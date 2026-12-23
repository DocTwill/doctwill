// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Table extraction from PDF structure tree.
//!
//! Implements table detection and reconstruction according to ISO 32000-1:2008 Section 14.8.4.3.4
//! (Table Elements).
//!
//! Table structure hierarchy:
//! - Table: Top-level container
//!   - THead: Optional header row group
//!   - TBody: One or more body row groups
//!   - TFoot: Optional footer row group
//! - TR: Table row (contains TH and/or TD cells)
//!   - TH: Table header cell
//!   - TD: Table data cell

use crate::error::Error;
use crate::extractors::forms::{EMPTY, TICKED};
use crate::geometry::Rect;
use crate::layout::{Color, FontWeight, TextBlock, TextSpan};
use crate::object::Object;
use crate::structure::types::{StructChild, StructElem, StructType};
use crate::text::ideographs;
use std::collections::HashMap;

/// A complete extracted table with rows and optional header information.
#[derive(Debug, Clone)]
pub struct Table {
    /// Rows of the table (alternating between header and body rows)
    pub rows: Vec<TableRow>,

    /// Whether the table has an explicit header section
    pub has_header: bool,

    /// Number of columns (inferred from first row)
    pub col_count: usize,

    /// Bounding box of the table region (used to exclude table spans from normal rendering)
    pub bbox: Option<Rect>,
}

/// The grid of a tagged table with merged cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableShape {
    /// Rows on this page
    pub rows: usize,

    /// Columns, counting each one that a merged cell covers
    pub columns: usize,

    /// Rows from the top that hold header cells only
    pub header_rows: usize,

    /// Row and column of each merged cell, from zero, then its rows and columns
    pub merges: Vec<[usize; 4]>,
}

/// A single row in a table.
#[derive(Debug, Clone)]
pub struct TableRow {
    /// Cells in this row
    pub cells: Vec<TableCell>,

    /// Whether this is a header row
    pub is_header: bool,
}

/// A single cell in a table.
#[derive(Debug, Clone)]
pub struct TableCell {
    /// Text content of the cell
    pub text: String,

    /// Original text spans that make up this cell's content, with
    /// font/style metadata preserved for format-aware rendering.
    pub spans: Vec<crate::layout::TextSpan>,

    /// Number of columns this cell spans (default 1)
    pub colspan: u32,

    /// Number of rows this cell spans (default 1)
    pub rowspan: u32,

    /// MCID values that make up this cell's content
    pub mcids: Vec<u32>,

    /// Bounding box of the cell (v0.3.14)
    pub bbox: Option<Rect>,

    /// Whether this is a header cell
    pub is_header: bool,
}

impl Default for Table {
    fn default() -> Self {
        Self::new()
    }
}

