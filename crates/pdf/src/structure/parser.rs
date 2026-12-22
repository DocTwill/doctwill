// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Parser for PDF structure trees.
//!
//! Parses StructTreeRoot and StructElem dictionaries according to PDF spec Section 14.7.

use super::types::{StructChild, StructElem, StructTreeRoot, StructType};
use crate::document::PdfDocument;
use crate::error::Error;
use crate::object::Object;
use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

use std::time::Duration;

/// An optional bound on structure-tree parsing.
///
/// A parsing library returns the *complete* tree by default, so the unbounded
/// guard (`ParseBudget::unbounded`) applies no time limit and no element cap.
/// Callers that deliberately want to bound the work — e.g. the extraction
/// reading-order strategy, which can fall back to content-stream order — build a
/// bounded guard from a wall-clock `Duration`, which also caps the element count
/// at [`MAX_STRUCT_ELEMENTS`]. On `wasm32-unknown-unknown` `std::time::Instant`
/// panics, so the time limit is a no-op there and only the element cap applies.
#[derive(Clone, Copy, Default)]
struct ParseBudget {
    #[cfg(not(target_arch = "wasm32"))]
    deadline: Option<std::time::Instant>,
    max_elements: Option<usize>,
    // Also bound acyclic chains of indirect /K and /OBJR nodes. This limits
    // the depth of later traversal, cloning and destruction of the parsed tree.
    depth: usize,
}

impl ParseBudget {
    /// No limit — parse the entire tree (the default for a general-purpose API).
    fn unbounded() -> Self {
        Self::default()
    }

    /// Bound parsing by `budget` wall-clock time, and cap the element count at
    /// [`MAX_STRUCT_ELEMENTS`] as a companion guard against pathological trees.
    fn from_option(budget: Option<Duration>) -> Self {
        match budget {
            None => Self::unbounded(),
            Some(_budget) => Self {
                #[cfg(not(target_arch = "wasm32"))]
                deadline: Some(std::time::Instant::now() + _budget),
                max_elements: Some(MAX_STRUCT_ELEMENTS),
                depth: 0,
            },
        }
    }

    /// Whether either bound has been exceeded at the current element count.
    /// Always `false` for an unbounded guard.
    #[inline]
    fn exceeded(&self, element_count: usize) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(deadline) = self.deadline {
            if std::time::Instant::now() > deadline {
                return true;
            }
        }
        self.max_elements.is_some_and(|max| element_count > max)
    }
}

/// A timer for measuring elapsed time, WASM-safe.
#[derive(Clone, Copy)]
struct Timer {
    #[cfg(not(target_arch = "wasm32"))]
    start: std::time::Instant,
}

impl Timer {
    fn now() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                start: std::time::Instant::now(),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {}
        }
    }

    fn elapsed_debug(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            format!("{:?}", self.start.elapsed())
        }
        #[cfg(target_arch = "wasm32")]
        {
            "(time unavailable on wasm)".to_string()
        }
    }
}

/// Maximum number of structure elements to parse.
/// Trees larger than this cause expensive traversal (seconds for 50K+ elements).
/// 10K elements is sufficient for any normal document; larger trees indicate
/// deeply structured books where content-stream order works equally well.
const MAX_STRUCT_ELEMENTS: usize = 10_000;

/// Decode a PDF text string (UTF-16BE/LE with BOM, or PDFDocEncoding).
fn decode_pdf_text_string(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        // UTF-16BE with BOM
        let utf16_pairs: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&utf16_pairs)
            .unwrap_or_else(|_| String::from_utf8_lossy(bytes).to_string())
    } else if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        // UTF-16LE with BOM
        let utf16_pairs: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&utf16_pairs)
            .unwrap_or_else(|_| String::from_utf8_lossy(bytes).to_string())
    } else {
        // PDFDocEncoding
        bytes
            .iter()
            .filter_map(|&b| crate::fonts::font_dict::pdfdoc_encoding_lookup(b))
            .collect()
    }
}

/// Modified by DocTwill: an object that is looked at where it stands in another
/// one, or where the document keeps it. A tree has an object for each paragraph
/// and cell of a document, so none is copied to be read.
enum Held<'a> {
    Here(&'a Object),
    Shared(Arc<Object>),
}

impl Held<'_> {
    fn into_owned(self) -> Object {
        match self {
            Self::Here(object) => object.clone(),
            Self::Shared(object) => Arc::unwrap_or_clone(object),
        }
    }
}

impl Deref for Held<'_> {
    type Target = Object;

    fn deref(&self) -> &Object {
        match self {
            Self::Here(object) => object,
            Self::Shared(object) => object,
        }
    }
}

/// Helper function to resolve an object (handles both direct objects and references).
fn resolve_object<'a>(document: &PdfDocument, obj: &'a Object) -> Result<Held<'a>, Error> {
    match obj {
        Object::Reference(obj_ref) => document.shared_object(*obj_ref).map(Held::Shared),
        _ => Ok(Held::Here(obj)),
    }
}

