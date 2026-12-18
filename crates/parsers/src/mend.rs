//! Worksheets with single cells that cannot be read.
//!
//! The reader of the cells stops at a cell whose address, type or value is none, and with it the
//! whole workbook. Some it takes for others without a word, as the place of a shared text that is
//! no number for the first text. Here such a cell costs that cell, and a formula that cannot be
//! read costs that formula: the workbook is read again from a copy without them, and a warning
//! counts them. Excel repairs such a file in the same way. Only a workbook that could not be read,
//! or where [`scan`](crate::visibility::scan) saw such a value, is looked through, so the others
//! take no time here.
use crate::{
    sheet_media::links,
    spreadsheet::position,
    visibility::{Hidden, digits, plain, rewrite},
};
use doctwill_core::{Result, invalid};
use quick_xml::{
    Reader,
    escape::{escape, unescape},
    events::{BytesStart, Event},
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    io::{BufReader, Cursor},
    ops::Range,
};
use zip::ZipArchive;

/// The attribute of a tag, if it has one.
fn value<'a>(tag: &'a BytesStart<'_>, key: &str) -> Result<Option<Cow<'a, str>>> {
    let found = tag.try_get_attribute(key).map_err(invalid)?;
    Ok(found.map(|attribute| attribute.value))
}

/// Whether a formula names the group that it belongs to and its area, where it has them.
fn formula(tag: &BytesStart<'_>) -> Result<bool> {
    let kind = value(tag, "t")?;
    let grouped = matches!(kind.as_deref(), Some("shared" | "array"));
    let place = value(tag, "ref")?.is_none_or(|place| plain(&place));
    let group = value(tag, "si")?.is_some_and(|group| digits(&group));
    Ok(!grouped || place && (group || kind.as_deref() != Some("shared")))
}

/// Whether the stored value of a cell is one of its type. `strings` is the number of shared texts.
/// This takes what the reader of the cells takes, and no more.
fn fits(kind: Option<&str>, text: &str, strings: usize) -> bool {
    let word = text.trim_ascii();
    let number = word.parse().map(f64::is_finite);
    match kind {
        Some("s" | "n") if text.is_empty() => true,
        Some("s") => digits(word) && word.parse().is_ok_and(|index: usize| index < strings),
        Some("n") => number == Ok(true),
        Some("b") => ["", "0", "1", "true", "false"].contains(&&*text.trim().to_ascii_lowercase()),
        // Without a type, what is no number is a text.
        None => number != Ok(false),
        Some("str" | "inlineStr" | "is" | "e" | "d") => true,
        Some(_) => false,
    }
}

/// The text of a value that is written in several pieces, such as `<![CDATA[5]]>`. Nothing when
/// other elements stand in it.
fn joined(pieces: &str) -> Option<String> {
    let mut xml = Reader::from_str(pieces);
    let mut text = String::new();
    loop {
        match xml.read_event().ok()? {
            Event::Text(piece) => text += &piece.xml10_content(),
            Event::CData(piece) => text += &piece.xml10_content(),
            Event::GeneralRef(name) => {
                text += &unescape(&format!("&{};", name.xml10_content())).ok()?;
            }
            Event::Comment(_) | Event::PI(_) => (),
            Event::Eof => return Some(text),
            _ => return None,
        }
    }
}

/// Whether this is the number of a row.
fn numbered(row: &str) -> bool {
    digits(row) && row.parse().is_ok_and(|row| (1..=1_048_576).contains(&row))
}

/// Pieces of a part in ascending order, with what stands in their place.
type Edits = Vec<(Range<usize>, Cow<'static, str>)>;

struct Damage<'a> {
    xml: Reader<&'a [u8]>,
    /// The number of shared texts.
    strings: usize,
    cuts: Edits,
    /// The cells and formulas that the cuts cost.
    lost: usize,
}