impl Table {
    /// Create a new extracted table
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            has_header: false,
            col_count: 0,
            bbox: None,
        }
    }

    /// Check whether this table looks like a real data grid as opposed to
    /// spurious spatial output (form layouts, label-colon-value pairs).
    ///
    /// A real grid (per #457 Step 4) has:
    /// - ≥2 rows
    /// - ≥2 columns
    /// - Consistent column population: at least 50% of rows must have
    ///   at least 2 non-empty cells. Filters out the common
    ///   form-as-table false positive where rows look like
    ///   `| Single label, all other slots empty | | | |`.
    pub fn is_real_grid(&self) -> bool {
        if self.col_count < 2 || self.rows.len() < 2 {
            return false;
        }
        let rows_with_two_or_more_filled_cells = self
            .rows
            .iter()
            .filter(|r| r.cells.iter().filter(|c| !c.text.trim().is_empty()).count() >= 2)
            .count();
        let ratio = rows_with_two_or_more_filled_cells as f32 / self.rows.len() as f32;

        // Wide tables (≥ 8 columns) are high-risk false positives: prose sentences
        // can be split into many single-phrase cells by decorative rule lines.
        // Real wide data tables have most rows densely filled (≥ 60% of columns);
        // prose-split false tables have highly variable row fill counts (some rows
        // have 1-2 filled cells, others have 10+), so the fraction of "dense" rows
        // is well below 70%.
        //
        // Exception: a consolidated multi-row table (issue 486) can contain a mix
        // of dense data rows and sparse header / multi-row-label rows.  The sparse
        // rows are legitimate table content (column headers split across multiple
        // visual rows, lane-count labels that only appear on the first row of a
        // sub-group), so a strict dense-row ratio rejects real tables.  Accept the
        // table if it has BOTH enough dense rows in absolute terms (≥ half the
        // column count) AND a meaningful dense-row ratio (≥ 40 %).
        if self.col_count >= 8 {
            let min_dense = ((self.col_count as f32 * 0.6) as usize).max(2);
            let dense_rows = self
                .rows
                .iter()
                .filter(|r| {
                    r.cells.iter().filter(|c| !c.text.trim().is_empty()).count() >= min_dense
                })
                .count();
            let dense_row_ratio = dense_rows as f32 / self.rows.len() as f32;
            if self.rows.len() >= 3 && ratio >= 0.7 && dense_row_ratio >= 0.70 {
                return true;
            }
            // Consolidated-table path: accept tables with many absolutely-dense
            // rows alongside sparse header/label rows (issue 486).
            let min_absolute_dense = (self.col_count / 2).max(3);
            return dense_rows >= min_absolute_dense && dense_row_ratio >= 0.40;
        }

        ratio >= 0.5
    }

    /// Render the table as clean, space-padded plain text.
    pub fn render_text(&self) -> String {
        let col_count = self.col_count;
        if col_count == 0 || self.rows.is_empty() {
            return String::new();
        }

        // Calculate column widths from cell content
        let mut col_widths = vec![0usize; col_count];
        for row in &self.rows {
            let mut col_idx = 0;
            for cell in &row.cells {
                if cell.colspan == 1 && col_idx < col_count {
                    let w = cell.text.trim().chars().count();
                    col_widths[col_idx] = col_widths[col_idx].max(w);
                }
                col_idx += cell.colspan as usize;
            }
        }

        // Ensure minimum width of 2 per column
        for w in &mut col_widths {
            if *w < 2 {
                *w = 2;
            }
        }

        // Trim trailing empty columns (no non-empty cell contributes content
        // to that column, including cells with colspan > 1 that cover it).
        let effective_cols = {
            let mut eff = col_widths.len();
            while eff > 0 {
                let col = eff - 1;
                let all_empty = self.rows.iter().all(|row| {
                    let mut ci = 0;
                    for cell in &row.cells {
                        let span = cell.colspan as usize;
                        let covers_col = ci <= col && col < ci + span;
                        if covers_col {
                            return cell.text.trim().is_empty();
                        }
                        ci += span;
                    }
                    true
                });
                if all_empty {
                    eff -= 1;
                } else {
                    break;
                }
            }
            eff
        };
        if effective_cols == 0 {
            return String::new();
        }
        let col_widths = &col_widths[..effective_cols];

        // Detect right-aligned columns (all non-empty cells look like numbers/currency)
        let is_right_aligned: Vec<bool> = (0..effective_cols)
            .map(|c| {
                let mut has_content = false;
                for row in &self.rows {
                    let mut ci = 0;
                    for cell in &row.cells {
                        if ci == c && cell.colspan == 1 {
                            let t = cell.text.trim();
                            if !t.is_empty() {
                                has_content = true;
                                // Check if it looks like a number or currency value
                                let stripped: String = t
                                    .chars()
                                    .filter(|ch| {
                                        !matches!(
                                            ch,
                                            '$' | '€'
                                                | '£'
                                                | ','
                                                | ' '
                                                | '%'
                                                | '+'
                                                | '-'
                                                | '('
                                                | ')'
                                        )
                                    })
                                    .collect();
                                if stripped.is_empty() || stripped.parse::<f64>().is_err() {
                                    return false;
                                }
                            }
                        }
                        ci += cell.colspan as usize;
                    }
                }
                has_content
            })
            .collect();

        let mut output = String::new();

        for row in &self.rows {
            let mut col_idx = 0;
            let mut cells_text = Vec::new();
            for cell in &row.cells {
                let text = cell.text.trim();
                if col_idx < effective_cols {
                    // For colspan > 1, calculate merged width
                    let width = if cell.colspan > 1 {
                        let end = (col_idx + cell.colspan as usize).min(effective_cols);
                        let base: usize = col_widths[col_idx..end].iter().sum();
                        // Add 2 spaces per gap between merged columns
                        base + (end - col_idx).saturating_sub(1) * 2
                    } else {
                        col_widths[col_idx]
                    };
                    let formatted = if cell.colspan == 1 && is_right_aligned[col_idx] {
                        format!("{:>width$}", text, width = width)
                    } else {
                        format!("{:<width$}", text, width = width)
                    };
                    cells_text.push(formatted);
                } else {
                    cells_text.push(text.to_string());
                }
                col_idx += cell.colspan as usize;
            }
            output.push_str(cells_text.join("  ").trim_end());
            output.push('\n');
        }

        output
    }

    /// The grid of the table, if any of its cells takes several rows or columns.
    pub fn shape(&self) -> Option<TableShape> {
        let mut merges = Vec::new();
        let mut columns = 0;
        for (row, cells) in self.rows.iter().map(|row| &row.cells).enumerate() {
            let mut column = 0;
            for cell in cells {
                let (high, wide) = (cell.rowspan.max(1) as usize, cell.colspan.max(1) as usize);
                if high > 1 || wide > 1 {
                    merges.push([row, column, high, wide]);
                }
                column += wide;
            }
            columns = columns.max(column);
        }
        let filled = |row: &TableRow| {
            let cells = row.cells.iter().filter(|cell| !cell.text.is_empty());
            (
                cells.clone().count(),
                cells.clone().all(|cell| cell.is_header),
            )
        };
        // Names stand side by side. Below them a cell on its own at the left,
        // often as wide as the table, is the title of the rows that follow.
        let title = |at: usize, row: &TableRow| {
            let first = row.cells.first().is_some_and(|cell| !cell.text.is_empty());
            let reached = |&[top, _, high, _]: &[usize; 4]| top < at && top + high > at;
            first && filled(row).0 == 1 && !merges.iter().any(reached)
        };
        let mut named = false;
        let header_rows = (self.rows.iter().enumerate())
            .take_while(|(at, row)| {
                let (count, all) = filled(row);
                let header = (row.is_header || all) && !(named && title(*at, row));
                named |= count > 1;
                header
            })
            .count();
        (!merges.is_empty()).then_some(TableShape {
            rows: self.rows.len(),
            columns,
            header_rows,
            merges,
        })
    }

    /// The loader draws a table with merged cells as HTML, where the marks of
    /// Markdown for bold and italic text would show as asterisks.
    fn plain_if_merged(&mut self) {
        if self.shape().is_none() {
            return;
        }
        let cells = self.rows.iter_mut().flat_map(|row| &mut row.cells);
        for span in cells.flat_map(|cell| &mut cell.spans) {
            span.font_weight = FontWeight::Normal;
            span.is_italic = false;
        }
    }

    /// Give a later part of a table the header that its page prints again.
    ///
    /// The tags hold a header once. Where a writer repeats it on the next page
    /// it marks it as an artifact, and without it the first row of values
    /// would name the columns. `first` has the rows at the beginning of the
    /// table. Those whose text stands again, outside the tags and directly
    /// above the part, are the header, also where the tags do not say so.
    pub(crate) fn repeat_header(&mut self, first: &[TableRow], spans: &[TextSpan]) {
        let wide = |rows: &[TableRow]| cells(rows).map(extent).fold(None, join);
        let Some((left, right)) = join(wide(&self.rows), wide(first)) else {
            return;
        };
        let own = (self.rows.iter()).find(|row| row.cells.iter().any(|c| !c.text.is_empty()));
        let top = own.map_or(f32::MIN, |row| {
            highest(row.cells.iter().flat_map(|c| &c.spans))
        });
        let mut above: Vec<_> = spans
            .iter()
            .filter(|s| s.mcid.is_none() || s.artifact_type.is_some())
            .filter(|s| s.bbox.y > top && s.bbox.x < right && s.bbox.x + s.bbox.width > left)
            .filter(|s| !s.text.trim().is_empty())
            .collect();
        above.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y));
        let text = |rows: &[TableRow]| letters(cells(rows).map(|cell| cell.text.as_str()));
        let headers: Vec<_> = (1..=first.len()).map(|n| text(&first[..n])).collect();
        let most = headers.last().map_or(0, Vec::len);
        let mut near: Vec<char> = Vec::new();
        for (i, span) in above.iter().enumerate() {
            near.extend(letters([span.text.as_str()]));
            if near.len() > most {
                return;
            }
            // Every run adds letters, so that only a few states have to be compared.
            let Some(n) = headers.iter().position(|header| header.len() == near.len()) else {
                continue;
            };
            near.sort_unstable();
            if headers[n] != near {
                continue;
            }
            let mut header = first[..=n].to_vec();
            // From the place on the first page to the one on this page.
            let begin = |x: f32, s: &TextSpan| x.min(s.bbox.x);
            let old = || cells(&first[..=n]).flat_map(|cell| &cell.spans);
            let new = || above[..=i].iter().copied();
            let across = new().fold(f32::MAX, begin) - old().fold(f32::MAX, begin);
            let up = highest(new()) - highest(old());
            for row in &mut header {
                row.is_header = true;
                for cell in &mut row.cells {
                    cell.is_header = true;
                    cell.mcids.clear();
                    for span in &mut cell.spans {
                        span.mcid = None;
                        span.bbox.x += across;
                        span.bbox.y += up;
                    }
                }
            }
            self.rows.splice(0..0, header);
            self.has_header = true;
            self.plain_if_merged();
            return;
        }
    }

    /// The runs that the table shows as its header outside the tags, if it has tags.
    /// See `repeat_header`.
    pub(crate) fn repeated(&self) -> Option<Vec<&TextSpan>> {
        let tagged = cells(&self.rows).any(|cell| !cell.mcids.is_empty());
        tagged.then(|| {
            let header = self.rows.iter().take_while(|row| row.is_header);
            let cells = header.flat_map(|row| &row.cells);
            let untagged = cells.filter(|cell| cell.mcids.is_empty());
            untagged.flat_map(|cell| &cell.spans).collect()
        })
    }

    /// Add a row to the table
    pub fn add_row(&mut self, row: TableRow) {
        if self.col_count == 0 && !row.cells.is_empty() {
            self.col_count = row.cells.len();
        }
        self.rows.push(row);
    }

    /// Check if table is empty
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Modified by DocTwill: forget the marks of the words in the ruled tables of a page where a table with boxes
/// to tick has a mark that holds words beside it too. A program can mark a whole page as one part, and the
/// mark of a cell is then that of every word there is. The places of the words tell what such a table holds.
/// Of other tables often only a part is found, and there the mark tells that the words beside it are its own.
pub(crate) fn forget_wide_marks(tables: &mut [Table], spans: &[TextSpan]) {
    /// How far from the lines of a table its words can begin, in points.
    const NEAR: f32 = 2.0;
    if tables.is_empty() {
        return;
    }
    let mut marks: HashMap<u32, [f32; 4]> = HashMap::new();
    for span in spans.iter().filter(|span| !span.text.trim().is_empty()) {
        let Some(mark) = span.mcid else { continue };
        let (x, y) = (span.bbox.x, span.bbox.y);
        let [left, low, right, high] = marks.entry(mark).or_insert([x, y, x, y]);
        (*left, *right) = (left.min(x), right.max(x));
        (*low, *high) = (low.min(y), high.max(y));
    }
    let is_wide = |table: &Table| {
        let Some(place) = table.bbox else {
            return false;
        };
        let (end, top) = (place.x + place.width, place.y + place.height);
        let beside = |[left, low, right, high]: &[f32; 4]| {
            *left < place.x - NEAR
                || *right > end + NEAR
                || *low < place.y - NEAR
                || *high > top + NEAR
        };
        let boxes = |cell: &TableCell| cell.text.contains([EMPTY, TICKED]);
        let mut own = cells(&table.rows).flat_map(|cell| &cell.mcids);
        cells(&table.rows).any(boxes) && own.any(|mark| marks.get(mark).is_some_and(beside))
    };
    if tables.iter().any(is_wide) {
        let rows = tables.iter_mut().flat_map(|table| &mut table.rows);
        for cell in rows.flat_map(|row| &mut row.cells) {
            cell.mcids.clear();
        }
    }
}

