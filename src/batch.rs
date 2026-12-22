mod window;

use crate::{
    Document, Error, Format, Loader, Result, archive,
    input::{named, open_file, read_bytes},
    reading, route,
};
use doctwill_core::invalid;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
    thread::{self, JoinHandle},
    time::Duration,
};
use window::Window;
pub use window::{before_ocr, start_ocr, stop_batch};

/// The input bytes in flight and the results waiting for their turn share
/// this budget. A single larger file is allowed, subject to the loader limits.
#[derive(Clone, Copy, Debug)]
pub struct BatchOptions {
    /// Concurrent readers, from 1 through 64.
    pub workers: usize,
    /// Positive admission budget in bytes. Passing a worker count alone gives 256 MiB.
    /// Readers already running can finish with results that exceed the budget.
    pub max_batch_bytes: usize,
}

impl BatchOptions {
    #[doc(hidden)]
    pub fn validate(self) -> Result<()> {
        if !(1..=64).contains(&self.workers) {
            return Err(Error::Option("workers must be in 1..=64".into()));
        }
        if self.max_batch_bytes == 0 {
            return Err(Error::Option("max_batch_bytes must be positive".into()));
        }
        Ok(())
    }
}

impl From<usize> for BatchOptions {
    fn from(workers: usize) -> Self {
        Self {
            workers,
            // The read-ahead keeps its 256 MiB when one file may expand further.
            max_batch_bytes: 256 << 20,
        }
    }
}

pub struct BatchItem<T = Document> {
    pub duration: Duration,
    pub path: String,
    pub result: Result<T>,
}

pub struct Batch<T = Document> {
    window: Arc<Window<T>>,
    producer: Option<JoinHandle<()>>,
}

impl<T> Drop for Batch<T> {
    fn drop(&mut self) {
        self.window.cancel();
        if let Some(thread) = self.producer.take() {
            let _ = thread.join();
        }
    }
}

impl<T> Iterator for Batch<T> {
    type Item = Result<BatchItem<T>>;
    fn next(&mut self) -> Option<Self::Item> {
        self.window.next(None).expect("no timeout")
    }
}

#[derive(Debug)]
pub struct Timeout;

impl<T> Batch<T> {
    /// Prevent new callbacks before releasing the interpreter lock to join.
    #[doc(hidden)]
    pub fn cancel(&self) {
        self.window.cancel();
    }

    /// Whether the consumer is handling the previous item outside next().
    #[doc(hidden)]
    pub fn outside(&self, outside: bool) {
        self.window.outside(outside);
    }

    /// Let a caller such as Python check for signals during a long read.
    pub fn next_timeout(
        &mut self,
        timeout: Duration,
    ) -> std::result::Result<Option<Result<BatchItem<T>>>, Timeout> {
        self.window.next(Some(timeout))
    }
}

/// Inputs for the higher-level Python readers. A caller-supplied iterator
/// remains lazy, including for mixtures of files, streams and in-memory bytes.
#[doc(hidden)]
pub enum BatchInput {
    Path(String, PathBuf),
    Bytes(String, usize, Box<dyn FnOnce() -> Vec<u8> + Send>),
    Failed(String, Error),
}

#[doc(hidden)]
pub enum Inputs {
    Root(PathBuf),
    Directory(PathBuf),
    List(Vec<PathBuf>),
    Stream(Box<dyn Iterator<Item = Result<BatchInput>> + Send>),
    Single(InputFile),
    Archive(&'static str, Vec<u8>),
}

enum Input {
    File(File, usize, usize),
    Member(Result<Vec<u8>>),
}

impl Input {
    fn read(self, adjust: impl FnMut(usize, usize)) -> Result<Vec<u8>> {
        match self {
            Self::File(file, size, limit) => read_file(file, size, limit, adjust),
            Self::Member(data) => data,
        }
    }
}

// Metadata is an admission estimate. A growing log can have more bytes by
// the time it is read, and a truncated one has fewer. Like load(), read to
// EOF or the input limit. Only an archive promises an exact member size.
fn read_file(
    mut source: impl Read,
    size: usize,
    limit: usize,
    mut adjust: impl FnMut(usize, usize),
) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size).map_err(invalid)?;
    let mut charged = size;
    loop {
        doctwill_core::cancel::check()?;
        let room = limit.saturating_sub(data.len());
        let next = (256 << 10).min(room.saturating_add(1));
        let n = source.by_ref().take(next as u64).read_to_end(&mut data)?;
        if data.len() > limit {
            return Err(Error::Limit("max_input_bytes", limit));
        }
        if data.len() > charged || (n < next && data.len() < charged) {
            adjust(charged, data.len());
            charged = data.len();
        }
        if n < next {
            return Ok(data);
        }
    }
}

