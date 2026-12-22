//! Pull-based worksheet XML reader used by the typed workbook interface.
//! Payload, style, formula and cell reference are read in one pass.
use doctwill_core::{
    Error, Result, invalid,
    scripts::{self, Script},
};
use quick_xml::{
    NsReader,
    escape::unescape,
    events::{BytesStart, Event},
};
use std::{
    collections::HashMap,
    io::{BufReader, Read},
};

pub type RawCell = (
    u32,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);
pub type RawRow = (u32, bool, Vec<RawCell>);
pub type Note = (String, HashMap<String, String>);

pub struct Worksheet<R: Read> {
    xml: NsReader<BufReader<R>>,
    buf: Vec<u8>,
    max_columns: usize,
    max_value: usize,
    number: u32,
    in_sheet: bool,
    depth: usize,
    root: bool,
    pub notes: Vec<Note>,
}

fn attr(tag: &BytesStart<'_>, name: &str) -> Result<Option<String>> {
    tag.try_get_attribute(name)
        .map_err(invalid)?
        .map(|a| unescape(&a.value).map(|s| s.into_owned()).map_err(invalid))
        .transpose()
}

fn column(reference: &str, row: u32) -> Result<u32> {
    let i = reference
        .find(|c: char| c.is_ascii_digit())
        .ok_or_else(|| invalid("invalid cell address"))?;
    if i == 0 || i > 3 || reference[i..].parse::<u32>() != Ok(row) {
        return Err(invalid("cell reference does not match row"));
    }
    let mut value = 0;
    for b in reference[..i].bytes() {
        if !b.is_ascii_alphabetic() {
            return Err(invalid("invalid cell column"));
        }
        value = value * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1);
    }
    Ok(value)
}

fn push(dst: &mut Option<String>, value: &str, limit: usize) -> Result<()> {
    let text = dst.get_or_insert_with(String::new);
    if text.len().saturating_add(value.len()) > limit {
        return Err(Error::Limit("max_value_bytes", limit));
    }
    text.push_str(value);
    Ok(())
}

impl<R: Read> Worksheet<R> {
    pub fn new(reader: R, max_columns: usize, max_value: usize) -> Self {
        let mut xml = NsReader::from_reader(BufReader::with_capacity(65536, reader));
        xml.config_mut().expand_empty_elements = true;
        Self {
            xml,
            buf: Vec::new(),
            max_columns,
            max_value,
            number: 0,
            in_sheet: false,
            depth: 0,
            root: false,
            notes: Vec::new(),
        }
    }
    pub fn reader(&mut self) -> &mut R {
        self.xml.get_mut().get_mut()
    }

