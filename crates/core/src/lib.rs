//! The versioned document model shared by Rust, Python and the CLI.
mod agent;
mod buffered;
#[doc(hidden)]
pub mod cancel;
#[doc(hidden)]
pub use buffered::json_bytes;
#[doc(hidden)]
pub mod comments;
pub mod emphasis;
#[doc(hidden)]
pub mod letters;
pub mod marks;
mod names;
#[doc(hidden)]
pub mod parts;
#[doc(hidden)]
pub mod plain;
mod programs;
#[doc(hidden)]
pub use programs::Programs;
mod quiet;
#[doc(hidden)]
pub mod scripts;
mod shown;
#[doc(hidden)]
pub mod signs;
#[doc(hidden)]
pub mod silent;
#[doc(hidden)]
pub mod titles;
pub use agent::AgentView;
#[doc(hidden)]
pub use names::{Sought, brief_names, end_name, shorter_names};
#[doc(hidden)]
pub use quiet::{callback, quietly, reading};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
pub use shown::{ABOVE, SAME, Shown, is_amount, is_covered, is_currency, is_number};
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
    /// A setting that cannot be used, or a program or its data that it needs and that is missing.
    /// The sentence stands alone: where Tesseract is not installed, no option is wrong.
    #[error("{0}")]
    Option(String),
}

pub fn invalid(error: impl std::fmt::Display) -> Error {
    let reason = error.to_string();
    let explanation = match reason.as_str() {
        "invalid Zip archive: Could not find EOCD" => "The end of the file is missing or damaged.",
        s if s.starts_with("invalid Zip archive:") => {
            "The list of files inside the document is damaged."
        }
        "unexpected end of file"
        | "failed to fill whole buffer"
        | "unexpected end of file while parsing" => {
            "The file ends before all its data can be read."
        }
        "invalid checksum" | "Invalid checksum" | "CRC32 checksum failed" => {
            "The data does not match its saved checksum."
        }
        _ => return Error::Invalid(reason),
    };
    Error::Invalid(format!("{explanation} ({reason})"))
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
    Pbix,
    Pbit,
    Pbip,
    Pbir,
    Bim,
    Tmdl,
    Doc,
    Ppt,
    Pps,
    Xls,
    Slk,
    Dif,
    Gnumeric,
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
    Dib,
    Ico,
    Pnm,
    Tga,
    Pcx,
    Psd,
    Pict,
    Eps,
    Jp2,
    Jxl,
    Jxr,
    Emf,
    Wmf,
    Svg,
    Sgi,
    Ras,
    Xbm,
    Xpm,
    Xwd,
    Wbmp,
    Qoi,
    Hdr,
    Exr,
    Dpx,
    Cin,
    Fits,
    Dds,
    Iff,
    Gem,
    Pix,
    Pgx,
    Pic,
    Pcd,
    Cals,
    Jbig2,
    Dcm,
}

impl Format {
    /// Formats decoded by the common picture reader.
    pub fn is_picture(self) -> bool {
        use Format::*;
        matches!(
            self,
            Png | Jpeg
                | Bmp
                | Webp
                | Tiff
                | Gif
                | Heic
                | Avif
                | Dib
                | Ico
                | Pnm
                | Tga
                | Pcx
                | Psd
                | Pict
                | Eps
                | Jp2
                | Jxl
                | Jxr
                | Emf
                | Wmf
                | Svg
                | Sgi
                | Ras
                | Xbm
                | Xpm
                | Xwd
                | Wbmp
                | Qoi
                | Hdr
                | Exr
                | Dpx
                | Cin
                | Fits
                | Dds
                | Iff
                | Gem
                | Pix
                | Pgx
                | Pic
                | Pcd
                | Cals
                | Jbig2
                | Dcm
        )
    }

    /// Whether a batch reads a file with this name from a folder or an archive: the endings that
    /// [Format::detect] knows, and those of templates, add-ins and flat XML files. The content of the
    /// latter says what they are.
    #[doc(hidden)]
    pub fn is_read_in_batch(path: &Path) -> bool {
        Self::detect(path).is_ok() || KNOWN_BY_CONTENT.contains(&ending(path).as_str())
    }

