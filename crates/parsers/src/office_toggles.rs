//! Bold and italic in a DOCX style are switches (ECMA-376 §17.7.3).
//! A true value reverses the inherited setting and a false one leaves it
//! alone. Direct formatting on a run specifies the result.
//! Where the shared reader's last-value-wins rule differs, give that run
//! the missing direct setting before the reader opens the part.
use super::{
    numbering::{attribute, children, is_on, next, reader, setting, skip},
    package::{self, Edits},
    xml::Tags,
};
use doctwill_core::{Error, Result};
use memchr::memmem;
use quick_xml::events::Event;
use std::collections::HashMap;

const BOLD: u8 = 1;
const ITALIC: u8 = 2;

#[derive(Clone, Copy, Default)]
struct Flags {
    /// The switches reversed an odd number of times.
    flipped: u8,
    /// The last value stated for each switch and which ones were stated.
    last: u8,
    stated: u8,
}

impl Flags {
    fn read(tags: &mut Tags<'_>) -> Option<Self> {
        let mut flags = Self::default();
        children(tags, |tags, tag, empty| {
            let bit = match tag.local_name().as_ref() {
                "b" => BOLD,
                "i" => ITALIC,
                _ => return skip(tags, tag, empty),
            };
            flags.stated |= bit;
            if is_on(setting(tag).as_deref()) {
                flags.last |= bit;
            } else {
                flags.last &= !bit;
            }
            skip(tags, tag, empty)
        })?;
        flags.flipped = flags.last;
        Some(flags)
    }

    fn over(self, base: Self) -> Self {
        Self {
            flipped: self.flipped ^ base.flipped,
            last: self.last | (base.last & !self.stated),
            stated: self.stated | base.stated,
        }
    }

    fn changed(self) -> u8 {
        self.last ^ self.flipped
    }
}

#[derive(Default)]
pub(super) struct Styles {
    defaults: Flags,
    styles: HashMap<String, Option<Flags>>,
    /// Could a paragraph alone need a correction?
    paragraphs: bool,
    /// Which switches a character style can set.
    characters: u8,
}

struct Definition {
    parent: Option<String>,
    character: bool,
    own: Flags,
}

impl Styles {
    /// Read only the switches and the parent of each named style. The
    /// shared reader already parses the full style sheet for the document.
    pub fn read(xml: &str) -> Self {
        // A lone switch has the same effect under either rule.
        let repeated = |sign: u8| {
            let bytes = xml.as_bytes();
            memchr::memchr_iter(sign, bytes)
                .filter(|&at| {
                    at > 0
                        && matches!(bytes[at - 1], b'<' | b':')
                        && bytes
                            .get(at + 1)
                            .is_some_and(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'))
                })
                .nth(1)
                .is_some()
        };
        if !repeated(b'b') && !repeated(b'i') {
            return Self::default();
        }
        let mut tags = reader(xml);
        let mut definitions = HashMap::new();
        let mut out = Self::default();
        while let Some(event) = next(&mut tags) {
            let Event::Start(t) = event else { continue };
            match t.local_name().as_ref() {
                "rPrDefault" => {
                    let _ = children(&mut tags, |tags, tag, empty| {
                        if !empty && tag.local_name().as_ref() == "rPr" {
                            out.defaults = Flags::read(tags)?;
                            Some(())
                        } else {
                            skip(tags, tag, empty)
                        }
                    });
                }
                "style" => {
                    // Keep to the style limit of the shared reader.
                    if definitions.len() == 20_000 {
                        break;
                    }
                    let character = match attribute(&t, "type").as_deref() {
                        Some("character") => true,
                        Some("paragraph") | None => false,
                        _ => continue,
                    };
                    let Some(id) = attribute(&t, "styleId") else {
                        continue;
                    };
                    let mut def = Definition {
                        parent: None,
                        character,
                        own: Flags::default(),
                    };
                    let _ = children(&mut tags, |tags, tag, empty| {
                        match tag.local_name().as_ref() {
                            "basedOn" => def.parent = setting(tag),
                            "rPr" if !empty => {
                                def.own = Flags::read(tags)?;
                                return Some(());
                            }
                            _ => {}
                        }
                        skip(tags, tag, empty)
                    });
                    definitions.insert(id, def);
                }
                _ => {}
            }
        }
        let mut path = Vec::new();
        for (id, def) in &definitions {
            // Visit each ancestor once, leaving a sentinel to stop cycles.
            let mut at = Some((id, def));
            let mut flags = Some(Flags::default());
            while let Some((id, current)) = at {
                if let Some(known) = out.styles.get(id) {
                    flags = *known;
                    break;
                }
                out.styles.insert(id.clone(), None);
                path.push((id, current));
                at = current
                    .parent
                    .as_ref()
                    .and_then(|id| definitions.get_key_value(id))
                    .filter(|(_, parent)| parent.character == def.character);
            }
            while let Some((id, current)) = path.pop() {
                flags = flags.map(|base| current.own.over(base));
                if let Some(slot) = out.styles.get_mut(id) {
                    *slot = flags;
                }
            }
            let Some(flags) = flags else { continue };
            if def.character {
                out.characters |= flags.stated;
            } else {
                out.paragraphs |= flags.over(out.defaults).changed() != 0;
            }
        }
        out
    }

    /// A part rarely uses a character style that changes emphasis. Look at
    /// just the style references before walking any of its paragraphs.
    fn needed(&self, xml: &str) -> bool {
        let references = |name: &'static str| {
            memmem::find_iter(xml.as_bytes(), name.as_bytes()).filter_map(|start| {
                let mut tags = reader(&xml[start..]);
                let tag = match tags.read_event().ok()? {
                    Event::Start(t) | Event::Empty(t) => t,
                    _ => return None,
                };
                self.styles.get(&setting(&tag)?)?.as_ref().copied()
            })
        };
        let mut characters = 0;
        if self.characters != 0 {
            for style in references("<w:rStyle") {
                if style.over(self.defaults).changed() != 0 {
                    return true;
                }
                characters |= style.stated;
            }
        }
        if !self.paragraphs && characters == 0 {
            return false;
        }
        references("<w:pStyle").any(|style| {
            let p = style.over(self.defaults);
            p.changed() != 0
                || p.flipped & characters != 0
                || self.defaults.flipped & characters != 0
        })
    }

