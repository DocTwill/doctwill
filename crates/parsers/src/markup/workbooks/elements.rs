//! The elements of a workbook that is XML, one behind the other, without a tree of the whole file.
use crate::markup::spreadsheetml::script;
use doctwill_core::{
    Result, invalid,
    scripts::{self, Script},
};
use quick_xml::{
    Reader,
    escape::unescape,
    events::{BytesStart, Event},
};
use std::borrow::Cow;

/// The attributes of an element by their names without the prefix. Programs forget the quotes of some.
pub(super) fn attributes<'t>(
    tag: &'t BytesStart<'_>,
) -> impl Iterator<Item = Result<(&'t str, Cow<'t, str>)>> {
    let mut list = tag.html_attributes();
    list.with_checks(false);
    list.flatten().map(|attribute| {
        let name = attribute.key.0;
        let name = name.rsplit_once(':').map_or(name, |(_, name)| name);
        let value = match attribute.value {
            Cow::Borrowed(value) => unescape(value).map_err(invalid)?,
            Cow::Owned(value) => unescape(&value).map_err(invalid)?.into_owned().into(),
        };
        Ok((name, value))
    })
}

pub(super) fn flagged(value: &str) -> bool {
    matches!(value.trim(), "1" | "true" | "TRUE")
}

pub(super) fn count(value: &str) -> u32 {
    value.trim().parse().unwrap_or(0)
}

/// Whether a text begins with an element of this name in a namespace that `own` knows.
pub(super) fn begins(text: &str, wanted: &str, own: impl Fn(&str) -> bool) -> bool {
    let mut xml = Reader::from_str(text);
    loop {
        match xml.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) => {
                let name = tag.name().0;
                let (prefix, name) = name.split_once(':').unwrap_or(("", name));
                let same = |key: &str| match key.strip_prefix("xmlns") {
                    Some(rest) => rest.strip_prefix(':').unwrap_or(rest) == prefix,
                    None => false,
                };
                let mut list = tag.attributes();
                list.with_checks(false);
                return name == wanted
                    && list.flatten().any(|a| same(a.key.0) && own(a.value.trim()));
            }
            Ok(Event::Eof) | Err(_) => return false,
            _ => {}
        }
    }
}

/// The text that a part of the XML stands for.
fn piece<'e>(event: &'e Event<'_>) -> Result<Option<Cow<'e, str>>> {
    Ok(Some(match event {
        Event::Text(part) => part.xml10_content(),
        Event::CData(part) => part.xml10_content(),
        Event::GeneralRef(name) => {
            let sign = format!("&{};", name.xml10_content());
            unescape(&sign).map_err(invalid)?.into_owned().into()
        }
        _ => return Ok(None),
    }))
}

pub(super) struct Elements<'t>(Reader<&'t [u8]>);

impl<'t> Elements<'t> {
    pub fn new(text: &'t str) -> Self {
        let mut xml = Reader::from_str(text);
        xml.config_mut().expand_empty_elements = true;
        Self(xml)
    }

    /// The next element inside of the one that is open. None at its end.
    pub fn child(&mut self) -> Result<Option<BytesStart<'t>>> {
        loop {
            match self.0.read_event().map_err(invalid)? {
                Event::Start(tag) => return Ok(Some(tag)),
                Event::End(_) => return Ok(None),
                Event::Eof => return Err(invalid("the XML ends early")),
                _ => {}
            }
        }
    }

    /// Passes over the rest of the element that was opened last, and gives its text. What stands
    /// higher or lower than the rest has its plain form: `10³`.
    pub fn text(&mut self) -> Result<String> {
        let mut text = String::new();
        self.rest(Some(&mut text))?;
        Ok(match scripts::plain(&text) {
            Cow::Owned(plain) => plain,
            Cow::Borrowed(_) => text,
        })
    }

    pub fn skip(&mut self) -> Result<()> {
        self.rest(None)
    }

    /// The text that stands in the element itself, or in the first of its children with this name.
    pub fn own(&mut self, name: &str) -> Result<String> {
        let (mut text, mut inner) = (String::new(), None);
        loop {
            match self.0.read_event().map_err(invalid)? {
                Event::Start(tag) if inner.is_none() && tag.local_name().as_ref() == name => {
                    inner = Some(self.text()?);
                }
                Event::Start(_) => self.skip()?,
                Event::End(_) => return Ok(inner.unwrap_or(text)),
                Event::Eof => return Err(invalid("the XML ends early")),
                event => text.push_str(&piece(&event)?.unwrap_or_default()),
            }
        }
    }

    fn rest(&mut self, mut text: Option<&mut String>) -> Result<()> {
        let mut depth = 1usize;
        // The open elements that raise or lower their text, and how deep they stand.
        let mut around: Vec<(usize, Script)> = Vec::new();
        while depth > 0 {
            let event = self.0.read_event().map_err(invalid)?;
            match &event {
                Event::Start(tag) => {
                    depth += 1;
                    let script = script(tag.local_name().as_ref());
                    around.extend(script.map(|script| (depth, script)));
                }
                Event::End(_) => {
                    around.pop_if(|(at, _)| *at == depth);
                    depth -= 1;
                }
                Event::Eof => return Err(invalid("the XML ends early")),
                _ => {}
            }
            if let Some(text) = &mut text
                && let Some(part) = piece(&event)?
            {
                match around.last() {
                    Some((_, script)) => text.push_str(&script.mark(&part)),
                    None => text.push_str(&part),
                }
            }
        }
        Ok(())
    }
}
