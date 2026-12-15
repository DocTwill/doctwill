//! Local document loading with a single Rust implementation for every binding.
mod batch;
pub use batch::{Batch, BatchItem, InputFile, InputFiles};
pub use doctwill_chunking::{Chunk, Passage, chunks, passages};
pub use doctwill_core::{
    AgentView, Block, Document, Error, Format, Kind, Limits, Merge, Metadata, Options, ParentCell,
    Result, Source, Table, TableCell, TableStyle,
};
pub use doctwill_parsers::{Answer, Recognizer, Records, Rows, Services, Tesseract, biff};
use std::{fs::File, io::Read, path::Path};

#[derive(Default, Clone)]
pub struct Loader {
    pub options: Options,
    pub services: Services,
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
        self.services.load(name.as_ref(), data, self.options)
    }

    /// Streaming CSV and TSV, without constructing a Document or Markdown string.
    pub fn rows(&self, path: impl AsRef<Path>) -> Result<Rows<std::io::Take<File>>> {
        let path = path.as_ref();
        let limit = self.options.limits.max_input_bytes;
        let file = open_file(path, limit)?;
        self.require_utf8()?;
        Rows::new(file.take(limit as u64), Format::detect(path)?, self.options)
    }

    /// Stream JSONL values paired with their one-based line numbers.
    pub fn records(&self, path: impl AsRef<Path>) -> Result<Records<std::io::Take<File>>> {
        let path = path.as_ref();
        let limit = self.options.limits.max_input_bytes;
        let file = open_file(path, limit)?;
        self.require_utf8()?;
        if Format::detect(path)? != Format::Jsonl {
            return Err(Error::Unsupported("record streaming requires JSONL".into()));
        }
        Ok(Records::new(file.take(limit as u64)))
    }

    fn require_utf8(&self) -> Result<()> {
        if let Some(value) = &self.services.encoding
            && !value.eq_ignore_ascii_case("utf-8")
            && !value.eq_ignore_ascii_case("utf8")
        {
            return Err(Error::Option(
                "row and record streams require UTF-8. Use load() for other encodings".into(),
            ));
        }
        Ok(())
    }
    /// Load a caller-supplied list of individual files, preserving input order.
    pub fn batch_files(&self, paths: Vec<std::path::PathBuf>, workers: usize) -> Result<Batch> {
        if paths.len() > self.options.limits.max_entries {
            return Err(Error::Limit("max_entries", self.options.limits.max_entries));
        }
        Batch::start(self.clone(), batch::Inputs::List(paths), workers)
    }

    /// A file, a directory tree or one archive. Members of archives are never unpacked to disk.
    pub fn batch(&self, path: impl AsRef<Path>, workers: usize) -> Result<Batch> {
        Batch::start(
            self.clone(),
            batch::Inputs::Root(path.as_ref().to_owned()),
            workers,
        )
    }
}

pub fn load(path: impl AsRef<Path>) -> Result<Document> {
    Loader::default().load(path)
}
pub use doctwill_parsers::typed;
pub use doctwill_parsers::worksheet::{Note, RawRow, Worksheet};
