//! A second, bounded pass over malformed XML. Keep all element and
//! attribute names literal. Never complete text, a reference or a start tag.
use crate::room;
use doctwill_core::{Builder, Error, Format, Result, cancel, invalid};
use quick_xml::events::BytesStart;
use roxmltree::{Error as Fault, TextPos};
use std::borrow::Cow;

fn forbidden(c: char) -> bool {
    // XML 1.0 §2.2. Rust strings already exclude surrogate code points.
    matches!(c, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\u{fffe}' | '\u{ffff}')
}

pub(crate) struct Repair {
    pub xml: String,
    pub omitted: usize,
    pub cut: bool,
    skipped: usize,
    pub bad_bytes: usize,
}

fn close(xml: &mut String, name: &str) {
    xml.push_str("</");
    xml.push_str(name);
    xml.push('>');
}

fn text(xml: &mut String, piece: &str) {
    // A hole is a separator even when the surrounding characters are digits.
    let mut gap = false;
    for c in piece.chars() {
        if forbidden(c) {
            if !gap {
                xml.push(' ')
            }
            gap = true;
        } else {
            xml.push(c);
            gap = false;
        }
    }
}

/// A numeric reference must represent an XML character too (§4.1).
/// Recognize only a complete reference, leaving declaration syntax,
/// CDATA and attribute values to their own readers.
fn characters(xml: &mut String, mut piece: &str) -> usize {
    let mut omitted = 0;
    while let Some((prefix, rest)) = piece.split_once("&#") {
        text(xml, prefix);
        let (digits, radix) = rest.strip_prefix('x').map_or((rest, 10), |s| (s, 16));
        let n = digits
            .bytes()
            .take_while(|b| {
                if radix == 16 {
                    b.is_ascii_hexdigit()
                } else {
                    b.is_ascii_digit()
                }
            })
            .count();
        if n > 0
            && digits.as_bytes().get(n) == Some(&b';')
            && u32::from_str_radix(&digits[..n], radix)
                .is_ok_and(|v| char::from_u32(v).is_none_or(forbidden))
        {
            omitted += 1;
            xml.push(' ');
            piece = &digits[n + 1..];
        } else {
            xml.push_str("&#");
            piece = rest;
        }
    }
    text(xml, piece);
    omitted
}

/// A broken tag may be skipped only in generic data. For HTML or Office,
/// that tag could have hidden everything that follows it.
fn sensitive(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    // Only complete XML names carry these meanings. For example, an
    // attribute describing a style gallery is not the HTML hidden flag.
    lower.contains("1999/xhtml")
        || lower.split('<').skip(1).any(|token| {
            let name = token
                .split([' ', '\t', '\n', '\r', '/', '>'])
                .next()
                .unwrap_or("");
            // HTML's style and template elements have no special meaning
            // in other XML vocabularies. XHTML is guarded above.
            matches!(name, "html" | "script" | "hidden")
                || matches!(
                    name.rsplit(':').next(),
                    Some("vanish" | "hidden-paragraph" | "hidden-text")
                )
                || token
                    .split_once('>')
                    .map_or(token, |(head, _)| head)
                    .split_whitespace()
                    .skip(1)
                    .any(|attr| {
                        let key = attr
                            .split('=')
                            .next()
                            .unwrap_or("")
                            .rsplit(':')
                            .next()
                            .unwrap_or("");
                        matches!(
                            key,
                            "hidden" | "is-hidden" | "visibility" | "display" | "style"
                        )
                    })
        })
}

/// In a package, require all start tags and visibility attributes to
/// survive intact. A cut inside a paragraph can precede a property that
/// hides it. Keep only completed paragraphs, rows or shapes in that case.
fn safe_end(format: Format, name: &str) -> bool {
    match format {
        Format::Docx => matches!(name, "p" | "tbl" | "tr"),
        Format::Pptx => matches!(name, "sp" | "pic" | "graphicFrame" | "grpSp"),
        Format::Odt => matches!(name, "p" | "h" | "table-row"),
        Format::Odp => matches!(name, "frame" | "page" | "table-row"),
        Format::Ods => name == "table-row",
        _ => false,
    }
}

/// A single, forward-only scan. Re-validate the whole result with the normal
/// parser. Apply the same 256-level ceiling as the typed XML reader.
fn scan(source: &str, format: Format, limit: usize) -> Result<Option<Repair>> {
    let generic = matches!(format, Format::Xml | Format::Svg);
    let may_skip = generic && !sensitive(source);
    let mut open: Vec<&str> = Vec::new();
    let mut xml = String::with_capacity(source.len());
    let mut at = 0;
    let mut skipped = 0;
    let mut nodes = 0;
    let mut checkpoint = None;
    let mut root = false;
    let mut cut = false;
    let mut damaged_text = false;
    let mut omitted = source.chars().filter(|&c| forbidden(c)).count();
    if source.contains("<!ENTITY") || source.contains("<\"") || source.contains("<'") {
        return Ok(None);
    }
    while at < source.len() {
        cancel::check()?;
        let rest = &source[at..];
        if !rest.starts_with('<') {
            let end = rest.find('<').unwrap_or(rest.len());
            let mut value = &rest[..end];
            if end == rest.len()
                && let Some((before, tail)) = value.rsplit_once('&')
                && !tail.contains(';')
            {
                value = before;
                cut = true;
            }
            if !damaged_text {
                omitted += characters(&mut xml, value);
            }
            damaged_text = false;
            at += end;
            continue;
        }
        // Comments and processing instructions are never source text.
        // Never resume at markup inside one of these regions.
        if rest.starts_with("<!--") || rest.starts_with("<?") || rest.starts_with("<![CDATA[") {
            let (from, stop) = if rest.starts_with("<!--") {
                (4, "-->")
            } else if rest.starts_with("<?") {
                (2, "?>")
            } else {
                (9, "]]>")
            };
            let Some(end) = rest[from..].find(stop) else {
                if from == 9 && generic && !open.is_empty() {
                    text(&mut xml, rest);
                    xml.push_str("]]>");
                }
                cut = true;
                break;
            };
            let end = end + from + stop.len();
            if from == 9 {
                text(&mut xml, &rest[..end]);
            } else if rest.starts_with("<?xml ") && root {
                cut = true;
                break;
            } else if !rest[..end].contains(forbidden) {
                xml.push_str(&rest[..end]);
            } else {
                xml.push(' ');
            }
            at += end;
            continue;
        }
        if rest.starts_with("<!DOCTYPE") {
            // Only a simple declaration. No subset, entity or external access.
            let Some(end) = rest.find('>') else {
                return Ok(None);
            };
            if !generic || root || rest[1..end].contains(['[', '<']) {
                return Ok(None);
            }
            at += end + 1;
            continue;
        }
        if rest.starts_with("<!") {
            if !may_skip || open.is_empty() {
                return Ok(None);
            }
            skipped += 1;
            at += rest[1..].find('<').map_or(rest.len(), |n| n + 1);
            xml.push(' ');
            continue;
        }
        // A literal '<' in an attribute is forbidden. Stop there too,
        // so a missing quote cannot eat every subsequent intact tag.
        let mut quote = None;
        let end = rest[1..].bytes().position(|b| {
            if b == b'<' {
                return true;
            }
            if Some(b) == quote {
                quote = None
            } else if quote.is_none() {
                if b == b'>' {
                    return true;
                }
                if matches!(b, b'\'' | b'"') {
                    quote = Some(b)
                }
            }
            false
        });
        let Some(len) = end else {
            cut = true;
            break;
        };
        let end = len + 1;
        let complete = rest.as_bytes()[end] == b'>';
        let token = &rest[..end + usize::from(complete)];
        let raw = rest[1..end].trim_end();
        at += token.len();
        let closing = raw.starts_with('/');
        let empty = raw.ends_with('/');
        let body = raw
            .strip_prefix('/')
            .unwrap_or_else(|| raw.strip_suffix('/').unwrap_or(raw));
        let n = body.find(char::is_whitespace).unwrap_or(body.len());
        let name = &body[..n];
        let local = name.rsplit(':').next().unwrap_or_default();
        let broken = !complete
            || name.is_empty()
            || name.contains(['<', '>', '/', '\'', '"', '=', '\u{fffd}'])
            || !name.starts_with(|c: char| c == '_' || c.is_alphabetic())
            || name.chars().any(|c| {
                c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | ':' | '.')
            })
            || body.contains(forbidden)
            || body.contains('\u{fffd}')
            || (closing && n != body.len())
            || (!closing
                && BytesStart::from_content(body, n)
                    .attributes()
                    .with_checks(false)
                    .any(|a| a.is_err()));
        if broken {
            // Skipping a damaged <defs> would expose all its children.
            if !may_skip
                || open.is_empty()
                || format == Format::Svg && crate::markup::xml::svg_definition(local)
            {
                return Ok(None);
            }
            skipped += 1;
            // The bytes after a malformed attribute may still be inside
            // its quotes. Resume only at the next markup boundary.
            damaged_text = !complete || body.contains(['"', '\'']) || body.contains(forbidden);
            xml.push(' ');
            continue;
        }
        damaged_text = false;
        if closing {
            if open.last() != Some(&name) {
                if !may_skip || open.is_empty() {
                    return Ok(None);
                }
                skipped += 1;
                if let Some(index) = open.iter().rposition(|&tag| tag == name) {
                    for tag in open.drain(index + 1..).rev() {
                        close(&mut xml, tag);
                    }
                } else {
                    xml.push(' ');
                    continue;
                }
            }
            open.pop();
        } else {
            if open.is_empty() && root {
                if !generic {
                    return Ok(None);
                }
                cut = true;
                break;
            }
            root = true;
            nodes += 1;
            if nodes > limit {
                return Err(Error::Limit("xml_nodes", limit));
            }
            if !empty {
                if open.len() >= 256 {
                    return Ok(None);
                }
                open.push(name);
            }
        }
        xml.push_str(token);
        if !generic && (closing || empty) && safe_end(format, local) {
            checkpoint = Some((xml.len(), open.clone()));
        }
    }
    if !root {
        return Ok(None);
    }
    if !open.is_empty() {
        cut = true;
        if !generic {
            let Some((end, stack)) = checkpoint else {
                return Ok(None);
            };
            xml.truncate(end);
            open = stack;
        }
        for name in open.into_iter().rev() {
            close(&mut xml, name)
        }
    }
    Ok(Some(Repair {
        xml,
        omitted,
        cut,
        skipped,
        bad_bytes: 0,
    }))
}