impl TableRow {
    /// Create a new table row
    pub fn new(is_header: bool) -> Self {
        Self {
            cells: Vec::new(),
            is_header,
        }
    }

    /// Check if any cell in this row has a colspan > 1 (v0.3.16).
    pub fn has_colspan(&self) -> bool {
        self.cells.iter().any(|c| c.colspan > 1)
    }

    /// Add a cell to the row
    pub fn add_cell(&mut self, cell: TableCell) {
        self.cells.push(cell);
    }
}

impl TableCell {
    /// Create a new table cell
    pub fn new(text: String, is_header: bool) -> Self {
        Self {
            text,
            spans: Vec::new(),
            colspan: 1,
            rowspan: 1,
            mcids: Vec::new(),
            bbox: None,
            is_header,
        }
    }
}

/// Find all Table structure elements in the structure tree for a given page.
///
/// Recursively walks the structure tree to collect StructElem nodes where
/// `struct_type == StructType::Table` and the element (or any descendant)
/// has marked content on the specified page.
///
/// # Arguments
/// * `struct_tree` - The structure tree root
/// * `page_num` - Page number to match (0-based)
///
/// # Returns
/// * `Vec<&StructElem>` - Table elements found for the page
pub fn find_table_elements(
    struct_tree: &crate::structure::types::StructTreeRoot,
    page_num: u32,
) -> Vec<&StructElem> {
    let mut tables = Vec::new();
    for elem in &struct_tree.root_elements {
        collect_table_elements(elem, page_num, &mut tables);
    }
    tables
}

/// Recursively collect Table elements that have content on the given page.
fn collect_table_elements<'a>(
    elem: &'a StructElem,
    page_num: u32,
    tables: &mut Vec<&'a StructElem>,
) {
    if elem.struct_type == StructType::Table {
        if element_has_page_content(elem, page_num) {
            tables.push(elem);
        }
        return; // Don't recurse into table children looking for nested tables
    }

    for child in &elem.children {
        if let StructChild::StructElem(child_elem) = child {
            collect_table_elements(child_elem, page_num, tables);
        }
    }
}

/// Paths into the shared, immutable structure tree. A table spanning
/// several pages stores its path once. No cell or descendant is copied.
#[derive(Default)]
pub(crate) struct TableIndex {
    pages: std::collections::HashMap<u32, Vec<usize>>,
    paths: Vec<Box<[usize]>>,
    /// The first and the last page of each table.
    extents: Vec<(u32, u32)>,
}

/// A table that the tags state on a page.
pub(crate) struct Tagged<'a> {
    /// Its number in the document.
    pub id: usize,
    pub elem: &'a StructElem,
    pub first_page: u32,
    pub last_page: u32,
}

impl TableIndex {
    pub(crate) fn new(tree: &crate::structure::StructTreeRoot) -> Self {
        let mut index = Self::default();
        for (root, elem) in tree.root_elements.iter().enumerate() {
            index.collect(elem, &mut vec![root]);
        }
        index
    }

    fn collect(&mut self, elem: &StructElem, path: &mut Vec<usize>) {
        // A table of one column is a frame around text, or around other tables.
        let frame = || {
            let mut rows = table_rows(elem).peekable();
            rows.peek().is_some() && rows.all(|(row, _)| row_cells(row).count() < 2)
        };
        if elem.struct_type == StructType::Table && !frame() {
            let mut pages = std::collections::BTreeSet::new();
            collect_content_pages(elem, &mut pages);
            if !pages.is_empty() {
                let id = self.paths.len();
                self.paths.push(path.clone().into_boxed_slice());
                let end = |page: Option<&u32>| page.copied().unwrap_or(0);
                self.extents.push((end(pages.first()), end(pages.last())));
                for page in pages {
                    self.pages.entry(page).or_default().push(id);
                }
            }
            return;
        }
        for (i, child) in elem.children.iter().enumerate() {
            if let StructChild::StructElem(child) = child {
                path.push(i);
                self.collect(child, path);
                path.pop();
            }
        }
    }

    pub(crate) fn on_page<'a>(
        &self,
        tree: &'a crate::structure::StructTreeRoot,
        page: u32,
    ) -> Vec<Tagged<'a>> {
        let Some(ids) = self.pages.get(&page) else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|&id| {
                let (root, children) = self.paths.get(id)?.split_first()?;
                let mut elem = tree.root_elements.get(*root)?;
                for &i in children {
                    let StructChild::StructElem(child) = elem.children.get(i)? else {
                        return None;
                    };
                    elem = child;
                }
                let &(first_page, last_page) = self.extents.get(id)?;
                Some(Tagged {
                    id,
                    elem,
                    first_page,
                    last_page,
                })
            })
            .collect()
    }
}

#[test]
fn table_index_borrows_one_copy_across_pages_in_reading_order() {
    use crate::structure::{McidScope, StructTreeRoot};
    let mut tree = StructTreeRoot::new();
    let mut wrapper = StructElem::new(StructType::P);
    let mut table = StructElem::new(StructType::Table);
    table.page = Some(1);
    table.add_child(StructChild::MarkedContentRef {
        mcid: 2,
        page: 3,
        scope: McidScope::Page(3),
    });
    wrapper.add_child(StructChild::ObjectRef(7, 0));
    wrapper.add_child(StructChild::StructElem(Box::new(table)));
    tree.add_root_element(wrapper);
    let mut other = StructElem::new(StructType::Table);
    other.page = Some(1);
    tree.add_root_element(other);
    let index = TableIndex::new(&tree);
    assert_eq!(index.paths.len(), 2);
    for page in 0..5 {
        let expected = find_table_elements(&tree, page);
        let got = index.on_page(&tree, page);
        assert_eq!(got.len(), expected.len());
        assert!(got
            .into_iter()
            .zip(expected)
            .all(|(a, b)| std::ptr::eq(a.elem, b)));
    }
    let (a, b) = (&index.on_page(&tree, 1)[0], &index.on_page(&tree, 3)[0]);
    assert!(std::ptr::eq(a.elem, b.elem) && a.id == b.id);
    assert_eq!((b.first_page, b.last_page), (1, 3));
}