    pub fn detect(path: &Path) -> Result<Self> {
        let ext = ending(path);
        Ok(match ext.as_str() {
            "txt" | "text" | "log" => Self::Txt,
            "md" | "markdown" => Self::Md,
            "csv" => Self::Csv,
            "tsv" => Self::Tsv,
            "json" => Self::Json,
            "jsonl" | "ndjson" => Self::Jsonl,
            "pdf" => Self::Pdf,
            "xls" => Self::Xls,
            "slk" | "sylk" => Self::Slk,
            "dif" => Self::Dif,
            "gnumeric" => Self::Gnumeric,
            "dxf" | "dxfb" => Self::Dxf,
            "dwg" => Self::Dwg,
            "htm" | "html" | "xhtml" => Self::Html,
            "xml" => Self::Xml,
            "odt" => Self::Odt,
            "odp" => Self::Odp,
            "ods" => Self::Ods,
            "png" | "apng" | "mng" | "jng" => Self::Png,
            "jpeg" | "jpg" | "jpe" | "jfif" | "mpo" | "jls" => Self::Jpeg,
            "bmp" => Self::Bmp,
            "webp" => Self::Webp,
            "tiff" | "tif" => Self::Tiff,
            "gif" => Self::Gif,
            "heic" | "heif" => Self::Heic,
            "avif" => Self::Avif,
            "ico" | "cur" => Self::Ico,
            "dib" => Self::Dib,
            "pnm" | "ppm" | "pgm" | "pbm" | "pam" | "pfm" | "phm" => Self::Pnm,
            "pcx" | "dcx" => Self::Pcx,
            "tga" => Self::Tga,
            "psd" | "psb" => Self::Psd,
            "pict" | "pct" => Self::Pict,
            "jp2" | "j2k" | "j2c" | "jpf" => Self::Jp2,
            "jxr" | "wdp" | "hdp" => Self::Jxr,
            "jxl" => Self::Jxl,
            "emf" | "emz" => Self::Emf,
            "wmf" | "wmz" => Self::Wmf,
            "svg" | "svgz" => Self::Svg,
            "eps" | "epsi" | "ept" => Self::Eps,
            "sgi" => Self::Sgi,
            "ras" => Self::Ras,
            "xbm" => Self::Xbm,
            "xpm" => Self::Xpm,
            "xwd" => Self::Xwd,
            "wbmp" => Self::Wbmp,
            "qoi" => Self::Qoi,
            "hdr" => Self::Hdr,
            "exr" => Self::Exr,
            "dpx" => Self::Dpx,
            "cin" => Self::Cin,
            "fits" | "fts" => Self::Fits,
            "dds" => Self::Dds,
            "iff" | "ilbm" | "lbm" => Self::Iff,
            "pgx" => Self::Pgx,
            "gem" => Self::Gem,
            "pix" => Self::Pix,
            "pic" => Self::Pic,
            "pcd" => Self::Pcd,
            "cals" => Self::Cals,
            "jbig2" | "jb2" => Self::Jbig2,
            "dcm" | "dicom" => Self::Dcm,
            "eml" => Self::Eml,
            "rtf" => Self::Rtf,
            "doc" | "dot" => Self::Doc,
            "ppt" | "pot" => Self::Ppt,
            "pps" => Self::Pps,
            "xlsm" => Self::Xlsm,
            "pbix" => Self::Pbix,
            "pbit" => Self::Pbit,
            "pbip" => Self::Pbip,
            "pbir" => Self::Pbir,
            "bim" => Self::Bim,
            "tmdl" => Self::Tmdl,
            "docx" | "docm" | "dotx" | "dotm" => Self::Docx,
            "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" => Self::Pptx,
            "xlsx" => Self::Xlsx,
            _ => return Err(Error::Unsupported(ext)),
        })
    }
}

/// Endings of templates, add-ins, master documents and flat XML files of Excel, PowerPoint and
/// OpenDocument programs.
const KNOWN_BY_CONTENT: [&str; 14] = [
    "xltx", "xltm", "xlam", "xlt", "xla", "ppa", "ott", "odm", "oth", "ots", "otp", "fodt", "fods",
    "fodp",
];

fn ending(path: &Path) -> String {
    let ending = path.extension().and_then(|s| s.to_str());
    ending.unwrap_or("").to_ascii_lowercase()
}

