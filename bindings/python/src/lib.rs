//! PyO3 only translates options, errors and on-demand views. Parsing stays off the GIL.
mod worksheet;
use doctwill::{
    Answer, Batch, Document, Error, Judge, Loader, Recognizer, Records, Rows, Tesseract,
};
use pyo3::types::{PyBytes, PyList};
use pyo3::{
    create_exception,
    exceptions::{PyOSError, PyValueError},
    prelude::*,
};
use std::{fs::File, io::Take, path::PathBuf, sync::Arc, sync::Mutex, time::Duration};

struct Agent {
    obj: Py<PyAny>,
    identity: Option<String>,
    hooks: Vec<String>,
}
impl Agent {
    fn new(py: Python<'_>, obj: Py<PyAny>) -> Self {
        let identity = obj
            .getattr(py, "cache_key")
            .ok()
            .and_then(|v| v.extract::<String>(py).ok())
            .filter(|s| !s.trim().is_empty());
        let hooks = obj
            .getattr(py, "hooks")
            .ok()
            .and_then(|v| v.extract::<Vec<String>>(py).ok())
            .unwrap_or_else(|| {
                vec![
                    "legibility".into(),
                    "boilerplate".into(),
                    "non_content".into(),
                ]
            });
        Self {
            obj,
            identity,
            hooks,
        }
    }
}
impl Recognizer for Agent {
    fn identity(&self) -> Option<String> {
        self.identity.clone()
    }
    fn recognize(&self, png: &[u8], neighbors: &[Vec<u8>]) -> doctwill::Result<Answer> {
        Python::attach(|py| -> PyResult<Answer> {
            let pages = PyList::new(py, neighbors.iter().map(|v| PyBytes::new(py, v)))?;
            let response = self
                .obj
                .bind(py)
                .call_method1("recognize", (PyBytes::new(py, png), pages))?;
            if let Ok(text) = response.extract::<String>() {
                return Ok(Answer {
                    text,
                    ..Default::default()
                });
            }
            pythonize::depythonize(&response).map_err(|e| PyValueError::new_err(e.to_string()))
        })
        .map_err(|_| Error::Invalid("OCR provider did not return a valid answer".into()))
    }
}
impl Judge for Agent {
    fn identity(&self) -> Option<String> {
        self.identity.clone()
    }
    fn enabled(&self, hook: &str) -> bool {
        self.hooks.iter().any(|h| h == hook)
    }
    fn score(&self, hook: &str, text: &str) -> Option<(f64, bool, u64)> {
        Python::attach(|py| {
            let judge = self.obj.bind(py);
            if judge.hasattr("score_with_usage").ok()? {
                judge
                    .call_method1("score_with_usage", (hook, text))
                    .ok()?
                    .extract()
                    .ok()
            } else {
                judge
                    .call_method1("score", (hook, text))
                    .ok()?
                    .extract()
                    .ok()
                    .map(|p| (p, false, 0))
            }
        })
    }
}

create_exception!(_native, DocumentError, PyValueError);
create_exception!(_native, LimitError, DocumentError);
create_exception!(_native, UnsupportedFormatError, DocumentError);

fn exception(e: Error) -> PyErr {
    match e {
        Error::Io(err) => err.into(),
        Error::Unsupported(_) => UnsupportedFormatError::new_err(e.to_string()),
        Error::Limit(_, _) => LimitError::new_err(e.to_string()),
        Error::Option(_) => PyValueError::new_err(e.to_string()),
        _ => DocumentError::new_err(e.to_string()),
    }
}
fn view(py: Python<'_>, value: &impl serde::Serialize) -> PyResult<Py<PyAny>> {
    pythonize::pythonize(py, value)
        .map(|obj| obj.unbind())
        .map_err(|e| DocumentError::new_err(e.to_string()))
}

