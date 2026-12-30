//! PyO3 only translates options, errors and on-demand views. Parsing stays off the GIL.
mod deck;
mod hosted;
mod json_size;
mod loaded;
mod memory;
mod outline;
mod parsed;
mod png;
mod shapes;
mod stream;
mod token_count;
mod workbook;
use stream::Stream;
mod worksheet;
use doctwill::{
    Answer, BatchOptions, Document, Error, Loader, Recognizer, Records, Rows, Tesseract,
};
use loaded::Loaded;
use pyo3::types::{PyBytes, PyDict, PyList, PyString};
use pyo3::{
    create_exception,
    exceptions::{PyBaseException, PyOSError, PyValueError},
    intern,
    prelude::*,
};
use std::{
    borrow::Cow,
    cell::Cell,
    collections::HashMap,
    fs::File,
    io::Take,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

/// A recognizer written in Python: `OCRAgent`, or a caller's own object with
/// `recognize(picture, neighbors)`. It may name its `provider`, `model` and
/// `picture_profile`, and say with `markdown = False` that it answers plain lines.
struct Agent {
    obj: Py<PyAny>,
    identity: Option<String>,
    profile: String,
    provider: String,
    model: String,
    markdown: bool,
    client_video: bool,
    /// How many of its calls may be under way at the same time, as its `max_concurrency` says.
    at_once: usize,
}
impl Agent {
    fn new(py: Python<'_>, obj: Py<PyAny>) -> Self {
        let text = |name: &str| {
            obj.getattr(py, name)
                .ok()
                .and_then(|v| v.extract::<String>(py).ok())
                .filter(|s| !s.trim().is_empty())
        };
        let identity = text("cache_key");
        let profile = text("picture_profile").unwrap_or_else(|| "default".into());
        let provider = text("provider")
            .map(|p| p.replace('_', "-"))
            .unwrap_or_else(|| "custom".into());
        let model = text("model")
            .or_else(|| identity.clone())
            .unwrap_or_default();
        let markdown = obj
            .getattr(py, "markdown")
            .ok()
            .and_then(|v| v.extract::<bool>(py).ok())
            .unwrap_or(true);
        let client_video = text("_execution").as_deref() == Some("client");
        let at_once = obj
            .getattr(py, "max_concurrency")
            .ok()
            .and_then(|v| v.extract::<usize>(py).ok())
            // A recognizer that takes a list decides itself how many calls it makes.
            .unwrap_or_else(|| {
                let many = obj.getattr(py, "recognize_many");
                1 + usize::from(many.is_ok_and(|many| many.bind(py).is_callable()))
            });
        Self {
            at_once,
            client_video,
            obj,
            identity,
            profile,
            provider,
            model,
            markdown,
        }
    }
}
impl Recognizer for Agent {
    fn identity(&self) -> Option<String> {
        self.identity.clone()
    }
    fn profile(&self) -> &str {
        &self.profile
    }
    fn reader(&self) -> (String, String) {
        (self.provider.clone(), self.model.clone())
    }
    fn markdown(&self) -> bool {
        self.markdown
    }
    fn recognize(&self, picture: &[u8], neighbors: &[Vec<u8>]) -> doctwill::Result<Answer> {
        doctwill::before_ocr()?;
        Python::attach(|py| {
            doctwill::start_ocr()?;
            let answer = || -> PyResult<Answer> {
                let pages = PyList::new(py, neighbors.iter().map(|v| PyBytes::new(py, v)))?;
                py.check_signals()?;
                let response = self
                    .obj
                    .bind(py)
                    .call_method1("recognize", (PyBytes::new(py, picture), pages))?;
                answered(&response)
            };
            answer().map_err(|error| failed(py, error))
        })
    }
    fn at_once(&self) -> usize {
        self.at_once
    }
    fn recognize_many(
        &self,
        pictures: &[doctwill::PictureRequest],
    ) -> Vec<Option<doctwill::Result<Answer>>> {
        // An error that belongs to no picture belongs to the first: its reader ends there.
        doctwill::before_ocr().map_or_else(
            |error| vec![Some(Err(error))],
            |()| {
                Python::attach(|py| {
                    if let Err(error) = doctwill::start_ocr() {
                        return vec![Some(Err(error))];
                    }
                    let ask = || -> PyResult<Vec<Bound<'_, PyAny>>> {
                        py.check_signals()?;
                        let shown = PyList::empty(py);
                        for picture in pictures {
                            let beside = picture.neighbors.iter().map(|v| PyBytes::new(py, v));
                            let beside = PyList::new(py, beside)?;
                            shown.append((PyBytes::new(py, picture.picture), beside))?;
                        }
                        let together = py.import("doctwill.ocr.together")?;
                        let answers = together.call_method1("ask", (self.obj.bind(py), shown))?;
                        answers.try_iter()?.collect()
                    };
                    match ask() {
                        Err(error) => vec![Some(Err(failed(py, error)))],
                        Ok(answers) => (answers.iter())
                            .map(|answer| match answer {
                                none if none.is_none() => None,
                                error if error.is_instance_of::<PyBaseException>() => {
                                    Some(Err(failed(py, PyErr::from_value(error.clone()))))
                                }
                                answer => Some(answered(answer).map_err(|error| failed(py, error))),
                            })
                            .collect(),
                    }
                })
            },
        )
    }
}

/// What a recognizer returned: a text, or a dictionary with `text`.
fn answered(response: &Bound<'_, PyAny>) -> PyResult<Answer> {
    if let Ok(text) = response.extract::<String>() {
        return Ok(Answer {
            text,
            ..Default::default()
        });
    }
    pythonize::depythonize(response).map_err(|e| {
        let error = PyErr::from(e);
        if error.is_instance_of::<pyo3::exceptions::PyException>(response.py()) {
            PyValueError::new_err(error.to_string())
        } else {
            error
        }
    })
}

/// The texts that a caller gives for pictures, by the id of each.
fn read_by_caller(texts: &Bound<'_, PyDict>) -> PyResult<HashMap<String, Answer>> {
    let mut readings = HashMap::with_capacity(texts.len());
    for (id, text) in texts {
        let name = id.extract::<String>().unwrap_or_default();
        // The text of a document names the picture by its file.
        let name = name.strip_suffix(".png").unwrap_or(&name);
        if !doctwill::is_picture(name) {
            return Err(PyValueError::new_err(format!(
                "readings takes the id of a picture, such as img-3f9c2a81b04d, for each text, not {}.",
                id.repr()?
            )));
        }
        let answer = answered(&text).map_err(|_| {
            PyValueError::new_err(format!(
                "readings takes a string or a dictionary with `text` for {name}."
            ))
        })?;
        readings.insert(name.to_owned(), answer);
    }
    Ok(readings)
}

/// What a recognizer raised. A wrong setting stops the read with its own sentence; any other failure is
/// named by its kind only, since provider messages can carry request details.
fn failed(py: Python<'_>, error: PyErr) -> Error {
    if !error.is_instance_of::<pyo3::exceptions::PyException>(py) {
        return doctwill::stop_batch(interrupt(error));
    }
    let value = error.value(py);
    let setting = value
        .getattr("setting")
        .and_then(|v| v.is_truthy())
        .unwrap_or(false);
    if setting {
        return Error::Option(value.to_string());
    }
    let kind = value
        .get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_else(|_| "an error".into());
    Error::Invalid(format!("the OCR provider raised {kind}"))
}
// A control-flow exception must retain its identity and traceback across the
// detached Rust parser, including when the callback interrupts an HTTP call.
fn interrupt(error: PyErr) -> Error {
    Error::Io(std::io::Error::new(std::io::ErrorKind::Interrupted, error))
}