fn eligible(fault: &Fault) -> bool {
    matches!(
        fault,
        Fault::UnclosedRootNode
            | Fault::UnexpectedEndOfStream
            | Fault::NonXmlChar(..)
            | Fault::InvalidChar(..)
            | Fault::InvalidChar2(..)
            | Fault::InvalidName(..)
            | Fault::UnexpectedCloseTag(..)
            | Fault::InvalidAttributeValue(..)
            | Fault::UnexpectedDeclaration(..)
            | Fault::UnknownToken(..)
            | Fault::MalformedEntityReference(..)
            | Fault::InvalidString(..)
    )
}

fn place(source: &str, fault: &Fault) -> TextPos {
    if matches!(
        fault,
        Fault::UnclosedRootNode | Fault::UnexpectedEndOfStream | Fault::NoRootNode
    ) {
        let row = memchr::memchr_iter(b'\n', source.as_bytes()).count() + 1;
        let column = source.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        TextPos::new(row as u32, column as u32)
    } else {
        fault.pos()
    }
}

#[cold]
pub(crate) fn document(
    out: &mut Builder,
    input: &str,
    raw: Option<&[u8]>,
    fault: Fault,
    limit: usize,
    svg: bool,
) -> Result<()> {
    let prefix = matches!(
        fault,
        Fault::NoRootNode
            | Fault::DuplicatedAttribute(..)
            | Fault::UnknownEntityReference(..)
            | Fault::UnknownNamespace(..)
            | Fault::InvalidComment(..)
            | Fault::InvalidCharacterData(..)
    );
    if !(eligible(&fault) || svg && prefix) {
        return Err(invalid(fault));
    }
    let pos = place(input, &fault);
    let mut bad = 0;
    let source = if let Some(bytes) = raw {
        bad = bytes.utf8_chunks().map(|c| c.invalid().len()).sum();
        String::from_utf8_lossy(bytes)
    } else {
        Cow::Borrowed(input)
    };
    // Use the whole XML scan first. A drawing with no safe way past
    // the fault may still have a readable prefix.
    let mut message = format!("Damaged XML at line {} column {}.", pos.row, pos.col);
    let format = if svg { Format::Svg } else { Format::Xml };
    if svg {
        out.field("incomplete_svg", true);
    }
    let legacy = raw.is_none()
        && out
            .doc
            .metadata
            .fields
            .get("encoding")
            .and_then(|v| v.as_str())
            .is_some_and(|e| !e.starts_with("utf-"));
    // Never resynchronize across damaged markup in a legacy single-byte
    // encoding. A random byte is indistinguishable from a letter.
    let whole = if eligible(&fault) {
        scan(&source, format, limit)?.filter(|r| !legacy || r.skipped == 0)
    } else {
        None
    };
    let partial;
    let (repaired, tree) = if let Some(repair) = &whole
        && let Some(tree) = validate(repair, limit)?
    {
        (repair, Some(tree))
    } else if let Some(repair) = &whole
        && repair.skipped != 0
        && !sensitive(&source)
    {
        (repair, None)
    } else if svg {
        let before = upto(&source, pos);
        let before = if matches!(fault, Fault::InvalidCharacterData(..)) {
            // For a stray CDATA terminator the parser points past the text.
            before.rsplit_once("]]>").map_or(before, |(s, _)| s)
        } else {
            before
        };
        partial = scan(before, format, limit)?;
        let Some(repair) = &partial else {
            out.field("incomplete", true);
            out.warn(format!("{message} No readable SVG content remains."));
            return Ok(());
        };
        let tree = validate(repair, limit)?.ok_or_else(|| invalid(&fault))?;
        (repair, Some(tree))
    } else {
        return Err(invalid(fault));
    };
    if tree.as_ref().is_some_and(|tree| {
        !svg && !tree.descendants().any(|node| {
            node.is_text() && !node.text().unwrap_or_default().trim().is_empty()
                || node.attributes().len() != 0
        })
    }) {
        return Err(invalid(fault));
    }
    if repaired.cut {
        message.push_str(" The end is missing or unreadable.")
    }
    if repaired.omitted != 0 {
        message.push_str(&format!(
            " Omitted {} forbidden characters.",
            repaired.omitted
        ))
    }
    if repaired.skipped != 0 {
        message.push_str(&format!(" Skipped {} broken tags.", repaired.skipped))
    }
    if bad != 0 {
        out.field("encoding", "utf-8");
        out.doc.warnings.retain(|w| {
            !w.starts_with("Inferred text encoding ")
                && !w.starts_with("Replaced bytes that are not valid in the inferred")
        });
        message.push_str(&format!(" Replaced {bad} invalid UTF-8 bytes."));
    }
    if let Some(w) = out
        .doc
        .warnings
        .pop_if(|w| w.starts_with("Inferred UTF-8.") || w.starts_with("Invalid UTF-8 at"))
    {
        message.push(' ');
        message.push_str(&w);
    }
    if tree.is_none() {
        message.push_str(" Read only text outside the tags.")
    }
    message.push_str(" Text may be missing.");
    out.warn(message);
    out.field("incomplete", true);
    if let Some(tree) = tree {
        return crate::markup::xml::recovered(out, &repaired.xml, &tree, limit);
    }
    plain(out, &repaired.xml, fault, svg)
}

