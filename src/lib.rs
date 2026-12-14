//! Local document loading with a single Rust implementation for every binding.
mod batch;
pub use batch::{Batch, BatchItem};
pub use doctwill_chunking::{Chunk, chunks};
pub use doctwill_core::{
    Block, Document, Error, Format, Kind, Limits, Metadata, Options, Result, Source,
};
pub use doctwill_parsers::{Records, Rows};
use std::{fs::File, io::Read, path::Path};

#[derive(Default, Clone, Copy)]
pub struct Loader {
    pub options: Options,
}

fn open_file(path: &Path, max: usize) -> Result<File> {
    if !path.metadata()?.is_file() {
        return Err(Error::Invalid("expected a regular file".into()));
    }
    let file = File::open(path)?;
    if file.metadata()?.len() > max as u64 {
        return Err(Error::Limit("max_input_bytes", max));
    }
    Ok(file)
}

fn read_bytes(reader: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(Error::Limit("max_input_bytes", limit));
    }
    Ok(data)
}

impl Loader {
    pub fn load(&self, path: impl AsRef<Path>) -> Result<Document> {
        let path = path.as_ref();
        let limit = self.options.limits.max_input_bytes;
        let file = open_file(path, limit)?;
        Format::detect(path)?;
        self.load_bytes(path, read_bytes(file, limit)?)
    }

    pub fn load_bytes(&self, name: impl AsRef<Path>, data: Vec<u8>) -> Result<Document> {
        doctwill_parsers::parse(name.as_ref(), data, self.options)
    }

    /// Streaming CSV and TSV, without constructing a Document or Markdown string.
    pub fn rows(&self, path: impl AsRef<Path>) -> Result<Rows<std::io::Take<File>>> {
        let path = path.as_ref();
        let limit = self.options.limits.max_input_bytes;
        let file = open_file(path, limit)?;
        Rows::new(file.take(limit as u64), Format::detect(path)?, self.options)
    }

    /// Stream JSONL values paired with their one-based line numbers.
    pub fn records(&self, path: impl AsRef<Path>) -> Result<Records<std::io::Take<File>>> {
        let path = path.as_ref();
        let limit = self.options.limits.max_input_bytes;
        let file = open_file(path, limit)?;
        if Format::detect(path)? != Format::Jsonl {
            return Err(Error::Unsupported("record streaming requires JSONL".into()));
        }
        Ok(Records::new(file.take(limit as u64)))
    }

    /// A file, a directory tree or one archive. Members of archives are never unpacked to disk.
    pub fn batch(&self, path: impl AsRef<Path>, workers: usize) -> Result<Batch> {
        Batch::start(*self, path.as_ref().to_owned(), workers)
    }
}

pub fn load(path: impl AsRef<Path>) -> Result<Document> {
    Loader::default().load(path)
}