#[pyclass(name = "Document", module = "doctwill", frozen)]
struct PyDocument(Document);
#[pymethods]
impl PyDocument {
    #[getter]
    fn content(&self) -> &str {
        &self.0.content
    }
    #[getter]
    fn metadata(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.metadata)
    }
    #[getter]
    fn warnings(&self) -> Vec<String> {
        self.0.warnings.clone()
    }
    #[getter]
    fn blocks(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.blocks)
    }
    /// The compatibility view represents each table as one element.
    /// Collapse rows before crossing the Python boundary, borrowing the
    /// original UTF-8 slice instead of encoding and slicing it in Python.
    fn _compat_blocks(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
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
            let text = doc
                .content
                .get(block.start..doc.blocks[end - 1].end)
                .ok_or_else(|| DocumentError::new_err("invalid block offsets"))?;
            items.push((i, kind, block.level, &block.source, text));
            i = end;
        }
        view(py, &items)
    }
    #[getter]
    fn images(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.images)
    }
    #[getter]
    fn tables(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.tables)
    }
    #[getter]
    fn cad(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.cad)
    }
    fn to_agent(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0.to_agent())
    }
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0)
    }
    #[pyo3(signature=(max_chars=1200,*,context_chars=2400,window=1))]
    fn passages(
        &self,
        py: Python<'_>,
        max_chars: usize,
        context_chars: usize,
        window: usize,
    ) -> PyResult<Py<PyAny>> {
        let parts = py
            .detach(|| doctwill::passages(&self.0, max_chars, context_chars, window))
            .map_err(exception)?;
        view(py, &parts)
    }
    #[pyo3(signature=(max_chars=1200))]
    fn chunks(&self, py: Python<'_>, max_chars: usize) -> PyResult<Py<PyAny>> {
        let chunks = py
            .detach(|| doctwill::chunks(&self.0, max_chars))
            .map_err(exception)?;
        view(py, &chunks)
    }
}

#[pyclass(name = "Loader", module = "doctwill", frozen)]
struct PyLoader(Loader);
#[pymethods]
impl PyLoader {
    #[new]
    #[pyo3(signature=(*,delimiter=None,strict_jsonl=false,max_input_bytes=None,max_output_bytes=None,max_archive_bytes=None,max_entries=None,max_blocks=None,max_cells=None,max_media_bytes=None,max_pixels=None,extract_images=false,image_references=false,estimate_ocr=false,location_markers=false,include_formulas=false,include_workflows=false,include_table_cells=false,ocr=None,judge=None,cache_dir=None,cache_ttl=None,force_ocr=false,context_pages=0,languages="eng",timeout=60,encoding=None,table_style="minimal_html"))]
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
        image_references: bool,
        estimate_ocr: bool,
        location_markers: bool,
        include_formulas: bool,
        include_workflows: bool,
        include_table_cells: bool,
        ocr: Option<Py<PyAny>>,
        judge: Option<Py<PyAny>>,
        cache_dir: Option<PathBuf>,
        cache_ttl: Option<u64>,
        force_ocr: bool,
        context_pages: usize,
        languages: &str,
        timeout: u64,
        encoding: Option<String>,
        table_style: &str,
        py: Python<'_>,
    ) -> PyResult<Self> {
        let mut loader = Loader::default();
        if context_pages > 4 {
            return Err(PyValueError::new_err(
                "context_pages must be between 0 and 4",
            ));
        }
        loader.options.table_style = table_style.parse().map_err(exception)?;
        loader.services.context_pages = context_pages;
        loader.services.cache_dir = cache_dir;
        loader.services.encoding = encoding;
        loader.services.cache_ttl = cache_ttl.map(Duration::from_secs);
        if let Some(obj) = ocr {
            if let Ok(name) = obj.extract::<String>(py) {
                if name != "tesseract" {
                    return Err(PyValueError::new_err(
                        "ocr must be tesseract or an OCRAgent",
                    ));
                }
                loader.services.ocr = Some(Arc::new(Tesseract {
                    languages: languages.to_owned(),
                    timeout: Duration::from_secs(timeout),
                }));
            } else {
                if !obj.bind(py).getattr("recognize")?.is_callable() {
                    return Err(PyValueError::new_err("OCR provider requires recognize()"));
                }
                loader.services.ocr = Some(Arc::new(Agent::new(py, obj)));
            }
        }
        let judge = match judge {
            Some(obj) if obj.bind(py).is_instance_of::<pyo3::types::PyString>() => {
                let resolved = py
                    .import("doctwill.judge")?
                    .call_method1("resolve_judge", (obj,))?;
                if resolved.is_none() {
                    None
                } else {
                    Some(resolved.unbind())
                }
            }
            other => other,
        };
        if let Some(obj) = judge {
            if !obj.bind(py).getattr("score")?.is_callable() {
                return Err(PyValueError::new_err("judge requires score()"));
            }
            loader.services.judge = Some(Arc::new(Agent::new(py, obj)));
        }
        let opts = &mut loader.options;
        opts.extract_images = extract_images;
        opts.image_references = image_references;
        opts.estimate_ocr = estimate_ocr;
        opts.location_markers = location_markers;
        opts.include_formulas = include_formulas;
        opts.include_workflows = include_workflows;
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
            limits.max_entries = n;
        }
        if let Some(n) = max_blocks {
            limits.max_blocks = n;
        }
        if let Some(n) = max_cells {
            limits.max_cells = n;
        }
        Ok(Self(loader))
    }
    fn load(&self, py: Python<'_>, path: PathBuf) -> PyResult<PyDocument> {
        py.detach(move || self.0.load(path))
            .map(PyDocument)
            .map_err(exception)
    }
    fn load_bytes(&self, py: Python<'_>, name: PathBuf, data: &[u8]) -> PyResult<PyDocument> {
        if data.len() > self.0.options.limits.max_input_bytes {
            return Err(exception(Error::Limit(
                "max_input_bytes",
                self.0.options.limits.max_input_bytes,
            )));
        }
        py.detach(move || self.0.load_bytes(name, data.to_vec()))
            .map(PyDocument)
            .map_err(exception)
    }
    fn rows(&self, py: Python<'_>, path: PathBuf) -> PyResult<PyRows> {
        let reader = py.detach(move || self.0.rows(path)).map_err(exception)?;
        Ok(PyRows(Some(reader)))
    }
    fn records(&self, py: Python<'_>, path: PathBuf) -> PyResult<PyRecords> {
        let reader = py.detach(move || self.0.records(path)).map_err(exception)?;
        Ok(PyRecords(Some(reader)))
    }
    #[pyo3(signature=(paths,*,workers=1))]
    fn batch_files(
        &self,
        py: Python<'_>,
        paths: Vec<PathBuf>,
        workers: usize,
    ) -> PyResult<PyBatch> {
        let stream = py
            .detach(move || self.0.batch_files(paths, workers))
            .map_err(exception)?;
        Ok(PyBatch(Mutex::new(Some(stream))))
    }
    #[pyo3(signature=(path,*,workers=1))]
    fn batch(&self, py: Python<'_>, path: PathBuf, workers: usize) -> PyResult<PyBatch> {
        let reader = py
            .detach(move || self.0.batch(path, workers))
            .map_err(exception)?;
        Ok(PyBatch(Mutex::new(Some(reader))))
    }
}