fn validate(repair: &Repair, limit: usize) -> Result<Option<roxmltree::Document<'_>>> {
    match crate::markup::xml::parse(&repair.xml, limit) {
        Ok(tree) => Ok(Some(tree)),
        Err(Fault::NodesLimitReached) => Err(Error::Limit("xml_nodes", limit)),
        Err(_) => Ok(None),
    }
}

/// No element or attribute is trusted as a label when a namespace or
/// structural boundary is gone. Emit character data, never tag syntax.
fn plain(out: &mut Builder, xml: &str, fault: Fault, svg: bool) -> Result<()> {
    use quick_xml::{Reader, events::Event};
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    let mut line = 1;
    loop {
        cancel::check()?;
        let start = reader.buffer_position() as usize;
        let event = match reader.read_event() {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::DocType(_)) => return Err(invalid(fault)),
            Ok(event) => event,
        };
        // No attribute can set visibility here (sensitive). The SVG
        // vocabulary itself can still hide a whole subtree.
        if svg
            && let Event::Start(tag) = &event
            && (tag.local_name().as_ref() == "script"
                || crate::markup::xml::svg_definition(tag.local_name().as_ref()))
        {
            reader.read_to_end(tag.name()).map_err(invalid)?;
        }
        let at = reader.buffer_position() as usize;
        let raw = &xml[start..at];
        let first = line;
        line += memchr::memchr_iter(b'\n', raw.as_bytes()).count();
        if let Event::Text(_) | Event::CData(_) = event {
            let value = raw
                .strip_prefix("<![CDATA[")
                .and_then(|s| s.strip_suffix("]]>"))
                .unwrap_or(raw);
            if value.trim().is_empty() {
                continue;
            }
            let full = room::whole(out, |out| {
                if !out.doc.content.is_empty() {
                    out.append("\n")?
                }
                for (i, body) in value.lines().enumerate() {
                    if i > 0 {
                        out.append("\n")?
                    }
                    crate::salvage::line(out, body, first + i)?;
                }
                Ok(())
            })?;
            if let Some(limit) = full {
                return room::ends_after(out, "line", first - 1, limit);
            }
        }
    }
    if out.doc.blocks.is_empty() {
        return Err(invalid(fault));
    }
    Ok(())
}

