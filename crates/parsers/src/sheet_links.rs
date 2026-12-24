//! The links on the cells of a worksheet. In the text of a workbook they have the form that links have in
//! the tables of other files, `[the words](address)`. What names the columns or tells tables apart reads
//! the words alone, and so do passages and the words for a search.
use super::{
    folders,
    office::{evident, target},
    spreadsheet::area,
};
use calamine::Dimensions;
use doctwill_core::{Builder, Limits, is_amount, marks, silent};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    cell::OnceCell,
    collections::{HashMap, hash_map::Entry},
};

/// A link can cover whole columns. One over more cells than that stands at the first of them alone.
const CELLS: u64 = 10_000;

/// What the links of a sheet may cover together
const ALL: u64 = 1_000_000;

/// The address belongs to a visible cell, independently of the rendering of its value.
/// Keep it out of the text used to detect tables, measure passages and build search units.
pub(super) struct Catalog {
    entries: Vec<(u32, Value)>,
    left: usize,
    count: (usize, &'static str),
    full: Option<&'static str>,
}

impl Catalog {
    pub fn new(limits: &Limits) -> Self {
        Self {
            entries: Vec::new(),
            left: limits.max_output_bytes.saturating_sub(2),
            count: if limits.max_blocks <= limits.max_cells {
                (limits.max_blocks, "max_blocks")
            } else {
                (limits.max_cells, "max_cells")
            },
            full: None,
        }
    }

    pub fn full(&self) -> bool {
        self.full.is_some()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn since(&mut self, first: usize) -> &mut [(u32, Value)] {
        &mut self.entries[first..]
    }

    /// A second attempt at a sheet must discard links of rows it did not keep.
    pub fn checkpoint(&self) -> impl Fn(&mut Self) + use<> {
        let (n, left, full) = (self.len(), self.left, self.full);
        move |catalog| {
            catalog.entries.truncate(n);
            catalog.left = left;
            catalog.full = full;
        }
    }

    pub fn add(&mut self, sheet: &str, (r, c): (u32, u32), text: &str, address: &str) {
        if self.full.is_some() || text.trim().is_empty() {
            return;
        }
        if self.entries.len() == self.count.0 {
            self.full = Some(self.count.1);
            return;
        }
        // Keep the size check ahead of allocating copies. A single link can cover a whole column.
        if address
            .len()
            .saturating_add(text.len())
            .saturating_add(sheet.len())
            > self.left
        {
            self.full = Some("max_output_bytes");
            return;
        }
        let mut item = json!({
            "sheet": sheet,
            "cell": super::spreadsheet::address(r,c),
            "text": marks::words(text),
            "address": address,
        });
        silent::clear_json(&mut item);
        // A table-local position, where present, takes at most three ten-digit indices.
        let size = serde_json::to_vec(&item).expect("a JSON value").len() + 72;
        let Some(left) = self.left.checked_sub(size) else {
            self.full = Some("max_output_bytes");
            return;
        };
        self.left = left;
        self.entries.push((c, item));
    }

    pub fn finish(&mut self, out: &mut Builder) {
        if !self.entries.is_empty() {
            let entries = std::mem::take(&mut self.entries)
                .into_iter()
                .map(|(_, v)| v);
            out.field("links", Value::Array(entries.collect()));
        }
        if let Some(limit) = self.full.take() {
            out.field("links_truncated", true);
            out.warn(format!("The list of worksheet links was cut at {limit}."));
        }
    }
}

struct Address {
    text: String,
    local: OnceCell<bool>,
}

impl Address {
    fn external(&self) -> bool {
        !*self.local.get_or_init(|| folders::local(&self.text))
    }
}

#[derive(Default)]
pub(super) struct Links {
    cells: HashMap<(u32, u32), usize>,
    /// Some can be [`local`](folders::local). To find out takes long, and most links of a table of
    /// statistics stand on amounts, which show no address.
    addresses: Vec<Address>,
}

impl Links {
    /// The links in the part of a worksheet behind its cells. Their addresses stand in the relations of the
    /// sheet. What cannot be read there gives no link.
    pub fn read(rest: &str, relations: &str) -> Self {
        let mut links = Self::default();
        if !names_links(rest) {
            return links;
        }
        let mut addresses = HashMap::new();
        elements(relations, "Relationship", |tag| {
            let [mode, id, address, kind] = values(tag, ["TargetMode", "Id", "Target", "Type"]);
            if mode.as_deref() == Some("External")
                && kind.is_none_or(|kind| kind.ends_with("/hyperlink"))
                && let (Some(id), Some(address)) = (id, address)
                && let Some(text) = target(&address)
            {
                // One relationship may be referenced by a whole sheet of cells.
                addresses.insert(id, links.addresses.len());
                links.addresses.push(Address {
                    text,
                    local: OnceCell::new(),
                });
            }
        });
        elements(rest, "hyperlink", |tag| {
            let [id, place, location] = values(tag, ["id", "ref", "location"]);
            let address = id.and_then(|id| addresses.get(&id));
            let area = place.and_then(|place| area(&place));
            if let (Some(area), Some(&link)) = (area, address) {
                let address = &links.addresses[link].text;
                match location.filter(|place| !place.is_empty()) {
                    Some(place) if !address.contains('#') => {
                        links.add(area, &format!("{address}#{place}"));
                    }
                    _ => links.cover(area, link),
                }
            }
        });
        links
    }