fn read_member(source: impl Read, size: usize) -> Result<Vec<u8>> {
    match read_file(source, size, size, |_, _| {}) {
        Ok(data) if data.len() == size => Ok(data),
        Err(error @ Error::Io(_)) => Err(error),
        _ => Err(invalid("archive member size mismatch")),
    }
}

/// Safe, bounded member bytes for consumers which need more than one source view.
pub struct InputFile {
    pub path: String,
    pub data: Result<Vec<u8>>,
}

pub struct InputFiles(FileStream);

enum FileStream {
    Single(Option<InputFile>),
    Many(Batch<Vec<u8>>),
}
impl Iterator for InputFiles {
    type Item = Result<InputFile>;
    fn next(&mut self) -> Option<Self::Item> {
        let stream = match &mut self.0 {
            FileStream::Single(file) => return file.take().map(Ok),
            FileStream::Many(stream) => stream,
        };
        stream.next().map(|item| {
            item.map(|item| InputFile {
                path: item.path,
                data: item.result,
            })
        })
    }
}
impl InputFiles {
    pub fn open(loader: Loader, path: PathBuf) -> Result<Self> {
        let source = Inputs::open(&loader, path)?;
        if let Inputs::Single(file) = source {
            return Ok(Self(FileStream::Single(Some(file))));
        }
        // Keep the raw byte stream pull-based, including for large archives.
        Batch::launch(
            loader,
            source,
            BatchOptions {
                workers: 1,
                max_batch_bytes: 1,
            },
            true,
            |_, _, bytes| Ok(bytes),
            Vec::capacity,
        )
        .map(|batch| Self(FileStream::Many(batch)))
    }
}

struct Producer<'a, T> {
    loader: &'a Loader,
    window: &'a Window<T>,
    all_files: bool,
    archive_bytes: usize,
    start: &'a mut dyn FnMut() -> Result<()>,
}

impl Batch<Vec<u8>> {
    /// A Python video batch admits bytes in parallel but must send recordings
    /// only for the document the caller is currently pulling.
    #[doc(hidden)]
    pub fn inputs(
        loader: Loader,
        paths: Inputs,
        options: BatchOptions,
        all_files: bool,
    ) -> Result<Self> {
        Self::launch(
            loader,
            paths,
            options,
            all_files,
            |_, _, bytes| Ok(bytes),
            Vec::capacity,
        )
    }
}

impl Batch {
    pub(crate) fn start(loader: Loader, paths: Inputs, options: BatchOptions) -> Result<Self> {
        Self::launch(
            loader,
            paths,
            options,
            false,
            |loader, name, data| loader.load_bytes(name, data),
            Document::buffered_bytes,
        )
    }
}

fn thread(name: &str) -> thread::Builder {
    thread::Builder::new().name(name.into()).stack_size(8 << 20)
}