/// Collect the set of pages on which `elem` (or any descendant) has content.
/// Mirrors the truth set of [`element_has_page_content`] across all pages.
fn collect_content_pages(elem: &StructElem, pages: &mut std::collections::BTreeSet<u32>) {
    if let Some(p) = elem.page {
        pages.insert(p);
    }
    for child in &elem.children {
        match child {
            StructChild::MarkedContentRef { page, .. } => {
                pages.insert(*page);
            }
            StructChild::StructElem(child_elem) => {
                collect_content_pages(child_elem, pages);
            }
            StructChild::ObjectRef(_, _) => {}
        }
    }
}

/// Check if a structure element or any descendant has marked content on the given page.
fn element_has_page_content(elem: &StructElem, page_num: u32) -> bool {
    // Check the element's own page attribute
    if elem.page == Some(page_num) {
        return true;
    }

    for child in &elem.children {
        match child {
            StructChild::MarkedContentRef { page, .. } => {
                if *page == page_num {
                    return true;
                }
            }
            StructChild::StructElem(child_elem) => {
                if element_has_page_content(child_elem, page_num) {
                    return true;
                }
            }
            StructChild::ObjectRef(_, _) => {}
        }
    }

    false
}

/// Extract a table from a structure element tree using TextSpans (MCID matching).
///
/// Converts TextSpans to a format suitable for MCID-based cell text extraction,
/// then delegates to the standard `extract_table` function.
///
/// # Arguments
/// * `table_elem` - The Table structure element
/// * `spans` - Text spans from the page (with MCID values)
///
/// # Returns
/// * `Table` containing all rows and cells
pub fn extract_table_from_spans(
    table_elem: &StructElem,
    spans: &[crate::layout::TextSpan],
) -> Result<Table, Error> {
    extract_table_from_spans_on_page(table_elem, spans, None)
}

/// Extract a table from one page's spans, resolving marked-content references
/// against that page. See `extract_table_on_page`.
pub fn extract_table_from_spans_on_page(
    table_elem: &StructElem,
    spans: &[crate::layout::TextSpan],
    page: Option<u32>,
) -> Result<Table, Error> {
    // Convert spans to TextBlocks for MCID matching, applying column-spanning
    // decimal split so that "12.11" (sailing score columns) becomes "12 11".
    let text_blocks: Vec<TextBlock> = spans
        .iter()
        .filter(|s| s.mcid.is_some())
        .map(|s| {
            let text = span_text_for_cell(s);
            TextBlock {
                glyph_count: 0,
                bbox: s.bbox,
                text,
                avg_font_size: s.font_size,
                dominant_font: s.font_name.clone(),
                is_bold: s.font_weight.is_bold(),
                is_italic: s.is_italic,
                mcid: s.mcid,
                sequence: s.sequence,
                rotation_degrees: s.rotation_degrees,
                rtl_place: None,
            }
        })
        .collect();
    extract_table_on_page(table_elem, &text_blocks, page)
}

/// Return the display text for a span when used as a table cell token.
/// Mirrors `PdfDocument::push_span_text`: splits column-spanning decimals
/// (e.g. "12.11" across adjacent score columns) at the decimal point.
pub(super) fn span_text_for_cell(span: &crate::layout::TextSpan) -> String {
    let text = &span.text;
    // Must be an "N.M" pattern with all-digit parts and a single dot.
    let dot_pos = match text.find('.') {
        Some(p) if p > 0 && p < text.len() - 1 => p,
        _ => return text.clone(),
    };
    if text[dot_pos + 1..].contains('.') {
        return text.clone();
    }
    if !text[..dot_pos].chars().all(|c| c.is_ascii_digit()) {
        return text.clone();
    }
    if !text[dot_pos + 1..].chars().all(|c| c.is_ascii_digit()) {
        return text.clone();
    }
    let char_count = text.chars().count();
    // Signal 1: sparse char_widths array (cw.len < char_count) means the
    // span was assembled from two concatenated Tj runs — see the matching
    // `is_column_spanning_decimal` rule in document.rs.  Catches sailing-
    // score cells emitted as a single Tj like "1.10" (cw=[w]) where the
    // PDF actually means "1" followed by "10" in adjacent score columns
    // (issue 487 nougat_018).  bbox.width can still be tight here, so the
    // bbox-inflation check below isn't sufficient.
    if !span.char_widths.is_empty() && span.char_widths.len() < char_count {
        return format!("{} {}", &text[..dot_pos], &text[dot_pos + 1..]);
    }
    let expected_width = if !span.char_widths.is_empty() {
        let cw_sum: f32 = span.char_widths.iter().sum();
        cw_sum * (char_count as f32 / span.char_widths.len() as f32)
    } else if span.font_size > 0.0 {
        // 0.50em per char: digits are narrower than average; keeps the
        // fallback from producing false negatives on word_spans (char_widths=[]).
        span.font_size * 0.50 * char_count as f32
    } else {
        return text.clone();
    };
    let gap = span.bbox.width - expected_width;
    if span.font_size > 0.0 && gap > span.font_size * 1.0 {
        format!("{} {}", &text[..dot_pos], &text[dot_pos + 1..])
    } else {
        text.clone()
    }
}

/// Extract a table from a structure element tree.
///
/// According to PDF spec Section 14.8.4.3.4, a Table element may contain:
/// - Direct TR (table row) children, OR
/// - THead (optional) + TBody (one or more) + TFoot (optional)
///
/// # Arguments
/// * `table_elem` - The Table structure element
/// * `text_blocks` - All text blocks in the document (for MCID matching)
///
/// # Returns
/// * `Table` containing all rows and cells
pub fn extract_table(table_elem: &StructElem, text_blocks: &[TextBlock]) -> Result<Table, Error> {
    extract_table_on_page(table_elem, text_blocks, None)
}

/// Extract a table, resolving marked-content references against one page.
///
/// `page` is the page whose spans `text_blocks` came from. A `Table` element
/// covers the whole table however many pages it is laid out across
/// (§14.8.4.3.4, `docs/spec/pdf.md`:37818), so without the qualifier every page
/// emits every row of it — and, because MCID numbering restarts in each content
/// stream (§14.7.4.2, :35825-35827), each of those rows then fills itself from
/// whatever this page happens to have numbered the same.
pub fn extract_table_on_page(
    table_elem: &StructElem,
    text_blocks: &[TextBlock],
    page: Option<u32>,
) -> Result<Table, Error> {
    let mut table = Table::new();
    let text = Marked::of(text_blocks);
    table.has_header = child_elements(table_elem).any(|e| e.struct_type == StructType::THead);
    let mut rows: Vec<_> = table_rows(table_elem).map(Row::of).collect();
    if let Some(page) = page {
        leave_other_pages(&mut rows, page);
    }

    let here = |row: &Row| page.is_none_or(|p| element_has_page_content(row.elem, p));
    let mut layout = Layout::of(&rows);
    let mut free = Vec::new();
    for (i, tagged) in rows.iter().enumerate() {
        if here(tagged) {
            let mut row = extract_row(tagged, &text, page)?;
            for cell in &mut row.cells {
                if layout.is_none() {
                    (cell.rowspan, cell.colspan) = (1, 1);
                } else if cell.rowspan > 1 {
                    // As many of its rows as stand on this page.
                    let last = rows.len().min(i + cell.rowspan as usize);
                    let shown = rows[i..last].iter().filter(|row| here(row));
                    cell.rowspan = shown.count().max(1) as u32;
                }
            }
            free.extend(layout.as_ref().map(Layout::free));
            table.add_row(row);
        }
        if let Some(layout) = &mut layout {
            layout.pass(&tagged.cells);
        }
    }
    if let Some(layout) = layout {
        place(&mut table.rows, &free, layout.width);
        table.col_count = layout.width;
    }
    if rows.iter().all(here) {
        close_up(&mut table);
    }

    table.plain_if_merged();
    Ok(table)
}

