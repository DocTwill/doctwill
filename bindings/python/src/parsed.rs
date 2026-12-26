//! Read-ahead for convert_all and ingest. A native result crosses into
//! Python only when the consumer needs it. Preserve the package only where
//! the Python layout pass needs a second view.
use super::{PyDocument, Stream, deck::Package, exception, options, workbook};
use bytes::Bytes;
use doctwill::{
    Batch, BatchInput, BatchItem, Beside, Document, Error, Format, Inputs, Loader, Result,
    is_workbook, label, reading, route, workbook::Workbook,
};
use pyo3::{exceptions::PyStopIteration, prelude::*, pybacked::PyBackedBytes, types::PyList};
use std::path::{Path, PathBuf};

enum Read {
    Document(Box<Document>),
    Workbook(Box<Workbook>),
}

/// Where a note stands: the number of its slide, or the names of its sheet and of its cell.
#[derive(IntoPyObject)]
pub(super) enum Place {
    Slide(usize),
    Cell(String, String),
}

pub(super) fn places(notes: Vec<(Beside, String)>) -> Vec<(Place, String)> {
    let place = |beside| match beside {
        Beside::Slide(slide) => Place::Slide(slide),
        Beside::Cell(sheet, cell) => Place::Cell(sheet, cell),
    };
    let notes = notes.into_iter();
    notes.map(|(beside, text)| (place(beside), text)).collect()
}

/// Only explicit requests for search keep an input after the digest.
pub(super) struct Input {
    loader: Box<Loader>,
    name: String,
    bytes: Bytes,
}

impl Input {
    pub(super) fn retain(
        py: Python<'_>,
        loader: &Loader,
        path: &Path,
        data: Option<&[u8]>,
    ) -> PyResult<PyDocument> {
        if loader.services.ocr.is_some() || loader.services.video.is_some() {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "retain_input cannot repeat ocr or video callbacks. Use ingest() or convert(..., to='chunks') for media, or supply saved readings.",
            ));
        }
        let (doc, digest, bytes) = crate::stream::detach(py, || -> Result<_> {
            let bytes = Bytes::from(match data {
                Some(data) => data.to_vec(),
                None => loader.read_input(path)?,
            });
            let (mut doc, digest) =
                loader
                    .services
                    .begin(path, bytes.clone(), loader.options, data.is_some())?;
            if data.is_some() {
                doctwill::name_pictures(&mut doc);
            }
            Ok((doc, digest, bytes))
        })?
        .map_err(exception)?;
        let mut loader = Box::new(loader.clone());
        // A second view must use precisely this input. Retain neither
        // the original directory nor access to a caller's disk cache.
        loader.services.cache_dir = None;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut result = PyDocument::with_limit(
            crate::loaded::Loaded::new(doc, digest),
            loader.options.limits.max_output_bytes,
        );
        result.2.pending = Some(Box::new(super::Pending::Search(Self {
            loader,
            name,
            bytes,
        })));
        Ok(result)
    }

    pub(super) fn chunks(
        &self,
        py: Python<'_>,
        size: i64,
        layers: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let convert = py.import("doctwill._convert")?;
        let (size, chosen): (usize, Py<PyAny>) = convert
            .call_method1("_chunking", ("chunks", size, layers))?
            .extract()?;
        let parsed = crate::stream::detach(py, || {
            reading("search chunks", || {
                Parsed::read(
                    &self.loader,
                    &self.name,
                    self.bytes.to_vec(),
                    Some(size),
                    true,
                )
            })
        })?
        .map_err(exception)?;
        let parts =
            reading("document layout", || Ok(parsed.into_parts(py))).map_err(exception)??;
        let images = self.loader.options.extract_images;
        Ok(convert
            .call_method1("_search_chunks", (&self.name, parts, size, chosen, images))?
            .unbind())
    }
}

struct Parsed {
    read: Read,
    calculations: super::Calculations,
    name: String,
    notice: Option<String>,
    package: Option<Package>,
    /// The notes of a deck or an XLS workbook.
    notes: Vec<(Beside, String)>,
}

impl Parsed {
    fn bytes(&self) -> usize {
        let result = match &self.read {
            Read::Document(doc) => size_of::<Document>() + doc.buffered_bytes(),
            Read::Workbook(book) => size_of::<Workbook>() + book.buffered_bytes(),
        };
        result
            + self
                .calculations
                .xls()
                .map_or(0, |xls| xls.buffered_bytes())
            + self.name.capacity()
            + self.notice.as_ref().map_or(0, String::capacity)
            + self.package.as_ref().map_or(0, Package::bytes)
            + self
                .notes
                .iter()
                .map(|(beside, text)| {
                    let names = match beside {
                        Beside::Slide(_) => 0,
                        Beside::Cell(sheet, cell) => sheet.capacity() + cell.capacity(),
                    };
                    size_of::<(Beside, String)>() + names + text.capacity()
                })
                .sum::<usize>()
    }

