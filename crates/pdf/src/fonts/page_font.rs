// Added by DocTwill to pdf_oxide 0.3.78.
//! The fonts of a page in the hands of the one thread that reads it.
use super::FontInfo;
use crate::object::{Object, ObjectRef};
use std::{cell::RefCell, collections::HashMap, ops::Deref, sync::Arc};

/// A font as the reader of one page holds it.
///
/// Each string, each run and each saved graphics state keeps its font. The
/// pages of a document share their fonts, and when several threads change one
/// counter for each string, it goes from processor to processor every time.
/// With four threads that took a twentieth of the time of a long document. So
/// a page takes a shared font once, and counts for itself who holds it.
#[derive(Clone, Debug)]
// The second counter is what this type is for.
#[allow(clippy::redundant_allocation)]
pub struct PageFont(Arc<Arc<FontInfo>>);

impl PageFont {
    /// Whether both are one font, and not only equal ones.
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(self.shared(), other.shared())
    }

    /// The font that the pages share.
    pub fn shared(&self) -> &Arc<FontInfo> {
        &self.0
    }
}

impl From<Arc<FontInfo>> for PageFont {
    fn from(font: Arc<FontInfo>) -> Self {
        Self(Arc::new(font))
    }
}

impl Deref for PageFont {
    type Target = FontInfo;

    fn deref(&self) -> &FontInfo {
        &self.0
    }
}

/// The fonts that resources list, by their names.
pub type FontList = HashMap<String, Arc<FontInfo>>;

/// The font that a graphics state sets, and its size (ISO 32000-1, 8.4.5).
pub(crate) fn of_state(font: &Object) -> Option<(ObjectRef, f32)> {
    let [font, size] = font.as_array()?.as_slice() else {
        return None;
    };
    let whole = || size.as_integer().map(|size| size as f64);
    let size = size.as_real().or_else(whole)?;
    Some((font.as_reference()?, size as f32))
}

/// Resources that list this font only, under the empty name.
pub(crate) fn listed(font: ObjectRef) -> Object {
    let list = |name: &str, entry| {
        let entries = HashMap::from([(name.to_owned(), entry)]);
        Object::Dictionary(entries.into())
    };
    list("Font", list("", Object::Reference(font)))
}

/// The fonts of a page or form. Thousands of them can share one list of
/// thousands of fonts (ISO 32000-1, 7.8.3), so it is not copied, and each takes
/// only what it uses.
#[derive(Clone, Debug, Default)]
pub struct FontSet {
    list: Arc<FontList>,
    used: RefCell<crate::QuickMap<String, PageFont>>,
}

impl FontSet {
    pub fn get(&self, name: &str) -> Option<PageFont> {
        if let Some(font) = self.used.borrow().get(name) {
            return Some(font.clone());
        }
        let font = PageFont::from(Arc::clone(self.list.get(name)?));
        self.used.borrow_mut().insert(name.to_owned(), font.clone());
        Some(font)
    }

    pub fn insert(&mut self, name: String, font: Arc<FontInfo>) {
        self.used.get_mut().remove(&name);
        Arc::make_mut(&mut self.list).insert(name, font);
    }

    pub fn list(&self) -> &Arc<FontList> {
        &self.list
    }
}

impl From<Arc<FontList>> for FontSet {
    fn from(list: Arc<FontList>) -> Self {
        Self {
            list,
            used: RefCell::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_takes_a_shared_font_once() {
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Count 0/Kids[]>>",
        ];
        let doc = crate::document::tree_tests::from_objects(&objects.map(String::from));
        let entry = |key: &str, value: &str| (key.to_owned(), Object::Name(value.to_owned()));
        let entries = [entry("Subtype", "Type1"), entry("BaseFont", "Helvetica")];
        let entries = Object::Dictionary(entries.into_iter().collect());
        let simple_font = || FontInfo::from_dict(&entries, &doc).unwrap();
        let font = Arc::new(simple_font());
        let page = PageFont::from(Arc::clone(&font));
        let runs = vec![page.clone(); 100];
        assert_eq!(Arc::strong_count(&font), 2);
        // Another page and another name of the page hold the same font.
        let other = PageFont::from(Arc::clone(&font));
        assert!(runs.iter().all(|run| run.is(&other)));
        assert!(!page.is(&PageFont::from(Arc::new(simple_font()))));
    }
}
