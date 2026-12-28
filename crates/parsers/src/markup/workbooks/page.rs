//! A web page as a workbook, as Excel opens one with the name `.xls`: on one sheet, a row for each
//! line of text and for each row of a table. In a web archive each sheet can be a page of its own.
//! What the page hides is left out, as `load()` leaves it out.
use super::values::{self, Column, Seen, Signs};
use crate::{
    markup::{
        Node, Plan, Words, elements, html, mail, shallow, sheets, spreadsheetml::named_format,
        unseen::Unseen, xhtml,
    },
    xls_book::{
        Book, Caps,
        sheets::{Cell, Kind, Look, MAX_ROWS, Sheets},
    },
};
use doctwill_core::{Error, Limits, Result, invalid, scripts};
use htmd::{HtmlToMarkdown, node::NodeAttrs};
use regex::Regex;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

/// Most number formats of a workbook, as in Excel.
const MAX_LOOKS: usize = 64_000;

/// Blank rows after a table. The reader of tables takes a single one for a gap in a table.
const GAP: u32 = 2;

/// The number formats that style sheets give: by class, then by tag. Both can be empty.
#[derive(Default)]
struct Formats(HashMap<String, HashMap<String, String>>);

impl Formats {
    fn read(&mut self, css: &str) {
        for rule in css.split('}') {
            let Some((head, body)) = rule.rsplit_once('{') else {
                continue;
            };
            let Some(code) = declared(body) else {
                continue;
            };
            for selector in sheets::selector(head).split(',') {
                // Of `table td.a` the last part names the cell.
                let own = selector.split([' ', '\t', '\r', '\n', '>']).next_back();
                let (tag, class) =
                    own.map_or(("", ""), |own| own.split_once('.').unwrap_or((own, "")));
                let plain = |name: &str| !name.contains(['.', '#', ':', '[', '*', '+', '~']);
                if plain(tag) && plain(class) && !(tag.is_empty() && class.is_empty()) {
                    let tags = self.0.entry(class.to_owned()).or_default();
                    tags.insert(tag.to_ascii_lowercase(), code.clone());
                }
            }
        }
    }

    fn of(&self, tag: &str, classes: &str) -> Option<&str> {
        let mut classes = classes.split_ascii_whitespace().rev().chain([""]);
        classes.find_map(|class| {
            let tags = self.0.get(class)?;
            tags.get(tag).or_else(|| tags.get("")).map(String::as_str)
        })
    }
}

/// The number format in the declarations of a rule or of an element, without its escapes.
fn declared(style: &str) -> Option<String> {
    // Most elements have a style without one.
    let holds = |word: &[u8]| memchr::memmem::find(style.as_bytes(), word).is_some();
    if !holds(b"umber") && !holds(b"UMBER") {
        return None;
    }
    let small = style.to_ascii_lowercase();
    let after = |word: &str| small.rfind(word).map(|at| at + word.len());
    // The second one is what Microsoft told the writers of web programs to use.
    let at = after("mso-number-format").or_else(|| after("vnd.ms-excel.numberformat"))?;
    let rest = style[at..].trim_start().strip_prefix(':')?.trim_start();
    let mut signs = rest.chars().peekable();
    let quote = signs.next_if(|sign| matches!(sign, '"' | '\''));
    let mut code = String::new();
    while let Some(sign) = signs.next() {
        match sign {
            '\\' => {
                let mut digits = String::new();
                while digits.len() < 6
                    && let Some(digit) = signs.next_if(char::is_ascii_hexdigit)
                {
                    digits.push(digit);
                }
                if digits.is_empty() {
                    code.extend(signs.next());
                } else {
                    let sign = u32::from_str_radix(&digits, 16).ok();
                    code.extend(sign.and_then(char::from_u32));
                    signs.next_if(|sign| sign.is_ascii_whitespace());
                }
            }
            ';' if quote.is_none() => break,
            _ if Some(sign) == quote => break,
            _ => code.push(sign),
        }
    }
    let code = code.trim();
    (!code.is_empty()).then(|| code.to_owned())
}

/// The number formats of the cells, by the numbers of their styles.
struct Looks {
    list: Vec<Look>,
    known: HashMap<String, usize>,
}

impl Looks {
    fn style(&mut self, code: &str) -> usize {
        let code = named_format(code);
        if code.is_empty() || code.eq_ignore_ascii_case("general") {
            return 0;
        }
        if let Some(&style) = self.known.get(code) {
            return style;
        }
        let style = self.list.len();
        if style >= MAX_LOOKS {
            return 0;
        }
        self.known.insert(code.to_owned(), style);
        self.list.push(Look {
            format: Some(code.to_owned()),
            ..Look::default()
        });
        style
    }
}