/// Take out the columns in which no text begins. They are the blanks of a
/// layout, or a cell states more columns than the table has. Only for a table
/// on one page: its parts must keep the same columns.
fn close_up(table: &mut Table) {
    let wide = |cell: &TableCell| cell.colspan.max(1) as usize;
    let mut used = vec![false; table.col_count];
    for row in &table.rows {
        let mut column = 0;
        for cell in &row.cells {
            if !cell.text.is_empty() && column < used.len() {
                used[column] = true;
            }
            column += wide(cell);
        }
    }
    if used.iter().all(|used| *used) || !used.contains(&true) {
        return;
    }
    for row in &mut table.rows {
        let mut column = 0;
        row.cells.retain_mut(|cell| {
            let covered = used.iter().skip(column).take(wide(cell));
            let left = covered.filter(|used| **used).count();
            column += wide(cell);
            cell.colspan = left as u32;
            left > 0
        });
    }
    table.col_count = used.iter().filter(|used| **used).count();
}

/// The text of a page by its marked-content identifiers.
///
/// One marked-content sequence can hold several lines and fonts. They follow
/// each other in the order in which they are drawn, also where the page as a
/// whole was read in columns.
struct Marked<'a>(HashMap<u32, Vec<&'a TextBlock>>);

impl<'a> Marked<'a> {
    fn of(blocks: &'a [TextBlock]) -> Self {
        let mut found: HashMap<u32, Vec<&TextBlock>> = HashMap::new();
        for block in blocks {
            if let Some(mcid) = block.mcid {
                found.entry(mcid).or_default().push(block);
            }
        }
        for blocks in found.values_mut() {
            blocks.sort_by_key(|block| block.sequence);
        }
        Self(found)
    }

    fn get(&self, mcid: u32) -> impl Iterator<Item = &'a TextBlock> + '_ {
        self.0.get(&mcid).into_iter().flatten().copied()
    }
}

/// The most columns of a table with merged cells. A damaged or hostile span
/// must not blow up the grid.
const MAX_COLUMNS: usize = 1000;

/// The rows and columns that the tags give to a cell.
fn cell_span(cell: &StructElem) -> (usize, usize) {
    let count = |key| {
        let count = cell.attributes.get(key).and_then(Object::as_integer);
        count.map_or(1, |n| n.clamp(1, MAX_COLUMNS as i64) as usize)
    };
    (count("RowSpan"), count("ColSpan"))
}

fn child_elements(elem: &StructElem) -> impl Iterator<Item = &StructElem> {
    elem.children.iter().filter_map(|child| match child {
        StructChild::StructElem(elem) => Some(&**elem),
        _ => None,
    })
}

/// The rows of a table, directly in it or in its groups, and whether they
/// stand in a header group. Other elements, such as a caption, are not part of
/// the grid.
fn table_rows(table: &StructElem) -> impl Iterator<Item = (&StructElem, bool)> {
    child_elements(table).flat_map(|child| {
        let group = matches!(
            child.struct_type,
            StructType::THead | StructType::TBody | StructType::TFoot
        );
        let header = child.struct_type == StructType::THead;
        let own = (child.struct_type == StructType::TR).then_some(child);
        let inner = group.then(|| child_elements(child)).into_iter().flatten();
        let inner = inner.filter(|elem| elem.struct_type == StructType::TR);
        own.into_iter().chain(inner).map(move |row| (row, header))
    })
}

fn row_cells(row: &StructElem) -> impl Iterator<Item = &StructElem> {
    child_elements(row).filter(|e| matches!(e.struct_type, StructType::TH | StructType::TD))
}

/// A row of a table in the tags, and those of its cells that count.
struct Row<'a> {
    elem: &'a StructElem,
    /// Whether it stands in a header group.
    header: bool,
    cells: Vec<&'a StructElem>,
}

impl<'a> Row<'a> {
    fn of((elem, header): (&'a StructElem, bool)) -> Self {
        let cells = row_cells(elem).collect();
        Self {
            elem,
            header,
            cells,
        }
    }
}

/// Take out of a row the cells of other pages, where they make it wider than
/// the table.
///
/// Acrobat writes the names that each page of a worksheet prints again as one
/// row, with the cells of all pages side by side: a table of two columns on 18
/// pages got 37. Of such a row the cells of this page count, or of its first
/// page where it does not reach this one. The others hold no text of the page.
/// Where another row is wider than most by itself, all cells stay.
fn leave_other_pages(rows: &mut [Row], page: u32) {
    let widths = |rows: &[Row]| -> Vec<Option<usize>> {
        let mut layout = Layout::new();
        rows.iter().map(|row| layout.pass(&row.cells)).collect()
    };
    let before = widths(rows);
    let mut count: HashMap<usize, usize> = HashMap::new();
    for width in before.iter().flatten().filter(|width| **width > 0) {
        *count.entry(*width).or_default() += 1;
    }
    let Some(usual) = count.into_iter().max_by_key(|&(width, rows)| (rows, width)) else {
        return;
    };
    let wide = |width: &Option<usize>| width.is_none_or(|width| width > usual.0);
    let mut taken = Vec::new();
    for (i, _) in before.iter().enumerate().filter(|(_, width)| wide(width)) {
        let cells = &mut rows[i].cells;
        let mut marks = Vec::new();
        let mut pages: Vec<Vec<u32>> = Vec::with_capacity(cells.len());
        for cell in cells.iter() {
            marks.clear();
            collect_mcids(cell, &mut 0, &mut marks);
            pages.push(marks.iter().map(|&(_, page, _)| page).collect());
        }
        let all = || pages.iter().flatten().copied();
        let own = if all().any(|at| at == page) {
            Some(page)
        } else {
            all().min()
        };
        let here = |pages: &Vec<u32>| pages.is_empty() || pages.iter().any(|&at| Some(at) == own);
        let left = cells.iter().zip(&pages).filter(|(_, pages)| here(pages));
        let left: Vec<&StructElem> = left.map(|(cell, _)| *cell).collect();
        if left.len() == cells.len() {
            break;
        }
        taken.push((i, std::mem::replace(cells, left)));
    }
    if widths(rows).iter().any(wide) {
        for (i, cells) in taken {
            rows[i].cells = cells;
        }
    }
}

/// The columns that merged cells of the rows above still cover.
///
/// A row states only the cells that begin in it. All rows of the table count,
/// also those on other pages: a cell can reach over the page break.
struct Layout {
    width: usize,
    /// For each column the rows that are still covered.
    covered: Vec<usize>,
}

impl Layout {
    fn new() -> Self {
        Self {
            width: 0,
            covered: Vec::new(),
        }
    }

    /// `None` where every row states a cell for each column, and where the
    /// spans do not agree with the rows: a file can state a span and write out
    /// the covered cells as well.
    fn of(rows: &[Row]) -> Option<Self> {
        let counts: Vec<_> = rows.iter().map(|row| row.cells.len()).collect();
        let even = |list: &[usize]| list.windows(2).all(|pair| pair[0] == pair[1]);
        let merged = rows
            .iter()
            .any(|row| row.cells.iter().any(|cell| !cell.attributes.is_empty()));
        if !merged && even(&counts) {
            return None;
        }
        let mut layout = Self::new();
        let mut widths = Vec::with_capacity(rows.len());
        for row in rows {
            widths.push(layout.pass(&row.cells)?);
        }
        let width = widths.iter().copied().max()?;
        // A few absurd spans must not turn a small file into a huge grid.
        let stated: usize = counts.iter().sum();
        let fits = width.saturating_mul(rows.len()) <= stated.saturating_mul(16).max(1 << 16);
        (fits && (even(&widths) || !even(&counts))).then(|| Self {
            width,
            covered: vec![0; width],
        })
    }

