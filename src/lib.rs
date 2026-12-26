//! Local document loading with a single Rust implementation for every binding.
mod batch;
#[cfg(feature = "explain")]
mod explain;
#[doc(hidden)]
#[cfg(feature = "explain")]
pub use doctwill_chunking::tokens;
#[cfg(feature = "explain")]
pub use explain::Explanation;
#[cfg(feature = "hosted-ocr")]
pub mod hosted;
mod input;
pub use batch::{Batch, BatchItem, BatchOptions, InputFile, InputFiles, Timeout};
#[doc(hidden)]
pub use batch::{BatchInput, Inputs, before_ocr, start_ocr, stop_batch};
pub use doctwill_chunking::{
    Chunk, Pair, Passage, Piece, Room, Style, Titles, chunks, index_rows, index_text, passages,
    table_pieces, titled_pieces,
};
#[doc(hidden)]
pub use doctwill_chunking::{plain_index_rows, plain_index_text, table_values};
#[doc(hidden)]
pub use doctwill_core::scripts::{
    costs as costly_signs, held as held_signs, plain as plain_marks, plain_of as plain_scripts,
    released as released_signs, typed_of as typed_scripts, typed_signs, typed_title,
};
pub use doctwill_core::{
    AgentView, Block, Document, Error, Format, Kind, Limits, Math, Merge, Metadata, Options,
    ParentCell, Picture, PicturePlace, ReadStatus, Reading, Result, Sent, Source, Table, TableCell,
    TableStyle,
};
#[doc(hidden)]
pub use doctwill_core::{
    plain::{described, is_picture},
    quietly, reading, shorter_names,
    silent::cleared,
};
pub use doctwill_parsers::route::{archive, describe, guess_encoding, label, route};
#[doc(hidden)]
pub use doctwill_parsers::route::{input as route_input, is_workbook};
pub use doctwill_parsers::{
    Answer, ModelRows, PictureRequest, Recognizer, Records, Route, Rows, Services, Tesseract, biff,
    workbooks, xls_book,
};
#[doc(hidden)]
pub use doctwill_parsers::{Digest, beside, names_contents, page_table, picture_titles};
pub use doctwill_renderers::{Output, render};
#[cfg(feature = "hosted-ocr")]
pub use hosted::HostedOcr;
pub use input::PathError;
use input::{open_file, read_bytes};
use std::{borrow::Cow, fs::File, io::Read, path::Path};

// What OCR reads and the standard form of its pictures.
#[doc(hidden)]
pub use doctwill_parsers::video_client;
pub use doctwill_parsers::{Beside, Clip, Scope, Statement, VideoAnswer, VideoReader, picture};

/// Gives each picture that the caller gets the title above or below it, at each of its places.
#[doc(hidden)]
pub fn name_pictures(doc: &mut Document) {
    if doc.images.is_empty() {
        return;
    }
    let pairs: Vec<_> = match doc.metadata.format {
        Format::Pdf => picture_titles(doc),
        _ => {
            let titles = Titles::read(doc);
            let pairs = titles.pairs.iter();
            pairs.map(|pair| (pair.shown, pair.title)).collect()
        }
    };
    let titles: std::collections::HashMap<usize, String> = (pairs.into_iter())
        .filter_map(|(shown, title)| Some((shown, doc.plain_text(title)?.trim().to_owned())))
        .collect();
    for place in doc.images.iter_mut().flat_map(|image| &mut image.places) {
        place.caption = place.block.and_then(|block| titles.get(&block).cloned());
    }
}

/// Reusable local document reader. The default reads visible text without OCR or a disk cache.
#[derive(Default, Clone)]
pub struct Loader {
    /// Rendering choices, workbook inventories and resource limits.
    pub options: Options,
    /// Optional OCR, persistent caching and text encoding.
    pub services: Services,
}

impl Loader {
    /// Render a local picture or PDF as one PNG per page, without calling OCR.
    /// The file name is used only for diagnostics. DPI applies only to PDFs.
    pub fn to_png(&self, path: impl AsRef<Path>, dpi: Option<u32>) -> Result<Vec<Vec<u8>>> {
        let path = path.as_ref();
        let limit = self.options.limits.max_input_bytes;
        let (file, size) = open_file(path, limit)?;
        let data = read_bytes(file, size, limit)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        doctwill_parsers::to_png(&name, data.into(), dpi, &self.options.limits)
    }