    pub fn apply(&self, xml: &str, left: &mut u64, limit: usize) -> Result<Option<String>> {
        if !self.needed(xml) {
            return Ok(None);
        }
        let mut tags = reader(xml);
        let mut edits = Edits::new();
        let mut paragraphs = Vec::new();
        let mut run = None;
        let get = |tag: &quick_xml::events::BytesStart<'_>| {
            setting(tag)
                .and_then(|id| self.styles.get(&id))
                .copied()
                .flatten()
                .unwrap_or_default()
        };
        while let Some(event) = next(&mut tags) {
            let at = tags.buffer_position() as usize;
            match &event {
                Event::Start(t) | Event::Empty(t) => {
                    let open = matches!(event, Event::Start(_));
                    match t.name().0 {
                        "w:p" if open => paragraphs.push(self.defaults),
                        "w:pStyle" => {
                            if let Some(p) = paragraphs.last_mut() {
                                *p = get(t).over(self.defaults);
                            }
                        }
                        "w:r" if open => {
                            run = paragraphs.last().map(|p| Run::new(*p, at));
                        }
                        "w:rPr" => {
                            if let Some(r) = &mut run {
                                r.properties = Some((at, open));
                            }
                        }
                        "w:rStyle" | "w:b" | "w:i" => {
                            if let Some(r) = &mut run {
                                match t.name().0 {
                                    "w:rStyle" => r.flags = get(t).over(r.flags),
                                    "w:b" => r.direct |= BOLD,
                                    _ => r.direct |= ITALIC,
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Event::End(t) => match t.name().0 {
                    "w:p" => {
                        paragraphs.pop();
                    }
                    "w:rPr" | "w:r" => {
                        if let Some(r) = run.take() {
                            r.correct(&mut edits, left, limit)?;
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        Ok((!edits.is_empty()).then(|| package::splice(xml, edits)))
    }
}

struct Run {
    flags: Flags,
    direct: u8,
    start: usize,
    properties: Option<(usize, bool)>,
}

impl Run {
    fn new(flags: Flags, start: usize) -> Self {
        Self {
            flags,
            direct: 0,
            start,
            properties: None,
        }
    }

    fn correct(self, edits: &mut Edits, left: &mut u64, limit: usize) -> Result<()> {
        let change = self.flags.changed() & !self.direct;
        if change == 0 {
            return Ok(());
        }
        let (range, before, after) = match self.properties {
            Some((at, true)) => (at..at, "", ""),
            Some((at, false)) => (at - 2..at, ">", "</w:rPr>"),
            None => (self.start..self.start, "<w:rPr>", "</w:rPr>"),
        };
        let mut text = String::from(before);
        for (bit, name) in [(BOLD, "b"), (ITALIC, "i")] {
            if change & bit != 0 {
                let value = u8::from(self.flags.flipped & bit != 0);
                text.push_str(&format!(r#"<w:{name} w:val="{value}"/>"#));
            }
        }
        text += after;
        *left = left
            .checked_sub((text.len() - range.len()) as u64)
            .ok_or(Error::Limit("max_archive_bytes", limit))?;
        edits.push((range, text));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_switches_and_unrelated_styles_do_not_require_a_walk() {
        let styles = Styles::read(
            r#"<w:styles>
            <w:style w:type="paragraph" w:styleId="Base"><w:rPr><w:b/></w:rPr></w:style>
            <w:style w:type="paragraph" w:styleId="Both"><w:basedOn w:val="Base"/><w:rPr><w:b/></w:rPr></w:style>
            <w:style w:type="character" w:styleId="Name"><w:rPr><w:b/></w:rPr></w:style>
            <w:style w:type="character" w:styleId="Link"><w:rPr><w:u/></w:rPr></w:style>
            </w:styles>"#,
        );
        assert!(!styles.needed(r#"<w:pStyle w:val="Base"/><w:rStyle w:val="Link"/>"#));
        assert!(!styles.needed(r#"<w:rStyle w:val="Name"/>"#));
        assert!(styles.needed(r#"<w:pStyle w:val="Base"/><w:rStyle w:val="Name"/>"#));
        assert!(styles.needed(r#"<w:pStyle w:val="Both"/>"#));
    }
}