/// Build a mapping from page object IDs to page indices.
/// This allows resolving /Pg references in marked content references.
fn build_page_map(document: &PdfDocument) -> HashMap<u32, u32> {
    let mut page_map = HashMap::new();

    // Get the root Pages node from the catalog
    let pages_ref = match document.catalog().ok().and_then(|cat| {
        cat.as_dict()
            .and_then(|d| d.get("Pages"))
            .and_then(|p| p.as_reference())
    }) {
        Some(r) => r,
        None => return page_map,
    };

    for (index, page) in document.page_leaves(pages_ref).into_iter().enumerate() {
        page_map.insert(page.id, index as u32);
    }
    page_map
}

/// Parse the complete structure tree from a PDF document.
///
/// Reads the `/StructTreeRoot` from the catalog and recursively parses every
/// structure element. This is the general-purpose entry point: it applies **no**
/// time budget and **no** element cap, so it returns the whole tree however large
/// it is. Callers that need to bound the work (e.g. to keep an interactive
/// pipeline responsive and fall back to another strategy) should use
/// [`parse_structure_tree_with_budget`].
///
/// # Returns
/// * `Ok(Some(StructTreeRoot))` - the document's structure tree
/// * `Ok(None)` - the document is not tagged (no `/StructTreeRoot`)
/// * `Err(Error)` - parsing failed
pub fn parse_structure_tree(document: &PdfDocument) -> Result<Option<StructTreeRoot>, Error> {
    parse_structure_tree_inner(document, ParseBudget::unbounded())
}

/// Parse the structure tree with an optional bound on the work done.
///
/// `budget` is a wall-clock limit: `None` parses the complete tree (identical to
/// [`parse_structure_tree`]); `Some(duration)` stops once the deadline is
/// exceeded (or a companion element cap is hit) and returns `Ok(None)` so the
/// caller can fall back to another strategy. Prefer `None` unless you have a
/// concrete responsiveness requirement — a bound can drop the tree on a slow
/// machine even when the document is perfectly valid.
pub fn parse_structure_tree_with_budget(
    document: &PdfDocument,
    budget: Option<Duration>,
) -> Result<Option<StructTreeRoot>, Error> {
    parse_structure_tree_inner(document, ParseBudget::from_option(budget))
}

fn parse_structure_tree_inner(
    document: &PdfDocument,
    deadline: ParseBudget,
) -> Result<Option<StructTreeRoot>, Error> {
    let parse_start = Timer::now();

    // Get catalog
    let catalog = document.catalog()?;

    // Check for StructTreeRoot in catalog dictionary
    let catalog_dict = catalog
        .as_dict()
        .ok_or_else(|| Error::InvalidPdf("Catalog is not a dictionary".into()))?;

    let struct_tree_root_ref = match catalog_dict.get("StructTreeRoot") {
        Some(obj) => obj,
        None => return Ok(None), // Not a tagged PDF
    };

    // Build page map for resolving /Pg references
    let page_map = build_page_map(document);

    // Resolve the StructTreeRoot object
    let struct_tree_root_obj = resolve_object(document, struct_tree_root_ref)?;

    // Parse StructTreeRoot dictionary — treat non-dict (e.g. Null from a
    // corrupted parse) as "no structure tree" rather than a hard error.
    let struct_tree_dict = match struct_tree_root_obj.as_dict() {
        Some(d) => d,
        None => {
            log::warn!(
                "StructTreeRoot resolved to {} (expected dictionary), treating as no structure tree",
                struct_tree_root_obj.type_name()
            );
            return Ok(None);
        }
    };

    let mut struct_tree = StructTreeRoot::new();

    // Parse RoleMap (optional)
    if let Some(role_map_obj) = struct_tree_dict.get("RoleMap") {
        let role_map_obj = resolve_object(document, role_map_obj)?;
        if let Some(role_map_dict) = role_map_obj.as_dict() {
            for (key, value) in role_map_dict.iter() {
                if let Some(name) = value.as_name() {
                    struct_tree.role_map.insert(key.clone(), name.to_string());
                }
            }
        }
    }

    // Skip ParentTree parsing — it's expensive (recursively loads/parses objects)
    // and not needed for text extraction. The forward traversal of /K children
    // provides reading order. ParentTree is only needed for reverse lookups
    // (MCID → StructElem), which are not used in the extraction pipeline.

    // Parse K (children) - can be a single element or array of elements
    let mut element_count: usize = 0;
    let mut visited: HashSet<u32> = HashSet::new();

    if let Some(k_obj) = struct_tree_dict.get("K") {
        let k_obj = resolve_object(document, k_obj)?;

        match &*k_obj {
            Object::Array(arr) => {
                // Multiple root elements
                for elem_obj in arr {
                    if deadline.exceeded(element_count) {
                        log::debug!(
                            "Structure tree parse budget exceeded, falling back to content order"
                        );
                        return Ok(None);
                    }
                    // Record root element IDs before descending so that a back-reference
                    // from any descendant to this root is detectable as a cycle.
                    if let Object::Reference(obj_ref) = elem_obj {
                        if !visited.insert(obj_ref.id) {
                            log::warn!(
                                "Cycle in structure tree: root object {} already visited, skipping",
                                obj_ref.id
                            );
                            continue;
                        }
                    }
                    if let Some(elem) = parse_struct_elem(
                        document,
                        elem_obj,
                        &struct_tree.role_map,
                        &page_map,
                        None,
                        deadline,
                        &mut element_count,
                        &mut visited,
                    )? {
                        struct_tree.add_root_element(elem);
                    }
                }
            }
            _ => {
                // Single root element
                if let Some(elem) = parse_struct_elem(
                    document,
                    &k_obj,
                    &struct_tree.role_map,
                    &page_map,
                    None,
                    deadline,
                    &mut element_count,
                    &mut visited,
                )? {
                    struct_tree.add_root_element(elem);
                }
            }
        }
    }

    log::debug!(
        "Structure tree parsed: {} elements, {} root elements in {}",
        element_count,
        struct_tree.root_elements.len(),
        parse_start.elapsed_debug()
    );

    Ok(Some(struct_tree))
}

