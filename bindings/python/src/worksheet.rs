use super::read_part;
use doctwill::{Across, Error, Note, RawRow, Worksheet};
use pyo3::IntoPyObjectExt;
use pyo3::{prelude::*, types::PyBytes};
use std::{
    collections::HashSet,
    io::{self, Read},
};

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
    /// `centered` are the styles whose text goes on over the blank cells after it, and `most` is how
    /// many such texts are told.
    #[new]
    #[pyo3(signature = (read, columns, value_bytes, centered=HashSet::new(), most=0))]
    fn new(
        read: Py<PyAny>,
        columns: usize,
        value_bytes: usize,
        centered: HashSet<String>,
        most: usize,
    ) -> Self {
        let source = Source { read, error: None };
        Self(Worksheet::new(source, columns, value_bytes).centered(centered, most))
    }
    /// The texts of the rows read so far that go on over blank cells: the row, the column of the
    /// text and the last blank one.
    fn across(&mut self) -> Vec<Across> {
        std::mem::take(&mut self.0.across)
    }
    /// How many cells of the rows read so far the file states again further on, where they count.
    #[getter]
    fn again(&self) -> usize {
        self.0.again
    }
    fn scan(
        &mut self,
        py: Python<'_>,
        shared: &[u8],
        temporal: HashSet<String>,
    ) -> PyResult<(Vec<doctwill::typed::ScanRow>, Vec<Note>, bool)> {
        let (rows, notes, done) = self.batch(py)?;
        let codes = crate::stream::detach(py, || {
            read_part("worksheet types", || {
                rows.into_iter()
                    .map(|row| doctwill::typed::classify(row, shared, &temporal))
                    .collect()
            })
        })??;
        Ok((codes, notes, done))
    }
    fn values(
        &mut self,
        py: Python<'_>,
        shared: &[u8],
        temporal: HashSet<String>,
    ) -> PyResult<(Py<PyAny>, Vec<Note>, bool)> {
        use doctwill::typed::Scalar;
        let (rows, notes, done) = self.batch(py)?;
        let results = crate::stream::detach(py, || {
            read_part("worksheet values", || {
                rows.into_iter()
                    .map(|r| doctwill::typed::values(r, shared, &temporal))
                    .collect::<Vec<_>>()
            })
        })??;
        let mut output = Vec::with_capacity(results.len());
        for (n, hidden, columns, fields, refs, special) in results {
            let mut row = Vec::with_capacity(fields.len());
            for f in fields {
                row.push(match f {
                    Scalar::Integer(v) => v.into_py_any(py)?,
                    Scalar::Float(v) => v.into_py_any(py)?,
                    Scalar::Bool(v) => v.into_py_any(py)?,
                    Scalar::Text(v) => v.into_py_any(py)?,
                    Scalar::Deferred => py.None(),
                });
            }
            output.push((n, hidden, columns, row, refs, special));
        }
        Ok((output.into_py_any(py)?, notes, done))
    }
    fn batch(&mut self, py: Python<'_>) -> PyResult<(Vec<RawRow>, Vec<Note>, bool)> {
        crate::stream::detach(py, || {
            read_part("worksheet rows", || {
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
        })??
    }
}

/// The cells of the visible sheets that do not show their value, and those that do not tell their
/// formula. For readers of the stored values, which have to leave them out.
#[pyfunction]
pub(crate) fn unseen(
    py: Python<'_>,
    data: &[u8],
) -> PyResult<std::collections::BTreeMap<String, [Vec<String>; 2]>> {
    crate::stream::detach(py, || {
        doctwill::reading("workbook visibility", || doctwill::unseen(data))
    })?
    .map_err(super::exception)
}

/// A name for each sheet of a list that no other has, and a warning about the new ones. `sheets` are
/// the names and the states in the list. All readers of a workbook give the same names.
#[pyfunction]
pub(crate) fn sheet_names(sheets: Vec<(String, String)>) -> (Vec<String>, Option<String>) {
    doctwill::sheet_names(sheets)
}

use doctwill::biff;

#[pyclass(frozen)]
pub(crate) struct BiffSheet(biff::Sheet);

#[pymethods]
impl BiffSheet {
    #[getter]
    fn name(&self) -> &str {
        &self.0.name
    }
    #[getter]
    fn state(&self) -> &str {
        self.0.state
    }
    #[getter]
    fn merges(&self) -> Vec<String> {
        self.0.merges.clone()
    }
    #[getter]
    fn hidden_columns(&self) -> Vec<(u32, u32)> {
        self.0.hidden_columns.clone()
    }
    #[getter]
    fn across(&self) -> Vec<Across> {
        self.0.across.clone()
    }
    #[getter]
    fn hidden_rows(&self) -> Vec<u32> {
        self.0.hidden_rows.iter().copied().collect()
    }
    /// The cells that do not show their value.
    #[getter]
    fn unseen(&self) -> Vec<String> {
        self.0.unseen.clone()
    }

    fn batch(&self, py: Python<'_>, offset: usize) -> PyResult<Py<PyAny>> {
        let sheet = &self.0;
        let start = offset.min(sheet.rows.len());
        let mut count = 0;
        let mut end = start;
        while end < sheet.rows.len() && end - start < 256 && count < 4096 {
            count += sheet.rows[end].1.len();
            end += 1;
        }
        super::view(py, &&sheet.rows[start..end])
    }
}

type BiffBook = (bool, std::collections::HashMap<u16, String>, Vec<BiffSheet>);
#[pyfunction]
pub(crate) fn read_biff(
    py: Python<'_>,
    data: &[u8],
    sheets: usize,
    cells: usize,
    value: usize,
    merges: usize,
) -> PyResult<Option<BiffBook>> {
    let result = crate::stream::detach(py, || {
        doctwill::reading("xls workbook", || {
            biff::read(data, sheets, cells, value, merges)
        })
    })?;
    match result {
        Ok(book) => Ok(book.map(|v| {
            (
                v.date1904,
                v.formats,
                v.sheets.into_iter().map(BiffSheet).collect(),
            )
        })),
        Err(Error::Limit(name, max)) => Err(super::LimitError::new_err((name, max))),
        Err(e) => Err(super::exception(e)),
    }
}

type XlsPackage = (Py<PyBytes>, Vec<String>);

fn caps([sheets, cells, merges, annotations, bytes]: [usize; 5]) -> doctwill::xls_book::Caps {
    doctwill::xls_book::Caps {
        sheets,
        cells,
        merges,
        annotations,
        bytes,
        // The reader of typed tables keeps so many, of new workbooks too.
        points: 5_000,
    }
}

fn package(
    py: Python<'_>,
    read: impl FnOnce() -> Result<doctwill::xls_book::Book, Error> + Send,
) -> PyResult<XlsPackage> {
    match crate::stream::detach(py, || doctwill::reading("workbook", read))? {
        Ok(book) => Ok((PyBytes::new(py, &book.package).unbind(), book.warnings)),
        Err(Error::Limit(name, max)) => Err(super::LimitError::new_err((name, max))),
        Err(e) => Err(super::exception(e)),
    }
}

/// An old workbook as an XLSX package, and warnings. `limits` are the most sheets, cells, merged
/// areas, annotations and bytes.
#[pyfunction]
pub(crate) fn xls_package(
    py: Python<'_>,
    data: &[u8],
    limits: [usize; 5],
    formulas: bool,
) -> PyResult<XlsPackage> {
    package(py, || {
        doctwill::xls_book::read(data, &caps(limits), formulas)
    })
}

/// The same for a workbook that is text, in the format that `route` told. `name` is for the sheet
/// of a page that names none.
#[pyfunction]
pub(crate) fn text_package(
    py: Python<'_>,
    data: &[u8],
    limits: [usize; 5],
    formulas: bool,
    format: &str,
    name: &str,
) -> PyResult<XlsPackage> {
    let format = match format {
        "xml" => doctwill::Format::Xml,
        "eml" => doctwill::Format::Eml,
        "slk" => doctwill::Format::Slk,
        "dif" => doctwill::Format::Dif,
        "gnumeric" => doctwill::Format::Gnumeric,
        _ => doctwill::Format::Html,
    };
    package(py, || {
        doctwill::workbooks::read(data, format, name, caps(limits), formulas)
    })
}

#[pyclass]
pub(crate) struct DelimitedReader(doctwill::typed::Delimited);
#[pymethods]
impl DelimitedReader {
    #[new]
    fn new(
        delimiter: char,
        quoting: bool,
        skip: usize,
        columns: usize,
        value_bytes: usize,
        field_chars: usize,
    ) -> Self {
        Self(doctwill::typed::Delimited::new(
            delimiter,
            quoting,
            skip,
            columns,
            value_bytes,
            field_chars,
        ))
    }
    fn feed(&mut self, py: Python<'_>, data: &str, eof: bool, scan: bool) -> PyResult<Py<PyAny>> {
        let rows = crate::stream::detach(py, || {
            doctwill::reading("delimited rows", || self.0.push(data, eof))
        })?
        .map_err(|e| match e {
            Error::Limit(name, value) => super::LimitError::new_err((name, value)),
            other => super::exception(other),
        })?;
        if scan {
            let codes = crate::stream::detach(py, || {
                rows.into_iter()
                    .map(|(r, values)| {
                        (
                            r,
                            values
                                .into_iter()
                                .map(|(c, v)| c << 4 | doctwill::typed::field_kind(&v))
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>()
            })?;
            return codes.into_py_any(py);
        }
        let output = rows
            .into_iter()
            .map(|(r, values)| {
                let (cols, text): (Vec<_>, Vec<_>) = values.into_iter().unzip();
                (r, false, cols, text, py.None())
            })
            .collect::<Vec<_>>();
        output.into_py_any(py)
    }
}