    /// The columns in which cells of the next row can stand.
    fn free(&self) -> Vec<usize> {
        let rows = |column| self.covered.get(column).copied().unwrap_or(0);
        (0..self.width).filter(|&c| rows(c) == 0).collect()
    }

    /// Go on to the next row. Gives the width of this one, if it is possible.
    fn pass(&mut self, cells: &[&StructElem]) -> Option<usize> {
        let mut column = 0;
        let mut tall = Vec::new();
        for cell in cells {
            let (high, wide) = cell_span(cell);
            while self.covered.get(column).is_some_and(|rows| *rows > 0) {
                column += 1;
            }
            if high > 1 {
                tall.push((column..column + wide, high - 1));
            }
            column += wide;
            if column > MAX_COLUMNS {
                return None;
            }
        }
        let last = self.covered.iter().rposition(|rows| *rows > 0);
        let width = column.max(last.map_or(0, |last| last + 1));
        for rows in &mut self.covered {
            *rows = rows.saturating_sub(1);
        }
        for (columns, rows) in tall {
            if self.covered.len() < columns.end {
                self.covered.resize(columns.end, 0);
            }
            self.covered[columns].fill(rows);
        }
        Some(width)
    }
}

/// The most rows of a header that a later page prints again.
pub(crate) const MAX_HEADER: usize = 8;

/// Whether a run outside the tags stands on the runs of such a header. See `Table::repeated`.
pub(crate) fn repeats(header: &[&TextSpan], run: &TextSpan) -> bool {
    if run.mcid.is_some() {
        return false;
    }
    let (left, right) = (run.bbox.x, run.bbox.x + run.bbox.width);
    let shared: f32 = (header.iter())
        .filter(|s| (s.bbox.y - run.bbox.y).abs() < run.font_size.max(1.0) * 0.5)
        .map(|s| right.min(s.bbox.x + s.bbox.width) - left.max(s.bbox.x))
        .filter(|shared| *shared > 0.0)
        .sum();
    shared > 0.5 * (right - left)
}

fn cells(rows: &[TableRow]) -> impl Iterator<Item = &TableCell> {
    rows.iter().flat_map(|row| &row.cells)
}

fn highest<'a>(spans: impl IntoIterator<Item = &'a TextSpan>) -> f32 {
    (spans.into_iter())
        .map(|span| span.bbox.y)
        .fold(f32::MIN, f32::max)
}

/// The characters of some texts without spaces, in the order of their codes:
/// a page can hold the same words in another order and in other pieces.
fn letters<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<char> {
    let mut found: Vec<char> = (texts.into_iter())
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect();
    found.sort_unstable();
    found
}

/// Where something stands on the page, from left to right.
type Extent = (f32, f32);

fn join(a: Option<Extent>, b: Option<Extent>) -> Option<Extent> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, b) => a.or(b),
    }
}

fn extent(cell: &TableCell) -> Option<Extent> {
    let spans = cell
        .spans
        .iter()
        .filter(|span| !span.text.trim().is_empty());
    spans
        .map(|span| Some((span.bbox.x, span.bbox.x + span.bbox.width)))
        .fold(None, join)
}

/// Put the cells of each row into their columns, with empty cells between
/// them. `free` names the columns that merged cells from above leave to a row.
///
/// Each cell takes the next free columns, as in HTML, where most tagged tables
/// come from. But Chrome leaves empty cells out of the tags, so a row can have
/// too few cells. Their place on the page then tells the columns.
fn place(rows: &mut [TableRow], free: &[Vec<usize>], width: usize) {
    let taken = |row: &TableRow| row.cells.iter().map(|c| c.colspan as usize).sum::<usize>();
    let mut columns: Vec<Option<Extent>> = vec![None; width];
    let mut complete = false;
    for (row, free) in rows.iter().zip(free) {
        if taken(row) == free.len() {
            complete = true;
            widen(&mut columns, row, free, 0..);
        }
    }
    if !complete {
        columns = apart(rows, width).unwrap_or(columns);
    }
    // Rows that find their columns widen them, which can help the others.
    let mut found: Vec<Option<Vec<usize>>> = vec![None; rows.len()];
    for _ in 0..2 {
        for ((row, free), starts) in rows.iter().zip(free).zip(&mut found) {
            if starts.is_none() && taken(row) < free.len() {
                *starts = stand(row, free, &columns);
                if let Some(starts) = starts {
                    widen(&mut columns, row, free, starts.iter().copied());
                }
            }
        }
    }
    let blank = |_| TableCell::new(String::new(), false);
    for ((row, free), starts) in rows.iter_mut().zip(free).zip(found) {
        let mut starts = starts.into_iter().flatten();
        let (mut at, mut column) = (0, 0);
        let mut cells = Vec::with_capacity(width);
        for cell in std::mem::take(&mut row.cells) {
            at = starts.next().unwrap_or(at);
            let start = free.get(at).copied().unwrap_or(column).max(column);
            cells.extend((column..start).map(blank));
            at += cell.colspan as usize;
            column = start + cell.colspan as usize;
            cells.push(cell);
        }
        cells.extend((column..width).map(blank));
        row.cells = cells;
    }
}

/// Add the places of a row to those of its columns. `starts` has the first
/// free column of each cell. With fewer entries than cells they follow on.
fn widen(
    columns: &mut [Option<Extent>],
    row: &TableRow,
    free: &[usize],
    starts: impl Iterator<Item = usize>,
) {
    let mut starts = starts.peekable();
    let mut next = 0;
    for cell in &row.cells {
        let start = starts.next().unwrap_or(next).max(next);
        next = start + cell.colspan as usize;
        if cell.colspan == 1 {
            if let Some(column) = free.get(start).and_then(|&c| columns.get_mut(c)) {
                *column = join(*column, extent(cell));
            }
        }
    }
}

/// The columns of a page on which no row is complete, if the cells leave
/// exactly that many of them apart.
fn apart(rows: &[TableRow], width: usize) -> Option<Vec<Option<Extent>>> {
    let single = |row: &'_ TableRow| {
        let cells = row.cells.iter().filter(|cell| cell.colspan == 1);
        cells.filter_map(extent).collect::<Vec<_>>()
    };
    let lines: Vec<_> = rows.iter().map(single).collect();
    let pairs = || lines.iter().flat_map(|line| line.windows(2));
    let leftwards = pairs().filter(|pair| pair[1].0 < pair[0].0).count() * 2 > pairs().count();
    let mut all: Vec<Extent> = lines.concat();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut columns: Vec<Extent> = Vec::new();
    for (left, right) in all {
        match columns.last_mut() {
            Some(last) if left < last.1 => last.1 = last.1.max(right),
            _ => columns.push((left, right)),
        }
    }
    if leftwards {
        columns.reverse();
    }
    (columns.len() == width).then(|| columns.into_iter().map(Some).collect())
}