impl<T: Send + 'static> Batch<T> {
    /// Parse every file, including those without a recognized extension.
    /// Used by bindings that always route by content and build specialized
    /// results such as a workbook index.
    #[doc(hidden)]
    pub fn read_with(
        loader: Loader,
        paths: Inputs,
        options: BatchOptions,
        parse: impl Fn(&Loader, &str, Vec<u8>) -> Result<T> + Send + Sync + 'static,
        size: fn(&T) -> usize,
    ) -> Result<Self> {
        Self::launch(loader, paths, options, true, parse, size)
    }

    fn launch(
        loader: Loader,
        paths: Inputs,
        options: BatchOptions,
        all_files: bool,
        parse: impl Fn(&Loader, &str, Vec<u8>) -> Result<T> + Send + Sync + 'static,
        size: fn(&T) -> usize,
    ) -> Result<Self> {
        options.validate()?;
        let window = Arc::new(Window::new(
            options,
            loader.services.ocr.is_some() || loader.services.video.is_some(),
        ));
        let reader = window.clone();
        let producer = thread("doctwill-batch").spawn(move || {
            let window = reader;
            let parse = Arc::new(parse);
            let mut workers = Vec::new();
            // Grow only as files arrive. A small directory or archive should
            // not have to start the entire requested pool.
            let mut start = || -> Result<()> {
                if workers.len() < options.workers {
                    let window = window.clone();
                    let loader = loader.clone();
                    let parse = parse.clone();
                    workers.push(thread("doctwill-reader").spawn(move || {
                        window.register();
                        window.worker(&loader, &*parse, size);
                    })?);
                }
                Ok(())
            };
            window.register();
            let mut producer = Producer {
                loader: &loader,
                window: &window,
                all_files,
                archive_bytes: 0,
                start: &mut start,
            };
            let result = reading("batch input", || producer.run(paths));
            window.finish(result);
            for worker in workers {
                let _ = worker.join();
            }
        })?;
        Ok(Self {
            window,
            producer: Some(producer),
        })
    }
}

/// The name of a file or folder found under `root`, with forward slashes.
fn relative(root: &Path, path: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(root)
        .map_err(invalid)?
        .to_string_lossy()
        .replace('\\', "/"))
}

/// A folder's device and inode, the same under every path that reaches it.
#[cfg(unix)]
fn folder_id(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|meta| (meta.dev(), meta.ino()))
}

/// Windows reports junctions and folder links as links, which the walk does
/// not follow, so no folder can be reached from inside itself.
#[cfg(not(unix))]
fn folder_id(_: &Path) -> Option<(u64, u64)> {
    None
}

/// Whether gzip data holds a TAR archive rather than one compressed file.
fn holds_tar(data: &[u8]) -> bool {
    let mut head = Vec::with_capacity(512);
    let read = flate2::read::MultiGzDecoder::new(data)
        .take(512)
        .read_to_end(&mut head);
    read.is_ok() && head.get(257..262) == Some(&b"ustar"[..])
}

impl Inputs {
    // Reading a plain file needs no producer, worker or rendezvous. Keep the
    // bytes already used to distinguish a document from an archive.
    pub fn open(loader: &Loader, path: PathBuf) -> Result<Self> {
        reading("input file", || Self::inspect(loader, path))
    }

    fn inspect(loader: &Loader, path: PathBuf) -> Result<Self> {
        if path.is_dir() {
            return Ok(Self::Directory(path));
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let lower = name.to_ascii_lowercase();
        let limit = loader.options.limits.max_input_bytes;
        let file = open_file(&path, limit)?;
        let size = file.metadata()?.len();
        if size > limit as u64 {
            return Err(Error::Limit("max_input_bytes", limit));
        }
        let size = size as usize;
        let data = read_file(file, size, limit, |_, _| {})?;
        let data = doctwill_parsers::project_input(&path, data, loader.options.limits)?;
        // The content decides whether the file is an archive. The name decides
        // only when the content shows neither an archive nor a document, as in
        // a damaged ZIP or an old TAR without its magic.
        let shown = match archive(&data) {
            Some("gzip") if !holds_tar(&data) => None,
            other => other,
        };
        let named = if lower.ends_with(".zip") {
            Some("ZIP")
        } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Some("gzip")
        } else if lower.ends_with(".tar") {
            Some("TAR")
        } else {
            None
        };
        let kind = shown.or_else(|| named.filter(|_| route(&path, &data).is_err()));
        Ok(match kind {
            Some(kind @ ("ZIP" | "gzip" | "TAR")) => Self::Archive(kind, data),
            _ => Self::Single(InputFile {
                path: name,
                data: Ok(data),
            }),
        })
    }
}