    fn read(
        loader: &Loader,
        path: &str,
        bytes: Vec<u8>,
        chunks: Option<usize>,
        convert: bool,
    ) -> Result<Self> {
        let mut loader = loader.clone();
        let mut calculations = super::Calculations::new(loader.options.limits.max_output_bytes);
        // A caller who hears what goes out hears the whole path, not the name that chooses the reader.
        loader.services.shown = loader.services.ocr.is_some().then(|| path.into());
        let path = Path::new(path);
        let filename = path.file_name().unwrap_or_default();
        let mut name = filename.to_string_lossy().into_owned();
        let Some(size) = chunks else {
            let doc = loader.load_bytes(filename, bytes)?;
            return Ok(Self {
                read: Read::Document(Box::new(doc)),
                calculations,
                name,
                notice: None,
                package: None,
                notes: Vec::new(),
            });
        };

        let routed = route(Path::new(filename), &bytes)?;
        let fmt = label(routed.format);
        // convert(..., to="chunks") normalizes aliases as well. Ingestion
        // keeps a matching extension, including .log, .jpg and .markdown.
        let keep = if convert {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(std::ffi::OsStr::new(fmt)))
        } else {
            routed.notice.is_none() && path.extension().is_some_and(|ext| !ext.is_empty())
        };
        if !keep {
            name = format!(
                "{}.{fmt}",
                path.file_stem().unwrap_or_default().to_string_lossy()
            );
        }
        let is_book = is_workbook(routed.format);
        loader.options.include_formulas = true;
        loader.options.include_workflows = is_book || routed.format == Format::Xls;
        // Stored model rows are flat, and each passage already retains
        // the complete text. Avoid a second copy of millions of cells.
        loader.options.include_table_cells = !is_book && routed.format != Format::Pbix;
        // A caller who gets the pictures has their signs instead.
        let hands = loader.options.extract_images;
        loader.options.image_references = routed.format == Format::Pdf && !hands;
        let mut notes = Vec::new();
        let (read, package) = if routed.format == Format::Pbix && !convert {
            let doc = loader
                .services
                .powerbi_passages(Path::new(&name), &bytes, loader.options)?;
            (Read::Document(Box::new(doc)), None)
        } else if is_book {
            let (services, path) = (&loader.services, Path::new(&name));
            // Only a result with readings of recordings shows its metadata.
            let book = match services.video {
                Some(_) => {
                    services.workbook(path, bytes, loader.options, size, &workbook::measure())
                }
                None => services.passages(path, bytes, loader.options, size, &|| {
                    Box::new(workbook::measure())
                }),
            };
            (Read::Workbook(Box::new(book?)), None)
        } else if Beside::format(routed.format) || routed.format == Format::Ods {
            // The passages give the notes of each shown slide, and those of the cells of a sheet. The
            // links on these cells give their words alone.
            let file = Bytes::from(bytes);
            let (path, slides) = (Path::new(&name), routed.format == Format::Pptx);
            let read = || (loader.services).indexed(path, file.clone(), loader.options, true, true);
            // Where OCR reads the pictures, nobody asks for the shapes.
            let (read, ahead) = match slides && loader.services.ocr.is_none() {
                true => doctwill::beside(read, || Package::ahead(file.clone())),
                false => (read(), None),
            };
            let (doc, recovered, spoken, xls) = read?;
            calculations.set_xls(xls);
            notes = spoken;
            let package = match recovered {
                Some(file) => Some(Package::open(file.into())),
                None => ahead.or_else(|| slides.then(|| Package::open(file))),
            };
            (Read::Document(Box::new(doc)), package)
        } else {
            (
                Read::Document(Box::new(loader.load_bytes(&name, bytes)?)),
                None,
            )
        };
        let read = match read {
            Read::Document(mut doc) => {
                doctwill::name_pictures(&mut doc);
                Read::Document(doc)
            }
            book => book,
        };
        Ok(Self {
            read,
            calculations,
            name,
            notice: routed.notice,
            package,
            notes,
        })
    }
}

#[pyclass(name = "_ParsedFiles", module = "doctwill._native")]
pub(super) struct ParsedFiles(Reader);

enum Reader {
    One(Option<BatchItem<Parsed>>),
    Many(Stream<Parsed>),
    Video(Stream<Vec<u8>>, Box<Loader>, Option<usize>, bool),
}

type Parts<'py> = (
    String,
    Option<String>,
    PyDocument,
    Option<Bound<'py, PyAny>>,
    Option<(Bound<'py, PyList>, Vec<String>)>,
    Vec<(Place, String)>,
);

