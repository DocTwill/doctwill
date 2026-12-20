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

pub(crate) fn open_file(path: &Path, max: usize) -> Result<File> {
    let meta = path.metadata().map_err(|error| named(path, error))?;
    if meta.is_dir() {
        return Err(named(path, ErrorKind::IsADirectory.into()));
    }
    if !meta.is_file() {
        let path = path.display();
        return Err(Error::Invalid(format!("{path} is not a regular file")));
    }
    let file = File::open(path).map_err(|error| named(path, error))?;
    if file.metadata()?.len() > max as u64 {
        return Err(Error::Limit("max_input_bytes", max));
    }
    Ok(file)
}

pub(crate) fn read_bytes(reader: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(Error::Limit("max_input_bytes", limit));
    }
    Ok(data)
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
