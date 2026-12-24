//! Keep Python involved only for reading a caller's stream and returning bytes.
use super::{DocumentError, LimitError, exception};
use doctwill::{Error, Loader};
use pyo3::{
    exceptions::{PyException, PyTypeError},
    prelude::*,
    types::{PyBool, PyBytes, PyInt, PyList},
};
use std::path::PathBuf;

fn error(err: Error) -> PyErr {
    match err {
        Error::Limit(name, value) => LimitError::new_err(format!(
            "to_png exceeded {name} ({value}). Use Loader({name}=...).to_png(source) to raise it."
        )),
        Error::Option(message) => DocumentError::new_err(message),
        Error::Io(ref cause) if cause.kind() != std::io::ErrorKind::Interrupted => {
            DocumentError::new_err(err.to_string())
        }
        _ => exception(err),
    }
}

fn stream(source: &Bound<'_, PyAny>, limit: usize) -> PyResult<Vec<u8>> {
    let read = match source.getattr("read") {
        Ok(read) if read.is_callable() => read,
        Err(e) if !e.is_instance_of::<PyException>(source.py()) => return Err(e),
        _ => {
            return Err(DocumentError::new_err(
                "Pass a path, bytes or an open binary file.",
            ));
        }
    };
    let mut data = Vec::new();
    // One extra byte distinguishes EOF from a stream beyond the input limit.
    // A short read is valid even before EOF, e.g. on an unbuffered pipe.
    loop {
        let size = (limit - data.len()).saturating_add(1).min(1 << 20);
        let chunk = read.call1((size,)).map_err(|e| {
            if e.is_instance_of::<PyException>(source.py()) {
                DocumentError::new_err(format!("Could not read binary file: {e}"))
            } else {
                e
            }
        })?;
        let bytes = chunk
            .cast::<PyBytes>()
            .map_err(|_| DocumentError::new_err("Open the file in binary mode (rb)."))?
            .as_bytes();
        if bytes.is_empty() {
            return Ok(data);
        }
        if bytes.len() > limit - data.len() {
            return Err(error(Error::Limit("max_input_bytes", limit)));
        }
        data.extend_from_slice(bytes);
    }
}

pub(super) fn convert<'py>(
    py: Python<'py>,
    loader: &Loader,
    source: &Bound<'py, PyAny>,
    dpi: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyList>> {
    let dpi = dpi
        .map(|value| {
            value
                .cast::<PyInt>()
                .ok()
                .and_then(|n| n.extract::<u32>().ok())
                .filter(|&n| n != 0 && !value.is_instance_of::<PyBool>())
                .ok_or_else(|| DocumentError::new_err("dpi must be a positive integer."))
        })
        .transpose()?;
    let pages = if let Ok(bytes) = source.cast::<PyBytes>() {
        let data = bytes.as_bytes();
        crate::stream::detach(py, || loader.to_png_bytes(data, dpi))?
    } else {
        match source.extract::<PathBuf>() {
            Ok(path) => crate::stream::detach(py, || loader.to_png(path, dpi))?,
            Err(e) if e.is_instance_of::<PyTypeError>(py) => {
                let data = stream(source, loader.options.limits.max_input_bytes)?;
                crate::stream::detach(py, move || loader.to_png_bytes(data, dpi))?
            }
            Err(e) if e.is_instance_of::<PyException>(py) => {
                return Err(DocumentError::new_err(format!("Could not read path: {e}")));
            }
            Err(e) => return Err(e),
        }
    }
    .map_err(error)?;
    PyList::new(py, pages.into_iter().map(|page| PyBytes::new(py, &page)))
}