impl doctwill::VideoReader for Agent {
    fn local_segments(&self) -> bool {
        self.client_video
    }
    fn check(&self) -> doctwill::Result<()> {
        Python::try_attach(|py| py.check_signals().map_err(interrupt))
            .unwrap_or_else(|| Err(Error::Io(std::io::ErrorKind::Interrupted.into())))
    }
    fn identity(&self) -> Option<String> {
        self.identity.clone()
    }
    fn reader(&self) -> (String, String) {
        (self.provider.clone(), self.model.clone())
    }
    fn recognize(
        &self,
        data: &[u8],
        clip: &doctwill::Clip,
    ) -> doctwill::Result<doctwill::VideoAnswer> {
        Python::attach(|py| {
            let answer = || -> PyResult<doctwill::VideoAnswer> {
                py.check_signals()?;
                let response = self
                    .obj
                    .bind(py)
                    .call_method1("recognize", (PyBytes::new(py, data), view(py, clip)?))?;
                pythonize::depythonize(&response).map_err(|e| PyValueError::new_err(e.to_string()))
            };
            answer().map_err(|error| {
                if !error.is_instance_of::<pyo3::exceptions::PyException>(py) {
                    return interrupt(error);
                }
                let value = error.value(py);
                if value
                    .getattr("setting")
                    .and_then(|v| v.is_truthy())
                    .unwrap_or(false)
                {
                    return Error::Option(value.to_string());
                }
                let kind = value
                    .get_type()
                    .name()
                    .map(|n| n.to_string())
                    .unwrap_or_else(|_| "an error".into());
                Error::Invalid(format!("The video reader raised {kind}."))
            })
        })
    }
}

/// The built-in Python provider can wait for a slot and retry a request
/// inside one recognize() call. Check again at that boundary.
#[pyfunction]
fn _before_ocr(py: Python<'_>) -> PyResult<()> {
    crate::stream::detach(py, doctwill::before_ocr)?.map_err(exception)?;
    doctwill::start_ocr().map_err(exception)?;
    py.check_signals()
}

/// A block's place, and the reading of the picture its text came from, if any.
#[derive(serde::Serialize)]
struct Located<'a> {
    #[serde(flatten)]
    source: &'a doctwill::Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    reading: Option<usize>,
}

/// Geometry needed for citations. The cell values stay on the native
/// document until a passage includes them separately from its text.
#[derive(serde::Serialize)]
struct TableLayout<'a> {
    start_block: usize,
    single_block_grid: bool,
    rows: usize,
    columns: usize,
    merges: bool,
    /// Whether a cell is as wide as the table: a title.
    titled: bool,
    /// Whether a cell reaches down over several rows.
    tall: bool,
    range: Option<&'a str>,
    parent_cell: Option<&'a doctwill::ParentCell>,
    header_rows: &'a [usize],
    header_table: Option<usize>,
    /// Whether the table begins with the names that the reader repeats from the page before.
    repeats: bool,
    /// The names of the columns, for a PDF: its tables go on over pages.
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<&'a [String]>,
}

create_exception!(
    _native,
    DocumentError,
    PyValueError,
    "The reader could not parse a document. Also exported as ProcessingError."
);
create_exception!(
    _native,
    LimitError,
    DocumentError,
    "The input or its processing exceeded a reader limit."
);
create_exception!(
    _native,
    UnsupportedFormatError,
    DocumentError,
    "The requested reader does not support this input format."
);

fn exception(e: Error) -> PyErr {
    match e {
        Error::Io(err) if err.kind() == std::io::ErrorKind::Interrupted => {
            if let Some(error) = err.into_inner().and_then(|e| e.downcast::<PyErr>().ok()) {
                *error
            } else {
                pyo3::exceptions::PyKeyboardInterrupt::new_err(())
            }
        }
        Error::Io(err) => match err.get_ref().and_then(|e| e.downcast_ref()) {
            Some(found) => path_error(err.kind(), found),
            None => err.into(),
        },
        Error::Unsupported(_) => UnsupportedFormatError::new_err(e.to_string()),
        Error::Limit(_, _) => LimitError::new_err(e.to_string()),
        Error::Option(_) => PyValueError::new_err(e.to_string()),
        _ => DocumentError::new_err(e.to_string()),
    }
}

/// A wrong path raises what `convert()` raises for it: the class of the system's error, the sentence
/// and the path as it was given. A folder stays a DocumentError here, as callers know it.
fn path_error(kind: std::io::ErrorKind, error: &doctwill::PathError) -> PyErr {
    use std::io::ErrorKind;
    // The numbers of ENOENT and EACCES are the same on every system that Python runs on.
    let number = match kind {
        ErrorKind::NotFound | ErrorKind::NotADirectory => 2,
        ErrorKind::PermissionDenied => 13,
        ErrorKind::IsADirectory => {
            return DocumentError::new_err(format!(
                "A folder, not a file; doctwill.convert_all converts every file in it: {}",
                error.path.display()
            ));
        }
        _ => return PyOSError::new_err(error.to_string()),
    };
    let path = error.path.as_os_str().to_owned();
    PyOSError::new_err((number, error.reason.clone(), path))
}

// Native passes made after parsing or by the typed workbook API. Keep
// Python errors as they are, including an interruption in a read callback.
fn read_part<T>(part: &str, work: impl FnOnce() -> T) -> PyResult<T> {
    doctwill::reading(part, || Ok(work())).map_err(exception)
}

fn view(py: Python<'_>, value: &impl serde::Serialize) -> PyResult<Py<PyAny>> {
    pythonize::pythonize(py, value)
        .map(|obj| obj.unbind())
        .map_err(|e| DocumentError::new_err(e.to_string()))
}

type TablePassage = (
    String,
    Vec<usize>,
    Option<(usize, usize)>,
    Option<(usize, usize)>,
    Option<Vec<(usize, usize)>>,
    Option<usize>,
    Option<Vec<(usize, usize)>>,
);

/// The batch reader keeps the XLS inventory until it knows the number of
/// graph blocks. A caller loading a single file can request an input snapshot
/// instead. Ordinary documents need neither.
enum Pending {
    Xls(doctwill::workbook::XlsFormulas),
    Search(parsed::Input),
}

struct Calculations {
    max_output_bytes: usize,
    pending: Option<Box<Pending>>,
}

impl Calculations {
    fn new(max_output_bytes: usize) -> Self {
        Self {
            max_output_bytes,
            pending: None,
        }
    }

    fn set_xls(&mut self, xls: Option<Box<doctwill::workbook::XlsFormulas>>) {
        self.pending = xls.map(|v| Box::new(Pending::Xls(*v)));
    }

    fn xls(&self) -> Option<&doctwill::workbook::XlsFormulas> {
        match self.pending.as_deref() {
            Some(Pending::Xls(xls)) => Some(xls),
            _ => None,
        }
    }
}