// Measured on a 2 MiB worker stack (debug, AArch64). Reserve half for
// callers, loading objects and the iterative overflow walk. Round the
// 13,680-byte parse_struct_elem + parse_k_children frame up to 16 KiB
// (4,800 bytes per level in release).
const MAX_TAG_DEPTH: usize = (2 << 20) / 2 / (16 << 10);

/// An OBJR can point to another indirect object. It does not introduce
/// another level of structure, so follow the chain without recursion.
fn structure_object<'a>(
    document: &PdfDocument,
    obj: &'a Object,
    visited: &mut HashSet<u32>,
) -> Result<Option<Held<'a>>, Error> {
    let mut value = resolve_object(document, obj)?;
    while let Some(dict) = value.as_dict() {
        if dict.get("Type").and_then(Object::as_name) != Some("OBJR") {
            break;
        }
        let Some(reference) = dict.get("Obj").and_then(Object::as_reference) else {
            return Ok(None);
        };
        if !visited.insert(reference.id) {
            return Ok(None);
        }
        let Ok(next) = document.shared_object(reference) else {
            return Ok(None);
        };
        value = Held::Shared(next);
    }
    Ok(Some(value))
}

/// Sentinel `StructElem.page` value for an explicit `/Pg` reference whose target
/// object is absent from the document's `/Pages` tree (e.g. a split/extracted
/// PDF whose `/StructTreeRoot` retains stale nodes from removed pages). Using a
/// sentinel distinct from `None` prevents bare integer MCIDs and inherited `/MCR`
/// entries under those stale nodes from defaulting to page 0 and colliding with
/// page 1's marked content.
const ABSENT_PAGE: u32 = u32::MAX;

/// Keep the `/RowSpan` and `/ColSpan` of a table cell (ISO 32000-1:2008,
/// 14.8.5.7, Table 349) where it takes more than one row or column. `/A` holds
/// one attribute object or an array of them, with revision numbers in between.
fn cell_spans(document: &PdfDocument, owners: &Object, spans: &mut HashMap<String, Object>) {
    let Ok(owners) = resolve_object(document, owners) else {
        return;
    };
    for owner in owners
        .as_array()
        .map_or(std::slice::from_ref(&*owners), Vec::as_slice)
    {
        let Ok(owner) = resolve_object(document, owner) else {
            continue;
        };
        let Some(entries) = owner
            .as_dict()
            .filter(|d| d.get("O").and_then(Object::as_name) == Some("Table"))
        else {
            continue;
        };
        for key in ["RowSpan", "ColSpan"] {
            let count = entries
                .get(key)
                .and_then(|value| resolve_object(document, value).ok()?.as_integer());
            if let Some(count) = count.filter(|n| *n > 1) {
                spans.insert(key.to_owned(), Object::Integer(count));
            }
        }
    }
}

fn element_header(
    document: &PdfDocument,
    obj: &Object,
    role_map: &HashMap<String, String>,
    page_map: &HashMap<u32, u32>,
) -> Result<Option<StructElem>, Error> {
    let Some(dict) = obj.as_dict() else {
        return Ok(None);
    };
    if dict
        .get("Type")
        .and_then(Object::as_name)
        .is_some_and(|t| t != "StructElem")
    {
        return Ok(None);
    }
    // Get /S (structure type) - REQUIRED
    let s_obj = match dict.get("S") {
        Some(obj) => obj,
        None => return Ok(None), // Missing /S, skip gracefully
    };
    let s_name = match s_obj.as_name() {
        Some(name) => name,
        None => return Ok(None), // /S not a name, skip
    };

    // Map custom types to standard types using RoleMap
    // Preserve the original role name when mapping occurs
    let mapped = role_map.get(s_name);
    let struct_type_str = mapped.map(|s| s.as_str()).unwrap_or(s_name);
    let struct_type = StructType::from_str(struct_type_str);

    let mut struct_elem = StructElem::new(struct_type);
    if mapped.is_some() {
        struct_elem.source_role = Some(s_name.to_string());
    }

    // Get /Pg (page) - optional, resolve to page number.
    // An explicit `/Pg` pointing outside `/Pages` marks the element as
    // `ABSENT_PAGE` so its MCIDs never default to page 0.
    if let Some(pg_obj) = dict.get("Pg") {
        struct_elem.page = Some(match pg_obj {
            Object::Reference(pg_ref) => page_map.get(&pg_ref.id).copied().unwrap_or(ABSENT_PAGE),
            _ => ABSENT_PAGE,
        });
    }

    // Of the attributes in /A only the rows and columns that a table cell
    // takes matter for its text.
    if matches!(struct_elem.struct_type, StructType::TH | StructType::TD) {
        if let Some(owners) = dict.get("A") {
            cell_spans(document, owners, &mut struct_elem.attributes);
        }
    }
    // Skip /Alt (alternate description) — not needed for text extraction.

    // Get /ActualText (replacement text) - optional, per PDF spec Section 14.9.4
    // When present, this text replaces all descendant content for the element.
    if let Some(at_obj) = dict.get("ActualText") {
        let at_obj = resolve_object(document, at_obj)?;
        if let Some(at_bytes) = at_obj.as_string() {
            let text = decode_pdf_text_string(at_bytes);
            if !text.is_empty() {
                struct_elem.actual_text = Some(text);
            }
        }
    }

    Ok(Some(struct_elem))
}