#[pymethods]
impl ParsedFiles {
    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    #[allow(clippy::type_complexity)]
    fn __next__<'py>(
        &mut self,
        py: Python<'py>,
    ) -> PyResult<Option<(String, Option<Parts<'py>>, Option<Py<PyAny>>)>> {
        let item = match &mut self.0 {
            Reader::One(slot) => slot.take(),
            Reader::Many(stream) => stream.next(py)?,
            Reader::Video(stream, loader, chunks, convert) => {
                let Some(item) = stream.next(py)? else {
                    return Ok(None);
                };
                let result = crate::stream::detach(py, || {
                    reading("batch item", || {
                        item.result.and_then(|data| {
                            Parsed::read(loader, &item.path, data, *chunks, *convert)
                        })
                    })
                })?;
                Some(BatchItem {
                    result,
                    path: item.path,
                    duration: item.duration,
                })
            }
        };
        let Some(item) = item else {
            return Ok(None);
        };
        let parts = item.result.and_then(|parsed| {
            // Packet conversion and opening a presentation for layout
            // happen on the consumer thread, outside the batch worker.
            reading("document layout", || Ok(parsed.into_parts(py)))
        });
        match parts {
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
                self.close(py);
                Err(exception(Error::Io(error)))
            }
            Err(error) => Ok(Some((
                item.path,
                None,
                Some(exception(error).into_value(py).into_any()),
            ))),
            Ok(parts) => Ok(Some((item.path, Some(parts?), None))),
        }
    }

    fn close(&mut self, py: Python<'_>) {
        match &mut self.0 {
            Reader::One(slot) => *slot = None,
            Reader::Many(stream) => stream.close(py),
            Reader::Video(stream, ..) => stream.close(py),
        }
    }
}

impl Parsed {
    fn into_parts(self, py: Python<'_>) -> PyResult<Parts<'_>> {
        let (document, packets) = match self.read {
            Read::Document(doc) => (*doc, None),
            Read::Workbook(mut book) => {
                let packets = workbook::packets(py, &mut book)?;
                (book.document, Some((packets, book.lost)))
            }
        };
        let package = self.package.map(|package| package.into_python(py));
        Ok((
            self.name,
            self.notice,
            PyDocument(document.into(), Default::default(), self.calculations),
            package.transpose()?,
            packets,
            places(self.notes),
        ))
    }
}

// Pull only the next descriptor from Python. A buffer stays owned by its
// caller until the window has admitted it. The copy into Rust runs detached.
type Listed = (
    String,
    Option<PathBuf>,
    Option<PyBackedBytes>,
    Option<String>,
);

fn listed(iterator: Py<PyAny>) -> impl Iterator<Item = Result<BatchInput>> {
    std::iter::from_fn(move || {
        Python::attach(|py| {
            let next = iterator
                .bind(py)
                .call_method0("__next__")
                .and_then(|item| item.extract::<Listed>());
            Some(match next {
                Ok((name, Some(path), _, _)) => Ok(BatchInput::Path(name, path)),
                Ok((name, _, Some(bytes), _)) => Ok(BatchInput::Bytes(
                    name,
                    bytes.len(),
                    Box::new(move || bytes.to_vec()),
                )),
                Ok((name, _, _, error)) => Ok(BatchInput::Failed(
                    name,
                    Error::Invalid(error.unwrap_or_default()),
                )),
                Err(error) if error.is_instance_of::<PyStopIteration>(py) => return None,
                Err(error) if !error.is_instance_of::<pyo3::exceptions::PyException>(py) => {
                    Err(doctwill::stop_batch(super::interrupt(error)))
                }
                Err(error) => Err(Error::Invalid(error.to_string())),
            })
        })
    })
}

pub(super) fn open(
    py: Python<'_>,
    loader: &Loader,
    source: Py<PyAny>,
    workers: usize,
    max_batch_bytes: Option<usize>,
    chunks: Option<usize>,
    convert: bool,
) -> PyResult<ParsedFiles> {
    let options = options(workers, max_batch_bytes);
    options.validate().map_err(exception)?;
    let paths = if let Ok(path) = source.extract::<PathBuf>(py) {
        crate::stream::detach(py, || Inputs::open(loader, path))?.map_err(exception)?
    } else if let Ok((name, data)) = source.extract::<(String, PyBackedBytes)>(py) {
        let limit = loader.options.limits.max_input_bytes;
        let data = if data.len() > limit {
            Err(Error::Limit("max_input_bytes", limit))
        } else {
            Ok(crate::stream::detach(py, move || data.to_vec())?)
        };
        Inputs::Single(doctwill::InputFile { path: name, data })
    } else {
        Inputs::Stream(Box::new(listed(source)))
    };
    if let Inputs::Single(file) = paths {
        let started = std::time::Instant::now();
        let result = crate::stream::detach(py, || {
            reading("input file", || {
                file.data
                    .and_then(|data| Parsed::read(loader, &file.path, data, chunks, convert))
            })
        })?;
        let item = BatchItem {
            path: file.path,
            result,
            duration: started.elapsed(),
        };
        return Ok(ParsedFiles(Reader::One(Some(item))));
    }
    if loader.services.video.is_some() {
        let stream = Stream::start(py, move || {
            Batch::inputs(loader.clone(), paths, options, true)
        })?;
        return Ok(ParsedFiles(Reader::Video(
            stream,
            Box::new(loader.clone()),
            chunks,
            convert,
        )));
    }
    let stream = Stream::start(py, move || {
        Batch::read_with(
            loader.clone(),
            paths,
            options,
            move |loader, path, data| Parsed::read(loader, path, data, chunks, convert),
            Parsed::bytes,
        )
    })?;
    Ok(ParsedFiles(Reader::Many(stream)))
}