/// A parsed file. The Markdown in content and the block offsets refer to the same rendering.
/// Use to_dict() to serialize the model and to_agent() for a structured evidence inventory.
#[pyclass(name = "Document", module = "doctwill", frozen)]
struct PyDocument(Loaded, OnceLock<doctwill::Titles>, Calculations);
impl PyDocument {
    fn new(doc: impl Into<Loaded>) -> Self {
        Self::with_limit(doc, doctwill::Limits::default().max_output_bytes)
    }
    /// XLS descriptions are made after the document leaves its reader. Keep
    /// the same byte limit for that second pass as for the visible rows.
    fn with_limit(doc: impl Into<Loaded>, max_output_bytes: usize) -> Self {
        Self(
            doc.into(),
            OnceLock::new(),
            Calculations::new(max_output_bytes),
        )
    }
    /// Which title belongs to which table, for the whole document at once.
    fn titles(&self) -> &doctwill::Titles {
        self.1.get_or_init(|| doctwill::Titles::read(&self.0))
    }
}
#[pymethods]
impl PyDocument {
    /// Markdown text of the document.
    #[getter]
    fn content<'py>(&self, py: Python<'py>) -> Bound<'py, PyString> {
        self.0.early(|doc| PyString::new(py, &doc.content))
    }
    /// Whether the text is empty or white space, without copying it to Python.
    fn _blank(&self) -> bool {
        self.0.early(|doc| doc.content.trim().is_empty())
    }
    /// Output advice is separate from extraction errors and serialized warnings.
    fn _program_notice(&self, view: &str) -> Option<String> {
        self.0.early(|doc| doc.program_notice(view))
    }
    /// File identity and format-specific fields, including hidden_content counts when applicable.
    #[getter]
    fn metadata(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.metadata)
    }
    /// Reader notices, including partial results that need review.
    #[getter]
    fn warnings(&self) -> Vec<String> {
        self.0.early(|doc| doc.warnings.clone())
    }
    /// Blocks in reading order. The half-open start and end offsets count UTF-8 bytes in content.
    #[getter]
    fn blocks(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.blocks)
    }
    /// The compatibility view represents each table as one element.
    /// Collapse rows before crossing the Python boundary, borrowing the
    /// original UTF-8 slice instead of encoding and slicing it in Python.
    /// With `plain`, each text stands as the file has it: passages are text,
    /// and only Markdown needs escapes.
    #[pyo3(signature=(*, plain=false))]
    fn _compat_blocks(&self, py: Python<'_>, plain: bool) -> PyResult<Py<PyAny>> {
        let doc = &self.0;
        let mut tables = doc.tables.iter().peekable();
        let mut items = Vec::new();
        let mut i = 0;
        while let Some(block) = doc.blocks.get(i) {
            let (kind, end) = match tables.peek() {
                Some(t) if t.start_block == i => {
                    let end = t.end_block;
                    if end <= i || end > doc.blocks.len() {
                        return Err(DocumentError::new_err("invalid table block range"));
                    }
                    tables.next();
                    (doctwill::Kind::Table, end)
                }
                _ => (block.kind, i + 1),
            };
            // To a passage, what somebody wrote about a picture is text, and the sign of a picture that
            // nobody described is nothing.
            let sign = doc.unescaped.get(&i);
            let kind = match sign.filter(|_| plain && kind == doctwill::Kind::Image) {
                Some(words) if words.is_empty() => {
                    i = end;
                    continue;
                }
                Some(_) => doctwill::Kind::Text,
                None => kind,
            };
            let text = match plain {
                true => doc.plain_range(i, end),
                false => (doc.content.get(block.start..doc.blocks[end - 1].end)).map(Cow::from),
            };
            let text = text.ok_or_else(|| DocumentError::new_err("invalid block offsets"))?;
            let source = Located {
                source: &block.source,
                reading: block.reading,
            };
            items.push((i, kind, block.level, source, text));
            i = end;
        }
        view(py, &items)
    }
    fn _is_picture(&self) -> bool {
        self.0.metadata.format.is_picture()
    }
    /// Whether the text has pictures alone, and no words that somebody wrote about one.
    fn _only_pictures(&self) -> bool {
        let wordless = |block: &doctwill::Block| {
            let text = self.0.content.get(block.start..block.end);
            let said = text.and_then(doctwill::described);
            block.kind == doctwill::Kind::Image && said.is_none_or(str::is_empty)
        };
        self.0.blocks.iter().all(wordless)
    }
    /// Which pages show pictures beside their text that nobody described and nobody read.
    fn _unread_pictures(&self) -> Option<String> {
        doctwill::unread_pictures(&self.0)
    }
    /// Picture and recording readings. A block’s reading field indexes this list from zero.
    #[getter]
    fn readings(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.readings)
    }
    /// Exported images, with source locations and base64 PNG data.
    #[getter]
    fn images(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.images)
    }
    /// Table dimensions, ranges, headers and merges, plus sparse cells when requested.
    #[getter]
    fn tables(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.tables)
    }
    fn _table_layout(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let pdf = self.0.metadata.format == doctwill::Format::Pdf;
        let layout: Vec<_> = self
            .0
            .tables
            .iter()
            .map(|table| TableLayout {
                start_block: table.start_block,
                single_block_grid: table.single_block_grid(&self.0),
                rows: table.rows,
                columns: table.columns,
                merges: !table.merges.is_empty(),
                titled: table.columns > 1
                    && (table.merges.iter()).any(|merge| merge.colspan >= table.columns),
                tall: table.merges.iter().any(|merge| merge.rowspan > 1),
                range: table.range.as_deref(),
                parent_cell: table.parent_cell.as_ref(),
                header_rows: &table.header_rows,
                header_table: table.header_table,
                repeats: table.end_block - table.start_block > table.rows,
                headers: pdf.then_some(table.headers.as_slice()),
            })
            .collect();
        view(py, &layout)
    }
    /// The first block of each table or picture that has a title, with the block of the title and those
    /// of the short lines between the title and its table.
    fn _titles(&self) -> Vec<(usize, usize, Vec<usize>)> {
        let lines = |pair: &doctwill::Pair| pair.lines.into_iter().flatten().collect();
        let pairs = self.titles().pairs.iter();
        pairs
            .map(|pair| (pair.shown, pair.title, lines(pair)))
            .collect()
    }
    /// The block of each picture on a PDF page that has a title, with the block of the title.
    fn _picture_titles(&self, py: Python<'_>) -> PyResult<Vec<(usize, usize)>> {
        crate::stream::detach(py, || doctwill::picture_titles(&self.0))
    }
    /// Formula passages beside the visible tables of a legacy workbook.
    fn _xls_formulas<'py>(
        &self,
        py: Python<'py>,
        size: usize,
        offset: usize,
    ) -> PyResult<(Bound<'py, PyList>, Vec<String>)> {
        if self.2.xls().is_some_and(|xls| xls.is_empty()) {
            return Ok((PyList::empty(py), Vec::new()));
        }
        let (packets, lost) = crate::stream::detach(py, || {
            doctwill::workbook::legacy_formulas(
                &self.0,
                size,
                offset,
                self.2.max_output_bytes,
                self.2.xls(),
                &workbook::measure(),
            )
        })?;
        Ok((
            workbook::from_packets(py, &self.0.metadata, packets, None)?,
            lost,
        ))
    }
    /// The cells of one table, as `tables` gives them. A packet cites each of them, and there are many: the names
    /// of their fields are made once for all.
    fn _table_cells(&self, py: Python<'_>, index: usize) -> PyResult<Option<Py<PyList>>> {
        let table = (self.0.tables.get(index))
            .ok_or_else(|| pyo3::exceptions::PyIndexError::new_err("invalid table index"))?;
        let Some(cells) = &table.cells else {
            return Ok(None);
        };
        let given = PyList::empty(py);
        for cell in cells {
            let doctwill::TableCell {
                row,
                column,
                rowspan,
                colspan,
                text,
                value,
            } = cell;
            let fields = PyDict::new(py);
            fields.set_item(intern!(py, "row"), row)?;
            fields.set_item(intern!(py, "column"), column)?;
            fields.set_item(intern!(py, "rowspan"), rowspan)?;
            fields.set_item(intern!(py, "colspan"), colspan)?;
            fields.set_item(intern!(py, "text"), text)?;
            if let Some(value) = value {
                fields.set_item(intern!(py, "value"), value)?;
            }
            given.append(fields)?;
        }
        Ok(Some(given.unbind()))
    }
    /// Structured drawing data, or None. The native inventory can include invisible definitions.
    #[getter]
    fn cad(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.cad)
    }
    /// `doc.cad["occurrences"]` alone, or None: the native model of a large
    /// drawing takes as long to turn into Python as the drawing takes to read.
    fn _cad_occurrences(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.cad.as_ref().and_then(|c| c.get("occurrences")))
    }
    /// The handle of each object of `doc.cad["native"]["entities"]`, in order,
    /// where its fields name one, as `{type: {"common": {"handle": n}}}`.
    fn _cad_handles(&self) -> Vec<Option<u64>> {
        let entities =
            (self.0.cad.as_ref()).and_then(|c| c.get("native")?.get("entities")?.as_array());
        entities.map_or_else(Vec::new, |list| {
            list.iter()
                .map(|wrapped| {
                    let (_, fields) = wrapped.as_object()?.iter().next()?;
                    let common = fields.as_object()?.get("common")?.as_object()?;
                    common.get("handle")?.as_u64()
                })
                .collect()
        })
    }
    /// One object of `doc.cad["native"]["entities"]`, as `doc.cad` gives it.
    fn _cad_entity(&self, py: Python<'_>, index: usize) -> PyResult<Py<PyAny>> {
        let entities =
            (self.0.cad.as_ref()).and_then(|c| c.get("native")?.get("entities")?.as_array());
        view(py, &entities.and_then(|list| list.get(index)))
    }
    /// Return the doctwill.agent.v1 inventory as a dictionary.
    fn to_agent(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.to_agent())
    }
    /// Return a dictionary of the document model, including warnings and requested inventories.
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &*self.0)
    }
    /// Render the data already read as markdown, text, html, xml or json.
    /// The default output limit is 128 MiB. Request any additional inventories when loading.
    #[pyo3(signature=(to="markdown", *, max_output_bytes=None))]
    fn render(
        &self,
        py: Python<'_>,
        to: &str,
        max_output_bytes: Option<usize>,
    ) -> PyResult<String> {
        let to: doctwill::Output = to.parse().map_err(exception)?;
        let limit = max_output_bytes.unwrap_or(doctwill::Limits::default().max_output_bytes);
        crate::stream::detach(py, || doctwill::render(&self.0, to, limit))?.map_err(exception)
    }
    /// Return passage dictionaries with source IDs, index text and optional neighboring context.
    /// Budgets count characters and require 0 < max_chars <= context_chars.
    /// Only the rendered blocks contribute. For a workbook this omits the overview
    /// and descriptions of formulas and macros. Use search_chunks() with retain_input=True,
    /// convert(path, to="chunks") or ingest() for search.
    #[pyo3(signature=(max_chars=1200,*,context_chars=2400,window=1))]
    fn passages(
        &self,
        py: Python<'_>,
        max_chars: usize,
        context_chars: usize,
        window: usize,
    ) -> PyResult<Py<PyAny>> {
        let parts = crate::stream::detach(py, || {
            doctwill::passages(&self.0, max_chars, context_chars, window)
        })?
        .map_err(exception)?;
        view(py, &parts)
    }
    /// Passages of whole rows of one table, with at most `size` tokens, or units of `measure`.
    /// Each comes with the blocks beside the table that it shows, and with its first and last row:
    /// those of the table, and those of the sheet or file. The first and last columns of each range
    /// that it shows follow, where these are not all columns, and then how many titles and labels stand
    /// above the text of a part of one row. With `unit`, the groups of columns of a wide table fit in
    /// search units of that size. `caption` holds the blocks of the caption and
    /// `names` the names of the columns, where the caller knows them. With `lines`, each title above
    /// the rows has a line of its own.
    #[pyo3(signature=(table, size, lead, measure=None, counter=None, *, unit=0, caption=None, names=None, lines=false))]
    #[allow(clippy::too_many_arguments)]
    fn _table_passages(
        &self,
        py: Python<'_>,
        table: usize,
        size: usize,
        lead: &str,
        measure: Option<Py<PyAny>>,
        mut counter: Option<PyRefMut<'_, token_count::Counter>>,
        unit: usize,
        caption: Option<Vec<usize>>,
        names: Option<Vec<String>>,
        lines: bool,
    ) -> PyResult<Vec<TablePassage>> {
        let doc = &self.0;
        let mut local = token_count::Counter::default();
        let shared = counter.as_deref_mut().unwrap_or(&mut local);
        let caption = caption
            .as_deref()
            .unwrap_or_else(|| self.titles().of(table));
        // Only a table that is part of a cell needs the titles of the whole document for this.
        let inner = (doc.tables.get(table)).is_some_and(|table| table.parent_cell.is_some());
        let inside = (inner).then(|| self.titles().inside(table)).flatten();
        let sheet = (doc.tables.get(table))
            .is_some_and(|table| matches!(table.source, doctwill::Source::Sheet { .. }));
        let sheet = (sheet).then(|| self.titles().sheet(table));
        let pieces = crate::stream::detach(py, || {
            let failed = Cell::new(None);
            let tokens = std::cell::RefCell::new(shared);
            let count = |text: &str| match &measure {
                None => tokens.borrow_mut().table(text),
                Some(measure) => Python::attach(|py| {
                    let size = measure.call1(py, (text,)).and_then(|size| size.extract(py));
                    size.unwrap_or_else(|error| {
                        failed.set(Some(error));
                        text.len()
                    })
                }),
            };
            let room = doctwill::Room {
                size,
                measure: &count,
                bytes: measure.is_none(),
            };
            let style = doctwill::Style {
                lead,
                rule: true,
                unit,
                lines,
                caption,
                inside,
                names: names.as_deref(),
                sheet: sheet.unwrap_or_default(),
            };
            let pieces = doctwill::titled_pieces(doc, table, &room, style);
            failed.take().map_or_else(|| pieces.map_err(exception), Err)
        })??;
        let grid = &doc.tables[table];
        let (start, own) = (grid.start_block, grid.start_block..grid.end_block);
        // The names from the page before stand in a block of their own, which is no row.
        let extra = own.len().saturating_sub(grid.rows);
        let row = |block: usize| match doc.blocks[block].source {
            doctwill::Source::Sheet { row, .. } => row,
            doctwill::Source::Row { row } => Some(row),
            _ => None,
        };
        let passage = |piece: doctwill::Piece| {
            let (mut own, above): (Vec<usize>, Vec<_>) = piece
                .blocks
                .into_iter()
                .partition(|block| own.contains(block));
            let ends = (own.iter().min().copied()).zip(own.iter().max().copied());
            let number = |block: usize| (block - start + 1).saturating_sub(extra).max(1);
            let rows = ends.map(|(first, last)| (number(first), number(last)));
            let source = ends.and_then(|(first, last)| row(first).zip(row(last)));
            let columns = piece.columns.map(|ranges| {
                let ends = ranges.into_iter().map(|range| (range.start + 1, range.end));
                ends.collect()
            });
            // A column group skips rows without values in that group.
            // Its first and last row alone would include unrelated labels.
            let mut runs: Vec<(usize, usize)> = Vec::new();
            if columns.is_some() && rows.is_some_and(|(a, b)| b - a + 1 > own.len()) {
                own.sort_unstable();
                for at in own.into_iter().map(number) {
                    match runs.last_mut() {
                        Some((_, end)) if at <= *end + 1 => *end = at,
                        _ => runs.push((at, at)),
                    }
                }
            }
            let runs = (runs.len() > 1).then_some(runs);
            (piece.text, above, rows, source, columns, piece.above, runs)
        };
        Ok(pieces.into_iter().map(passage).collect())
    }
    /// Build the search chunks of convert(path, to="chunks") from a retained input.
    /// Load with retain_input=True to keep the original bytes in memory. Each call
    /// parses those bytes again without opening the original file. The token budget
    /// and embedding layers work as in convert(). No OCR or video callbacks run.
    #[pyo3(signature=(*,size=4096,layers=None))]
    fn search_chunks(
        &self,
        py: Python<'_>,
        size: i64,
        layers: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let Some(Pending::Search(input)) = self.2.pending.as_deref() else {
            return Err(PyValueError::new_err(
                "Use load(..., retain_input=True) or load_bytes(..., retain_input=True) for search_chunks(), or use convert(path, to='chunks') or ingest().",
            ));
        };
        input.chunks(py, size, layers)
    }
    /// Return per-block text spans up to max_chars characters, with UTF-8 byte offsets.
    /// These spans omit workbook overviews and descriptions of formulas and macros.
    /// Use search_chunks() with retain_input=True, convert(path, to="chunks") or
    /// ingest() for passages with citations and search units.
    #[pyo3(signature=(max_chars=1200))]
    fn chunks(&self, py: Python<'_>, max_chars: usize) -> PyResult<Py<PyAny>> {
        let chunks = crate::stream::detach(py, || doctwill::chunks(&self.0, max_chars))?
            .map_err(exception)?;
        view(py, &chunks)
    }
}

