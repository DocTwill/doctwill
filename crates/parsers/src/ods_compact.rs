//! Only a sheet whose body exceeds the tree budget takes this path.
//! A consolidation setting is a list of source ranges, not cell text.
//! Coalesce runs of empty cells as the ODF repeat attribute does. Keep
//! the tree byte bound and charge the full original part to the package.
use doctwill_core::{Error, Result, invalid};
use quick_xml::{
    events::Event,
    name::{Namespace, ResolveResult},
    reader::NsReader,
};
use std::io::{Read, Seek};
use zip::ZipArchive;

const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";

pub(crate) fn text<R: Read + Seek>(zip: &mut ZipArchive<R>, limit: usize) -> Result<String> {
    let part = zip.by_name("content.xml").map_err(invalid)?;
    let size = part.size();
    let exceeded = || Error::Limit("xml_part_bytes", limit);
    // This extra pass holds the part and the compacted copy at the
    // same time. Bound its input to the Office reader's 64 MiB floor.
    if size > 64 << 20 {
        return Err(exceeded());
    }
    let mut xml = String::new();
    part.take(size.saturating_add(1)).read_to_string(&mut xml)?;
    if xml.len() as u64 != size {
        return Err(invalid("mismatched length of content.xml"));
    }
    compact(&xml, limit).ok_or_else(exceeded)
}

fn compact(xml: &str, limit: usize) -> Option<String> {
    let mut reader = NsReader::from_str(xml);
    let mut out = String::new();
    let mut copied = 0;
    let mut blank: Option<(&str, usize)> = None;
    loop {
        let start = reader.buffer_position() as usize;
        if start - copied > limit.saturating_sub(out.len()) {
            return None;
        }
        let event = reader.read_event().ok()?;
        let end = reader.buffer_position() as usize;
        let mut drop_value = None;
        if let Event::Empty(tag) = &event {
            let (namespace, local) = reader.resolver().resolve_element(tag.name());
            if namespace == ResolveResult::Bound(Namespace(TABLE)) {
                let name = tag.name().0;
                if local.as_ref() == "table-cell"
                    && name.contains(':')
                    && tag.attributes_raw().trim().is_empty()
                {
                    // A run of empty cells has no value, formula, style,
                    // visibility, span, or object. Keep its full width.
                    if blank.is_none() {
                        out.push_str(xml.get(copied..start)?);
                        blank = Some((xml.get(start + 1..start + 1 + name.len())?, 0));
                    }
                    if let Some((previous, count)) = &mut blank
                        && *previous == name
                    {
                        *count += 1;
                        copied = end;
                        continue;
                    }
                } else if local.as_ref() == "consolidation" {
                    for attribute in tag.attributes() {
                        let attribute = attribute.ok()?;
                        let (ns, key) = reader.resolver().resolve_attribute(attribute.key);
                        if ns == ResolveResult::Bound(Namespace(TABLE))
                            && key.as_ref() == "source-cell-range-addresses"
                            && let std::borrow::Cow::Borrowed(value) = attribute.value
                            && !value.is_empty()
                        {
                            // Validate escaping before removing this optional
                            // attribute value. Retain the element itself.
                            quick_xml::escape::unescape(value).ok()?;
                            let at = (value.as_ptr() as usize).checked_sub(xml.as_ptr() as usize)?;
                            if at < start || at + value.len() > end {
                                return None;
                            }
                            drop_value = Some(at..at + value.len());
                        }
                    }
                }
            }
        }
        if let Some((name, count)) = blank.take() {
            let (prefix, _) = name.split_once(':')?;
            if count == 1 {
                out.push_str(&format!("<{name}/>"));
            } else {
                out.push_str(&format!(
                    "<{name} {prefix}:number-columns-repeated=\"{count}\"/>"
                ));
            }
        }
        if let Some(range) = drop_value {
            if range.start - copied > limit.saturating_sub(out.len()) {
                return None;
            }
            out.push_str(xml.get(copied..range.start)?);
            copied = range.end;
        }
        if matches!(event, Event::Eof) {
            break;
        }
    }
    if xml.len() - copied > limit.saturating_sub(out.len()) {
        return None;
    }
    out.push_str(&xml[copied..]);
    (out.len() <= limit).then_some(out)
}