/// Resource limits for one document or batch. Byte limits use binary units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Limits {
    /// Bytes in a single input, including an archive passed as input. Default 64 MiB.
    pub max_input_bytes: usize,
    /// Bytes of document text. Default 128 MiB. Serialized output may need more space.
    pub max_output_bytes: usize,
    /// Expanded archive bytes. Default 512 MiB; set it lower for untrusted uploads.
    pub max_archive_bytes: usize,
    /// Archive members in a batch, media placements or OCR readings. Default 4,096.
    /// The files of a folder or a list of paths do not count. To apply a custom
    /// value to Office package parts as well, use [Limits::set_max_entries].
    pub max_entries: usize,
    /// Maximum parts per Office or OpenDocument package. With `None`, a nondefault
    /// `max_entries` applies here too. Otherwise the package default is 100,000.
    /// An explicit `Some` takes precedence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_package_entries: Option<usize>,
    /// Document blocks. Default 1,000,000.
    pub max_blocks: usize,
    /// Table and worksheet cell budget. Default 10,000,000.
    pub max_cells: usize,
    /// Byte budget for media and image data. Default 64 MiB.
    pub max_media_bytes: usize,
    /// Pixel budget for a decoded picture or rendered PDF page. Default 32,000,000.
    /// Individual decoders can impose additional limits.
    pub max_pixels: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 64 << 20,
            max_output_bytes: 128 << 20,
            max_archive_bytes: 512 << 20,
            max_entries: 4096,
            max_package_entries: None,
            max_blocks: 1_000_000,
            max_cells: 10_000_000,
            max_media_bytes: 64 << 20,
            max_pixels: 32_000_000,
        }
    }
}
impl Limits {
    /// Set the caller's entry ceiling everywhere, including Office packages.
    pub fn set_max_entries(&mut self, count: usize) {
        self.max_entries = count;
        self.max_package_entries = Some(count);
    }
}
#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum TableStyle {
    #[default]
    MinimalHtml,
    StyledHtml,
    MarkdownGrid,
    /// HTML rows with implicit closing tags for cells. Row boundaries stay explicit.
    CompactHtml,
}
impl std::str::FromStr for TableStyle {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "minimal_html" => Ok(Self::MinimalHtml),
            "styled_html" => Ok(Self::StyledHtml),
            "compact_html" => Ok(Self::CompactHtml),
            "markdown_grid" => Ok(Self::MarkdownGrid),
            _ => Err(Error::Option(format!("unknown table style {s}"))),
        }
    }
}
/// How the text of a document has the formulas of a PDF. Tables and the names of their columns hold
/// them as text in any case.
#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Math {
    /// As text, with `<sub>` and `<sup>`.
    #[default]
    Text,
    /// As LaTeX between dollar signs where the reader is sure of a formula, and as text elsewhere.
    Latex,
}
impl std::str::FromStr for Math {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "latex" => Ok(Self::Latex),
            _ => Err(Error::Option(format!(
                "math must be 'text' or 'latex', not {s:?}"
            ))),
        }
    }
}
/// Document reader options. All flags default to false.
#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct Options {
    /// Rendering for tables such as merged grids. Defaults to [TableStyle::MinimalHtml].
    pub table_style: TableStyle,
    /// How the formulas of a PDF are written. Defaults to [Math::Text].
    pub math: Math,
    /// Bounds on the work of reading a file. See [Limits] for defaults.
    pub limits: Limits,
    /// CSV separator, detected by default. Use an ASCII byte other than NUL, CR, LF or
    /// a double quote. TSV always uses tab.
    pub delimiter: Option<u8>,
    /// Fail at a malformed JSON Lines record. The default document read keeps its line as text,
    /// warns and marks the document incomplete.
    pub strict_jsonl: bool,
    /// Keep supported pictures as base64-encoded PNGs in [Document::images].
    pub extract_images: bool,
    /// Request PDF picture placements without exporting image data.
    pub image_references: bool,
    /// Estimate PDF OCR inputs when OCR and image extraction are both off.
    pub estimate_ocr: bool,
    /// Include document boundaries in Markdown used for text-only replay.
    pub location_markers: bool,
    /// With OCR enabled, include text-bearing PDF pages and small embedded pictures
    /// within the selected OCR scope.
    pub force_ocr: bool,
    /// Collect visible XLSX and XLSM formulas with stored results. No recalculation.
    pub include_formulas: bool,
    /// Collect static spreadsheet workflow evidence, without running any macros.
    pub include_workflows: bool,
    /// Add the source code of each macro to the workflow evidence, with its line numbers. Code can
    /// hold passwords, server names and paths. The source of a locked project or of a hidden sheet
    /// stays out.
    pub include_macro_source: bool,
    /// Place PowerPoint speaker notes and comments after each visible slide.
    pub include_slide_notes: bool,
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
    /// The header of a Word document, read once at the start of the first
    /// section that shows it. One-based.
    Header {
        section: usize,
    },
    /// The footer of a Word document, read once at the end of the first
    /// section that shows it. One-based.
    Footer {
        section: usize,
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
    /// The text was read from a picture: an index in `Document.readings`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<usize>,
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
    /// Every picture or page that OCR was asked to read, read or not. Empty without OCR.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readings: Vec<Reading>,
    /// The texts of blocks that Markdown holds with escapes, without them, by block index. Read
    /// them with [`Document::plain_text`].
    #[doc(hidden)]
    #[serde(skip)]
    pub unescaped: BTreeMap<usize, String>,
    /// The elements that are pictures or hold some, by their number in [`Source::Element`]. Most
    /// of these say nothing, so no block shows where they stand. None if the reader does not tell.
    #[doc(hidden)]
    #[serde(skip)]
    pub pictures: Option<Vec<usize>>,
    /// Paragraph-relative floating tables by their table indices.
    /// Only used for Word caption placement.
    #[doc(hidden)]
    #[serde(skip)]
    pub floating_tables: Vec<usize>,
    /// The native model of a drawing in `cad` has none of the signs that no viewer shows. Its reader
    /// looks for them, so that nobody walks the whole model once more.
    #[doc(hidden)]
    #[serde(skip)]
    pub plain_model: bool,
    /// Counts for output-specific notices, never part of document JSON.
    #[doc(hidden)]
    #[serde(skip)]
    pub programs: Programs,
}