    /// Adds a link on an area of cells. A place in the workbook itself leads nowhere from its text, and so
    /// does a file on the computer of its author, whose folders often name a person.
    pub fn add(&mut self, area: Dimensions, address: &str) {
        let Some(address) = target(address) else {
            return;
        };
        self.addresses.push(Address {
            text: address,
            local: OnceCell::new(),
        });
        self.cover(area, self.addresses.len() - 1);
    }

    fn cover(&mut self, area: Dimensions, link: usize) {
        let ((top, left), (bottom, right)) = (area.start, area.end);
        let count = |from: u32, to: u32| u64::from(to.saturating_sub(from)) + 1;
        let cells = count(top, bottom) * count(left, right);
        let (bottom, right) = match cells > CELLS || cells + self.cells.len() as u64 > ALL {
            true => (top, left),
            false => (bottom, right),
        };
        for row in top..=bottom {
            for column in left..=right {
                match self.cells.entry((row, column)) {
                    Entry::Vacant(cell) => {
                        cell.insert(link);
                    }
                    // A link that shows stays under one that does not.
                    Entry::Occupied(mut cell) if self.addresses[link].external() => {
                        cell.insert(link);
                    }
                    Entry::Occupied(_) => {}
                }
            }
        }
    }

    /// Adds the link that a formula makes, `HYPERLINK("https://example.org", "words")`, where it names the
    /// address itself.
    pub fn formula(&mut self, cell: (u32, u32), formula: &str) {
        if let Some(address) = stated(formula) {
            let area = Dimensions {
                start: cell,
                end: cell,
            };
            self.add(area, &address);
        }
    }