/// Reusable reader for local files and byte strings. All settings are keyword-only.
/// Read with load() or load_bytes(). Use rows() for CSV and TSV, records() for
/// JSON Lines and batch() or batch_files() for ordered results.
///
/// The defaults return Markdown, blocks, metadata, tables and reader warnings.
/// Request sparse table values with include_table_cells, workbook formulas with
/// include_formulas and static workflow metadata with include_workflows.
///
/// OCR, recording analysis, image export and disk caching are off by default.
/// Hosted readers receive selected media. Configure a private cache_dir if needed.
/// Byte limits are integers. The defaults allow 64 MiB of input and 128 MiB of
/// document text. See docs/loaders.md for the other limits and stream settings.
#[pyclass(name = "Loader", module = "doctwill", frozen)]
struct PyLoader(Loader);

fn options(workers: usize, max_batch_bytes: Option<usize>) -> BatchOptions {
    let mut options = BatchOptions::from(workers);
    if let Some(bytes) = max_batch_bytes {
        options.max_batch_bytes = bytes;
    }
    options
}

#[pymethods]
impl PyLoader {
    #[new]
    #[pyo3(signature=(*,delimiter=None,strict_jsonl=false,max_input_bytes=None,max_output_bytes=None,max_archive_bytes=None,max_entries=None,max_blocks=None,max_cells=None,max_media_bytes=None,max_pixels=None,extract_images=false,readings=None,image_references=false,estimate_ocr=false,location_markers=false,include_formulas=false,include_workflows=false,include_slide_notes=false,include_macro_source=false,include_table_cells=false,ocr=None,video=None,max_video_seconds=None,max_video_calls=32,cache_dir=None,cache_ttl=None,force_ocr=false,context_pages=0,languages="eng",timeout=60,encoding=None,table_style="minimal_html",math="text"))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        delimiter: Option<char>,
        strict_jsonl: bool,
        max_input_bytes: Option<usize>,
        max_output_bytes: Option<usize>,
        max_archive_bytes: Option<usize>,
        max_entries: Option<usize>,
        max_blocks: Option<usize>,
        max_cells: Option<usize>,
        max_media_bytes: Option<usize>,
        max_pixels: Option<u64>,
        extract_images: bool,
        readings: Option<Bound<'_, PyDict>>,
        image_references: bool,
        estimate_ocr: bool,
        location_markers: bool,
        include_formulas: bool,
        include_workflows: bool,
        include_slide_notes: bool,
        include_macro_source: bool,
        include_table_cells: bool,
        ocr: Option<Py<PyAny>>,
        video: Option<Py<PyAny>>,
        max_video_seconds: Option<f64>,
        max_video_calls: u64,
        cache_dir: Option<PathBuf>,
        cache_ttl: Option<u64>,
        force_ocr: bool,
        context_pages: usize,
        languages: &str,
        timeout: u64,
        encoding: Option<String>,
        table_style: &str,
        math: &str,
        py: Python<'_>,
    ) -> PyResult<Self> {
        let mut loader = Loader::default();
        if context_pages > 4 {
            return Err(PyValueError::new_err(
                "context_pages must be between 0 and 4",
            ));
        }
        loader.options.table_style = table_style.parse().map_err(exception)?;
        loader.options.math = math.parse().map_err(exception)?;
        loader.services.context_pages = context_pages;
        loader.services.cache_dir = cache_dir;
        loader.services.encoding = encoding;
        loader.services.cache_ttl = cache_ttl.map(Duration::from_secs);
        if let Some(obj) = ocr {
            // One meaning of ocr= everywhere: doctwill.ocr.setting.resolve.
            let (reader, languages, scope): (Py<PyAny>, String, String) = py
                .import("doctwill.ocr.setting")?
                .call_method1("resolve", (obj, languages))?
                .extract()?;
            loader.services.scope = scope.parse().map_err(exception)?;
            if reader.extract::<String>(py).is_ok_and(|r| r == "tesseract") {
                loader.services.ocr = Some(Arc::new(Tesseract {
                    languages,
                    timeout: Duration::from_secs(timeout),
                }));
            } else if let Some(agent) = hosted::Direct::of(py, &reader) {
                loader.services.ocr = Some(Arc::new(agent));
            } else if !reader.is_none(py) {
                loader.services.ocr = Some(Arc::new(Agent::new(py, reader)));
            }
        }
        if let Some(texts) = readings {
            loader.services.readings = Some(Arc::new(read_by_caller(&texts)?));
        }
        if let Some(obj) = video {
            let reader = py
                .import("doctwill.video")?
                .call_method1("resolve", (obj,))?;
            if !reader.is_none() {
                loader.services.video = Some(Arc::new(Agent::new(py, reader.unbind())));
            }
        }
        if max_video_seconds.is_some_and(|n| !n.is_finite() || n < 0.) {
            return Err(PyValueError::new_err(
                "max_video_seconds must be non-negative and finite.",
            ));
        }
        loader.services.max_video_seconds = max_video_seconds;
        loader.services.max_video_calls = Some(max_video_calls);
        let opts = &mut loader.options;
        opts.extract_images = extract_images;
        opts.image_references = image_references;
        opts.estimate_ocr = estimate_ocr;
        opts.location_markers = location_markers;
        opts.include_formulas = include_formulas;
        opts.include_workflows = include_workflows || include_macro_source;
        opts.include_slide_notes = include_slide_notes;
        opts.include_macro_source = include_macro_source;
        opts.include_table_cells = include_table_cells;
        opts.force_ocr = force_ocr;
        if let Some(n) = max_media_bytes {
            opts.limits.max_media_bytes = n;
        }
        if let Some(n) = max_pixels {
            opts.limits.max_pixels = n;
        }
        if let Some(d) = delimiter {
            if !d.is_ascii() || matches!(d, '\0' | '\r' | '\n' | '"') {
                return Err(PyValueError::new_err("expected a single ASCII delimiter"));
            }
            opts.delimiter = Some(d as u8);
        }
        opts.strict_jsonl = strict_jsonl;
        let limits = &mut opts.limits;
        if let Some(n) = max_input_bytes {
            limits.max_input_bytes = n;
        }
        if let Some(n) = max_output_bytes {
            limits.max_output_bytes = n;
        }
        if let Some(n) = max_archive_bytes {
            limits.max_archive_bytes = n;
        }
        if let Some(n) = max_entries {
            limits.set_max_entries(n);
        }
        if let Some(n) = max_blocks {
            limits.max_blocks = n;
        }
        if let Some(n) = max_cells {
            limits.max_cells = n;
        }
        Ok(Self(loader))
    }
    /// Read one local file. Inspect Document.warnings for omissions.
    /// Set retain_input=True to keep the input bytes for Document.search_chunks().
    #[pyo3(signature=(path,*,retain_input=false))]
    fn load(&self, py: Python<'_>, path: PathBuf, retain_input: bool) -> PyResult<PyDocument> {
        if retain_input {
            return parsed::Input::retain(py, &self.0, &path, None);
        }
        crate::stream::detach(py, move || self.0.begin(path))?
            .map(|(doc, digest)| {
                PyDocument::with_limit(
                    Loaded::new(doc, digest),
                    self.0.options.limits.max_output_bytes,
                )
            })
            .map_err(exception)
    }
    /// Return one PNG byte string per picture or PDF page, using this loader's limits.
    /// A binary file is read from its current position and stays open.
    /// DPI applies only to PDFs and defaults to the OCR resolution for each page.
    #[pyo3(signature = (source, *, dpi=None))]
    fn to_png<'py>(
        &self,
        py: Python<'py>,
        source: &Bound<'py, PyAny>,
        dpi: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyList>> {
        png::convert(py, &self.0, source, dpi)
    }
    /// Refuse an input of more bytes than this loader reads, before anyone takes it into memory.
    fn _admit(&self, size: usize) -> PyResult<()> {
        match self.0.options.limits.max_input_bytes {
            limit if size > limit => Err(exception(Error::Limit("max_input_bytes", limit))),
            _ => Ok(()),
        }
    }
    /// Read bytes with a name hint. A recognized signature takes precedence over the extension.
    /// Set retain_input=True to keep the input bytes for Document.search_chunks().
    #[pyo3(signature=(name,data,*,retain_input=false))]
    fn load_bytes(
        &self,
        py: Python<'_>,
        name: PathBuf,
        data: &[u8],
        retain_input: bool,
    ) -> PyResult<PyDocument> {
        self._admit(data.len())?;
        if retain_input {
            return parsed::Input::retain(py, &self.0, &name, Some(data));
        }
        crate::stream::detach(py, move || self.0.begin_bytes(name, data.to_vec()))?
            .map(|(doc, digest)| {
                PyDocument::with_limit(
                    Loaded::new(doc, digest),
                    self.0.options.limits.max_output_bytes,
                )
            })
            .map_err(exception)
    }
    /// Read a single file, without building the Python packet graph or an index.
    #[pyo3(signature=(name,data=None))]
    fn _explain(
        &self,
        py: Python<'_>,
        name: PathBuf,
        data: Option<&[u8]>,
    ) -> PyResult<(String, PyDocument)> {
        if let Some(data) = data {
            self._admit(data.len())?;
        }
        let shown = crate::stream::detach(py, move || {
            doctwill::reading("explanation", || match data {
                Some(data) => self.0.explain_bytes(name, data.to_vec()),
                None => self.0.explain(name),
            })
        })?
        .map_err(exception)?;
        Ok((shown.text, PyDocument::new(shown.document)))
    }
    /// The document of a PPTX, PPT or PPS deck or an XLS workbook, and the notes that it leaves
    /// out: those of each shown slide by its number from one, or those of each cell that shows by
    /// the names of its sheet and of itself. Read so, the links on the cells of an XLS or ODS sheet
    /// give their words alone, as passages have them, also without `notes`.
    #[pyo3(signature=(name, data, notes=true, *, passages=false))]
    #[allow(clippy::type_complexity)]
    fn _noted(
        &self,
        py: Python<'_>,
        name: PathBuf,
        data: &[u8],
        notes: bool,
        passages: bool,
    ) -> PyResult<(PyDocument, Vec<(parsed::Place, String)>)> {
        self._admit(data.len())?;
        crate::stream::detach(py, move || {
            self.0
                .services
                .indexed(&name, data.to_vec().into(), self.0.options, notes, passages)
        })?
        .map(|(doc, _, notes, xls)| {
            let mut parsed = PyDocument::with_limit(doc, self.0.options.limits.max_output_bytes);
            parsed.2.set_xls(xls);
            (parsed, parsed::places(notes))
        })
        .map_err(exception)
    }
    /// The document of a workbook without its cells, the packets that hold them, and what is
    /// missing from them.
    #[allow(clippy::type_complexity)]
    fn _workbook<'py>(
        &self,
        py: Python<'py>,
        name: PathBuf,
        data: &[u8],
        size: usize,
    ) -> PyResult<(PyDocument, Bound<'py, PyList>, Vec<String>)> {
        let mut book = workbook::read(py, &self.0, &name, data, size)?;
        let packets = read_part("workbook passages", || workbook::packets(py, &mut book))??;
        let lost = std::mem::take(&mut book.lost);
        Ok((PyDocument::new(book.document), packets, lost))
    }
    #[pyo3(signature=(source, workers, max_batch_bytes, chunks, convert))]
    fn _parsed(
        &self,
        py: Python<'_>,
        source: Py<PyAny>,
        workers: usize,
        max_batch_bytes: Option<usize>,
        chunks: Option<usize>,
        convert: bool,
    ) -> PyResult<parsed::ParsedFiles> {
        parsed::open(
            py,
            &self.0,
            source,
            workers,
            max_batch_bytes,
            chunks,
            convert,
        )
    }
    fn _inputs(&self, py: Python<'_>, path: PathBuf) -> PyResult<PyInputs> {
        let files = crate::stream::detach(py, || doctwill::InputFiles::open(self.0.clone(), path))?
            .map_err(exception)?;
        Ok(PyInputs(Mutex::new(Some(files))))
    }
    /// Stream UTF-8 CSV/TSV rows or a visible Power BI table by name.
    #[pyo3(signature=(path, *, table=None))]
    fn rows(&self, py: Python<'_>, path: PathBuf, table: Option<String>) -> PyResult<PyRows> {
        let reader = crate::stream::detach(py, move || {
            if table.is_some()
                || matches!(doctwill::Format::detect(&path), Ok(doctwill::Format::Pbix))
            {
                let rows = self.0.model_rows(path, table.as_deref());
                // A name that selects no table keeps the class that it has had.
                rows.map(RowSource::Model).map_err(|error| match error {
                    Error::Option(sentence) => DocumentError::new_err(sentence),
                    error => exception(error),
                })
            } else {
                self.0.rows(path).map(RowSource::Text).map_err(exception)
            }
        })??;
        let warnings = match &reader {
            RowSource::Model(model) => model.warnings.clone(),
            RowSource::Text(_) => Vec::new(),
        };
        Ok(PyRows(Some(reader), warnings))
    }
    /// Stream UTF-8 JSON Lines. A malformed line raises an error. Iteration can continue.
    fn records(&self, py: Python<'_>, path: PathBuf) -> PyResult<PyRecords> {
        let reader = crate::stream::detach(py, move || self.0.records(path))?.map_err(exception)?;
        Ok(PyRecords(Some(reader)))
    }
    /// Read a list of paths in order. Use 1 to 64 workers and a positive read-ahead budget
    /// in bytes (default 256 MiB). Work already in progress can exceed the budget.
    #[pyo3(signature=(paths,*,workers=1,max_batch_bytes=None))]
    fn batch_files(
        &self,
        py: Python<'_>,
        paths: Vec<PathBuf>,
        workers: usize,
        max_batch_bytes: Option<usize>,
    ) -> PyResult<PyBatch> {
        let opts = options(workers, max_batch_bytes);
        if self.0.services.video.is_some() {
            return PyBatch::video(py, &self.0, doctwill::Inputs::List(paths), opts);
        }
        Stream::start(py, move || self.0.batch_files(paths, opts))
            .map(|s| PyBatch(BatchReader::Documents(s)))
    }
    /// Read a file, directory tree or archive in order. The defaults are one worker and
    /// a 256 MiB read-ahead budget. Call close() on the iterator if you stop early.
    #[pyo3(signature=(path,*,workers=1,max_batch_bytes=None))]
    fn batch(
        &self,
        py: Python<'_>,
        path: PathBuf,
        workers: usize,
        max_batch_bytes: Option<usize>,
    ) -> PyResult<PyBatch> {
        let opts = options(workers, max_batch_bytes);
        if self.0.services.video.is_some() {
            return PyBatch::video(py, &self.0, doctwill::Inputs::Root(path), opts);
        }
        Stream::start(py, move || self.0.batch(path, opts))
            .map(|s| PyBatch(BatchReader::Documents(s)))
    }
}

