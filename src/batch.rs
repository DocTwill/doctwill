use crate::{Document, Error, Format, Loader, Result, open_file, read_bytes};
use doctwill_core::invalid;
use rayon::prelude::*;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender},
};

pub struct BatchItem {
    pub duration: std::time::Duration,
    pub path: String,
    pub result: Result<Document>,
}

pub struct Batch(Receiver<Result<BatchItem>>);
impl Iterator for Batch {
    type Item = Result<BatchItem>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.recv().ok()
    }
}

pub(crate) enum Inputs {
    Root(PathBuf),
    List(Vec<PathBuf>),
}

enum Input {
    Path(PathBuf),
    Member(Result<Vec<u8>>),
}

/// Safe, bounded member bytes for consumers which need more than one source view.
pub struct InputFile {
    pub path: String,
    pub data: Result<Vec<u8>>,
}

pub struct InputFiles(Receiver<Result<InputFile>>);
impl Iterator for InputFiles {
    type Item = Result<InputFile>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.recv().ok()
    }
}
impl InputFiles {
    pub fn open(loader: Loader, path: PathBuf) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(0);
        Producer::launch(loader, Inputs::Root(path), 1, Sink::Files(tx))?;
        Ok(Self(rx))
    }
}

enum Sink {
    Documents(SyncSender<Result<BatchItem>>),
    Files(SyncSender<Result<InputFile>>),
}
struct Producer {
    loader: Loader,
    tx: Sink,
    pool: Option<rayon::ThreadPool>,
    pending: Vec<(String, Input)>,
    workers: usize,
}

impl Batch {
    pub(crate) fn start(loader: Loader, path: Inputs, workers: usize) -> Result<Self> {
        if !(1..=64).contains(&workers) {
            return Err(Error::Option("workers must be in 1..=64".into()));
        }
        let (tx, rx) = mpsc::sync_channel(0);
        Producer::launch(loader, path, workers, Sink::Documents(tx))?;
        Ok(Self(rx))
    }
}

impl Producer {
    fn launch(loader: Loader, path: Inputs, workers: usize, tx: Sink) -> Result<()> {
        // A rendezvous channel applies backpressure. Dropping the iterator disconnects the producer.
        std::thread::Builder::new()
            .name("doctwill-batch".into())
            .stack_size(8 << 20)
            .spawn(move || {
                let mut source = Producer {
                    loader,
                    tx,
                    pool: None,
                    pending: Vec::new(),
                    workers,
                };
                let result = source.run(path);
                let flushed = source.flush();
                if let Err(err) = result.and(flushed) {
                    match source.tx {
                        Sink::Files(tx) => {
                            let _ = tx.send(Err(err));
                        }
                        Sink::Documents(tx) => {
                            let _ = tx.send(Err(err));
                        }
                    }
                }
            })?;
        Ok(())
    }

    fn run(&mut self, paths: Inputs) -> Result<()> {
        if self.workers > 1 {
            self.pool = Some(
                rayon::ThreadPoolBuilder::new()
                    .num_threads(self.workers)
                    .stack_size(8 << 20)
                    .build()
                    .map_err(invalid)?,
            );
        }
        let path = match paths {
            Inputs::Root(ref path) => path.as_path(),
            Inputs::List(paths) => {
                for path in paths {
                    self.enqueue(path.to_string_lossy().into_owned(), Input::Path(path))?;
                }
                return Ok(());
            }
        };
        if path.is_dir() {
            return self.directory(path);
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let lower = name.to_ascii_lowercase();
        let limit = self.loader.options.limits.max_input_bytes;
        if lower.ends_with(".zip") {
            self.zip(open_file(path, limit)?)
        } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            self.tar(flate2::read::MultiGzDecoder::new(open_file(path, limit)?))
        } else if lower.ends_with(".tar") {
            self.tar(open_file(path, limit)?)
        } else {
            self.enqueue(name, Input::Path(path.to_owned()))
        }
    }

