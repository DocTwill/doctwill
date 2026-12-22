//! Opens the caller's file. An error names the path as the caller gave it.
use doctwill_core::{Error, Result};
use std::{
    fmt,
    fs::File,
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};

/// What is wrong with a path that cannot be read, in words, and the path as the caller gave it.
/// It stands inside [`Error::Io`], whose kind is the one the system reported.
#[derive(Debug)]
pub struct PathError {
    pub reason: String,
    pub path: PathBuf,
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.reason, self.path.display())
    }
}

impl std::error::Error for PathError {}

/// Names the path in an error of the file system. A relative path is told with the folder that it
/// was looked for in, since that is what is wrong with it most of the time.
pub(crate) fn named(path: &Path, error: io::Error) -> Error {
    let kind = error.kind();
    let reason = match kind {
        // A folder of the path that is a file holds no file either.
        ErrorKind::NotFound | ErrorKind::NotADirectory => match std::env::current_dir() {
            Ok(folder) if path.is_relative() => {
                format!("No such file in the current folder {}", folder.display())
            }
            _ => "No such file".into(),
        },
        ErrorKind::PermissionDenied => "Permission denied".into(),
        ErrorKind::IsADirectory => "A folder, not a file".into(),
        _ => error.to_string(),
    };
    let path = path.to_owned();
    io::Error::new(kind, PathError { reason, path }).into()
}

/// The file, and how many bytes it has now.
pub(crate) fn open_file(path: &Path, max: usize) -> Result<(File, usize)> {
    let meta = path.metadata().map_err(|error| named(path, error))?;
    if meta.is_dir() {
        return Err(named(path, ErrorKind::IsADirectory.into()));
    }
    if !meta.is_file() {
        let path = path.display();
        return Err(Error::Invalid(format!("{path} is not a regular file")));
    }
    let file = File::open(path).map_err(|error| named(path, error))?;
    let size = file.metadata()?.len();
    if size > max as u64 {
        return Err(Error::Limit("max_input_bytes", max));
    }
    Ok((file, size as usize))
}

/// The whole of a file that has about this size.
pub(crate) fn read_bytes(mut file: impl Read, size: usize, limit: usize) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(size.min(limit));
    fill(&mut file, &mut data)?;
    let more = limit.saturating_sub(data.len()) as u64;
    file.take(more.saturating_add(1)).read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(Error::Limit("max_input_bytes", limit));
    }
    Ok(data)
}

/// Read into the room that is there. Most files are small, and come in one piece this way: a reader that
/// does not know the size asks the system for a few kilobytes at a time.
pub(crate) fn fill(source: &mut impl Read, data: &mut Vec<u8>) -> io::Result<()> {
    let mut end = data.len();
    data.resize(data.capacity().min(end + (256 << 10)), 0);
    while end < data.len() {
        match source.read(&mut data[end..]) {
            Ok(0) => break,
            Ok(n) => end += n,
            Err(error) if error.kind() == ErrorKind::Interrupted => (),
            Err(error) => return Err(error),
        }
    }
    data.truncate(end);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(path: &Path) -> (ErrorKind, String) {
        match open_file(path, 100) {
            Err(Error::Io(error)) => (error.kind(), error.to_string()),
            other => panic!("{other:?}"),
        }
    }

    /// Gives at most so many bytes at a time, and counts how often it is asked.
    struct Slow<'a>(&'a [u8], usize, usize);

    impl Read for Slow<'_> {
        fn read(&mut self, room: &mut [u8]) -> io::Result<usize> {
            self.2 += 1;
            if self.1 < 100 && self.2.is_multiple_of(3) {
                return Err(ErrorKind::Interrupted.into());
            }
            let most = room.len().min(self.1);
            self.0.read(&mut room[..most])
        }
    }

    #[test]
    fn a_file_is_read_whole_whatever_its_size_was_said_to_be() {
        let words: Vec<u8> = (0..700_000).map(|n| (n % 251) as u8).collect();
        for length in [0, 1, 5000, 262_144, 700_000] {
            let words = &words[..length];
            for size in [0, 1, length.saturating_sub(1), length, length + 9] {
                let whole = Slow(words, usize::MAX, 0);
                assert_eq!(read_bytes(whole, size, 700_000).unwrap(), words);
            }
            let pieces = Slow(words, 99, 0);
            assert_eq!(read_bytes(pieces, length, length).unwrap(), words);
            if length > 0 {
                let long = read_bytes(words, length, length - 1);
                assert!(matches!(long, Err(Error::Limit("max_input_bytes", _))));
            }
        }
        let mut file = Slow(&words[..200_000], usize::MAX, 0);
        read_bytes(&mut file, 200_000, 700_000).unwrap();
        assert_eq!(
            file.2, 2,
            "one call for the words, and one that finds the end"
        );
    }

    #[test]
    fn a_path_that_cannot_be_read_is_named_as_it_was_given() {
        let folder = tempfile::tempdir().unwrap();
        let missing = folder.path().join("plan.pdf");
        let (kind, text) = opened(&missing);
        assert_eq!(kind, ErrorKind::NotFound);
        assert_eq!(text, format!("No such file: {}", missing.display()));
        // A file stands where the path has a folder.
        std::fs::write(&missing, "words").unwrap();
        let inside = missing.join("page.pdf");
        let (_, text) = opened(&inside);
        assert_eq!(text, format!("No such file: {}", inside.display()));
        let (kind, text) = opened(folder.path());
        assert_eq!(kind, ErrorKind::IsADirectory);
        assert_eq!(
            text,
            format!("A folder, not a file: {}", folder.path().display())
        );
        let (_, text) = opened(Path::new("no/such/plan.pdf"));
        let here = std::env::current_dir().unwrap();
        assert_eq!(
            text,
            format!(
                "No such file in the current folder {}: no/such/plan.pdf",
                here.display()
            )
        );
    }
}
