//! The versioned document model shared by Rust, Python and the CLI.
mod agent;
pub use agent::AgentView;
use serde::{Deserialize, Serialize};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    Dxf,
    Dwg,
    Html,
    Xml,
    Odt,
    Odp,
    Ods,
    Rtf,
    Eml,
    Png,
    Jpeg,
    Bmp,
    Webp,
    Tiff,
    Gif,
    Heic,
    Avif,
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
            "dxf" | "dxfb" => Self::Dxf,
            "dwg" => Self::Dwg,
            "htm" | "html" | "xhtml" => Self::Html,
            "xml" => Self::Xml,
            "odt" => Self::Odt,
            "odp" => Self::Odp,
            "ods" => Self::Ods,
            "png" => Self::Png,
            "jpeg" | "jpg" => Self::Jpeg,
            "bmp" => Self::Bmp,
            "webp" => Self::Webp,
            "tiff" | "tif" => Self::Tiff,
            "gif" => Self::Gif,
            "heic" | "heif" => Self::Heic,
            "avif" => Self::Avif,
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

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_output_bytes: usize,
    pub max_archive_bytes: usize,
    pub max_entries: usize,
    pub max_blocks: usize,
    pub max_cells: usize,
    pub max_media_bytes: usize,
    pub max_pixels: u64,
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
            max_media_bytes: 64 << 20,
            max_pixels: 32_000_000,
        }
    }
}
#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum TableStyle {
    #[default]
    MinimalHtml,
    StyledHtml,
    MarkdownGrid,
}
impl std::str::FromStr for TableStyle {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "minimal_html" => Ok(Self::MinimalHtml),
            "styled_html" => Ok(Self::StyledHtml),
            "markdown_grid" => Ok(Self::MarkdownGrid),
            _ => Err(Error::Option(format!("unknown table style {s}"))),
        }
    }
}
#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct Options {
    pub table_style: TableStyle,
    pub limits: Limits,
    pub delimiter: Option<u8>,
    pub strict_jsonl: bool,
    pub extract_images: bool,
    /// Retain PDF picture placements without decoding the raster.
    pub image_references: bool,
    /// Estimate distinct PDF OCR inputs without rendering or calling a provider.
    pub estimate_ocr: bool,
    /// Include document boundaries in Markdown used for text-only replay.
    pub location_markers: bool,
    pub force_ocr: bool,
    pub include_formulas: bool,
    /// Collect static spreadsheet workflow evidence, without running any macros.
    pub include_workflows: bool,
    /// Retain nonempty cells and merge anchors before Markdown escaping.
    pub include_table_cells: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Metadata {
    pub filename: String,
    pub format: Format,
    pub size_bytes: usize,
    pub sha256: String,
    #[serde(flatten)]
    pub fields: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Source {
    Cad {
        layout: String,
        layer: String,
        entity: String,
        handle: Option<String>,
        block: Option<String>,
        insert: Option<usize>,
        element: usize,
    },
    Cell {
        sheet: String,
        row: usize,
        column: usize,
    },
    Lines {
        first: usize,
        last: usize,
    },
    Row {
        row: usize,
    },
    Sheet {
        sheet: String,
        row: Option<usize>,
    },
    Element {
        element: usize,
    },
    Slide {
        slide: usize,
    },
    Page {
        page: usize,
    },
    Document,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Heading,
    Text,
    Table,
    TableHeader,
    TableRow,
    Record,
    Code,
    Image,
    Ocr,
    Caption,
}

/// Half-open UTF-8 offsets in the rendered Markdown. Sources are one-based.
#[derive(Debug, Serialize, Deserialize)]
pub struct Block {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
    pub level: Option<u8>,
    pub source: Source,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Document {
    pub schema_version: u8,
    pub metadata: Metadata,
    pub content: String,
    pub blocks: Vec<Block>,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub images: Vec<Picture>,
    #[serde(default)]
    pub tables: Vec<Table>,
    /// Native drawing graph and resolved CAD occurrences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cad: Option<Value>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Picture {
    pub source: Source,
    pub media_type: String,
    pub data: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Table {
    pub source: Source,
    /// Includes all the table blocks in [start_block, end_block).
    pub start_block: usize,
    pub end_block: usize,
    pub rows: usize,
    pub columns: usize,
    pub headers: Vec<String>,
    pub merges: Vec<Merge>,
    pub range: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<Vec<TableCell>>,
    /// The containing table and cell for a nested Word table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_cell: Option<ParentCell>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ParentCell {
    /// Zero-based index in Document.tables. Cell coordinates are one-based.
    pub table_index: usize,
    pub row: usize,
    pub column: usize,
}

/// One-based, table-local cell origin and its displayed text. Covered
/// positions have no separate value. Unlisted positions are empty.
#[derive(Debug, Serialize, Deserialize)]
pub struct TableCell {
    pub row: usize,
    pub column: usize,
    pub rowspan: usize,
    pub colspan: usize,
    pub text: String,
}

impl TableCell {
    pub fn single(row: usize, column: usize, text: &str) -> Self {
        Self {
            row,
            column,
            rowspan: 1,
            colspan: 1,
            text: text.to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Merge {
    /// One-based position in the rendered grid.
    pub row: usize,
    pub column: usize,
    pub rowspan: usize,
    pub colspan: usize,
}

impl Document {
    pub fn block_text(&self, block: &Block) -> Option<&str> {
        self.content.get(block.start..block.end)
    }
}

pub struct Builder {
    pub include_table_cells: bool,
    pending_marker: Option<(&'static str, usize)>,
    pub table_style: TableStyle,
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
            pending_marker: None,
            include_table_cells: false,
            table_style: TableStyle::default(),
            doc: Document {
                schema_version: 1,
                metadata,
                content: String::new(),
                blocks: Vec::new(),
                warnings: Vec::new(),
                images: vec![],
                tables: vec![],
                cad: None,
            },
            limits,
        })
    }
    pub fn field(&mut self, key: &'static str, value: impl Into<Value>) {
        self.doc
            .metadata
            .fields
            .insert(key.to_owned(), value.into());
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
    /// Defer the comment until there is real content. A failed scan or
    /// empty slide must remain empty, and the marker owns no source span.
    pub fn mark(&mut self, unit: &'static str, number: usize) {
        self.pending_marker = Some((unit, number));
    }
    pub fn start_block(&mut self) -> Result<usize> {
        if let Some((unit, number)) = self.pending_marker.take() {
            self.append(&format!("<!-- {unit} {number} -->\n\n"))?;
        }
        Ok(self.doc.content.len())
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
        let start = self.start_block()?;
        self.append(text)?;
        self.finish_block(start, kind, source, level)
    }
}
