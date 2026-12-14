use doctwill::{Error, Note, RawRow, Worksheet};
use pyo3::{prelude::*, types::PyBytes};
use std::io::{self, Read};

struct Source {
    read: Py<PyAny>,
    error: Option<PyErr>,
}
impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        Python::attach(|py| -> PyResult<usize> {
            let result = self.read.bind(py).call1((buf.len(),))?;
            let bytes = result.cast::<PyBytes>()?.as_bytes();
            if bytes.len() > buf.len() {
                return Err(pyo3::exceptions::PyValueError::new_err(
                    "read returned too many bytes",
                ));
            }
            buf[..bytes.len()].copy_from_slice(bytes);
            Ok(bytes.len())
        })
        .map_err(|e| {
            self.error = Some(e);
            io::Error::other("input stream failed")
        })
    }
}
#[pyclass]
pub(crate) struct SheetReader(Worksheet<Source>);
#[pymethods]
impl SheetReader {
    #[new]
    fn new(read: Py<PyAny>, columns: usize, value_bytes: usize) -> Self {
        Self(Worksheet::new(
            Source { read, error: None },
            columns,
            value_bytes,
        ))
    }
    fn batch(&mut self, py: Python<'_>) -> PyResult<(Vec<RawRow>, Vec<Note>, bool)> {
        py.detach(|| {
            let mut rows = Vec::new();
            let mut count = 0;
            let mut eof = false;
            while rows.len() < 256 && count < 4096 {
                match self.0.next_row() {
                    Ok(Some((0, _, _))) => break,
                    Ok(Some(row)) => {
                        count += row.2.len();
                        rows.push(row);
                    }
                    Ok(None) => {
                        eof = true;
                        break;
                    }
                    Err(err) => {
                        if let Some(e) = self.0.reader().error.take() {
                            return Err(e);
                        }
                        if let Error::Limit(name, value) = err {
                            return Err(super::LimitError::new_err((name, value)));
                        }
                        return Err(super::exception(err));
                    }
                }
            }
            Ok((rows, std::mem::take(&mut self.0.notes), eof))
        })
    }
}