/// What a page says about the value of a cell.
#[derive(Default)]
struct Said {
    kind: Option<Kind>,
    style: usize,
    /// The value itself, where the cell shows it in another way
    value: Option<String>,
    link: Option<String>,
}

impl crate::markup::More for Said {
    const LISTS: bool = false;
    const ADDRESSES: bool = false;

    fn look(&self) -> Option<doctwill_renderers::Look> {
        None
    }
}

/// What Excel notes about a cell when it writes a page. Other programs know these marks too.
/// `strings`: every cell of the table is text that does not say that it is a number.
fn said(cell: &Node, shown: &str, formats: &Formats, looks: &mut Looks, strings: bool) -> Said {
    let Node::Html(node) = cell else {
        return Said::default();
    };
    let attrs: NodeAttrs = node.attrs();
    let own = attrs.get("style").and_then(declared);
    let classes = attrs.get("class").unwrap_or_default();
    let code = own.as_deref().or_else(|| formats.of(cell.tag(), classes));
    let text = strings || attrs.get("x:str").is_some() || code == Some("@");
    // The attribute holds the value, or stands empty when the cell shows it as it is.
    let value = |key| {
        attrs
            .get(key)
            .map(|value| if value.is_empty() { shown } else { value })
    };
    let marked = if let Some(value) = value("x:num") {
        values::number(value).map(|value| (Kind::Number, Some(value)))
    } else if let Some(value) = value("x:bool") {
        let names = [("true", "1"), ("false", "0")].into_iter();
        let mut names = names.filter(|(name, _)| value.trim().eq_ignore_ascii_case(name));
        names
            .next()
            .map(|(_, value)| (Kind::Bool, Some(value.to_owned())))
    } else {
        value("x:err").map(|value| (Kind::Error, Some(value.trim().to_owned())))
    };
    let (kind, value) = match marked {
        Some((kind, value)) => (Some(kind), value),
        None => (text.then_some(Kind::Text), None),
    };
    let link = node.find(|node| node.tag_name() == Some("a") && node.attr("href").is_some());
    let link = link.and_then(|link| elements::target(&link.attr("href")?));
    Said {
        kind,
        style: code.map_or(0, |code| looks.style(code)),
        value,
        // A place on the page is none in the workbook.
        link: link.filter(|link| !link.starts_with('#') || link.contains('!')),
    }
}

/// A sheet that a page names: `x:ExcelWorksheet` in the part of its head that only Excel reads.
struct Listed {
    name: String,
    /// The page that holds it, in a file of its own
    source: Option<String>,
    state: &'static str,
}

fn listed(text: &str, most: usize) -> Vec<Listed> {
    static SHEET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<x:ExcelWorksheet>(.*?)</x:ExcelWorksheet>").expect("a valid pattern")
    });
    static PARTS: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [
            r"(?is)<x:Name>(.*?)</x:Name>",
            r#"(?is)<x:WorksheetSource\s[^>]*?HRef\s*=\s*["']([^"']*)["']"#,
            r"(?is)<x:Visible>\s*(\w+)",
        ]
        .map(|pattern| Regex::new(pattern).expect("a valid pattern"))
    });
    let sheets = SHEET.captures_iter(text).take(most);
    sheets
        .filter_map(|sheet| {
            let sheet = sheet.get(1)?.as_str();
            let part = |at: usize| {
                let found = PARTS[at].captures(sheet)?.get(1)?.as_str().trim();
                let found =
                    quick_xml::escape::unescape(found).map_or(found.into(), Cow::into_owned);
                (!found.is_empty()).then_some(found)
            };
            Some(Listed {
                name: part(0).unwrap_or_default(),
                source: part(1),
                state: match part(2).as_deref() {
                    None => "visible",
                    Some(state) if state.eq_ignore_ascii_case("SheetVisible") => "visible",
                    Some(state) if state.eq_ignore_ascii_case("SheetVeryHidden") => "veryHidden",
                    Some(_) => "hidden",
                },
            })
        })
        .collect()
}

/// The files of the sheets that a page names as hidden
pub(in crate::markup) fn hidden_sheets(text: &str) -> HashSet<String> {
    let sheets = listed(text, usize::MAX).into_iter();
    sheets
        .filter(|sheet| sheet.state != "visible")
        .filter_map(|sheet| Some(file_name(sheet.source.as_deref()?).to_owned()))
        .collect()
}