    pub fn next_row(&mut self) -> Result<Option<RawRow>> {
        let mut row = None;
        let mut hidden = false;
        let mut last = 0u32;
        let mut current: Option<RawCell> = None;
        let mut phonetic = false;
        let mut sink = None;
        // How the run of rich text at hand is set, and whether the cell has one with such a look.
        let mut script = None;
        let mut marked = false;
        loop {
            self.buf.clear();
            let event = self.xml.read_event_into(&mut self.buf).map_err(invalid)?;
            if event.len() > 4 << 20 && !matches!(event, Event::Text(_) | Event::CData(_)) {
                return Err(invalid("oversized worksheet XML token"));
            }
            match event {
                Event::DocType(_) => {
                    return Err(invalid("worksheet document types are not allowed"));
                }
                Event::Start(tag) => {
                    self.depth += 1;
                    if self.depth > 64 {
                        return Err(invalid("worksheet nesting too deep"));
                    }
                    if self.depth == 1 {
                        if self.root {
                            return Err(invalid("multiple XML roots"));
                        }
                        self.root = true;
                    }
                    match tag.local_name().as_ref() {
                        "sheetData" => self.in_sheet = true,
                        "row" if self.in_sheet => {
                            if row.is_some() {
                                return Err(invalid("nested rows"));
                            }
                            let n = attr(&tag, "r")?
                                .map(|r| r.parse::<u32>())
                                .transpose()
                                .map_err(invalid)?
                                .unwrap_or(self.number + 1);
                            if n <= self.number || n > 1048576 {
                                return Err(invalid("invalid worksheet row number"));
                            }
                            self.number = n;
                            row = Some(Vec::new());
                            hidden = crate::visibility::Line::of(&tag)?.closed;
                        }
                        "c" if row.is_some() => {
                            if current.is_some() {
                                return Err(invalid("nested cells"));
                            }
                            let c = match tag.try_get_attribute("r").map_err(invalid)? {
                                Some(r) => column(&r.value, self.number)?,
                                None => last + 1,
                            };
                            if c > 16384 {
                                return Err(invalid("cell past XFD"));
                            }
                            last = last.max(c);
                            (script, marked) = (None, false);
                            let mut ty = attr(&tag, "t")?;
                            if ty.as_deref() == Some("e")
                                && let Some(vm) = attr(&tag, "vm")?
                            {
                                ty = Some(format!("vm{vm}"));
                            }
                            current = Some((c, ty, attr(&tag, "s")?, None, None));
                        }
                        "rPh" => phonetic = true,
                        "r" => script = None,
                        "vertAlign" if current.is_some() => {
                            script = attr(&tag, "val")?.as_deref().and_then(Script::named);
                        }
                        "t" | "v" | "f" if !phonetic && current.is_some() => {
                            let formula = tag.local_name().as_ref() == "f";
                            sink = Some(formula);
                            let cell = current.as_mut().unwrap();
                            if formula {
                                cell.4 = Some(String::new());
                            } else {
                                let text = cell.3.get_or_insert_with(String::new);
                                text.extend(script.map(|script| script.marks()[0]));
                                marked |= script.is_some();
                            }
                        }
                        name @ ("mergeCell" | "hyperlink" | "col" | "drawing")
                            if !self.in_sheet =>
                        {
                            let mut attrs = HashMap::new();
                            for a in tag.attributes() {
                                let a = a.map_err(invalid)?;
                                let key = if a.key.local_name().as_ref() == "id" {
                                    let (uri, _) = self.xml.resolver().resolve_attribute(a.key);
                                    if !crate::office::names::link_id(uri) {
                                        continue;
                                    }
                                    "r:id"
                                } else {
                                    a.key.0
                                };
                                attrs.insert(
                                    key.to_owned(),
                                    unescape(&a.value).map_err(invalid)?.into_owned(),
                                );
                            }
                            self.notes.push((name.to_owned(), attrs));
                            if self.notes.len() >= 256 {
                                return Ok(Some((0, false, vec![])));
                            }
                        }
                        _ => (),
                    }
                }
                Event::End(tag) => {
                    self.depth = self
                        .depth
                        .checked_sub(1)
                        .ok_or_else(|| invalid("unmatched worksheet element"))?;
                    match tag.local_name().as_ref() {
                        "t" | "v" | "f" => {
                            if sink.take() == Some(false)
                                && let Some(cell) = current.as_mut()
                                && let Some(text) = &mut cell.3
                            {
                                text.extend(script.map(|script| script.marks()[1]));
                            }
                        }
                        "rPh" => phonetic = false,
                        "c" => {
                            if let (Some(mut cell), Some(cells)) = (current.take(), row.as_mut())
                                && (cell.3.is_some() || cell.4.is_some())
                            {
                                if cells.len() >= self.max_columns {
                                    return Err(Error::Limit("max_columns", self.max_columns));
                                }
                                if marked {
                                    cell.3 = cell.3.map(|text| scripts::plain(&text).into_owned());
                                }
                                cells.push(cell);
                            }
                        }
                        "row" if row.is_some() => {
                            let mut cells = row.take().unwrap();
                            if !cells.is_sorted_by_key(|x| x.0) {
                                cells.sort_unstable_by_key(|x| x.0);
                            }
                            if cells.windows(2).any(|pair| pair[0].0 == pair[1].0) {
                                return Err(invalid("duplicate cell"));
                            }
                            return Ok(Some((self.number, hidden, cells)));
                        }
                        "sheetData" => self.in_sheet = false,
                        _ => (),
                    }
                }
                Event::Eof => {
                    if self.depth != 0 || !self.root {
                        return Err(invalid("incomplete worksheet XML"));
                    }
                    return Ok(None);
                }
                _ => {
                    if let (Some(formula), Some(cell)) = (sink, current.as_mut()) {
                        let dst = if formula { &mut cell.4 } else { &mut cell.3 };
                        match event {
                            Event::Text(t) => push(dst, &t.xml10_content(), self.max_value)?,
                            Event::CData(t) => push(dst, &t.xml10_content(), self.max_value)?,
                            Event::GeneralRef(e) => push(
                                dst,
                                &unescape(&format!("&{};", e.xml10_content())).map_err(invalid)?,
                                self.max_value,
                            )?,
                            _ => (),
                        }
                    }
                }
            }
        }
    }
}