/// The first free column of each cell of a row that has too few cells: the
/// one arrangement, in order, that stands clearly nearer to the other rows
/// than every other one.
fn stand(row: &TableRow, free: &[usize], columns: &[Option<Extent>]) -> Option<Vec<usize>> {
    let cells = &row.cells;
    // One cell of words stands for a group of rows, wherever it is printed.
    if cells.is_empty()
        || cells.len() * free.len() > 4096
        || (cells.len() == 1 && !cells[0].text.contains(char::is_numeric))
    {
        return None;
    }
    // How far a cell is from the columns that begin at a free one.
    let away = |cell: &TableCell, at: usize| -> f32 {
        let wide = cell.colspan as usize;
        let Some(places) = free.get(at..at + wide) else {
            return f32::INFINITY;
        };
        if places[wide - 1] - places[0] + 1 != wide {
            return f32::INFINITY;
        }
        let column = places.iter().map(|&c| columns[c]).fold(None, join);
        let (Some((left, right)), Some((a, b))) = (column, extent(cell)) else {
            return 0.0;
        };
        let gap = (left - b).max(a - right).max(0.0);
        let edges = [a - left, b - right, (a + b - left - right) / 2.0];
        gap + 0.1 * edges.into_iter().map(f32::abs).fold(f32::MAX, f32::min)
    };
    let (n, m) = (cells.len(), free.len());
    let costs: Vec<Vec<f32>> = (cells.iter())
        .map(|cell| (0..m).map(|at| away(cell, at)).collect())
        .collect();
    // The least cost of the cells up to one, if they end before a column, and
    // of the cells from one on, if they begin there or later.
    let mut front = vec![vec![0.0; m + 1]; n + 1];
    let mut back = vec![vec![0.0; m + 1]; n + 1];
    for i in 0..n {
        let wide = cells[i].colspan as usize;
        front[i + 1][0] = f32::INFINITY;
        for at in 1..=m {
            let last = at.checked_sub(wide);
            let here = last.map_or(f32::INFINITY, |from| front[i][from] + costs[i][from]);
            front[i + 1][at] = here.min(front[i + 1][at - 1]);
        }
    }
    for i in (0..n).rev() {
        let wide = cells[i].colspan as usize;
        back[i][m] = f32::INFINITY;
        for at in (0..m).rev() {
            let next = back[i + 1].get(at + wide).copied().unwrap_or(f32::INFINITY);
            back[i][at] = (costs[i][at] + next).min(back[i][at + 1]);
        }
    }
    let best = back[0][0];
    let size = cells.iter().flat_map(|c| &c.spans).map(|s| s.font_size);
    let clear = 0.25 * size.fold(0.0, f32::max);
    let mut starts = Vec::with_capacity(n);
    for (i, cell) in cells.iter().enumerate() {
        let wide = cell.colspan as usize;
        let total = |at: usize| {
            let next = back[i + 1].get(at + wide).copied().unwrap_or(f32::INFINITY);
            front[i][at] + costs[i][at] + next
        };
        let at = (0..m).min_by(|&a, &b| total(a).total_cmp(&total(b)))?;
        if (0..m).any(|other| other != at && total(other) < best + clear) {
            return None;
        }
        starts.push(at);
    }
    best.is_finite().then_some(starts)
}

/// Extract a single row (TR element).
fn extract_row(tagged: &Row, text: &Marked, page_filter: Option<u32>) -> Result<TableRow, Error> {
    let mut row = TableRow::new(tagged.header);
    for cell in &tagged.cells {
        let header = cell.struct_type == StructType::TH;
        row.add_cell(extract_cell(cell, text, header, page_filter)?);
    }
    Ok(row)
}

/// Extract a single cell (TH or TD element).
fn extract_cell(
    cell_elem: &StructElem,
    text: &Marked,
    is_header: bool,
    page_filter: Option<u32>,
) -> Result<TableCell, Error> {
    // Collect all marked-content references from this cell, each with the page
    // whose content stream its number belongs to.
    let mut mcid_refs = Vec::new();
    collect_mcids(cell_elem, &mut 0, &mut mcid_refs);
    // `text_blocks` are one page's spans, so a reference naming another page's
    // stream can never be satisfied here and must not be matched by number.
    if let Some(page) = page_filter {
        mcid_refs.retain(|(_, p, _)| *p == page);
    }

    // Find all text blocks that match these MCIDs, joining them with position-aware
    // spacing: insert a space only when there is a genuine horizontal gap between
    // adjacent spans on the same line, or when spans are on different lines.
    // This prevents spurious spaces inside CJK expressions like "Q（peu/d）" whose
    // glyphs are stored as separate marked-content runs that abut each other.
    let mut cell_text = String::new();
    // Issue #8 fix: also collect per-block style info as synthetic TextSpans
    // so the markdown renderer's `render_table_markdown` can emit bold /
    // italic markers per fragment. Without this, the tagged-PDF path
    // produced cells with empty `spans`, which the markdown renderer
    // falls back from to plain text — losing ~73% of inline formatting
    // in the reporter's 54-PDF corpus.
    let mut cell_spans: Vec<TextSpan> = Vec::new();
    let mut prev_block: Option<(&TextBlock, usize)> = None;
    // Whether a blank of its own stands behind the last block.
    let mut painted = false;
    let blocks: Vec<(&TextBlock, usize)> = (mcid_refs.iter())
        .flat_map(|&(mcid, _, paragraph)| text.get(mcid).map(move |block| (block, paragraph)))
        .collect();
    let edges = blocks.iter().map(|(block, _)| block.bbox.right());
    let edge = edges.fold(f32::MIN, f32::max);
    for (block, paragraph) in blocks {
        let mut leading_space = false;
        let mut own = block.text.as_str();
        if own.trim().is_empty() && ideographs::ends(&cell_text) {
            painted = true;
            continue;
        }
        let painted = std::mem::take(&mut painted);
        if !cell_text.is_empty() {
            let need_space = if let Some((prev, before)) = prev_block {
                let y_diff = (block.bbox.y - prev.bbox.y).abs();
                let line_h = prev.bbox.height.max(block.bbox.height);
                if y_diff > line_h * 0.5 && ideographs::line_runs_on(&prev.text, own) {
                    // Whether the page shows a blank at the end of this line does not
                    // hang on those that the file writes there.
                    own = own.trim_start();
                    let parts = cell_spans.last_mut().map(|span| &mut span.text);
                    for text in parts.into_iter().chain([&mut cell_text]) {
                        text.truncate(text.trim_end().len());
                    }
                    let room = (edge - prev.bbox.right()) / prev.avg_font_size.max(1.0);
                    paragraph != before || ideographs::had_room(own, room)
                } else if painted {
                    true
                } else if prev.text.ends_with(' ') || own.starts_with(' ') {
                    false
                } else if y_diff > line_h * 0.5 {
                    // Another line, unless the first one ends inside a word.
                    !crate::pipeline::converters::divided(&prev.text, &block.text)
                } else {
                    // Same line — only insert a space when there is an actual
                    // horizontal gap (> 15% of font size, matching document.rs).
                    let gap = block.bbox.x - (prev.bbox.x + prev.bbox.width);
                    let font_size = prev.avg_font_size.max(block.avg_font_size).max(1.0);
                    if gap <= font_size * 0.15 {
                        false
                    } else {
                        // Suppress space insertion when one side is CJK and the
                        // other is CJK or a fullwidth/math operator (e.g. ≤, ＜, μ).
                        // This mirrors the CJK-pair suppression in document.rs and
                        // converters/mod.rs (Issue #485).
                        #[inline(always)]
                        fn is_cjk(c: char) -> bool {
                            matches!(c,
                                '\u{3040}'..='\u{309F}' |   // Hiragana
                                '\u{30A0}'..='\u{30FF}' |   // Katakana
                                '\u{4E00}'..='\u{9FFF}' |   // CJK Unified Ideographs
                                '\u{AC00}'..='\u{D7AF}' |   // Hangul
                                '\u{3400}'..='\u{4DBF}' |   // CJK Extension A
                                '\u{20000}'..='\u{2A6DF}'   // CJK Extension B
                            )
                        }
                        #[inline(always)]
                        fn is_fw_math(c: char) -> bool {
                            matches!(c,
                                '\u{FF0B}' | '\u{FF0D}' |
                                '\u{FF1A}' | '\u{FF1B}' |
                                '\u{FF1C}'..='\u{FF1E}' |
                                '\u{2260}' | '\u{2248}' |
                                '\u{2264}'..='\u{2265}' |
                                '\u{00B5}' | '\u{03BC}' |
                                '\u{00B1}' | '\u{00D7}' | '\u{00F7}'
                            )
                        }
                        let p_last = prev.text.chars().next_back();
                        let b_first = block.text.chars().next();
                        let suppress = if let (Some(p), Some(b)) = (p_last, b_first) {
                            let p_cjk = is_cjk(p);
                            let b_cjk = is_cjk(b);
                            (p_cjk || is_fw_math(p)) && (b_cjk || is_fw_math(b)) && (p_cjk || b_cjk)
                        } else {
                            false
                        };
                        !suppress
                    }
                }
            } else {
                !cell_text.ends_with(' ')
            };
            if need_space {
                cell_text.push(' ');
                leading_space = true;
            }
        }
        cell_text.push_str(own);
        // Synthesize a minimal TextSpan capturing the block's
        // style. Only the fields the markdown converter
        // consults (text, font_weight, is_italic, font_size,
        // bbox) need real values — everything else is filled
        // from sensible defaults. Carry the inter-block space
        // into the span text as well: the markdown/HTML table
        // renderers reconstruct spacing from the spans (not from
        // cell_text), and their horizontal-gap heuristic cannot
        // see a line wrap, so without this they glue tokens
        // across wrapped lines. Both renderers already treat a
        // leading space in the span text as authoritative
        // (their `already_has_space` guard), so this never
        // double-spaces.
        let span_text = if leading_space {
            let mut s = String::with_capacity(own.len() + 1);
            s.push(' ');
            s.push_str(own);
            s
        } else {
            own.to_owned()
        };
        cell_spans.push(TextSpan {
            provenance: None,
            artifact_type: None,
            text: span_text,
            bbox: block.bbox,
            font_name: block.dominant_font.clone(),
            font_size: block.avg_font_size,
            font_weight: if block.is_bold {
                FontWeight::Bold
            } else {
                FontWeight::Normal
            },
            is_italic: block.is_italic,
            is_monospace: false,
            color: Color::black(),
            mcid: block.mcid,
            mcid_scope: None,
            sequence: 0,
            offset_semantic: false,
            split_boundary_before: false,
            char_spacing: 0.0,
            word_spacing: 0.0,
            horizontal_scaling: 100.0,
            primary_detected: false,
            char_widths: vec![],
            char_x_offsets: Vec::new(),
            heading_level: None,
            rotation_degrees: block.rotation_degrees,
            wmode: 0,
            text_rise: 0.0,
            rtl_draw_logical: false,
            rtl_keep_order: false,
            rtl_painted: None,
            rtl_place: None,
            rtl_glyphs: None,
            blank_before: None,
            mirrored: false,
            page_rotation_applied: 0,
            is_invisible: false,
        });
        prev_block = Some((block, paragraph));
    }

    let mut cell = TableCell::new(cell_text.trim().to_string(), is_header);
    let (rows, columns) = cell_span(cell_elem);
    (cell.rowspan, cell.colspan) = (rows as u32, columns as u32);
    cell.mcids = mcid_refs.into_iter().map(|(mcid, ..)| mcid).collect();
    cell.spans = cell_spans;

    Ok(cell)
}