    fn enqueue(&mut self, name: String, input: Input) -> Result<()> {
        if let Sink::Files(tx) = &self.tx {
            let limit = self.loader.options.limits.max_input_bytes;
            let data = match input {
                Input::Path(file) => open_file(&file, limit).and_then(|f| read_bytes(f, limit)),
                Input::Member(data) => data,
            };
            return tx
                .send(Ok(InputFile { path: name, data }))
                .map_err(|_| Error::Io(io::ErrorKind::Interrupted.into()));
        }
        self.pending.push((name, input));
        if self.pending.len() >= self.workers {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        let Sink::Documents(tx) = &self.tx else {
            return Ok(());
        };
        let loader = &self.loader;
        let parse = |(path, input): (String, Input)| {
            let started = std::time::Instant::now();
            let result = match input {
                Input::Path(file) => loader.load(file),
                Input::Member(data) => data.and_then(|data| loader.load_bytes(&path, data)),
            };
            BatchItem {
                path,
                result,
                duration: started.elapsed(),
            }
        };
        let items: Vec<_> = if let Some(pool) = &self.pool {
            let jobs = std::mem::take(&mut self.pending);
            pool.install(|| jobs.into_par_iter().map(parse).collect())
        } else {
            self.pending.drain(..).map(parse).collect()
        };
        for item in items {
            tx.send(Ok(item))
                .map_err(|_| Error::Io(io::ErrorKind::Interrupted.into()))?;
        }
        Ok(())
    }

    fn directory(&mut self, root: &Path) -> Result<()> {
        let exclude = self
            .loader
            .services
            .cache_dir
            .as_ref()
            .and_then(|dir| dir.canonicalize().ok());
        let mut stack = vec![root.to_owned()];
        let mut count = 0;
        let max = self.loader.options.limits.max_entries;
        while let Some(path) = stack.pop() {
            if path.is_dir() {
                let mut children = Vec::new();
                for entry in fs::read_dir(path)? {
                    let entry = entry?;
                    count += 1;
                    if count > max {
                        return Err(Error::Limit("max_entries", max));
                    }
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
                children.sort_unstable();
                stack.extend(children.into_iter().rev());
            } else if matches!(self.tx, Sink::Files(_)) || Format::detect(&path).is_ok() {
                let name = path
                    .strip_prefix(root)
                    .map_err(invalid)?
                    .to_string_lossy()
                    .replace('\\', "/");
                self.enqueue(name, Input::Path(path))?;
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
        let mut name = String::new();
        for part in raw.split('/') {
            if part == "." {
                continue;
            }
            if part.is_empty() || part == ".." || part.contains(['\\', ':', '\0']) {
                return self.enqueue(
                    raw.to_owned(),
                    Input::Member(Err(invalid("invalid archive path"))),
                );
            }
            if !name.is_empty() {
                name.push('/');
            }
            name.push_str(part);
        }
        let limit = self.loader.options.limits.max_input_bytes;
        let data = if name.is_empty() || !regular {
            Err(invalid("expected a regular archive member"))
        } else if !seen.insert(name.clone()) {
            Err(invalid("duplicate archive member"))
        } else if size > limit as u64 {
            Err(Error::Limit("max_input_bytes", limit))
        } else {
            let allowed = if matches!(self.tx, Sink::Files(_)) {
                Ok(())
            } else {
                Format::detect(Path::new(&name)).map(|_| ())
            };
            allowed.and_then(|_| {
                let bytes = read_bytes(source, limit)?;
                if bytes.len() as u64 != size {
                    return Err(invalid("archive member size mismatch"));
                }
                Ok(bytes)
            })
        };
        self.enqueue(name, Input::Member(data))
    }

    fn zip(&mut self, file: File) -> Result<()> {
        let limits = self.loader.options.limits;
        let mut archive = zip::ZipArchive::new(file).map_err(invalid)?;
        if archive.len() > limits.max_entries {
            return Err(Error::Limit("max_entries", limits.max_entries));
        }
        let mut remaining = limits.max_archive_bytes as u64;
        let mut seen = HashSet::new();
        for i in 0..archive.len() {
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