impl Document {
    fn new(metadata: Metadata) -> Self {
        Self {
            schema_version: 1,
            metadata,
            content: String::new(),
            blocks: Vec::new(),
            warnings: Vec::new(),
            images: vec![],
            tables: vec![],
            cad: None,
            readings: vec![],
            unescaped: BTreeMap::new(),
            pictures: None,
            floating_tables: Vec::new(),
            plain_model: false,
            programs: Programs::default(),
        }
    }
}

/// One picture or page given to OCR: where it is, what became of it, and who read it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reading {
    /// The page, slide, sheet cell or element the picture belongs to.
    pub source: Source,
    /// `page` for a rendered PDF page, `file` for a file that is a picture,
    /// `picture` for a picture inside a document.
    pub object: String,
    /// The blocks written from it, `[start_block, end_block)`. Empty unless read.
    pub start_block: usize,
    pub end_block: usize,
    pub status: ReadStatus,
    /// The recognizer and the model it used, as the caller configured them.
    pub provider: String,
    pub model: String,
    /// The recognizer's own confidence from 0 to 1, where it gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    /// The standard picture: its size and the digest of its pixels.
    pub width: u32,
    pub height: u32,
    pub sha256: String,
    /// What was sent: one entry for each piece, scaled and cut to the
    /// limits of the reader. Empty when nothing was sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sent: Vec<Sent>,
    /// One-based page of a picture file with several pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<usize>,
    /// The reading of an identical picture whose text stands at its first place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<usize>,
    /// Why it was not read, in one sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What the recognizer says about it beside its text.
    #[serde(flatten)]
    pub found: Found,
}

/// What a recognizer can say about a picture beside its text. Each part is empty where it says nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// `chart`, `table`, `diagram`, `form`, `photo`, `map`, `handwriting`, `formula`, `page` or
    /// `other`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// `clear` if every word can be read for certain, `partly` if some cannot, `poor` if most cannot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legibility: Option<String>,
    /// The words that can be read in another way as well.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unsure: Vec<Doubt>,
    /// The numbers that are printed in a chart.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<ChartValue>,
    /// The arrows and lines of a diagram.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// The boxes and round buttons of a form.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub boxes: Vec<TickBox>,
}