/// Recursively collect this element's marked-content references as
/// `(mcid, page)` pairs.
///
/// The page has to travel with the identifier. ISO 32000-1:2008 §14.7.4.2
/// (`docs/spec/pdf.md`:35825-35827) says an MCID "uniquely identifies the
/// marked-content sequence **within its content stream**", and Table 324
/// (:35912) repeats it for the marked-content reference dictionary — so the
/// number alone names nothing. `/Pg` (Table 324 at :35909, Table 323 at
/// :35712) is what names the stream, and a `Table` element legitimately spans
/// pages (§14.8.4.3.4, :37818). Dropping the page made every page's cells
/// resolve against every other page's numbering.
///
/// The third number tells the paragraphs of the cell apart: `paragraph` counts
/// where one of them begins or ends.
fn collect_mcids(elem: &StructElem, paragraph: &mut usize, mcids: &mut Vec<(u32, u32, usize)>) {
    for child in &elem.children {
        match child {
            StructChild::MarkedContentRef { mcid, page, .. } => {
                mcids.push((*mcid, *page, *paragraph));
            }
            StructChild::StructElem(child_elem) => {
                let kind = &child_elem.struct_type;
                let parts = usize::from(kind.is_block() || matches!(kind, StructType::LI));
                *paragraph += parts;
                // Recursively collect from child elements
                collect_mcids(child_elem, paragraph, mcids);
                *paragraph += parts;
            }
            StructChild::ObjectRef(_, _) => {
                // Skip object references
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The question of each run, asked of the whole table.
    fn asked_of_the_table(table: &Table, run: &TextSpan) -> bool {
        if run.mcid.is_some() || cells(&table.rows).all(|cell| cell.mcids.is_empty()) {
            return false;
        }
        let (left, right) = (run.bbox.x, run.bbox.x + run.bbox.width);
        let header = table.rows.iter().take_while(|row| row.is_header);
        let shared: f32 = header
            .flat_map(|row| &row.cells)
            .filter(|cell| cell.mcids.is_empty())
            .flat_map(|cell| &cell.spans)
            .filter(|s| (s.bbox.y - run.bbox.y).abs() < run.font_size.max(1.0) * 0.5)
            .map(|s| right.min(s.bbox.x + s.bbox.width) - left.max(s.bbox.x))
            .filter(|shared| *shared > 0.0)
            .sum();
        shared > 0.5 * (right - left)
    }

    #[test]
    fn the_runs_of_a_header_are_gathered_once_for_all_runs_of_a_page() {
        let mut state = 11_u64;
        let mut below = |n: u64| {
            state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        let mut found = [0; 2];
        for _ in 0..400 {
            let mut run = |marked: u64| TextSpan {
                bbox: Rect::new(
                    below(200) as f32,
                    below(6) as f32 * 4.0,
                    below(60) as f32,
                    9.0,
                ),
                font_size: below(14) as f32,
                mcid: (below(10) < marked).then_some(1),
                ..TextSpan::default()
            };
            let page: Vec<_> = (0..40).map(|_| run(2)).collect();
            let mut table = Table::new();
            for _ in 0..4 {
                let spans: Vec<Vec<_>> = (0..4).map(|_| vec![run(0), run(0)]).collect();
                let cells = spans.into_iter().map(|spans| TableCell {
                    text: String::new(),
                    spans,
                    colspan: 1,
                    rowspan: 1,
                    mcids: Vec::new(),
                    bbox: None,
                    is_header: false,
                });
                table.rows.push(TableRow {
                    cells: cells.collect(),
                    is_header: false,
                });
            }
            for row in &mut table.rows {
                row.is_header = below(3) > 0;
                for cell in &mut row.cells {
                    cell.mcids.extend((below(6) == 0).then_some(2));
                }
            }
            let header = table.repeated();
            for run in &page {
                let there = header.as_ref().is_some_and(|header| repeats(header, run));
                assert_eq!(there, asked_of_the_table(&table, run));
                found[usize::from(there)] += 1;
            }
        }
        assert!(found.iter().all(|n| *n > 1000), "{found:?}");
    }
}
