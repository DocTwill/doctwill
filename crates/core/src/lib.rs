//! The versioned document model shared by Rust, Python and the CLI.
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("unsupported format: {0}")]
    Unsupported(String),
    #[error("invalid document: {0}")]
    Invalid(String),
    #[error("exceeded {0} ({1})")]
    Limit(&'static str, usize),
    #[error("invalid option: {0}")]
    Option(String),
}

pub fn invalid(error: impl std::fmt::Display) -> Error {
    Error::Invalid(error.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Txt,
    Md,
    Csv,
    Tsv,
    Json,
    Jsonl,
    Pdf,
    Docx,
    Pptx,
    Xlsx,
    Xlsm,
    Doc,
    Ppt,
    Pps,
    Xls,
    Html,
    Xml,
    Odt,
    Odp,
    Ods,
    Rtf,
    Eml,
}

impl Format {
    pub fn detect(path: &Path) -> Result<Self> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        Ok(match ext.as_str() {
            "txt" | "text" | "log" => Self::Txt,
            "md" | "markdown" => Self::Md,
            "csv" => Self::Csv,
            "tsv" => Self::Tsv,
            "json" => Self::Json,
            "jsonl" | "ndjson" => Self::Jsonl,
            "pdf" => Self::Pdf,
            "xls" => Self::Xls,
            "htm" | "html" => Self::Html,
            "xml" => Self::Xml,
            "odt" => Self::Odt,
            "odp" => Self::Odp,
            "ods" => Self::Ods,
            "eml" => Self::Eml,
            "rtf" => Self::Rtf,
            "doc" => Self::Doc,
            "ppt" => Self::Ppt,
            "pps" => Self::Pps,
            "xlsm" => Self::Xlsm,
            "docx" => Self::Docx,
            "pptx" => Self::Pptx,
            "xlsx" => Self::Xlsx,
            _ => return Err(Error::Unsupported(ext)),
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_output_bytes: usize,
    pub max_archive_bytes: usize,
    pub max_entries: usize,
    pub max_blocks: usize,
    pub max_cells: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 64 << 20,
            max_output_bytes: 128 << 20,
            max_archive_bytes: 256 << 20,
            max_entries: 4096,
            max_blocks: 1_000_000,
            max_cells: 10_000_000,
        }
    }
}
#[derive(Debug, Default, Clone, Copy)]
pub struct Options {
    pub limits: Limits,
    pub delimiter: Option<u8>,
    pub strict_jsonl: bool,
}

#[derive(Debug, Serialize)]
pub struct Metadata {
    pub filename: String,
    pub format: Format,
    pub size_bytes: usize,
    pub sha256: String,
    #[serde(flatten)]
    pub fields: BTreeMap<&'static str, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Source {
    Lines { first: usize, last: usize },
    Row { row: usize },
    Sheet { sheet: String, row: Option<usize> },
    Element { element: usize },
    Slide { slide: usize },
    Page { page: usize },
    Document,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Heading,
    Text,
    Table,
    TableHeader,
    TableRow,
    Record,
    Code,
}

/// Half-open UTF-8 offsets in the rendered Markdown. Sources are one-based.
#[derive(Debug, Serialize)]
pub struct Block {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
    pub level: Option<u8>,
    pub source: Source,
}

#[derive(Debug, Serialize)]
pub struct Document {
    pub schema_version: u8,
    pub metadata: Metadata,
    pub content: String,
    pub blocks: Vec<Block>,
    pub warnings: Vec<String>,
}

impl Document {
    pub fn block_text(&self, block: &Block) -> Option<&str> {
        self.content.get(block.start..block.end)
    }
}

pub struct Builder {
    pub doc: Document,
    pub limits: Limits,
}
impl Builder {
    pub fn new(path: &Path, format: Format, bytes: &[u8], limits: Limits) -> Result<Self> {
        if bytes.len() > limits.max_input_bytes {
            return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
        }
        let metadata = Metadata {
            filename: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            format,
            size_bytes: bytes.len(),
            sha256: format!("{:x}", Sha256::digest(bytes)),
            fields: BTreeMap::new(),
        };
        Ok(Self {
            doc: Document {
                schema_version: 1,
                metadata,
                content: String::new(),
                blocks: Vec::new(),
                warnings: Vec::new(),
            },
            limits,
        })
    }
    pub fn field(&mut self, key: &'static str, value: impl Into<Value>) {
        self.doc.metadata.fields.insert(key, value.into());
    }
    pub fn warn(&mut self, message: String) {
        match self.doc.warnings.len() {
            0..100 => self.doc.warnings.push(message),
            100 => self.doc.warnings.push("Further warnings omitted".into()),
            _ => (),
        }
    }
    pub fn append(&mut self, text: &str) -> Result<()> {
        if text.len()
            > self
                .limits
                .max_output_bytes
                .saturating_sub(self.doc.content.len())
        {
            return Err(Error::Limit(
                "max_output_bytes",
                self.limits.max_output_bytes,
            ));
        }
        self.doc.content.push_str(text);
        Ok(())
    }
    pub fn finish_block(
        &mut self,
        start: usize,
        kind: Kind,
        source: Source,
        level: Option<u8>,
    ) -> Result<()> {
        if self.doc.blocks.len() >= self.limits.max_blocks {
            return Err(Error::Limit("max_blocks", self.limits.max_blocks));
        }
        self.doc.blocks.push(Block {
            start,
            end: self.doc.content.len(),
            kind,
            level,
            source,
        });
        Ok(())
    }
    pub fn block(
        &mut self,
        text: &str,
        kind: Kind,
        source: Source,
        level: Option<u8>,
    ) -> Result<()> {
        if !self.doc.content.is_empty() {
            self.append("\n\n")?;
        }
        let start = self.doc.content.len();
        self.append(text)?;
        self.finish_block(start, kind, source, level)
    }
}