/// Parse a structure element (StructElem) from a PDF object.
///
/// Returns `Ok(None)` if the deadline is exceeded, causing the caller to
/// abandon the tree and fall back to content-stream order.
fn parse_struct_elem(
    document: &PdfDocument,
    obj: &Object,
    role_map: &HashMap<String, String>,
    page_map: &HashMap<u32, u32>,
    inherited_page: Option<u32>,
    deadline: ParseBudget,
    element_count: &mut usize,
    visited: &mut HashSet<u32>,
) -> Result<Option<StructElem>, Error> {
    let deadline = ParseBudget {
        depth: deadline.depth + 1,
        ..deadline
    };
    // Check the (optional) budget before doing work.
    if deadline.exceeded(*element_count) {
        return Ok(None);
    }
    *element_count += 1;

    let Some(obj) = structure_object(document, obj, visited)? else {
        return Ok(None);
    };
    let Some(mut struct_elem) = element_header(document, &obj, role_map, page_map)? else {
        return Ok(None);
    };
    if struct_elem.page.is_none() {
        struct_elem.page = inherited_page;
    }
    // Parse /K (children)
    if let Some(k_obj_raw) = obj.as_dict().and_then(|d| d.get("K")) {
        // When /K is an indirect reference that resolves to a struct elem dictionary
        // (as opposed to an array), we lose the object ID after resolve_object and
        // the Dictionary arm of parse_k_children cannot check for cycles.
        // Load it here while we still have the reference ID, insert into visited,
        // and short-circuit if it has already been visited.
        if let Object::Reference(r) = k_obj_raw {
            let k_resolved = match document.shared_object(*r) {
                Ok(obj) => obj,
                Err(e) => {
                    log::warn!("Failed to load /K reference {}: {}", r.id, e);
                    return Ok(Some(struct_elem));
                }
            };
            if k_resolved.as_dict().is_some() {
                // /K points directly at a struct elem — guard against cycles.
                if !visited.insert(r.id) {
                    log::warn!(
                        "Cycle in structure tree: /K object {} already visited, skipping children",
                        r.id
                    );
                    return Ok(Some(struct_elem));
                }
            }
            parse_k_children(
                document,
                &k_resolved,
                &mut struct_elem,
                role_map,
                page_map,
                deadline,
                element_count,
                visited,
            )?;
        } else {
            let k_obj = resolve_object(document, k_obj_raw)?;
            parse_k_children(
                document,
                &k_obj,
                &mut struct_elem,
                role_map,
                page_map,
                deadline,
                element_count,
                visited,
            )?;
        }
    }

    Ok(Some(struct_elem))
}