enum RowSource {
    Text(Rows<Take<File>>),
    Model(doctwill::ModelRows),
}

/// Rows including the header. Power BI nulls are None.
#[pyclass(name = "Rows", module = "doctwill")]
struct PyRows(Option<RowSource>, Vec<String>);
#[pymethods]
impl PyRows {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }
    #[getter]
    fn warnings(&self) -> Vec<String> {
        self.1.clone()
    }
    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<Vec<Option<String>>>> {
        let next = crate::stream::detach(py, || match self.0.as_mut()? {
            RowSource::Text(r) => r
                .next()
                .map(|v| v.map(|fields| fields.into_iter().map(Some).collect())),
            RowSource::Model(r) => r.next(),
        })?;
        if !matches!(next, Some(Ok(_))) {
            self.close();
        }
        next.transpose().map_err(exception)
    }
    /// Release the file and end iteration.
    fn close(&mut self) {
        self.0 = None;
    }
}

/// Iterator of JSON Lines pairs (one-based line number, parsed value). Blank lines are skipped.
#[pyclass(name = "Records", module = "doctwill")]
struct PyRecords(Option<Records<Take<File>>>);
#[pymethods]
impl PyRecords {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }
    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<(usize, Py<PyAny>)>> {
        let Some(next) = crate::stream::detach(py, || self.0.as_mut().and_then(Iterator::next))?
        else {
            self.close();
            return Ok(None);
        };
        let (line, value) = next.map_err(exception)?;
        Ok(Some((line, view(py, &value)?)))
    }
    /// Release the file and end iteration.
    fn close(&mut self) {
        self.0 = None;
    }
}