/// A word that was read in one way and can be read in another.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Doubt {
    /// As it stands in the text. Empty if only a second reading has the other words.
    pub read: String,
    /// What it could be. Empty if nobody can say.
    pub instead: String,
    pub why: String,
}

/// A number at a bar, a point or a slice of a chart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartValue {
    pub label: String,
    pub value: String,
    pub unit: String,
    pub series: String,
}

/// A connection in a diagram.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    pub from: String,
    pub to: String,
    /// What is written at it.
    pub words: String,
}

/// A box to tick.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TickBox {
    pub label: String,
    /// `ticked`, `empty` or `unclear`.
    pub state: String,
}

/// One picture as it went to the reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub media_type: String,
    pub width: u32,
    pub height: u32,
    pub bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadStatus {
    /// Its text is in the blocks.
    Read,
    /// The same picture was read before; its text stands there.
    Repeat,
    /// A local check found nothing that could be text, so it was not sent.
    NoText,
    /// The recognizer answered with nothing.
    Empty,
    /// The recognizer refused to read it.
    Refused,
    /// The answer stopped at the recognizer's output limit.
    Cut,
    /// The recognizer was not sure enough of what it read.
    LowConfidence,
    /// The picture could not be decoded or the recognizer failed.
    Failed,
    /// A limit of the reader stopped it before it was read.
    Skipped,
}

impl Source {
    /// The place in words, for warnings: `page 3`, `sheet Costs, cell B12`.
    pub fn place(&self) -> String {
        match self {
            Source::Page { page } => format!("page {page}"),
            Source::Slide { slide } => format!("slide {slide}"),
            Source::Cell { sheet, row, column } => {
                let mut name = String::new();
                let mut n = *column;
                while n > 0 {
                    let digit = (n - 1) % 26;
                    name.insert(0, char::from(b'A' + digit as u8));
                    n = (n - 1) / 26;
                }
                format!("sheet {sheet}, cell {name}{row}")
            }
            Source::Sheet { sheet, row: None } => format!("sheet {sheet}"),
            Source::Sheet {
                sheet,
                row: Some(row),
            } => format!("sheet {sheet}, row {row}"),
            Source::Element { element } => format!("element {element}"),
            Source::Lines { first, last } if first == last => format!("line {first}"),
            Source::Lines { first, last } => format!("lines {first}-{last}"),
            Source::Row { row } => format!("row {row}"),
            Source::Cad { layout, handle, .. } => match handle {
                Some(handle) => format!("layout {layout}, handle {handle}"),
                None => format!("layout {layout}"),
            },
            Source::Header { section } => format!("the header of section {section}"),
            Source::Footer { section } => format!("the footer of section {section}"),
            Source::Document => "the document".into(),
        }
    }
}

/// A picture as OCR would get it, for a caller who asks for the pictures: upright, in RGB, with white
/// behind transparent parts. One that comes again is there once, with all its places.
#[derive(Debug, Serialize, Deserialize)]
pub struct Picture {
    /// `img-` and the first twelve digits of the digest of its pixels, which its reading has too. The
    /// same picture has the same one in every file and every run.
    #[serde(default)]
    pub id: String,
    /// The first place that shows it.
    pub source: Source,
    pub media_type: String,
    /// The PNG file in base64.
    pub data: String,
    /// The digest of the PNG file.
    pub sha256: String,
    pub width: u32,
    pub height: u32,
    /// `page` for a rendered PDF page, `file` for a file that is a picture, `picture` for a picture
    /// inside a document.
    #[serde(default)]
    pub object: String,
    /// The places that show it, in the order of the file.
    #[serde(default)]
    pub places: Vec<PicturePlace>,
    /// Why OCR would not get it, in a few words. Such a picture has no sign in the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<String>,
}