/// Parse the /K entry (children) of a structure element.
fn parse_k_children(
    document: &PdfDocument,
    k_obj: &Object,
    parent: &mut StructElem,
    role_map: &HashMap<String, String>,
    page_map: &HashMap<u32, u32>,
    deadline: ParseBudget,
    element_count: &mut usize,
    visited: &mut HashSet<u32>,
) -> Result<(), Error> {
    if deadline.depth >= MAX_TAG_DEPTH && !matches!(k_obj, Object::Integer(_)) {
        return append_deep_content(
            document,
            k_obj,
            parent,
            role_map,
            page_map,
            deadline,
            element_count,
            visited,
        );
    }
    match k_obj {
        Object::Integer(mcid) => {
            // Single MCID — bare integer child references the page's
            // own content stream (ISO 32000-1:2008 §14.7.5.4.2 "MCR"
            // form is reserved for cross-stream refs).
            if parent.page != Some(ABSENT_PAGE) {
                let page = parent.page.unwrap_or(0);
                parent.add_child(StructChild::MarkedContentRef {
                    mcid: *mcid as u32,
                    page,
                    scope: crate::structure::McidScope::Page(page),
                });
            }
        }

        Object::Array(arr) => {
            // Array of children
            for child_obj in arr {
                // Check the (optional) budget before descending.
                if deadline.exceeded(*element_count) {
                    return Ok(());
                }

                // Guard against cycles before resolving: an indirect reference that has
                // already been visited would resolve to a dictionary and slip through to
                // parse_struct_elem without any ID to check. Capture the ID now, while we
                // still have the unresolved Reference, so the check happens before loading.
                if let Object::Reference(obj_ref) = child_obj {
                    if !visited.insert(obj_ref.id) {
                        log::warn!(
                            "Cycle in structure tree: object {} already visited, skipping",
                            obj_ref.id
                        );
                        continue;
                    }
                }

                let child_obj = resolve_object(document, child_obj)?;

                match &*child_obj {
                    Object::Integer(mcid) => {
                        // Bare integer MCID — page's own content stream.
                        if parent.page != Some(ABSENT_PAGE) {
                            let page = parent.page.unwrap_or(0);
                            parent.add_child(StructChild::MarkedContentRef {
                                mcid: *mcid as u32,
                                page,
                                scope: crate::structure::McidScope::Page(page),
                            });
                        }
                    }

                    Object::Dictionary(_) => {
                        // Could be a StructElem or marked content reference
                        if let Some(child_elem) = parse_struct_elem(
                            document,
                            &child_obj,
                            role_map,
                            page_map,
                            parent.page,
                            deadline,
                            element_count,
                            visited,
                        )? {
                            parent.add_child(StructChild::StructElem(Box::new(child_elem)));
                        } else {
                            // Try parsing as marked content reference
                            if let Some(mcr) = parse_marked_content_ref_with_parent(
                                document,
                                &child_obj,
                                page_map,
                                parent.page,
                            )? {
                                parent.add_child(mcr);
                            }
                        }
                    }

                    Object::Reference(obj_ref) => {
                        // Double-indirect reference — guard against cycles here too.
                        if !visited.insert(obj_ref.id) {
                            log::warn!(
                                "Cycle in structure tree: object {} already visited, skipping",
                                obj_ref.id
                            );
                            continue;
                        }
                        // Resolve indirect reference and try to parse as StructElem
                        match document.shared_object(*obj_ref) {
                            Ok(resolved) => {
                                if let Some(child_elem) = parse_struct_elem(
                                    document,
                                    &resolved,
                                    role_map,
                                    page_map,
                                    parent.page,
                                    deadline,
                                    element_count,
                                    visited,
                                )? {
                                    parent.add_child(StructChild::StructElem(Box::new(child_elem)));
                                } else if let Some(mcr) = parse_marked_content_ref_with_parent(
                                    document,
                                    &resolved,
                                    page_map,
                                    parent.page,
                                )? {
                                    parent.add_child(mcr);
                                }
                            }
                            Err(e) => {
                                log::warn!(
                                    "Failed to resolve ObjectRef {} {}: {}",
                                    obj_ref.id,
                                    obj_ref.gen,
                                    e
                                );
                            }
                        }
                    }

                    _ => {
                        // Unknown child type, skip
                    }
                }
            }
        }

        Object::Dictionary(_) => {
            // Single dictionary child
            if let Some(child_elem) = parse_struct_elem(
                document,
                k_obj,
                role_map,
                page_map,
                parent.page,
                deadline,
                element_count,
                visited,
            )? {
                parent.add_child(StructChild::StructElem(Box::new(child_elem)));
            } else {
                // Try parsing as marked content reference
                if let Some(mcr) =
                    parse_marked_content_ref_with_parent(document, k_obj, page_map, parent.page)?
                {
                    parent.add_child(mcr);
                }
            }
        }

        Object::Reference(obj_ref) => {
            // Guard against cycles: skip if this object has already been visited.
            if !visited.insert(obj_ref.id) {
                log::warn!(
                    "Cycle in structure tree: object {} already visited, skipping",
                    obj_ref.id
                );
                return Ok(());
            }
            // Resolve indirect reference and try to parse as StructElem
            match document.shared_object(*obj_ref) {
                Ok(resolved) => {
                    if let Some(child_elem) = parse_struct_elem(
                        document,
                        &resolved,
                        role_map,
                        page_map,
                        parent.page,
                        deadline,
                        element_count,
                        visited,
                    )? {
                        parent.add_child(StructChild::StructElem(Box::new(child_elem)));
                    } else if let Some(mcr) = parse_marked_content_ref_with_parent(
                        document,
                        &resolved,
                        page_map,
                        parent.page,
                    )? {
                        parent.add_child(mcr);
                    }
                }
                Err(e) => {
                    log::warn!(
                        "Failed to resolve ObjectRef {} {}: {}",
                        obj_ref.id,
                        obj_ref.gen,
                        e
                    );
                }
            }
        }

        _ => {
            // Unknown K type
        }
    }

    Ok(())
}