/// One path and its duration in seconds, with either a Document or an error string.
#[pyclass(name = "BatchItem", module = "doctwill", frozen)]
struct PyItem {
    #[pyo3(get)]
    duration: f64,
    #[pyo3(get)]
    path: String,
    #[pyo3(get)]
    document: Option<Py<PyDocument>>,
    #[pyo3(get)]
    error: Option<String>,
}

/// Ordered iterator of BatchItem results. Call close() when stopping early.
#[pyclass(name = "Batch", module = "doctwill")]
struct PyBatch(BatchReader);

enum BatchReader {
    Documents(Stream<Document>),
    Video(Stream<Vec<u8>>, Box<Loader>),
}

impl PyBatch {
    fn video(
        py: Python<'_>,
        loader: &Loader,
        paths: doctwill::Inputs,
        opts: BatchOptions,
    ) -> PyResult<Self> {
        let stream = Stream::start(py, move || {
            doctwill::Batch::inputs(loader.clone(), paths, opts, false)
        })?;
        Ok(Self(BatchReader::Video(stream, Box::new(loader.clone()))))
    }
}
#[pymethods]
impl PyBatch {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }
    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<PyItem>> {
        let item = match &self.0 {
            BatchReader::Documents(reader) => {
                let Some(item) = reader.next(py)? else {
                    return Ok(None);
                };
                item
            }
            BatchReader::Video(reader, loader) => {
                let Some(item) = reader.next(py)? else {
                    return Ok(None);
                };
                let now = std::time::Instant::now();
                let result = crate::stream::detach(py, || {
                    item.result
                        .and_then(|bytes| loader.load_bytes(&item.path, bytes))
                })?;
                if matches!(&result,Err(Error::Io(e)) if e.kind()==std::io::ErrorKind::Interrupted)
                {
                    reader.close(py);
                    return Err(exception(result.unwrap_err()));
                }
                doctwill::BatchItem {
                    path: item.path,
                    result,
                    duration: item.duration + now.elapsed(),
                }
            }
        };
        let (document, error) = match item.result {
            Ok(doc) => (Some(Py::new(py, PyDocument::new(doc))?), None),
            Err(e) => (None, Some(e.to_string())),
        };
        Ok(Some(PyItem {
            duration: item.duration.as_secs_f64(),
            path: item.path,
            document,
            error,
        }))
    }
    /// Stop reading and wait for outstanding work. Started provider calls can still be billed.
    fn close(&mut self, py: Python<'_>) {
        match &self.0 {
            BatchReader::Documents(reader) => reader.close(py),
            BatchReader::Video(reader, _) => reader.close(py),
        }
    }
}

