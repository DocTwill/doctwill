//! The slide graph reads a handful of XML parts from bytes the loader
//! already owns. Keep the ZIP directory and current read in Rust, so opening a
//! deck does not build a Python ZipInfo object per image, layout and theme.
//! For packages with ambiguous names or damaged entries the Python reader
//! still makes the decision and gives its own error.
use super::shapes::{self, Link, Shape};
use pyo3::{exceptions::PyValueError, prelude::*, pybacked::PyBackedBytes, types::PyBytes};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
    sync::Arc,
};
use zip::{ZipArchive, ZipReadOptions};

enum Data {
    Python(PyBackedBytes),
    Owned(Arc<Vec<u8>>),
}

impl AsRef<[u8]> for Data {
    fn as_ref(&self) -> &[u8] {
        match self {
            Data::Python(data) => data.as_ref(),
            Data::Owned(data) => data.as_slice(),
        }
    }
}

#[pyclass(module = "doctwill._native", name = "_DeckArchive")]
pub(super) struct Archive {
    zip: ZipArchive<Cursor<Data>>,
    original: Option<Arc<Vec<u8>>>,
    folded: HashMap<String, usize>,
}

impl Archive {
    /// Move the loader's original bytes into the layout reader. A second
    /// owner lets zipfile read them if any individual part is damaged.
    pub(super) fn package<'py>(py: Python<'py>, bytes: Vec<u8>) -> PyResult<Bound<'py, PyAny>> {
        let original = Arc::new(bytes);
        if let Some(mut archive) =
            py.detach(|| Self::open(Data::Owned(original.clone()), &original))
        {
            archive.original = Some(original);
            Ok(Bound::new(py, archive)?.into_any())
        } else {
            Ok(PyBytes::new(py, &original).into_any())
        }
    }

    fn open(data: Data, raw: &[u8]) -> Option<Self> {
        let zip = ZipArchive::new(Cursor::new(data)).ok()?;
        if zip.has_duplicate_names() || !zip.comment().is_empty() || zip.offset() != 0 {
            return None;
        }
        let mut folded = HashMap::new();
        let mut previous = None;
        for (i, name) in zip.file_names_raw().enumerate() {
            // Python decodes legacy names with its own code page and
            // interprets a null byte as the end of a name.
            if !name.is_ascii() || name.contains(&0) || name.contains(&b'\\') {
                return None;
            }
            // Only handle ordinary ZIP 2.0 entries in physical order.
            // The central header's byte 6 is the required ZIP version.
            let part = zip.by_index_data(i).ok()?;
            let header = usize::try_from(part.central_header_start()).ok()?;
            if *raw.get(header.checked_add(6)?)? > 20
                || part.flags().as_u16() & !0x80e != 0
                || previous.is_some_and(|pos| pos >= part.header_start())
                || part.name().ok()?.as_bytes() != name
            {
                return None;
            }
            previous = Some(part.header_start());
            if name.iter().any(u8::is_ascii_uppercase) {
                let key = std::str::from_utf8(name).ok()?.to_ascii_lowercase();
                folded.entry(key).or_insert(i);
            }
        }
        Some(Self {
            zip,
            original: None,
            folded,
        })
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.zip.index_for_name_raw(name.as_bytes()).or_else(|| {
            // An exact lower-case name wins over a folded alias too.
            let lower = name.to_lowercase();
            self.zip
                .index_for_name_raw(lower.as_bytes())
                .or_else(|| self.folded.get(&lower).copied())
        })
    }

    fn read(&mut self, at: usize, limit: u64) -> Option<Vec<u8>> {
        // As in zipfile, the data must end before the next header.
        let end = if at + 1 < self.zip.len() {
            self.zip.by_index_data(at + 1).ok()?.header_start()
        } else {
            self.zip.central_directory_start()
        };
        let options = ZipReadOptions::new().enforce_header_consistency(true);
        let file = self.zip.by_index_with_options(at, options).ok()?;
        let size = file.size();
        if size > limit || file.data_start()?.checked_add(file.compressed_size())? > end {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(size.saturating_add(1))
            .read_to_end(&mut bytes)
            .ok()?;
        (bytes.len() as u64 == size).then_some(bytes)
    }
}

#[pymethods]
impl Archive {
    #[new]
    fn new(py: Python<'_>, data: &Bound<'_, PyBytes>) -> PyResult<Self> {
        let raw = data.as_bytes();
        let owned = Data::Python(data.extract()?);
        py.detach(|| Self::open(owned, raw))
            .ok_or_else(|| PyValueError::new_err("Use the original ZIP reader"))
    }

    fn _original<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyBytes>> {
        self.original.as_ref().map(|data| PyBytes::new(py, data))
    }

    fn __contains__(&self, name: &str) -> bool {
        // Exact or already folded names are used when choosing whether
        // to unquote a relationship target.
        self.zip.index_for_name_raw(name.as_bytes()).is_some() || self.folded.contains_key(name)
    }

    fn read_part<'py>(
        &mut self,
        py: Python<'py>,
        name: &str,
        limit: u64,
    ) -> Option<Bound<'py, PyBytes>> {
        let at = self.index(name)?;
        let bytes = py.detach(|| self.read(at, limit))?;
        Some(PyBytes::new(py, &bytes))
    }

    /// The size of an XML part, and the part without what the slide graph never looks at. Nothing
    /// if a parser has to see the whole part.
    fn read_outline<'py>(
        &mut self,
        py: Python<'py>,
        name: &str,
        limit: u64,
    ) -> Option<(usize, Bound<'py, PyBytes>)> {
        let at = self.index(name)?;
        let (size, kept) = py.detach(|| {
            let bytes = self.read(at, limit)?;
            Some((bytes.len(), super::outline::outline(&bytes)?))
        })?;
        Some((size, PyBytes::new(py, &kept)))
    }

    /// The size of a slide, layout or master, whether it shows, and its shapes. Nothing if a parser
    /// has to see the part.
    fn read_shapes(
        &mut self,
        py: Python<'_>,
        name: &str,
        limit: u64,
    ) -> Option<(usize, Option<String>, Vec<Shape>)> {
        let at = self.index(name)?;
        py.detach(|| {
            let bytes = self.read(at, limit)?;
            let (show, shapes) = shapes::of_slide(&bytes)?;
            Some((bytes.len(), show, shapes))
        })
    }

    /// The size of the main part, and the links to the slides. Nothing if a parser has to see it.
    fn read_slides(
        &mut self,
        py: Python<'_>,
        name: &str,
        limit: u64,
    ) -> Option<(usize, Vec<Option<String>>)> {
        let at = self.index(name)?;
        py.detach(|| {
            let bytes = self.read(at, limit)?;
            Some((bytes.len(), shapes::slides(&bytes)?))
        })
    }

    /// The size of a list of links, and the links. Nothing if a parser has to see the list.
    fn read_links(&mut self, py: Python<'_>, name: &str, limit: u64) -> Option<(usize, Vec<Link>)> {
        let at = self.index(name)?;
        py.detach(|| {
            let bytes = self.read(at, limit)?;
            Some((bytes.len(), shapes::links(&bytes)?))
        })
    }
}