impl Damage<'_> {
    fn at(&self) -> usize {
        self.xml.buffer_position() as usize
    }

    fn cut(&mut self, start: usize, instead: &'static str) {
        self.cuts.push((start..self.at(), instead.into()));
    }

    /// Goes through what a cell of this type holds, up to its end. Tells whether its value can be
    /// read, and whether there is one or a formula.
    fn cell(&mut self, kind: Option<&str>) -> Result<(bool, bool)> {
        let (mut readable, mut holds, mut valued) = (true, false, false);
        let inline = matches!(kind, Some("inlineStr" | "is"));
        loop {
            let start = self.at();
            let event = self.xml.read_event().map_err(invalid)?;
            let (part, empty) = match event {
                Event::Start(part) => (part, false),
                Event::Empty(part) => (part, true),
                Event::End(end) if end.local_name().as_ref() == "c" => {
                    return Ok((readable, holds));
                }
                Event::Eof => return Err(invalid("a cell without an end")),
                _ => continue,
            };
            let inner = self.at();
            let text = match empty {
                true => None,
                false => Some(self.xml.read_text(part.name()).map_err(invalid)?),
            };
            let text = text.as_deref().unwrap_or_default();
            match part.local_name().as_ref() {
                // Behind the value, a formula takes the value away.
                "f" if valued || !formula(&part)? => {
                    self.cut(start, "");
                    self.lost += 1;
                }
                // The text stands in an element of its own, and a value only repeats it.
                "v" if inline && valued => self.cut(start, ""),
                "v" if !inline => {
                    let words = matches!(kind, Some("str" | "e" | "d"));
                    let pieces = text.contains('<') || !words && text.contains('&');
                    let whole = match pieces {
                        true => joined(text),
                        false => Some(text.to_owned()),
                    };
                    let whole = whole.filter(|whole| !valued && fits(kind, whole, self.strings));
                    if let Some(whole) = whole.as_ref().filter(|_| pieces) {
                        let whole = escape(whole.as_str()).into_owned();
                        self.cuts.push((inner..inner + text.len(), whole.into()));
                    }
                    readable &= whole.is_some();
                    holds |= !text.trim().is_empty();
                    valued |= !text.is_empty();
                }
                "v" => (),
                "is" => {
                    readable &= !valued;
                    (holds, valued) = (true, true);
                }
                "f" => holds = true,
                // What later versions add to a cell is not part of its value.
                _ => self.cut(start, ""),
            }
        }
    }

    fn sheet(&mut self) -> Result<()> {
        loop {
            let start = self.at();
            let (tag, empty) = match self.xml.read_event().map_err(invalid)? {
                Event::Start(tag) => (tag, false),
                Event::Empty(tag) => (tag, true),
                Event::End(tag) if tag.local_name().as_ref() == "sheetData" => return Ok(()),
                Event::Eof => return Ok(()),
                _ => continue,
            };
            match tag.local_name().as_ref() {
                // A row without a number follows the one above it. Its cells say where they stand.
                "row" if value(&tag, "r")?.is_some_and(|row| !numbered(&row)) => {
                    // The name stays as it is, for its end repeats it.
                    let name = start + 1 + tag.name().as_ref().len();
                    self.cut(name, if empty { "/>" } else { ">" });
                }
                "c" => {
                    let placed = value(&tag, "r")?.is_none_or(|place| {
                        place.bytes().all(|b| b.is_ascii_alphanumeric())
                            && position(&place).is_some()
                    });
                    // The format can be one that shows nothing.
                    let styled = value(&tag, "s")?.is_none_or(|style| digits(&style));
                    let kind = value(&tag, "t")?;
                    let (before, lost) = (self.cuts.len(), self.lost);
                    let (readable, holds) = match empty {
                        true => (true, false),
                        false => self.cell(kind.as_deref())?,
                    };
                    if !(placed && styled && readable) {
                        self.cuts.truncate(before);
                        self.cut(start, "");
                        self.lost = lost + usize::from(holds || self.lost > lost);
                    }
                }
                _ => (),
            }
        }
    }
}

/// What has to go from a worksheet so that it can be read, and the number of cells and formulas
/// that this costs.
fn damage(xml: &str, strings: usize) -> Result<(Edits, usize)> {
    let mut damage = Damage {
        xml: Reader::from_str(xml),
        strings,
        cuts: Vec::new(),
        lost: 0,
    };
    damage.sheet()?;
    Ok((damage.cuts, damage.lost))
}

/// The number of shared texts.
fn strings(zip: &mut ZipArchive<Cursor<&[u8]>>) -> Result<usize> {
    let parts = links(zip, "xl/workbook.xml", "sharedStrings")?;
    let Some(part) = parts.into_values().next() else {
        return Ok(0);
    };
    let part = zip.by_name(&part).map_err(invalid)?;
    let size = part.size();
    let mut xml = Reader::from_reader(BufReader::new(std::io::Read::take(part, size)));
    let (mut buffer, mut count) = (Vec::new(), 0);
    loop {
        match xml.read_event_into(&mut buffer).map_err(invalid)? {
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "si" => {
                count += 1;
            }
            Event::Eof => return Ok(count),
            _ => (),
        }
        buffer.clear();
    }
}

