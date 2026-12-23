//! The links on the cells of a worksheet. In the text of a workbook they have the form that links have in
//! the tables of other files, `[the words](address)`. What names the columns or tells tables apart reads
//! the words alone, and so do passages and the words for a search.
use super::{
    folders,
    office::{evident, target},
    spreadsheet::area,
};
use calamine::Dimensions;
use doctwill_core::marks;
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::collections::HashMap;

/// A link can cover whole columns. One over more cells than that stands at the first of them alone.
const CELLS: u64 = 10_000;

/// What the links of a sheet may cover together
const ALL: u64 = 1_000_000;

#[derive(Default)]
pub(super) struct Links {
    cells: HashMap<(u32, u32), usize>,
    addresses: Vec<String>,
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
            let outside = value(tag, "TargetMode").is_some_and(|mode| mode == "External");
            if let (true, Some(id), Some(address)) =
                (outside, value(tag, "Id"), value(tag, "Target"))
            {
                addresses.insert(id, address);
            }
        });
        elements(rest, "hyperlink", |tag| {
            let address = value(tag, "id").and_then(|id| addresses.get(&id));
            let area = value(tag, "ref").and_then(|place| area(&place));
            if let (Some(area), Some(address)) = (area, address) {
                match value(tag, "location").filter(|place| !place.is_empty()) {
                    Some(place) if !address.contains('#') => {
                        links.add(area, &format!("{address}#{place}"));
                    }
                    _ => links.add(area, address),
                }
            }
        });
        links
    }

    /// Adds a link on an area of cells. A place in the workbook itself leads nowhere from its text, and so
    /// does a file on the computer of its author, whose folders often name a person.
    pub fn add(&mut self, area: Dimensions, address: &str) {
        let Some(address) = target(address).filter(|address| !folders::local(address)) else {
            return;
        };
        let ((top, left), (bottom, right)) = (area.start, area.end);
        let count = |from: u32, to: u32| u64::from(to.saturating_sub(from)) + 1;
        let cells = count(top, bottom) * count(left, right);
        let (bottom, right) = match cells > CELLS || cells + self.cells.len() as u64 > ALL {
            true => (top, left),
            false => (bottom, right),
        };
        let link = self.addresses.len();
        self.addresses.push(address);
        for row in top..=bottom {
            self.cells
                .extend((left..=right).map(|column| ((row, column), link)));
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
        if let Some(&link) = self.cells.get(&from) {
            self.cells.insert(to, link);
        }
    }

    /// The text of a cell with its link, in the first line of it, as no link reaches over the end of a line. An
    /// address says nothing beside a text that holds it.
    pub fn on(&self, cell: (u32, u32), text: String) -> String {
        let Some(address) = self.cells.get(&cell).map(|&link| &self.addresses[link]) else {
            return text;
        };
        let start = text.len() - text.trim_start().len();
        let words = text[start..].lines().next().unwrap_or_default().trim_end();
        let end = start + words.len();
        if words.is_empty() || evident(words, 0..words.len(), address) || holds(&text, address) {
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
    address.contains("://") && !bare.is_empty() && text.match_indices(bare).any(|(at, _)| ends(at))
}

/// Whether the part of a worksheet behind its cells has links
pub(super) fn names_links(rest: &str) -> bool {
    memchr::memmem::find(rest.as_bytes(), b"hyperlink ").is_some()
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

/// The value of an attribute by its name without a prefix
fn value(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    let mut attributes = tag.attributes().flatten();
    let found = attributes.find(|attribute| attribute.key.local_name().as_ref() == name)?;
    let text = quick_xml::escape::unescape(&found.value).ok()?;
    Some(text.into_owned())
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