/// The complete content of a part before the first fault in its markup or its characters, and whether
/// that is the whole part.
pub(crate) fn before_fault(format: Format, bytes: &[u8]) -> Result<Option<(String, bool)>> {
    if crate::office::encoding::needs_conversion(bytes) {
        return Ok(None);
    }
    let limit = crate::tree::MAX_NODES as usize;
    let source = bytes.utf8_chunks().next().map_or("", |chunk| chunk.valid());
    let whole = source.len() == bytes.len();
    let fault = match crate::markup::xml::parse(source, limit) {
        Ok(_) => return Ok(Some((source.to_owned(), whole))),
        Err(Fault::NodesLimitReached) => return Err(Error::Limit("xml_nodes", limit)),
        Err(fault) => fault,
    };
    let Some(repair) = scan(upto(source, place(source, &fault)), format, limit)? else {
        return Ok(None);
    };
    Ok(validate(&repair, limit)?
        .is_some()
        .then_some((repair.xml, false)))
}

/// The text before a place that the parser names.
fn upto(source: &str, pos: TextPos) -> &str {
    let rows = source.split_inclusive('\n').take(pos.row as usize - 1);
    let line: usize = rows.map(str::len).sum();
    let chars = source[line..].chars().take(pos.col as usize - 1);
    let col: usize = chars.map(char::len_utf8).sum();
    &source[..line + col]
}

pub(crate) fn part(format: Format, bytes: &[u8]) -> Result<Option<Repair>> {
    if crate::office::encoding::needs_conversion(bytes) {
        return Ok(None);
    }
    let (source, bad) = match std::str::from_utf8(bytes) {
        Ok(text) => (text, 0),
        Err(e) if e.error_len().is_none() => (
            std::str::from_utf8(&bytes[..e.valid_up_to()]).map_err(invalid)?,
            bytes.len() - e.valid_up_to(),
        ),
        Err(_) => return Ok(None),
    };
    match crate::tree::parse(source) {
        Ok(_) => return Ok(None),
        Err(e @ Error::Limit(..)) => return Err(e),
        Err(_) => {}
    }
    let Some(mut repaired) = scan(source, format, crate::tree::MAX_NODES as usize)? else {
        return Ok(None);
    };
    repaired.bad_bytes = bad;
    if !repaired.cut && repaired.omitted == 0 {
        return Ok(None);
    }
    crate::tree::parse(&repaired.xml)?;
    Ok(Some(repaired))
}