#[pyclass(name = "_InputFiles", module = "doctwill._native")]
struct PyInputs(Mutex<Option<doctwill::InputFiles>>);

#[pymethods]
impl PyInputs {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }
    #[allow(clippy::type_complexity)]
    fn __next__(
        &mut self,
        py: Python<'_>,
    ) -> PyResult<Option<(String, Option<Py<PyBytes>>, Option<String>)>> {
        let stream = self
            .0
            .get_mut()
            .map_err(|_| PyOSError::new_err("closed inputs"))?;
        let Some(item) = crate::stream::detach(py, || stream.as_mut().and_then(Iterator::next))?
        else {
            return Ok(None);
        };
        let item = item.map_err(exception)?;
        Ok(Some(match item.data {
            Ok(data) => (item.path, Some(PyBytes::new(py, &data).unbind()), None),
            Err(e) => (item.path, None, Some(e.to_string())),
        }))
    }
    fn close(&mut self) {
        self.0 = Mutex::new(None);
    }
}

/// The format the content shows, with the name as a hint, and a notice when the
/// name points elsewhere. Archives and unknown content raise.
#[pyfunction]
fn route(py: Python<'_>, name: PathBuf, data: &[u8]) -> PyResult<(&'static str, Option<String>)> {
    let routed = crate::stream::detach(py, || doctwill::route(&name, data))?.map_err(exception)?;
    Ok((doctwill::label(routed.format), routed.notice))
}

/// The text encoding `load` reads undeclared bytes in: UTF-8 when valid, else its guess.
#[pyfunction]
fn guess_encoding(data: &[u8]) -> &'static str {
    doctwill::guess_encoding(data).name()
}

/// The kind of archive the bytes are (ZIP, TAR, gzip ...), or None.
#[pyfunction]
fn archive(data: &[u8]) -> Option<&'static str> {
    doctwill::archive(data)
}

/// Ordinary text only. The vocabulary is compiled in, with no tokenizer download.
#[pyfunction]
fn count_tokens(py: Python<'_>, text: &str) -> PyResult<usize> {
    crate::stream::text(py, text, || token_count::ordinary(text))
}

/// Where each token of `count_tokens` ends in the text, counted in characters. A token that ends inside
/// a character ends after it, so every offset can cut the text.
#[pyfunction]
fn token_ends(py: Python<'_>, text: &str) -> PyResult<Vec<usize>> {
    crate::stream::text(py, text, || {
        let mut ends = Vec::new();
        let mut chars = 0;
        let mut starts = text.char_indices().map(|(at, _)| at).peekable();
        token_count::ends(text, |end| {
            while starts.next_if(|&at| at < end).is_some() {
                chars += 1;
            }
            ends.push(chars);
        });
        ends
    })
}

fn project<'py>(
    text: &Bound<'py, PyString>,
    read: fn(&str) -> Cow<'_, str>,
) -> PyResult<Bound<'py, PyString>> {
    let py = text.py();
    let raw = text.to_str()?;
    Ok(match crate::stream::text(py, raw, || read(raw))? {
        Cow::Borrowed(_) => text.clone(),
        Cow::Owned(value) => PyString::new(py, &value),
    })
}

/// A formula as passages print it: a local file has lost its folders.
#[pyfunction]
fn _formula_text<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::workbook::formula_text)
}

/// The same for what a cell shows, in words about it.
#[pyfunction]
fn _value_text<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::workbook::value_text)
}

/// Raised and lowered figures without tags, `10³` for `10<sup>3</sup>`: the form of a title.
#[pyfunction]
fn _plain_scripts<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::plain_scripts)
}

/// The same for a text whose raised and lowered figures stand between marks.
#[pyfunction]
fn _plain_marks<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::plain_marks)
}

/// The same as people type them, `10^3` and `m2`, also for the characters `³` and `²`: the form of the
/// text for a search.
#[pyfunction]
fn _typed_scripts<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::typed_scripts)
}

/// The same for the characters alone, where a tag is what the file says.
#[pyfunction]
fn _typed_signs<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::typed_signs)
}

/// How many characters of a text take more room typed than as they stand, such as `㎡` for `m2`.
#[pyfunction]
fn _costly_signs(text: &str) -> usize {
    doctwill::costly_signs(text)
}

/// The text with all of these but the first ones out of the sight of any reader of it.
#[pyfunction]
fn _held_signs(text: &str, first: usize) -> String {
    doctwill::held_signs(text, first)
}

/// The text with the characters that `_held_signs` took out of sight.
#[pyfunction]
fn _released_signs(text: &str) -> String {
    doctwill::released_signs(text)
}

/// The same for a title, also for `x^(a)` in it, to compare it with a text that may show it.
#[pyfunction]
fn _typed_title<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::typed_title)
}

/// A text without the signs that no viewer shows, as the native reader leaves them out.
#[pyfunction]
fn _cleared<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::cleared)
}

/// Whether a line names contents, such as `Table of contents`, `Inhalt`, `目次` or `List of figures`.
#[pyfunction]
fn _names_contents(line: &str) -> bool {
    doctwill::names_contents(line)
}

/// Use the Office reader's alternative text rule on worksheet drawings.
#[pyfunction]
fn written_description(text: &str) -> bool {
    doctwill::picture::written_description(text)
}

/// A private copy for the typed spreadsheet and slide layout readers.
#[pyfunction]
fn _recover_package<'py>(
    py: Python<'py>,
    data: &[u8],
    name: PathBuf,
    limit: usize,
) -> PyResult<Option<(Bound<'py, PyBytes>, String)>> {
    let mut limits = doctwill::Limits::default();
    limits.max_archive_bytes = limits.max_archive_bytes.min(limit);
    let format = doctwill::Format::detect(&name).map_err(exception)?;
    let result = crate::stream::detach(py, || {
        doctwill::Services::recover_package(data, format, limits)
    })?
    .map_err(exception)?;
    Ok(result.map(|(bytes, message)| (PyBytes::new(py, &bytes), message)))
}