#[pyclass(name = "Rows", module = "doctwill")]
struct PyRows(Option<Rows<Take<File>>>);
#[pymethods]
impl PyRows {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }
    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<Vec<String>>> {
        let next = py.detach(|| self.0.as_mut().and_then(Iterator::next));
        if !matches!(next, Some(Ok(_))) {
            self.close();
        }
        next.transpose().map_err(exception)
    }
    fn close(&mut self) {
        self.0 = None;
    }
}

#[pyclass(name = "Records", module = "doctwill")]
struct PyRecords(Option<Records<Take<File>>>);
#[pymethods]
impl PyRecords {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }
    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<(usize, Py<PyAny>)>> {
        let Some(next) = py.detach(|| self.0.as_mut().and_then(Iterator::next)) else {
            self.close();
            return Ok(None);
        };
        let (line, value) = next.map_err(exception)?;
        Ok(Some((line, view(py, &value)?)))
    }
    fn close(&mut self) {
        self.0 = None;
    }
}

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

#[pyclass(name = "Batch", module = "doctwill")]
struct PyBatch(Mutex<Option<Batch>>);
#[pymethods]
impl PyBatch {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }
    fn __next__(&mut self, py: Python<'_>) -> PyResult<Option<PyItem>> {
        let stream = self
            .0
            .get_mut()
            .map_err(|_| PyOSError::new_err("closed batch"))?;
        let next = py.detach(|| stream.as_mut().and_then(Iterator::next));
        if !matches!(next, Some(Ok(_))) {
            *stream = None;
        }
        let Some(item) = next else {
            return Ok(None);
        };
        let item = item.map_err(exception)?;
        let (document, error) = match item.result {
            Ok(doc) => (Some(Py::new(py, PyDocument(doc))?), None),
            Err(e) => (None, Some(e.to_string())),
        };
        Ok(Some(PyItem {
            duration: item.duration.as_secs_f64(),
            path: item.path,
            document,
            error,
        }))
    }
    fn close(&mut self) {
        self.0 = Mutex::new(None);
    }
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyLoader>()?;
    m.add_class::<worksheet::SheetReader>()?;
    m.add_class::<worksheet::BiffSheet>()?;
    m.add_class::<worksheet::DelimitedReader>()?;
    m.add_function(wrap_pyfunction!(worksheet::read_biff, m)?)?;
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