/// A copy of a workbook, and how many cells and formulas each of its visible sheets loses in it.
pub(super) type Mended = (Vec<u8>, BTreeMap<String, usize>);

/// A workbook without the cells and formulas that cannot be read. Nothing when all of them can.
pub(super) fn mend(bytes: &[u8], sheets: &HashMap<String, Hidden>) -> Result<Option<Mended>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
    let strings = strings(&mut zip)?;
    // A sheet that does not say what it hides is not read at all.
    let clear = sheets.iter().filter(|(_, hidden)| !hidden.unclear);
    let names: HashMap<_, _> = clear.map(|(name, own)| (&*own.part, name)).collect();
    let parts = names.keys().map(|&part| part.to_owned()).collect();
    let (mut lost, mut changed) = (BTreeMap::new(), false);
    let copy = rewrite(zip, None, &parts, |part, xml| {
        let (cuts, count) = damage(&xml, strings)?;
        if count > 0 {
            lost.insert(names[part].clone(), count);
        }
        if cuts.is_empty() {
            return Ok(xml);
        }
        changed = true;
        let mut rest = String::with_capacity(xml.len());
        let mut from = 0;
        for (span, instead) in cuts {
            rest.push_str(&xml[from..span.start]);
            rest.push_str(&instead);
            from = span.end;
        }
        rest.push_str(&xml[from..]);
        Ok(rest)
    })?;
    Ok(changed.then_some((copy, lost)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mended(cells: &str) -> (String, usize) {
        let head = "<worksheet><sheetData>";
        let xml = format!("{head}{cells}</sheetData><mergeCells/></worksheet>");
        let (cuts, lost) = damage(&xml, 2).unwrap();
        let mut rest = xml.clone();
        for (span, instead) in cuts.into_iter().rev() {
            rest.replace_range(span, &instead);
        }
        let end = rest.find("</sheetData>").unwrap();
        (rest[head.len()..end].to_owned(), lost)
    }

    #[test]
    fn a_cell_that_cannot_be_read_costs_that_cell() {
        let good = r#"<c r="B1"><v>5</v></c>"#;
        for bad in [
            r#"<c r="A1" t="s"><v>2</v></c>"#,
            r#"<c r="A1" t="s"><v>-1</v></c>"#,
            r#"<c r="A1" t="s"><v>+1</v></c>"#,
            r#"<c r="A1" t="s"><v>1.0</v></c>"#,
            r#"<c r="A1" t="s"><v>99999999999999999999999</v></c>"#,
            r#"<c r="A1" t="n"><v>1.5e400</v></c>"#,
            r#"<c r="A1"><v>-inf</v></c>"#,
            r#"<c r="A1"><v>NaN</v></c>"#,
            r#"<c r="A1" s="x"><v>2</v></c>"#,
            r#"<c r="A1" s=""><v>2</v></c>"#,
            r#"<c r="A1"><v>1</v><v>2</v></c>"#,
            r#"<c r="A1"><v>1<b/></v></c>"#,
            r#"<c r="$A$1"><v>2</v></c>"#,
            r#"<c r="A1" t="n"><v>three</v></c>"#,
            r#"<c r="A1" t="b"><v>2</v></c>"#,
            r#"<c r="A1" t="z"><v>2</v></c>"#,
            r#"<c r="XFE1"><v>2</v></c>"#,
            r#"<c r="A0"><f>B1</f></c>"#,
            r#"<c r="?"><f t="shared">B1</f><v>2</v></c>"#,
        ] {
            let row = format!(r#"<row r="1">{bad}{good}</row>"#);
            let (rest, lost) = mended(&row);
            assert_eq!(
                (rest.as_str(), lost),
                (&*format!(r#"<row r="1">{good}</row>"#), 1)
            );
        }
    }

    #[test]
    fn what_can_be_read_stays() {
        let row = r#"<row><c t="s"><v> 1 </v></c><c r="B1"><v>three</v></c><c t="n"><v/></c>
            <c t="b"><v>TRUE</v></c><c t="str"><f>A1</f><v>x</v></c><c t="e"><v>#NEW!</v></c>
            <c t="inlineStr"><is><t>y</t></is></c><c t="d"><v>2026-12-16</v></c><c s="9"/>
            <c s="0"><v>-4.4E-2</v></c><c t="str"><v>a &amp; b</v></c><c t="n"><v>1e300</v></c>
            <c t="inlineStr"><v>y</v><is><t>y</t></is></c><c><v>1,5</v></c>
            <c><f t="shared" si="0"/></c><c><f t="array" ref="C1:B2">A1</f></c></row>"#;
        assert_eq!(mended(row), (row.to_owned(), 0));
    }

    #[test]
    fn only_the_part_that_cannot_be_read_goes() {
        let cases = [
            // A formula without its group, or with an area that is none, leaves the value.
            (
                r#"<c><f t="shared">A1</f><v>5</v></c>"#,
                r#"<c><v>5</v></c>"#,
                1,
            ),
            (r#"<c><f t="shared"/><v>5</v></c>"#, r#"<c><v>5</v></c>"#, 1),
            (r#"<c><f t="array" ref="A:B">1</f></c>"#, "<c></c>", 1),
            // What a later version adds to a cell costs nothing.
            (
                r#"<c><v>5</v><extLst><ext/></extLst></c>"#,
                r#"<c><v>5</v></c>"#,
                0,
            ),
            (
                r#"<c r="?"/><c r="A1"><v>5</v></c>"#,
                r#"<c r="A1"><v>5</v></c>"#,
                0,
            ),
            // A value in pieces is one value.
            (
                r#"<c t="str"><v><![CDATA[A & B]]><!-- so --> &lt;</v></c>"#,
                r#"<c t="str"><v>A &amp; B &lt;</v></c>"#,
                0,
            ),
            (r#"<c><v>1<!-- -->5&#46;5</v></c>"#, "<c><v>15.5</v></c>", 0),
            (
                r#"<c t="s"><v><![CDATA[1]]></v></c>"#,
                r#"<c t="s"><v>1</v></c>"#,
                0,
            ),
            // The reader of the cells loses a value that something follows.
            (r#"<c><v>5</v><f>A1</f></c>"#, "<c><v>5</v></c>", 1),
            (
                r#"<c t="inlineStr"><is><t>y</t></is><v>y</v></c>"#,
                r#"<c t="inlineStr"><is><t>y</t></is></c>"#,
                0,
            ),
            // Spaces are no value.
            (r#"<c t="n"><v> </v></c>"#, "", 0),
            (r#"<c t="s"><v> </v></c>"#, "", 0),
            // A row says where it stands, and so do its cells.
            (
                r#"<x:row r="one" ht="9"><c r="A1"/></x:row>"#,
                r#"<x:row><c r="A1"/></x:row>"#,
                0,
            ),
            (r#"<row r="-1"/><row r="2"/>"#, r#"<row/><row r="2"/>"#, 0),
            (r#"<row r="0"/><row r="2000000"/>"#, "<row/><row/>", 0),
        ];
        for (cells, rest, lost) in cases {
            assert_eq!(mended(cells), (rest.to_owned(), lost), "{cells}");
        }
    }

    #[test]
    fn nothing_odd_is_left_in_the_copy() {
        for cell in [
            r#"<c t="s"><v>x</v></c>"#,
            r#"<c t="s"><v> </v></c>"#,
            r#"<c t="s"><v><![CDATA[1]]></v></c>"#,
            r#"<c t="str"><v>one<![CDATA[ & two]]></v></c>"#,
            r#"<c><v>1<!-- -->5</v></c>"#,
            r#"<c t="b"><v><x/>1</v></c>"#,
            r#"<c><v>5</v><f>A1</f></c>"#,
            r#"<c><v>5</v><v/></c>"#,
            r#"<c t="inlineStr"><is><t>y</t></is><v>y</v></c>"#,
            r#"<c s="x"><f>A1</f></c>"#,
        ] {
            let odd = |cell: &str| {
                let xml = format!("<sheetData>{cell}</sheetData>");
                crate::visibility::scan(xml.as_bytes()).unwrap().odd
            };
            let (rest, _) = mended(cell);
            assert!(odd(cell) && !odd(&rest), "{cell} {rest}");
        }
    }

    #[test]
    fn xml_that_is_none_is_refused() {
        for cells in ["<c><v>5</c>", "<c>", "<row r=1/>"] {
            assert!(
                damage(&format!("<sheetData>{cells}"), 0).is_err(),
                "{cells}"
            );
        }
    }
}