/// One place that shows a picture.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PicturePlace {
    pub source: Source,
    /// The block of the text that is its sign, `![a pump](img-3f9c2a81b04d.png)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<usize>,
    /// One-based page of a picture file with several pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<usize>,
    /// Left, top, right and bottom on its page, in points from the upper left corner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox_pt: Option<Value>,
    /// What somebody wrote about it for a reader who does not see it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    /// The title above or below it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Table {
    pub source: Source,
    /// Includes all the table blocks in [start_block, end_block).
    pub start_block: usize,
    pub end_block: usize,
    pub rows: usize,
    pub columns: usize,
    /// The name of each column. Where a header has several rows, its names are joined from the
    /// outside in: `2024 / Net`.
    pub headers: Vec<String>,
    /// The rows that hold these names, counted from one. Rows above them are titles and notes.
    /// Empty where no row names the columns.
    #[serde(default)]
    pub header_rows: Vec<usize>,
    /// The table that holds the header instead, as its position in Document.tables. Blank rows of
    /// a sheet part its rows from these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_table: Option<usize>,
    pub merges: Vec<Merge>,
    pub range: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<Vec<TableCell>>,
    /// The containing table and cell for a nested Word table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_cell: Option<ParentCell>,
}

impl Table {
    /// A PDF table that has one block for the whole grid. Its lines
    /// already supply their own rule and escaping for passage readers.
    #[doc(hidden)]
    pub fn single_block_grid(&self, doc: &Document) -> bool {
        doc.metadata.format == Format::Pdf
            && self.rows > 1
            && self.end_block.checked_sub(self.start_block) == Some(1)
            && doc
                .blocks
                .get(self.start_block)
                .is_some_and(|b| b.kind == Kind::Table)
    }