/// At the stack boundary, retain the document order of all content below
/// this element. Collapse only intervening wrappers, keeping the role,
/// page and replacement text of the element owning each content item.
fn append_deep_content(
    document: &PdfDocument,
    root: &Object,
    parent: &mut StructElem,
    role_map: &HashMap<String, String>,
    page_map: &HashMap<u32, u32>,
    budget: ParseBudget,
    element_count: &mut usize,
    visited: &mut HashSet<u32>,
) -> Result<(), Error> {
    // Owners in this stack are empty headers, never recursive subtrees.
    let mut pending = vec![(root.clone(), None::<usize>, parent.page)];
    let mut owners: Vec<StructElem> = Vec::new();
    let mut last_owner = None;
    while let Some((raw, owner, inherited_page)) = pending.pop() {
        if budget.exceeded(*element_count) {
            break;
        }
        if raw.as_reference().is_some_and(|r| !visited.insert(r.id)) {
            continue;
        }
        let Some(value) = structure_object(document, &raw, visited)? else {
            continue;
        };
        let value = value.into_owned();
        let content = match value {
            Object::Array(kids) => {
                pending.extend(
                    kids.into_iter()
                        .rev()
                        .map(|kid| (kid, owner, inherited_page)),
                );
                continue;
            }
            Object::Integer(mcid) => {
                if inherited_page == Some(ABSENT_PAGE) {
                    continue;
                }
                let page = inherited_page.unwrap_or(0);
                StructChild::MarkedContentRef {
                    mcid: mcid as u32,
                    page,
                    scope: crate::structure::McidScope::Page(page),
                }
            }
            Object::Dictionary(_) => {
                *element_count += 1;
                if let Some(mut elem) = element_header(document, &value, role_map, page_map)? {
                    let Object::Dictionary(mut dict) = value else {
                        continue;
                    };
                    let Some(kids) = dict.remove("K") else {
                        continue;
                    };
                    if owner.is_some() {
                        document.note_flattened_tags();
                    }
                    elem.page = elem.page.or(inherited_page);
                    if let Some(i) = owner {
                        let ancestor = &mut owners[i];
                        if ancestor.struct_type.is_heading() && !elem.struct_type.is_heading() {
                            elem.struct_type = ancestor.struct_type.clone();
                        }
                        if elem.actual_text.is_none() {
                            // A replacement belongs to a whole marked sequence.
                            // Move it to the first child instead of duplicating it
                            // at every level of a long chain.
                            elem.actual_text = ancestor.actual_text.take();
                        }
                    }
                    pending.push((kids, Some(owners.len()), elem.page));
                    owners.push(elem);
                    continue;
                }
                let Some(mcr) = parse_marked_content_ref_with_parent(
                    document,
                    &value,
                    page_map,
                    inherited_page,
                )?
                else {
                    continue;
                };
                mcr
            }
            _ => continue,
        };
        if let Some(i) = owner {
            if last_owner != Some(i) {
                let replacement = owners[i].actual_text.take();
                let mut elem = owners[i].clone();
                elem.actual_text = replacement;
                elem.add_child(content);
                parent.add_child(StructChild::StructElem(Box::new(elem)));
            } else if let Some(StructChild::StructElem(elem)) = parent.children.last_mut() {
                elem.add_child(content);
            }
        } else {
            parent.add_child(content);
        }
        last_owner = owner;
    }
    Ok(())
}

/// Parse a marked content reference dictionary.
///
/// According to ISO 32000-1:2008 §14.7.5.4.2, a marked content reference
/// (MCR) dictionary has:
/// - `/Type /MCR` (optional but, when present, fixes the dict's identity)
/// - `/Pg` — page reference (optional; inherits enclosing StructElem
///   `/Pg` when absent)
/// - `/MCID` — required marked-content identifier
/// - `/Stm` — optional reference to the content stream that holds the
///   MCID. When absent, the MCID lives in the page's own content
///   stream. When present, the stream's dictionary determines the
///   scope:
///     - `/Subtype /Form` → Form XObject scope
///     - `/PatternType 1` → Tiling Pattern scope
///     - anything else → falls back to Page scope with a debug log,
///       since we can't classify the stream.
#[cfg(test)]
fn parse_marked_content_ref(
    document: &PdfDocument,
    obj: &Object,
    page_map: &HashMap<u32, u32>,
) -> Result<Option<StructChild>, Error> {
    parse_marked_content_ref_with_parent(document, obj, page_map, None)
}

fn parse_marked_content_ref_with_parent(
    document: &PdfDocument,
    obj: &Object,
    page_map: &HashMap<u32, u32>,
    inherited_page: Option<u32>,
) -> Result<Option<StructChild>, Error> {
    let dict = match obj.as_dict() {
        Some(d) => d,
        None => return Ok(None),
    };

    // Check for /Type /MCR
    if let Some(type_obj) = dict.get("Type") {
        if let Some(type_name) = type_obj.as_name() {
            if type_name == "OBJR" && document.has_form() {
                return Ok(field_ref(document, dict, page_map, inherited_page));
            }
            if type_name != "MCR" {
                return Ok(None);
            }
        }
    }

    // Get /MCID
    let mcid = match dict.get("MCID").and_then(|obj| obj.as_integer()) {
        Some(mcid) => mcid,
        None => return Ok(None), // Missing /MCID, skip gracefully
    };

    // Get /Pg (page reference) and resolve to page number. If `/Pg` is present
    // but targets a page absent from `/Pages`, skip the stale MCR instead of
    // aliasing it onto page 0.
    let page = match dict.get("Pg") {
        Some(Object::Reference(pg_ref)) => match page_map.get(&pg_ref.id) {
            Some(&page_num) => page_num,
            None => return Ok(None),
        },
        Some(_) => return Ok(None),
        None => match inherited_page {
            Some(ABSENT_PAGE) => return Ok(None),
            Some(p) => p,
            None => 0,
        },
    };

    // Resolve /Stm to determine the MCID's content-stream scope.
    // `/StmOwn` is the "inline image" form (§14.7.5.4.2) — out of
    // scope here since inline images do not carry their own MCID
    // namespace.
    let scope = resolve_mcr_scope(document, dict, page);

    Ok(Some(StructChild::MarkedContentRef {
        mcid: mcid as u32,
        page,
        scope,
    }))
}