struct Pages {
    book: Sheets,
    limits: Limits,
    /// How many cells the workbook may still hold.
    left: usize,
    /// The next row of the sheet, from 0
    row: u32,
    /// How many tables were written.
    tables: usize,
    /// Of the last one: the next row after it, its columns and its rows
    last: (u32, usize, usize),
    /// How the page writes its numbers.
    signs: Signs,
    formats: Formats,
    looks: Looks,
    warnings: Vec<String>,
    /// How many parts of the pages nothing on them shows.
    hidden: usize,
}

impl Pages {
    fn new(caps: Caps) -> Self {
        let limits = Limits {
            max_blocks: MAX_ROWS as usize,
            max_cells: caps.cells,
            ..Limits::default()
        };
        Self {
            book: Sheets::new(caps),
            limits,
            left: limits.max_cells,
            row: 0,
            tables: 0,
            last: (0, 0, 0),
            signs: Signs::default(),
            formats: Formats::default(),
            looks: Looks {
                list: vec![Look::default()],
                known: HashMap::new(),
            },
            warnings: Vec::new(),
            hidden: 0,
        }
    }

    fn warn(&mut self, warning: String) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// Writes a page as a sheet.
    fn sheet(&mut self, name: &str, state: &'static str, text: &str) -> Result<()> {
        if text.len() > self.limits.max_input_bytes {
            let most = self.limits.max_input_bytes;
            return Err(Error::Limit("max_input_bytes", most));
        }
        let strict = text.trim_start().starts_with("<?xml") || text.contains(xhtml::NAMESPACE);
        let rewritten = strict.then(|| xhtml::rewrite(text, &[])).flatten();
        let (text, changes) = shallow::prepare(rewritten.as_deref().unwrap_or(text));
        // Nothing here runs scripts, so the text for that case applies.
        let parser = HtmlToMarkdown::builder().scripting_enabled(false).build();
        let tree = parser.html_to_tree(&text)?;
        let mut unseen = Unseen::find(&tree.root(), changes.styled.then_some(&*text));
        let _page = unseen.enter();
        let (mut css, mut seen) = (String::new(), Seen::default());
        html::walk(tree.root(), |node| {
            if let Some(text) = node.text() {
                seen.look(&text);
            } else if node.tag_name() == Some("style") {
                let texts = std::iter::successors(node.first_child(), |node| node.next_sibling());
                texts.for_each(|node| css.extend(node.text().as_deref()));
            }
            Ok(())
        })?;
        self.formats.read(&css);
        self.signs = seen.signs();
        for notice in changes.notices() {
            self.warn(notice);
        }
        if unseen.loading {
            self.warn(html::LOADING.into());
        }
        self.hidden += unseen.counts.iter().map(|(_, count)| count).sum::<usize>();
        self.book.begin(name.to_owned())?;
        self.book.state(state);
        (self.row, self.last) = (0, (0, 0, 0));
        self.part(&Node::Html(tree.root()), 0)
    }

    /// Goes to the next row, and tells its number.
    fn step(&mut self) -> Result<u32> {
        let row = self.row;
        self.book.row(row, false)?;
        self.row += 1;
        Ok(row)
    }

    /// Text between tables: a row for each line.
    fn lines(&mut self, text: &str) -> Result<()> {
        for line in scripts::plain(text).lines() {
            let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
            if line.is_empty() {
                continue;
            }
            self.step()?;
            self.book.cell(Cell {
                column: 0,
                style: 0,
                kind: Kind::Text,
                formula: None,
                value: Some(&line),
            })?;
        }
        Ok(())
    }

    /// What a part of a page holds, in its order.
    fn part(&mut self, node: &Node, depth: usize) -> Result<()> {
        let mut words = Words::default();
        node.text(&mut words, 0)?;
        let (text, mut from) = (words.text, 0);
        for (table, place) in words.tables.iter().zip(words.places) {
            // Signs around nothing are taken back, also those before a table.
            let mut place = place.clamp(from, text.len().max(from));
            while !text.is_char_boundary(place) {
                place -= 1;
            }
            self.lines(text.get(from..place).unwrap_or_default())?;
            from = place;
            self.table(table, depth + 1)?;
        }
        self.lines(text.get(from..).unwrap_or_default())
    }

