//! Find the table element that holds a marked text in a tagged PDF.
//!
//! The parent tree leads from the mark on the page straight to its structure
//! element (ISO 32000-1, 14.7.4.4), so a large structure tree is never walked.
use doctwill_pdf::{
    PdfDocument,
    object::{Object, ObjectRef},
};
use std::collections::{HashMap, HashSet};

type Dict = HashMap<String, Object>;

/// Entries of the parent tree and of its lists that one document may read
/// here. In a damaged file every page can name the same long list.
const ENTRIES: usize = 2_000_000;

#[derive(Default)]
pub struct Tags {
    opened: bool,
    /// The parent tree by the key of the page. One node can hold the keys of
    /// all pages, so it is read only once.
    parents: HashMap<i64, Object>,
    entries: usize,
    roles: Dict,
    /// Parent elements by mark for the pages asked last.
    pages: Vec<(usize, Vec<Object>)>,
    /// Answers for the elements on the way up. The upper ones list the whole
    /// document and are expensive to load.
    known: HashMap<ObjectRef, Option<ObjectRef>>,
}

fn load(pdf: &PdfDocument, value: &Object) -> Option<Object> {
    match value.as_reference() {
        Some(at) => pdf.load_object(at).ok(),
        None => Some(value.clone()),
    }
}

fn dict(pdf: &PdfDocument, value: Option<&Object>) -> Option<Dict> {
    match load(pdf, value?)? {
        Object::Dictionary(d) => Some(d),
        _ => None,
    }
}

impl Tags {
    fn list(&mut self, pdf: &PdfDocument, value: Option<&Object>) -> Vec<Object> {
        let value = value.filter(|_| self.entries <= ENTRIES);
        let Some(Object::Array(list)) = value.and_then(|v| load(pdf, v)) else {
            return Vec::new();
        };
        self.entries += list.len();
        list
    }

    fn open(&mut self, pdf: &PdfDocument) -> Option<()> {
        self.opened = true;
        let catalog = pdf.catalog().ok()?;
        let root = dict(pdf, catalog.as_dict()?.get("StructTreeRoot"))?;
        self.roles = dict(pdf, root.get("RoleMap")).unwrap_or_default();
        let mut nodes = vec![root.get("ParentTree")?.clone()];
        // A damaged tree can be circular.
        let mut seen = HashSet::new();
        while let Some(node) = nodes.pop() {
            if node.as_reference().is_some_and(|at| !seen.insert(at)) {
                continue;
            }
            let Some(node) = dict(pdf, Some(&node)) else {
                continue;
            };
            for [key, value] in self.list(pdf, node.get("Nums")).as_chunks::<2>().0 {
                if let Some(key) = key.as_integer() {
                    self.parents.insert(key, value.clone());
                }
            }
            nodes.extend(self.list(pdf, node.get("Kids")));
        }
        Some(())
    }

    fn parents(&mut self, pdf: &PdfDocument, page: usize) -> Option<usize> {
        if let Some(i) = self.pages.iter().position(|p| p.0 == page) {
            return Some(i);
        }
        if self.parents.is_empty() {
            return None;
        }
        let sheet = pdf.get_page(page - 1).ok()?;
        let key = sheet.as_dict()?.get("StructParents")?.as_integer()?;
        let found = self.parents.get(&key).cloned();
        let list = self.list(pdf, found.as_ref());
        if self.pages.len() >= 3 {
            self.pages.remove(0);
        }
        self.pages.push((page, list));
        Some(self.pages.len() - 1)
    }

    /// The innermost table around the content with this mark on a page.
    pub fn table(&mut self, pdf: &PdfDocument, page: usize, mark: u32) -> Option<ObjectRef> {
        if !self.opened {
            self.open(pdf);
        }
        let i = self.parents(pdf, page)?;
        let mut at = self.pages[i].1.get(mark as usize)?.as_reference();
        let mut path = Vec::new();
        let mut table = None;
        while let Some(element) = at.filter(|_| path.len() < 64) {
            if let Some(&answer) = self.known.get(&element) {
                table = answer;
                break;
            }
            path.push(element);
            let Some(fields) = dict(pdf, Some(&Object::Reference(element))) else {
                break;
            };
            if self.is_table(&fields) {
                table = Some(element);
                break;
            }
            at = fields.get("P").and_then(Object::as_reference);
        }
        self.known.extend(path.into_iter().map(|e| (e, table)));
        table
    }

    fn is_table(&self, element: &Dict) -> bool {
        let mut name = element.get("S").and_then(Object::as_name).unwrap_or("");
        for _ in 0..8 {
            match self.roles.get(name).and_then(Object::as_name) {
                Some(next) if name != "Table" => name = next,
                _ => break,
            }
        }
        name == "Table"
    }
}