/// A verified package for the typed workbook reader.
#[pyfunction]
fn _excel_package<'py>(
    py: Python<'py>,
    data: &[u8],
    limit: usize,
) -> PyResult<Option<(&'static str, Bound<'py, PyBytes>)>> {
    let mut limits = doctwill::Limits::default();
    limits.max_archive_bytes = limits.max_archive_bytes.min(limit);
    let (route, package) = crate::stream::detach(py, || {
        doctwill::route_input(std::path::Path::new(""), data, limits)
    })?
    .map_err(exception)?;
    Ok(package.map(|v| (doctwill::label(route.format), PyBytes::new(py, &v))))
}

/// Prepare prose and rendered tables for indexing. Remove layout marks and eligible
/// numeric amounts in table cells. Cite the original text when answering a question.
#[pyfunction]
fn index_text<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::index_text)
}

/// The same for a piece of a rendered table, where a cut row can lack its edges.
#[pyfunction]
fn index_rows<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::index_rows)
}

/// `index_text` for the text of a passage, where `&lt;` is what the file says and no escape.
#[pyfunction]
fn _plain_index_text<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::plain_index_text)
}

/// `index_rows` for the text of a passage.
#[pyfunction]
fn _plain_index_rows<'py>(text: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    project(text, doctwill::plain_index_rows)
}

/// Column names that take at most `room` tokens as a row of a Markdown table, shortened where they
/// need more, or None without room for all of them.
#[pyfunction]
fn _shorter_names(
    py: Python<'_>,
    names: Vec<String>,
    room: usize,
) -> PyResult<Option<Vec<String>>> {
    let names: Vec<_> = names.iter().map(|name| &**name).collect();
    let fits = |names: &[String]| {
        let row = format!("| {} |", names.join(" | "));
        token_count::ordinary(&row) <= room
    };
    crate::stream::detach(py, || doctwill::shorter_names(&names, fits))
}

/// A document with nothing but a table that a page shows only in its Markdown, below its caption.
#[pyfunction]
#[pyo3(signature=(text, caption=None))]
fn _page_table(text: &str, caption: Option<&str>) -> PyResult<PyDocument> {
    let table = doctwill::page_table(text, caption);
    table.map(PyDocument::new).map_err(exception)
}

#[pyfunction]
fn _table_values(text: &str) -> Option<(String, Vec<String>)> {
    doctwill::table_values(text)
}

/// The places of the words that the index form of a lettering block of a
/// drawing in capitals writes in lower case, as [start, end) in code points of
/// the text, in order.
#[pyfunction]
fn cad_lettering(text: &str, entity: &str) -> Vec<(usize, usize)> {
    let words = doctwill::lettering::index_words(text, entity);
    if text.is_ascii() {
        return words.into_iter().map(|w| (w.start, w.end)).collect();
    }
    // The places come in order, so one pass counts the code points before each.
    let (mut byte, mut point) = (0, 0);
    let mut points = |to: usize| {
        point += text[byte..to].chars().count();
        byte = to;
        point
    };
    words
        .into_iter()
        .map(|w| (points(w.start), points(w.end)))
        .collect()
}

/// Decode only a requested interval of the recording already in memory.
#[pyfunction]
fn _video_sample(py: Python<'_>, data: &[u8], query: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let spec = pythonize::depythonize(query)
        .map_err(|_| PyValueError::new_err("Invalid video request."))?;
    let result = crate::stream::detach(py, || doctwill::video_client::sample(data, spec))?;
    py.check_signals()?;
    let sample = result.map_err(|reason| {
        if doctwill::video_client::interrupted(&reason) {
            pyo3::exceptions::PyKeyboardInterrupt::new_err(())
        } else {
            PyValueError::new_err(reason)
        }
    })?;
    view(py, &sample)
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    memory::keep();
    stream::register(m)?;
    m.add_function(wrap_pyfunction!(json_size::_fits_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(json_size::_json_left, m)?)?;
    m.add_function(wrap_pyfunction!(json_size::_json, m)?)?;
    m.add_function(wrap_pyfunction!(json_size::_json_within, m)?)?;
    m.add_function(wrap_pyfunction!(_video_sample, m)?)?;
    m.add_class::<deck::Archive>()?;
    m.add_class::<token_count::Counter>()?;
    m.add_function(wrap_pyfunction!(count_tokens, m)?)?;
    m.add_function(wrap_pyfunction!(token_ends, m)?)?;
    m.add_function(wrap_pyfunction!(route, m)?)?;
    m.add_function(wrap_pyfunction!(_recover_package, m)?)?;
    m.add_function(wrap_pyfunction!(_excel_package, m)?)?;
    m.add_function(wrap_pyfunction!(archive, m)?)?;
    m.add_function(wrap_pyfunction!(guess_encoding, m)?)?;
    m.add_function(wrap_pyfunction!(_before_ocr, m)?)?;
    m.add_class::<hosted::Hosted>()?;
    m.add_function(wrap_pyfunction!(hosted::_ocr_settings, m)?)?;
    m.add_function(wrap_pyfunction!(hosted::_ocr_instead, m)?)?;
    m.add_function(wrap_pyfunction!(hosted::_ocr_providers, m)?)?;
    m.add_function(wrap_pyfunction!(hosted::_ocr_address, m)?)?;
    m.add_function(wrap_pyfunction!(hosted::_ocr_is_near, m)?)?;
    m.add_function(wrap_pyfunction!(_formula_text, m)?)?;
    m.add_function(wrap_pyfunction!(_value_text, m)?)?;
    m.add_function(wrap_pyfunction!(_plain_scripts, m)?)?;
    m.add_function(wrap_pyfunction!(_plain_marks, m)?)?;
    m.add_function(wrap_pyfunction!(_typed_scripts, m)?)?;
    m.add_function(wrap_pyfunction!(_typed_signs, m)?)?;
    m.add_function(wrap_pyfunction!(_costly_signs, m)?)?;
    m.add_function(wrap_pyfunction!(_held_signs, m)?)?;
    m.add_function(wrap_pyfunction!(_released_signs, m)?)?;
    m.add_function(wrap_pyfunction!(_cleared, m)?)?;
    m.add_function(wrap_pyfunction!(_typed_title, m)?)?;
    m.add_function(wrap_pyfunction!(_names_contents, m)?)?;
    m.add_function(wrap_pyfunction!(written_description, m)?)?;
    m.add_function(wrap_pyfunction!(index_text, m)?)?;
    m.add_function(wrap_pyfunction!(index_rows, m)?)?;
    m.add_function(wrap_pyfunction!(_plain_index_text, m)?)?;
    m.add_function(wrap_pyfunction!(_plain_index_rows, m)?)?;
    m.add_function(wrap_pyfunction!(_shorter_names, m)?)?;
    m.add_function(wrap_pyfunction!(_page_table, m)?)?;
    m.add_function(wrap_pyfunction!(_table_values, m)?)?;
    m.add_function(wrap_pyfunction!(cad_lettering, m)?)?;
    m.add_class::<parsed::ParsedFiles>()?;
    m.add_class::<PyInputs>()?;
    m.add_class::<PyLoader>()?;
    m.add_class::<worksheet::SheetReader>()?;
    m.add_class::<worksheet::BiffSheet>()?;
    m.add_class::<worksheet::DelimitedReader>()?;
    m.add_function(wrap_pyfunction!(worksheet::read_biff, m)?)?;
    m.add_function(wrap_pyfunction!(worksheet::xls_package, m)?)?;
    m.add_function(wrap_pyfunction!(worksheet::text_package, m)?)?;
    m.add_function(wrap_pyfunction!(worksheet::unseen, m)?)?;
    m.add_function(wrap_pyfunction!(worksheet::sheet_names, m)?)?;
    m.add_class::<PyDocument>()?;
    m.add_class::<PyRows>()?;
    m.add_class::<PyRecords>()?;
    m.add_class::<PyBatch>()?;
    m.add_class::<PyItem>()?;
    m.add("DocumentError", m.py().get_type::<DocumentError>())?;
    m.add("LimitError", m.py().get_type::<LimitError>())?;
    m.add(
        "UnsupportedFormatError",
        m.py().get_type::<UnsupportedFormatError>(),
    )?;
    Ok(())
}
