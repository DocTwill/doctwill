//! PyO3 only translates options, errors and on-demand views. Parsing stays off the GIL.
use doctwill::{Batch, Document, Error, Loader, Records, Rows};
use pyo3::{
    create_exception,
    exceptions::{PyOSError, PyValueError},
    prelude::*,
};
use std::{fs::File, io::Take, path::PathBuf, sync::Mutex};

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
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        view(py, &self.0)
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
    #[pyo3(signature=(*,delimiter=None,strict_jsonl=false,max_input_bytes=None,max_output_bytes=None,max_archive_bytes=None,max_entries=None,max_blocks=None,max_cells=None))]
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
    ) -> PyResult<Self> {
        let mut loader = Loader::default();
        let opts = &mut loader.options;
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