/// Modified by DocTwill: a form field is no marked content of its page, so an
/// element names its object (ISO 32000-1, 14.7.4.3). What it shows is read at
/// this place among the content of the element.
fn field_ref(
    document: &PdfDocument,
    dict: &HashMap<String, Object>,
    page_map: &HashMap<u32, u32>,
    inherited_page: Option<u32>,
) -> Option<StructChild> {
    let field = dict.get("Obj")?.as_reference()?;
    let widget = document.load_object(field).ok()?;
    let widget = widget.as_dict()?;
    if widget.get("Subtype")?.as_name()? != "Widget" {
        return None;
    }
    let of = |page: &Object| page_map.get(&page.as_reference()?.id).copied();
    let page = match dict.get("Pg") {
        Some(page) => of(page)?,
        None => widget.get("P").and_then(of).or(inherited_page)?,
    };
    if page == ABSENT_PAGE {
        return None;
    }
    Some(StructChild::MarkedContentRef {
        mcid: crate::extractors::forms::field_content(field)?,
        page,
        scope: crate::structure::McidScope::Page(page),
    })
}

/// Determine the `McidScope` for a marked-content reference dict.
///
/// When `/Stm` is absent the MCID belongs to the enclosing page's
/// content stream; the scope is `Page(page)`. When `/Stm` is present
/// the referenced stream's dictionary classifies the scope: Form
/// XObjects produce `Form(ref)`, Tiling Patterns produce
/// `Pattern(ref)`. An unclassifiable `/Stm` (unresolved, missing
/// subtype, or unrecognised type) falls back to `Page(page)` with a
/// debug log so the assembler still has *some* lookup key — at worst
/// the lookup misses and the raw glyphs flow through unchanged, which
/// is strictly safer than a collision.
fn resolve_mcr_scope(
    document: &PdfDocument,
    mcr_dict: &HashMap<String, Object>,
    page: u32,
) -> crate::structure::McidScope {
    use crate::structure::McidScope;

    let stm = match mcr_dict.get("Stm") {
        Some(s) => s,
        None => return McidScope::Page(page),
    };

    let stm_ref = match stm {
        Object::Reference(r) => *r,
        _ => {
            log::debug!("MCR /Stm is not an indirect reference; defaulting to page scope");
            return McidScope::Page(page);
        }
    };

    let stm_obj = match document.shared_object(stm_ref) {
        Ok(o) => o,
        Err(e) => {
            log::debug!(
                "MCR /Stm {} {} could not be resolved ({}); defaulting to page scope",
                stm_ref.id,
                stm_ref.gen,
                e
            );
            return McidScope::Page(page);
        }
    };

    // For both streams and dictionaries, locate the dict-half.
    let stream_dict: &HashMap<String, Object> = match &*stm_obj {
        Object::Stream { dict, .. } => dict,
        Object::Dictionary(d) => d,
        _ => {
            log::debug!(
                "MCR /Stm {} {} resolves to non-stream/non-dict; defaulting to page scope",
                stm_ref.id,
                stm_ref.gen
            );
            return McidScope::Page(page);
        }
    };

    // Form XObject: /Type /XObject /Subtype /Form (or /Subtype /Form
    // alone — producers sometimes omit /Type because it is optional on
    // an XObject stream per §8.8).
    if let Some(subtype) = stream_dict.get("Subtype").and_then(|o| o.as_name()) {
        if subtype == "Form" {
            return McidScope::Form(stm_ref);
        }
    }

    // Tiling Pattern: /PatternType 1 (per §8.7.3.3). Shading patterns
    // (PatternType 2) do not have a content stream of their own and
    // cannot host MCIDs.
    if let Some(pt) = stream_dict.get("PatternType").and_then(|o| o.as_integer()) {
        if pt == 1 {
            return McidScope::Pattern(stm_ref);
        }
    }

    log::debug!(
        "MCR /Stm {} {} has unknown subtype/pattern type; defaulting to page scope",
        stm_ref.id,
        stm_ref.gen
    );
    McidScope::Page(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_budget_unbounded_never_exceeds() {
        // The default (general-purpose) guard imposes no cap: a huge element
        // count must not trip it, so `parse_structure_tree` returns the whole tree.
        let guard = ParseBudget::unbounded();
        assert!(!guard.exceeded(0));
        assert!(!guard.exceeded(MAX_STRUCT_ELEMENTS + 1));
        assert!(!guard.exceeded(usize::MAX));
        // `None` budget is the unbounded guard.
        assert!(!ParseBudget::from_option(None).exceeded(usize::MAX));
    }

    #[test]
    fn parse_budget_bounded_caps_element_count() {
        // A bounded guard (Some(duration)) still applies the companion element
        // cap, deterministically, independent of wall-clock timing.
        let guard = ParseBudget::from_option(Some(Duration::from_secs(3600)));
        assert!(!guard.exceeded(MAX_STRUCT_ELEMENTS));
        assert!(guard.exceeded(MAX_STRUCT_ELEMENTS + 1));
    }

    #[test]
    fn test_struct_type_mapping() {
        let role_map = {
            let mut map = HashMap::new();
            map.insert("Heading1".to_string(), "H1".to_string());
            map
        };

        let mapped = role_map
            .get("Heading1")
            .map(|s| s.as_str())
            .unwrap_or("Heading1");
        assert_eq!(mapped, "H1");
    }

    #[test]
    fn test_decode_pdf_text_string_utf8() {
        let text = b"Hello World";
        assert_eq!(decode_pdf_text_string(text), "Hello World");
    }

    #[test]
    fn test_decode_pdf_text_string_utf16be() {
        // UTF-16BE BOM + "AB"
        let bytes = vec![0xFE, 0xFF, 0x00, 0x41, 0x00, 0x42];
        assert_eq!(decode_pdf_text_string(&bytes), "AB");
    }

    #[test]
    fn test_decode_pdf_text_string_utf16le() {
        // UTF-16LE BOM + "AB"
        let bytes = vec![0xFF, 0xFE, 0x41, 0x00, 0x42, 0x00];
        assert_eq!(decode_pdf_text_string(&bytes), "AB");
    }

    #[test]
    fn test_decode_pdf_text_string_pdfdoc_encoding() {
        // ASCII subset works as PDFDocEncoding
        let bytes = vec![0x48, 0x65, 0x6C, 0x6C, 0x6F]; // "Hello"
        let result = decode_pdf_text_string(&bytes);
        assert_eq!(result, "Hello");
    }

    #[test]
    fn test_resolve_object_direct() {
        // Direct object should be returned as-is
        let obj = Object::Integer(42);
        let doc = {
            let pdf = build_test_pdf();
            PdfDocument::from_bytes(pdf).unwrap()
        };
        let result = resolve_object(&doc, &obj).unwrap();
        assert!(matches!(result, Held::Here(v) if std::ptr::eq(v, &obj)));
    }

    fn minimal_test_doc() -> PdfDocument {
        let pdf = build_test_pdf();
        PdfDocument::from_bytes(pdf).unwrap()
    }

    #[test]
    fn test_parse_marked_content_ref_not_dict() {
        let doc = minimal_test_doc();
        let obj = Object::Integer(5);
        let page_map = HashMap::new();
        let result = parse_marked_content_ref(&doc, &obj, &page_map).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_parse_marked_content_ref_wrong_type() {
        let doc = minimal_test_doc();
        let mut dict = HashMap::new();
        dict.insert("Type".to_string(), Object::Name("NotMCR".to_string()));
        dict.insert("MCID".to_string(), Object::Integer(5));
        let obj = Object::Dictionary(dict);
        let page_map = HashMap::new();
        let result = parse_marked_content_ref(&doc, &obj, &page_map).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_parse_marked_content_ref_missing_mcid() {
        let doc = minimal_test_doc();
        let mut dict = HashMap::new();
        dict.insert("Type".to_string(), Object::Name("MCR".to_string()));
        let obj = Object::Dictionary(dict);
        let page_map = HashMap::new();
        let result = parse_marked_content_ref(&doc, &obj, &page_map).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_parse_marked_content_ref_valid() {
        let doc = minimal_test_doc();
        let mut dict = HashMap::new();
        dict.insert("Type".to_string(), Object::Name("MCR".to_string()));
        dict.insert("MCID".to_string(), Object::Integer(7));
        let obj = Object::Dictionary(dict);
        let page_map = HashMap::new();
        let result = parse_marked_content_ref(&doc, &obj, &page_map).unwrap();
        assert!(result.is_some());
        if let Some(StructChild::MarkedContentRef { mcid, page, scope }) = result {
            assert_eq!(mcid, 7);
            assert_eq!(page, 0); // default
            assert_eq!(scope, crate::structure::McidScope::Page(0));
        }
    }

    #[test]
    fn test_parse_marked_content_ref_with_page() {
        let doc = minimal_test_doc();
        let mut page_map = HashMap::new();
        page_map.insert(10, 2u32); // object 10 -> page 2

        let mut dict = HashMap::new();
        dict.insert("Type".to_string(), Object::Name("MCR".to_string()));
        dict.insert("MCID".to_string(), Object::Integer(3));
        dict.insert(
            "Pg".to_string(),
            Object::Reference(crate::object::ObjectRef { id: 10, gen: 0 }),
        );
        let obj = Object::Dictionary(dict);
        let result = parse_marked_content_ref(&doc, &obj, &page_map).unwrap();
        if let Some(StructChild::MarkedContentRef { mcid, page, scope }) = result {
            assert_eq!(mcid, 3);
            assert_eq!(page, 2);
            assert_eq!(scope, crate::structure::McidScope::Page(2));
        } else {
            panic!("Expected MarkedContentRef");
        }
    }

    #[test]
    fn test_parse_structure_tree_untagged_pdf() {
        let pdf = build_test_pdf();
        let doc = PdfDocument::from_bytes(pdf).unwrap();
        let result = parse_structure_tree(&doc).unwrap();
        assert!(result.is_none()); // No StructTreeRoot in minimal PDF
    }

    /// Build a minimal PDF for testing
    fn build_test_pdf() -> Vec<u8> {
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let off1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
        );

        let xref_offset = pdf.len();
        pdf.extend_from_slice(b"xref\n0 4\n");
        pdf.extend_from_slice(b"0000000000 65535 f \r\n");
        pdf.extend_from_slice(format!("{:010} 00000 n \r\n", off1).as_bytes());
        pdf.extend_from_slice(format!("{:010} 00000 n \r\n", off2).as_bytes());
        pdf.extend_from_slice(format!("{:010} 00000 n \r\n", off3).as_bytes());
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                xref_offset
            )
            .as_bytes(),
        );
        pdf
    }
}