impl<T> Producer<'_, T> {
    fn run(&mut self, paths: Inputs) -> Result<()> {
        match paths {
            Inputs::Single(file) => {
                (self.start)()?;
                let size = file.data.as_ref().map_or(0, Vec::len);
                self.window
                    .submit(file.path, size, 0, || Input::Member(file.data))
            }
            Inputs::Archive(kind, data) => self.archive(kind, data),
            Inputs::Directory(path) => self.directory(&path),
            Inputs::Root(path) => self.run(Inputs::open(self.loader, path)?),
            Inputs::Stream(paths) => {
                let limit = self.loader.options.limits.max_input_bytes;
                let mut paths = paths;
                loop {
                    self.window.check()?;
                    let Some(input) = paths.next() else { break };
                    match input? {
                        BatchInput::Path(name, path) => self.path(name, &path)?,
                        BatchInput::Failed(name, error) => {
                            (self.start)()?;
                            self.error(name, error)?;
                        }
                        BatchInput::Bytes(name, size, read) => {
                            (self.start)()?;
                            if size > limit {
                                self.error(name, Error::Limit("max_input_bytes", limit))?;
                            } else {
                                self.window
                                    .submit(name, size, 0, || Input::Member(Ok(read())))?;
                            }
                        }
                    }
                }
                Ok(())
            }
            Inputs::List(paths) => {
                for path in paths {
                    self.path(path.to_string_lossy().into_owned(), &path)?;
                }
                Ok(())
            }
        }
    }

    fn archive(&mut self, kind: &'static str, data: Vec<u8>) -> Result<()> {
        self.archive_bytes = data.capacity();
        match kind {
            "ZIP" => self.zip(io::Cursor::new(data)),
            "gzip" => self.tar(flate2::read::MultiGzDecoder::new(&data[..])),
            "TAR" => self.tar(&data[..]),
            _ => Err(invalid("unknown archive type")),
        }
    }

    fn error(&self, name: String, error: Error) -> Result<()> {
        self.window
            .submit(name, 0, self.archive_bytes, || Input::Member(Err(error)))
    }

    fn path(&mut self, name: String, path: &Path) -> Result<()> {
        self.window.check()?;
        (self.start)()?;
        if matches!(Format::detect(path), Ok(Format::Pbip | Format::Pbir)) {
            let limits = self.loader.options.limits;
            let read = || {
                let file = open_file(path, limits.max_input_bytes)?;
                let data = read_bytes(file, limits.max_input_bytes)?;
                doctwill_parsers::project_input(path, data, limits)
            };
            let result = reading("Power BI project", read);
            let size = result.as_ref().map_or(0, Vec::len);
            return self.window.submit(name, size, 0, || Input::Member(result));
        }
        let limit = self.loader.options.limits.max_input_bytes;
        let open = || -> Result<_> {
            let file = open_file(path, limit)?;
            let size = file.metadata()?.len();
            if size > limit as u64 {
                return Err(Error::Limit("max_input_bytes", limit));
            }
            Ok((file, size as usize))
        };
        match open() {
            Ok((file, size)) => self
                .window
                .submit(name, size, 0, || Input::File(file, size, limit)),
            Err(error) => self.error(name, error),
        }
    }

    /// Every file of a folder the caller names is read, however many there
    /// are. `max_entries` guards archives, whose listing comes from the data
    /// itself; a folder on the caller's disk is not such data. Links are not
    /// followed: an entry that is a link is neither a file nor a folder here.
    /// A mount can still place a folder inside itself, so a folder that is one
    /// of its own parents is reported and not entered again.
    fn directory(&mut self, root: &Path) -> Result<()> {
        let exclude = self
            .loader
            .services
            .cache_dir
            .as_ref()
            .and_then(|dir| dir.canonicalize().ok());
        // Each path still to visit, with the number of folders above it.
        let mut stack = vec![(root.to_owned(), 0)];
        // The folders from the root down to the one being listed.
        let mut parents = Vec::new();
        while let Some((path, depth)) = stack.pop() {
            self.window.check()?;
            if path.is_dir() {
                if path.extension().is_some_and(|s| s == "Report")
                    && path.join("definition.pbir").symlink_metadata().is_ok()
                {
                    let entry = path.join("definition.pbir");
                    self.path(relative(root, &entry)?, &entry)?;
                    continue;
                }
                if doctwill_parsers::is_model_dir(&path) {
                    (self.start)()?;
                    let data =
                        doctwill_parsers::standalone_model(&path, self.loader.options.limits);
                    let size = data.as_ref().map_or(0, Vec::len);
                    let name = if path == root {
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    } else {
                        relative(root, &path)?
                    };
                    self.window.submit(name, size, 0, || Input::Member(data))?;
                    continue;
                }
                parents.truncate(depth);
                let id = folder_id(&path);
                if id.is_some() && parents.contains(&id) {
                    let error = io::Error::other(
                        "this folder is the same folder as one above it, mounted inside \
                         itself: its files are read there, once",
                    );
                    self.error(relative(root, &path)?, error.into())?;
                    continue;
                }
                parents.push(id);
                let mut children = Vec::new();
                for entry in fs::read_dir(&path).map_err(|error| named(&path, error))? {
                    self.window.check()?;
                    let entry = entry?;
                    let ty = entry.file_type()?;
                    if ty.is_dir()
                        && exclude.as_ref().is_some_and(|cache| {
                            entry.path().canonicalize().ok().as_ref() == Some(cache)
                        })
                    {
                        continue;
                    }
                    if ty.is_file() || ty.is_dir() {
                        children.push(entry.path());
                    }
                }
                // Consume each referenced component exactly once. A Fabric
                // checkout can contain reports without any .pbip entry.
                let mut referenced = HashSet::new();
                for child in &children {
                    if child
                        .extension()
                        .is_some_and(|s| s == "Report" || s.eq_ignore_ascii_case("pbip"))
                        && let Ok(sibling) =
                            doctwill_parsers::referenced_sibling(child, self.loader.options.limits)
                        && (!child.is_dir() || doctwill_parsers::is_model_dir(&sibling))
                    {
                        referenced.insert(sibling);
                    }
                }
                children.retain(|p| !referenced.contains(p));
                children.sort_unstable();
                stack.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
            } else if self.all_files || Format::is_read_in_batch(&path) {
                self.path(relative(root, &path)?, &path)?;
            }
        }
        Ok(())
    }

    fn member(
        &mut self,
        raw: &str,
        regular: bool,
        size: u64,
        source: impl Read,
        seen: &mut HashSet<String>,
    ) -> Result<()> {
        (self.start)()?;
        let mut name = String::new();
        for part in raw.split('/') {
            if part == "." {
                continue;
            }
            if part.is_empty() || part == ".." || part.contains(['\\', ':', '\0']) {
                return self.error(raw.to_owned(), invalid("invalid archive path"));
            }
            if !name.is_empty() {
                name.push('/');
            }
            name.push_str(part);
        }
        let limit = self.loader.options.limits.max_input_bytes;
        let error = if name.is_empty() || !regular {
            Some(invalid("expected a regular archive member"))
        } else if !seen.insert(name.clone()) {
            Some(invalid("duplicate archive member"))
        } else if size > limit as u64 {
            Some(Error::Limit("max_input_bytes", limit))
        } else if !self.all_files && !Format::is_read_in_batch(Path::new(&name)) {
            Format::detect(Path::new(&name)).err()
        } else {
            None
        };
        if let Some(error) = error {
            return self.error(name, error);
        }
        self.window
            .submit(name, size as usize, self.archive_bytes, || {
                Input::Member(reading("archive member", || {
                    read_member(source, size as usize)
                }))
            })
    }

    fn zip(&mut self, file: impl Read + io::Seek) -> Result<()> {
        let limits = self.loader.options.limits;
        let mut archive = zip::ZipArchive::new(file).map_err(invalid)?;
        if archive.len() > limits.max_entries {
            return Err(Error::Limit("max_entries", limits.max_entries));
        }
        let mut projects = doctwill_parsers::ArchiveProjects::scan(&mut archive, limits)?;
        let mut remaining = limits.max_archive_bytes as u64;
        let mut seen = HashSet::new();
        for i in 0..archive.len() {
            self.window.check()?;
            if projects.internal(i) {
                continue;
            }
            if let Some(result) = projects.package(&mut archive, i, limits) {
                (self.start)()?;
                let name = if let Some(model) = projects.model_name(i) {
                    model.to_owned()
                } else {
                    archive
                        .by_index_data(i)
                        .map_err(invalid)?
                        .name()
                        .map_err(invalid)?
                        .into_owned()
                };
                let size = result.as_ref().map_or(0, Vec::len);
                self.window
                    .submit(name, size, self.archive_bytes, || Input::Member(result))?;
                continue;
            }
            let mut entry = archive.by_index(i).map_err(invalid)?;
            if entry.is_dir() {
                continue;
            }
            let size = entry.size();
            remaining = remaining
                .checked_sub(size)
                .ok_or(Error::Limit("max_archive_bytes", limits.max_archive_bytes))?;
            let name = entry.name().map_err(invalid)?.into_owned();
            self.member(
                &name,
                entry.is_file() && !entry.is_symlink(),
                size,
                (&mut entry).take(size.saturating_add(1)),
                &mut seen,
            )?;
        }
        Ok(())
    }

    fn tar(&mut self, stream: impl Read) -> Result<()> {
        let limits = self.loader.options.limits;
        // Bound headers and extension records as well as regular file payloads.
        let overhead = limits
            .max_entries
            .saturating_mul(2048)
            .saturating_add(10240);
        let mut archive = tar::Archive::new(
            stream.take(limits.max_archive_bytes.saturating_add(overhead) as u64),
        );
        let mut seen = HashSet::new();
        let mut remaining = limits.max_archive_bytes as u64;
        for (i, entry) in archive.entries()?.enumerate() {
            self.window.check()?;
            if i >= limits.max_entries {
                return Err(Error::Limit("max_entries", limits.max_entries));
            }
            let entry = entry?;
            let kind = entry.header().entry_type();
            if kind.is_dir() {
                continue;
            }
            let name = String::from_utf8(entry.path_bytes().into_owned()).map_err(invalid)?;
            let size = entry.size();
            remaining = remaining
                .checked_sub(size)
                .ok_or(Error::Limit("max_archive_bytes", limits.max_archive_bytes))?;
            self.member(&name, kind.is_file(), size, entry, &mut seen)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_uses_the_callers_thread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brief.txt");
        std::fs::write(&path, b"short").unwrap();
        let mut stream = InputFiles::open(Loader::default(), path).unwrap();
        assert!(matches!(stream.0, FileStream::Single(_)));
        assert_eq!(stream.next().unwrap().unwrap().data.unwrap(), b"short");
        assert!(stream.next().is_none());
    }

    #[test]
    fn disk_size_is_an_estimate_but_member_size_is_exact() {
        let data = &b"live log"[..];
        for estimate in [1, 8, 12] {
            let mut bytes = estimate;
            let read = read_file(data, estimate, 12, |old, new| bytes = bytes - old + new);
            assert_eq!(read.unwrap(), data);
            assert_eq!(bytes, data.len());
            assert_eq!(read_member(data, estimate).is_ok(), estimate == data.len());
        }
        assert!(matches!(
            read_file(data, 1, 6, |_, _| {}),
            Err(Error::Limit("max_input_bytes", 6))
        ));
    }
}