    /// Gives the link of a cell to the one that shows its value.
    pub fn follow(&mut self, from: (u32, u32), to: (u32, u32)) {
        if let Some(&link) = self.cells.get(&from)
            && self.addresses[link].external()
        {
            self.cells.insert(to, link);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Only external destinations that are meaningful away from the author's computer.
    pub fn record(&self, catalog: &mut Catalog, sheet: &str, cell: (u32, u32), text: &str) {
        if self.cells.is_empty() {
            return;
        }
        if let Some(link) = self.cells.get(&cell).map(|&i| &self.addresses[i])
            && link.external()
            && let Some((scheme, rest)) = link.text.split_once(':')
            && !rest.is_empty()
            && !scheme.eq_ignore_ascii_case("file")
            && !scheme.contains(['/', '?', '#'])
        {
            catalog.add(sheet, cell, text, &link.text);
        }
    }

    /// The text of a cell with its link, in the first line of it, as no link reaches over the end of a line. An
    /// address says nothing beside a text that holds it.
    pub fn on(&self, cell: (u32, u32), text: String) -> String {
        let Some(link) = self.cells.get(&cell).map(|&link| &self.addresses[link]) else {
            return text;
        };
        let address = &link.text;
        // The writer of a table takes the address off an amount.
        if is_amount(&marks::words(&text), false) {
            return text;
        }
        let start = text.len() - text.trim_start().len();
        let words = text[start..].lines().next().unwrap_or_default().trim_end();
        let end = start + words.len();
        let shown = || evident(words, 0..words.len(), address) || holds(&text, address);
        if words.is_empty() || shown() || !link.external() {
            return text;
        }
        let mut out = String::with_capacity(text.len() + address.len() + 16);
        out.push_str(&text[..start]);
        marks::put(&mut out, "[");
        out.push_str(words);
        marks::put(&mut out, &format!("]({})", marks::address(address)));
        out.push_str(&text[end..]);
        out
    }
}

/// Whether a text names an address itself, whichever way it begins: `https://`, `http://` or `www.`
fn holds(text: &str, address: &str) -> bool {
    let bare = address.split_once("://").map_or(address, |(_, rest)| rest);
    let bare = bare.strip_prefix("www.").unwrap_or(bare);
    let bare = bare.strip_suffix('/').unwrap_or(bare);
    let ends = |at: usize| {
        let rest = text[at + bare.len()..].trim_start_matches('/');
        rest.chars()
            .next()
            .is_none_or(|sign| sign.is_whitespace() || ",;)>\"'".contains(sign))
    };
    // Most cells are shorter than their address, and to get ready for a search takes longer than that.
    (1..=text.len()).contains(&bare.len())
        && address.contains("://")
        && text.match_indices(bare).any(|(at, _)| ends(at))
}

/// Whether the part of a worksheet behind its cells has links
pub(super) fn names_links(rest: &str) -> bool {
    let word = b"hyperlink";
    memchr::memmem::find_iter(rest.as_bytes(), word).any(|i| {
        rest.as_bytes()
            .get(i + word.len())
            .is_some_and(u8::is_ascii_whitespace)
    })
}

/// Gives each element of this name in a piece of XML, up to a place that cannot be read.
fn elements(xml: &str, name: &str, mut give: impl FnMut(&BytesStart<'_>)) {
    let mut xml = Reader::from_str(xml);
    // The piece begins behind the start of the elements around it.
    xml.config_mut().allow_unmatched_ends = true;
    loop {
        match xml.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) if tag.local_name().as_ref() == name => {
                give(&tag);
            }
            Ok(Event::Eof) | Err(_) => return,
            _ => (),
        }
    }
}

/// The values of attributes by their names without a prefix, the first one of each name. A sheet can have
/// tens of thousands of links, so the attributes of a tag are read once for all names.
fn values<const N: usize>(tag: &BytesStart<'_>, names: [&str; N]) -> [Option<String>; N] {
    let mut found = [const { None::<Option<String>> }; N];
    for attribute in tag.attributes().flatten() {
        let own = attribute.key.local_name();
        let at = names.iter().position(|name| own.as_ref() == *name);
        if let Some(value @ None) = at.map(|at| &mut found[at]) {
            let text = quick_xml::escape::unescape(&attribute.value).ok();
            *value = Some(text.map(Cow::into_owned));
        }
    }
    found.map(Option::flatten)
}

/// The address in a formula that begins with it as a text of its own
fn stated(formula: &str) -> Option<String> {
    const NAME: &str = "HYPERLINK(";
    let formula = formula.trim_start_matches(['=', '+', ' ']);
    let name = formula.get(..NAME.len())?;
    let rest = formula[NAME.len()..].trim_start().strip_prefix('"')?;
    if !name.eq_ignore_ascii_case(NAME) {
        return None;
    }
    let mut address = String::new();
    let mut signs = rest.chars().peekable();
    while let Some(sign) = signs.next() {
        if sign != '"' {
            address.push(sign);
        } else if signs.next_if_eq(&'"').is_some() {
            address.push('"');
        } else {
            let next = signs.find(|sign| !sign.is_whitespace());
            return next
                .is_none_or(|sign| matches!(sign, ',' | ';' | ')'))
                .then_some(address);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_states_its_address() {
        for (formula, address) in [
            (
                r#"HYPERLINK("https://a.org/x","words")"#,
                Some("https://a.org/x"),
            ),
            (
                r#"=hyperlink( "https://a.org/x" )"#,
                Some("https://a.org/x"),
            ),
            (
                r#"HYPERLINK("https://a.org/""q""";B2)"#,
                Some(r#"https://a.org/"q""#),
            ),
            // Only a calculation knows these.
            (r#"HYPERLINK("https://a.org/"&A1,"words")"#, None),
            (r#"HYPERLINK(A1,"words")"#, None),
            (r#"IF(A1,HYPERLINK("https://a.org"),"")"#, None),
            (r#"HYPERLINK("https://a.org"#, None),
            ("HYPERLINKS(1)", None),
            ("ÄÖÜÄÖÜ(1)", None),
        ] {
            assert_eq!(stated(formula).as_deref(), address, "{formula}");
        }
    }

    #[test]
    fn a_local_link_never_shows_and_an_amount_has_none() {
        let area = |row| Dimensions {
            start: (row, 1),
            end: (row, 1),
        };
        let shown = |links: &Links, row, text: &str| links.on((row, 1), text.into());
        let has = |links: &Links, row| shown(links, row, "Bolt").contains("](https://a.org/x)");
        let mut links = Links::default();
        links.add(area(1), "https://a.org/x");
        for local in [
            r"C:\Users\jane\list.xls",
            "https://firm-my.sharepoint.com/personal/jane_doe/list.xls",
        ] {
            // Neither over a link that shows nor alone, nor from a cell that is covered
            links.add(area(1), local);
            links.add(area(2), local);
            links.follow((2, 1), (1, 1));
            links.follow((2, 1), (3, 1));
            assert!(has(&links, 1), "{local}");
            assert_eq!([2, 3].map(|row| shown(&links, row, "Bolt")), ["Bolt"; 2]);
        }
        links.add(area(2), "https://a.org/x");
        assert!(has(&links, 2));
        for amount in ["1,234", " -5 % ", "–", "12.5"] {
            assert_eq!(shown(&links, 1, amount), amount);
        }
        for text in ["2024", "007", "12 bolts"] {
            assert_ne!(shown(&links, 1, text), text);
        }
    }

    #[test]
    fn a_link_over_whole_columns_stands_at_its_first_cell() {
        let area = |end| Dimensions { start: (1, 1), end };
        let mut links = Links::default();
        links.add(area((1_048_575, 3)), "https://a.org/all");
        links.add(area((0, 0)), "#Sheet2!A1");
        assert_eq!(links.cells.len(), 1);
        links.add(area((3, 2)), "https://a.org/some");
        assert_eq!(links.cells.len(), 6);
        let shown = |cell, text: &str| marks::words(&links.on(cell, text.into())).into_owned();
        assert_eq!(shown((3, 2), "a"), "a");
        assert!(links.on((3, 2), " a \nb".into()).contains("a.org/some"));
        assert_eq!(links.on((3, 3), "a".into()), "a");
        // The address stands in the text already.
        for text in [
            "https://a.org/some/",
            "http://a.org/some",
            "Some (www.a.org/some), and",
            "a.org/some",
        ] {
            assert_eq!(links.on((1, 1), text.into()), text);
        }
        for text in ["https://a.org/some/more", "a.org", "http://b.org/some"] {
            assert!(
                links
                    .on((1, 1), text.into())
                    .contains("](https://a.org/some)"),
                "{text}"
            );
        }
    }
}