    fn table(&mut self, table: &Node, depth: usize) -> Result<()> {
        if depth > 24 {
            return Err(Error::Limit("nested_tables", 24));
        }
        let mut inside = false;
        if let Node::Html(node) = table {
            let mut tables = 0;
            node.find(|node| {
                tables += usize::from(node.tag_name() == Some("table"));
                tables > 1
            });
            inside = tables > 1;
        }
        if inside && elements::arranges(table) {
            return self.arranged(table, depth);
        }
        let strings = table.attr("x:str").is_some();
        let (formats, looks) = (&self.formats, &mut self.looks);
        let plan = Plan::lay(
            table,
            &mut self.left,
            self.limits,
            0,
            &mut |_, _| {},
            &mut |cell, shown, _| said(cell, &scripts::plain(shown), formats, looks, strings),
        )?;
        self.write(plan)
    }

    /// The cells of a table that only places the parts of a page, one after the other.
    fn arranged(&mut self, node: &Node, depth: usize) -> Result<()> {
        for child in node.children().filter(|node| !node.hidden()) {
            match child.tag() {
                "thead" | "tbody" | "tfoot" | "tr" => self.arranged(&child, depth)?,
                "td" | "th" | "caption" => self.part(&child, depth)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn write(&mut self, mut plan: Plan<Said>) -> Result<()> {
        for (_, shown) in plan.rows.iter_mut().flatten() {
            if let Cow::Owned(plain) = scripts::plain(shown) {
                *shown = plain;
            }
        }
        self.hidden += plan.hidden_cols;
        self.lines(&plan.caption)?;
        let (after, columns, rows) = self.last;
        let one = rows == 1 || plan.rows.len() == 1;
        if one && after == self.row && after > 0 && columns == plan.columns {
            // Programs write each line of a form, or the heads of columns, as a table of its own.
            self.row -= GAP;
        }
        let rows = plan.rows.len();
        let mut columns = vec![Column::default(); plan.columns];
        for ((column, shown), said) in plan.rows.iter().flatten().zip(&plan.more) {
            if said.kind.is_none() {
                columns[*column].look(shown, self.signs);
            }
        }
        let signs: Vec<_> = columns
            .iter()
            .map(|column| column.signs(self.signs))
            .collect();
        let (top, mut said) = (self.row, plan.more.into_iter());
        for cells in plan.rows {
            let row = self.step()?;
            for ((column, shown), mut said) in cells.into_iter().zip(&mut said) {
                let signs = signs[column].filter(|_| said.kind.is_none());
                let meant = signs.and_then(|signs| values::meant(&shown, signs));
                if let Some((kind, value, format)) = meant {
                    (said.kind, said.value) = (Some(kind), Some(value));
                    if said.style == 0 {
                        said.style = self.looks.style(&format);
                    }
                }
                let column = column as u32;
                self.book.cell(Cell {
                    column,
                    style: said.style,
                    kind: said.kind.unwrap_or(Kind::Text),
                    formula: None,
                    value: Some(said.value.as_deref().unwrap_or(&shown)),
                })?;
                if let Some(link) = said.link {
                    self.book.link([row, row, column, column], &link)?;
                }
            }
        }
        for span in plan.spans {
            let (row, column) = (top + span.row as u32 - 1, span.column as u32 - 1);
            let (bottom, right) = (
                row + span.rowspan as u32 - 1,
                column + span.colspan as u32 - 1,
            );
            self.book.merge([row, bottom, column, right])?;
        }
        self.row += GAP;
        self.tables += 1;
        self.last = (self.row, plan.columns, rows);
        for (_, _, inner) in plan.nested {
            self.write(inner)?;
        }
        Ok(())
    }

    fn finish(self) -> Result<Book> {
        let mut book = self.book.finish(&self.looks.list, false)?;
        book.warnings = self.warnings;
        if self.hidden > 0 {
            book.warnings.push(html::left_out(self.hidden));
        }
        Ok(book)
    }
}

/// A page that is a workbook, or a web archive with a page for each sheet. `name` is that of the file,
/// for a page that does not name its sheet.
pub(super) fn read(text: &str, name: &str, caps: Caps) -> Result<Book> {
    let page = mail::Part {
        address: String::new(),
        text: text.to_owned(),
        style: false,
    };
    book(&[page], name, caps)
}

pub(super) fn archive(bytes: &[u8], name: &str, caps: Caps) -> Result<(Book, bool)> {
    let (parts, cut) = mail::archived(bytes, Limits::default())?;
    Ok((book(&parts, name, caps)?, cut))
}

fn book(parts: &[mail::Part], name: &str, caps: Caps) -> Result<Book> {
    let mut pages = Pages::new(caps);
    for part in parts.iter().filter(|part| part.style) {
        pages.formats.read(&part.text);
    }
    let page = |named: Option<&str>| {
        let mut pages = parts.iter().filter(|part| !part.style);
        pages.find(|part| named.is_none_or(|name| file_name(&part.address) == name))
    };
    let main = page(None).ok_or_else(|| invalid("the file holds no workbook"))?;
    let sheets = listed(&main.text, caps.sheets.saturating_add(1));
    let mut found = false;
    for sheet in &sheets {
        let source = sheet.source.as_deref().map(file_name);
        if let Some(part) = source.and_then(|source| page(Some(source))) {
            pages.sheet(&sheet.name, sheet.state, &part.text)?;
            found = true;
        }
    }
    if !found {
        let told = sheets.first().map(|sheet| &*sheet.name);
        let name = told.filter(|name| !name.is_empty()).unwrap_or(name);
        pages.sheet(name, "visible", &main.text)?;
        if pages.tables == 0 && sheets.iter().any(|sheet| sheet.source.is_some()) {
            return Err(invalid(
                "the page only names the sheets of a workbook, which are files of their own",
            ));
        }
    }
    pages.finish()
}

/// The last part of an address. Archives write whole addresses, and pages short ones.
pub(in crate::markup) fn file_name(address: &str) -> &str {
    let name = address.rsplit(['/', '\\']).next();
    name.unwrap_or(address).trim()
}

#[cfg(test)]
mod tests {
    use super::{Formats, declared, listed};

    #[test]
    fn a_number_format_is_read_without_its_escapes() {
        let read = |style: &str| declared(style).unwrap_or_default();
        assert_eq!(read(r#"color:red;mso-number-format:"\@""#), "@");
        assert_eq!(read(r"mso-number-format:\@; color:red"), "@");
        assert_eq!(read(r#"MSO-Number-Format : '\#\,\#\#0\.00';"#), "#,##0.00");
        assert_eq!(
            read(r#"mso-number-format:"\0022$\0022\#\,\#\#0""#),
            "\"$\"#,##0"
        );
        assert_eq!(
            read(r#"mso-number-format:"0\;\[Red\]0";color:red"#),
            "0;[Red]0"
        );
        assert_eq!(read("vnd.ms-excel.numberformat:@"), "@");
        assert_eq!(read("mso-number-format:\"Short Date\""), "Short Date");
        assert_eq!(declared("color:red"), None);
        assert_eq!(declared("mso-number-format:"), None);
        assert_eq!(declared("mso-number-format:\"\\"), None);
        assert_eq!(read("mso-number-format:\"\\110000 a"), "a");
    }

    #[test]
    fn a_cell_gets_the_format_of_its_class_before_that_of_its_tag() {
        let mut formats = Formats::default();
        formats.read(
            "<!-- /* a */ td { mso-number-format:General } .a, table th.b{mso-number-format:\"\\@\"}\n\
             td.a { mso-number-format:0% } .c:hover { mso-number-format:0 } .d {color:red}",
        );
        assert_eq!(formats.of("td", ""), Some("General"));
        assert_eq!(formats.of("th", ""), None);
        assert_eq!(formats.of("th", "x a"), Some("@"));
        assert_eq!(formats.of("td", "a"), Some("0%"));
        assert_eq!(formats.of("th", "b"), Some("@"));
        assert_eq!(formats.of("td", "b c d"), Some("General"));
    }

    #[test]
    fn a_page_names_its_sheets() {
        let page = "<!--[if gte mso 9]><xml><x:ExcelWorkbook><x:ExcelWorksheets>\
            <x:ExcelWorksheet><x:Name>A &amp; B</x:Name><x:WorksheetSource HRef=\"f/sheet001.htm\"/>\
            </x:ExcelWorksheet><x:excelworksheet><x:name>C</x:name><x:WorksheetOptions>\
            <x:Visible>SheetHidden</x:Visible></x:WorksheetOptions></x:excelworksheet>";
        let sheets = listed(page, 9);
        assert_eq!(sheets.len(), 2);
        assert_eq!((&*sheets[0].name, sheets[0].state), ("A & B", "visible"));
        assert_eq!(sheets[0].source.as_deref(), Some("f/sheet001.htm"));
        assert_eq!((&*sheets[1].name, sheets[1].state), ("C", "hidden"));
        assert_eq!(listed(page, 1).len(), 1);
    }
}