    /// Render buffered data with the same limits as [Self::to_png].
    pub fn to_png_bytes<'a>(
        &self,
        data: impl Into<Cow<'a, [u8]>>,
        dpi: Option<u32>,
    ) -> Result<Vec<Vec<u8>>> {
        doctwill_parsers::to_png("", data.into(), dpi, &self.options.limits)
    }

    /// Read one regular file. Inspect the returned document’s warnings for partial results.
    pub fn load(&self, path: impl AsRef<Path>) -> Result<Document> {
        let path = path.as_ref();
        self.load_bytes(path, self.read_input(path)?)
    }

    /// Read one input under this loader's limits, including project files.
    /// A binding may keep the same buffer for a later search view.
    #[doc(hidden)]
    pub fn read_input(&self, path: &Path) -> Result<Vec<u8>> {
        let limit = self.options.limits.max_input_bytes;
        let (file, size) = open_file(path, limit)?;
        let data = read_bytes(file, size, limit)?;
        // The content decides the reader, so an unknown or missing extension is read too.
        doctwill_parsers::project_input(path, data, self.options.limits)
    }

    /// [Self::load] for a caller that may need no more than the text. The digest of the file comes
    /// when it is asked for, and until then its place in the metadata is empty.
    #[doc(hidden)]
    pub fn begin(&self, path: impl AsRef<Path>) -> Result<(Document, Option<Digest>)> {
        let path = path.as_ref();
        self.services
            .begin(path, self.read_input(path)?, self.options, false)
    }

    /// The same for buffered input, and for a caller that is going to ask for the digest, as an index
    /// does: a thread beside the reader makes that of a large file.
    #[doc(hidden)]
    pub fn begin_bytes(
        &self,
        name: impl AsRef<Path>,
        data: Vec<u8>,
    ) -> Result<(Document, Option<Digest>)> {
        let mut read = self
            .services
            .begin(name.as_ref(), data, self.options, true)?;
        name_pictures(&mut read.0);
        Ok(read)
    }

    /// Read buffered input. A signature takes precedence over the name. A known text
    /// extension selects the reader for text without a signature.
    pub fn load_bytes(&self, name: impl AsRef<Path>, data: Vec<u8>) -> Result<Document> {
        let mut doc = self.services.load(name.as_ref(), data, self.options)?;
        name_pictures(&mut doc);
        Ok(doc)
    }

    /// The passages of an XLSX or XLSM workbook for an index, with the evidence of each.
    /// A passage has at most `size` units of `measure`, which counts no more units than bytes.
    pub fn workbook(
        &self,
        name: impl AsRef<Path>,
        data: Vec<u8>,
        size: usize,
        measure: &dyn Fn(&str) -> usize,
    ) -> Result<workbook::Workbook> {
        self.services
            .workbook(name.as_ref(), data, self.options, size, measure)
    }

    /// Read a visible Power BI table, including its header, with explicit
    /// nulls. Omit the selector only for a single visible table.
    pub fn model_rows(&self, path: impl AsRef<Path>, table: Option<&str>) -> Result<ModelRows> {
        let path = path.as_ref();
        let limit = self.options.limits.max_input_bytes;
        let (file, size) = open_file(path, limit)?;
        let data = read_bytes(file, size, limit)?;
        ModelRows::open(&data, table, self.options.limits)
    }

    /// Streaming CSV and TSV, without constructing a Document or Markdown string.
    pub fn rows(&self, path: impl AsRef<Path>) -> Result<Rows<std::io::Take<File>>> {
        let path = path.as_ref();
        let limit = self.options.limits.max_input_bytes;
        let (file, _) = open_file(path, limit)?;
        self.require_utf8()?;
        Rows::new(file.take(limit as u64), Format::detect(path)?, self.options)
    }

    /// Stream JSONL values paired with their one-based line numbers.
    pub fn records(&self, path: impl AsRef<Path>) -> Result<Records<std::io::Take<File>>> {
        let path = path.as_ref();
        let limit = self.options.limits.max_input_bytes;
        let (file, _) = open_file(path, limit)?;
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
    /// The list is the caller's own, so `max_entries` does not bound its length.
    pub fn batch_files(
        &self,
        paths: Vec<std::path::PathBuf>,
        options: impl Into<BatchOptions>,
    ) -> Result<Batch> {
        Batch::start(self.clone(), batch::Inputs::List(paths), options.into())
    }

    /// A file, a directory tree or one archive. Members of archives are never unpacked to disk.
    pub fn batch(&self, path: impl AsRef<Path>, options: impl Into<BatchOptions>) -> Result<Batch> {
        Batch::start(
            self.clone(),
            batch::Inputs::Root(path.as_ref().to_owned()),
            options.into(),
        )
    }
}

/// Read one local file with the default [Loader].
pub fn load(path: impl AsRef<Path>) -> Result<Document> {
    Loader::default().load(path)
}
pub use doctwill_parsers::lettering;
pub use doctwill_parsers::sheet_names;
pub use doctwill_parsers::typed;
pub use doctwill_parsers::unread_pictures;
pub use doctwill_parsers::unseen;
pub use doctwill_parsers::workbook;
pub use doctwill_parsers::worksheet::{Across, Note, RawRow, Worksheet};