    /// Whether a row, counted from one, is a heading of the rows below it: it names the columns, or it is
    /// a title as wide as the table right above such rows.
    pub fn heads(&self, row: usize) -> bool {
        let Some(&first) = self.header_rows.first() else {
            return false;
        };
        let title = |row| {
            let at = (self.merges).binary_search_by_key(&(row, 1), |m| (m.row, m.column));
            at.is_ok_and(|at| {
                self.merges[at].colspan == self.columns && self.merges[at].rowspan == 1
            })
        };
        match row < first {
            true => row > 0 && (row..first).all(title),
            false => self.header_rows.binary_search(&row).is_ok(),
        }
    }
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
    /// What a worksheet or a chart stores, where `text` is not that number: plain digits, or a date
    /// and time in ISO 8601 order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl TableCell {
    pub fn single(row: usize, column: usize, text: &str) -> Self {
        Self {
            row,
            column,
            rowspan: 1,
            colspan: 1,
            text: text.to_owned(),
            value: None,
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
    /// The file is read for passages, where a link on the cell of a worksheet gives its words alone.
    #[doc(hidden)]
    pub plain_cells: bool,
    pending_marker: Option<(&'static str, usize)>,
    pub table_style: TableStyle,
    pub doc: Document,
    pub limits: Limits,
    /// While set, every finished block was read from this picture (`Document.readings`).
    pub reading: Option<usize>,
}

/// How far a document is written. What was written after it can be taken back.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    content: usize,
    blocks: usize,
    tables: usize,
    warnings: usize,
    pictures: Option<usize>,
    marker: Option<(&'static str, usize)>,
}

/// The SHA-256 of some bytes in hexadecimal digits.
pub fn sha256(bytes: &[u8]) -> String {
    sha256_of(&[bytes])
}

/// The same for bytes that come in several parts.
pub fn sha256_of(parts: &[&[u8]]) -> String {
    sha256_from(parts.iter().copied())
}

/// The same for parts that are looked at one after the other.
#[doc(hidden)]
pub fn sha256_from<'a>(parts: impl Iterator<Item = &'a [u8]>) -> String {
    let digit = |value: u8| char::from(b"0123456789abcdef"[usize::from(value)]);
    let mut hash = Sha256::new();
    parts.for_each(|part| hash.update(part));
    let hash = hash.finalize();
    let pairs = hash.iter().flat_map(|byte| [byte >> 4, byte & 15]);
    pairs.map(digit).collect()
}

impl Builder {
    pub fn new(path: &Path, format: Format, bytes: &[u8], limits: Limits) -> Result<Self> {
        let mut out = Self::undigested(path, format, bytes.len(), limits)?;
        out.doc.metadata.sha256 = sha256(bytes);
        Ok(out)
    }
    /// The same document from its beginning, for a file that is gone through twice.
    #[doc(hidden)]
    pub fn blank(&self) -> Self {
        let from = &self.doc.metadata;
        let mut doc = Document::new(Metadata {
            filename: from.filename.clone(),
            format: from.format,
            size_bytes: from.size_bytes,
            sha256: from.sha256.clone(),
            fields: from.fields.clone(),
        });
        doc.warnings.clone_from(&self.doc.warnings);
        Self {
            include_table_cells: self.include_table_cells,
            plain_cells: self.plain_cells,
            pending_marker: None,
            table_style: self.table_style,
            doc,
            limits: self.limits,
            reading: None,
        }
    }
    /// For a caller that puts the digest of the file in later.
    #[doc(hidden)]
    pub fn undigested(path: &Path, format: Format, size: usize, limits: Limits) -> Result<Self> {
        if size > limits.max_input_bytes {
            return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
        }
        let metadata = Metadata {
            filename: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            format,
            size_bytes: size,
            sha256: String::new(),
            fields: BTreeMap::new(),
        };
        Ok(Self {
            pending_marker: None,
            include_table_cells: false,
            plain_cells: false,
            table_style: TableStyle::default(),
            doc: Document::new(metadata),
            limits,
            reading: None,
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
    /// The end of the document so far.
    pub fn place(&self) -> Place {
        Place {
            content: self.doc.content.len(),
            blocks: self.doc.blocks.len(),
            tables: self.doc.tables.len(),
            warnings: self.doc.warnings.len(),
            pictures: self.doc.pictures.as_ref().map(Vec::len),
            marker: self.pending_marker,
        }
    }
    /// Takes back the text, the blocks, the tables, the warnings and what is known of pictures behind
    /// this place.
    pub fn back(&mut self, place: Place) {
        self.doc.content.truncate(place.content);
        self.doc.blocks.truncate(place.blocks);
        self.doc.tables.truncate(place.tables);
        let floats = &mut self.doc.floating_tables;
        floats.truncate(floats.partition_point(|&table| table < place.tables));
        self.doc.warnings.truncate(place.warnings);
        self.doc.unescaped.split_off(&place.blocks);
        match (&mut self.doc.pictures, place.pictures) {
            (Some(pictures), Some(count)) => pictures.truncate(count),
            (pictures, _) => *pictures = None,
        }
        self.pending_marker = place.marker;
    }
    /// An empty document with the same options, for a part that is written beside this one.
    pub fn beside(&self) -> Self {
        let metadata = Metadata {
            filename: String::new(),
            format: self.doc.metadata.format,
            size_bytes: 0,
            sha256: String::new(),
            fields: BTreeMap::new(),
        };
        Self {
            pending_marker: None,
            include_table_cells: self.include_table_cells,
            plain_cells: self.plain_cells,
            table_style: self.table_style,
            doc: Document::new(metadata),
            limits: self.limits,
            reading: self.reading,
        }
    }
    /// Adds a part that was written beside this document.
    pub fn join(&mut self, part: Self) -> Result<()> {
        if !self.doc.content.is_empty() && !part.doc.content.is_empty() {
            self.append("\n\n")?;
        }
        let (text, first) = (self.doc.content.len(), self.doc.blocks.len());
        self.append(&part.doc.content)?;
        if part.doc.blocks.len() > self.limits.max_blocks.saturating_sub(first) {
            return Err(Error::Limit("max_blocks", self.limits.max_blocks));
        }
        self.doc
            .blocks
            .extend(part.doc.blocks.into_iter().map(|mut block| {
                block.start += text;
                block.end += text;
                block
            }));
        if !part.doc.floating_tables.is_empty() {
            let tables = self.doc.tables.len();
            self.doc
                .floating_tables
                .extend(part.doc.floating_tables.into_iter().map(|id| tables + id));
        }
        let texts = part.doc.unescaped.into_iter();
        (self.doc.unescaped).extend(texts.map(|(block, text)| (block + first, text)));
        self.doc
            .tables
            .extend(part.doc.tables.into_iter().map(|mut table| {
                table.start_block += first;
                table.end_block += first;
                table
            }));
        part.doc.warnings.into_iter().for_each(|w| self.warn(w));
        Ok(())
    }
    #[inline]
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
        cancel::check()?;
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
            reading: self.reading,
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

#[cfg(test)]
mod tests {
    #[test]
    fn hashes_are_written_in_small_digits() {
        let known = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(super::sha256(b"abc"), known);
        assert_eq!(super::sha256_of(&[b"a", b"", b"bc"]), known);
    }
}
