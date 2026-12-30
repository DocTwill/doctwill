//! E-mail messages as their readers see them: the subject, who wrote to whom
//! and when, the body, the names of the attachments, and the messages that
//! came attached. Readable text attachments get their own headings.
//! With OCR, pictures among the parts are read where they stand.
use super::{Node, html, html_reading, shallow, unseen};
use crate::services::Session;
use doctwill_core::{Builder, Kind, Limits, Result, Source, marks};
use mail_parser::{
    Addr, Address, DateTime, HeaderName, Message, MessagePart, MimeHeaders, PartType,
};
use std::{borrow::Cow, collections::HashSet};

mod mime;

/// Attached messages are written down to this heading level; deeper ones are
/// only named.
const MAX_LEVEL: u8 = 6;

pub(crate) fn mail(out: &mut Builder, session: &mut Session, bytes: &[u8]) -> Result<()> {
    let (message, cut, deep) = mime::parse(bytes, out.limits)?;
    if deep {
        out.warn("MIME content nested more than 32 levels deep was left out.".into());
    }
    if let Some(subject) = message.subject() {
        out.field("subject", subject);
    }
    for (key, address) in [
        ("from", message.from()),
        ("to", message.to()),
        ("cc", message.cc()),
    ] {
        if let Some(text) = address.map(addresses).filter(|text| !text.is_empty()) {
            out.field(key, text);
        }
    }
    // The Date line keeps the words of the message, whatever they say.
    if let Some(date) = message.date().filter(|date| exists(date)) {
        out.field("date", date.to_rfc3339());
    }
    let mut reader = Reader {
        out,
        // Pictures in a message are looked at only for OCR, or for a caller who gets them.
        ocr: session.ocr(),
        session: session.media().then_some(session),
        cut,
        deep: false,
        unread: 0,
        words: false,
        pictures: false,
    };
    let names = reader.message(&message, 1, None, None)?;
    if !names.is_empty() {
        reader.out.field("attachments", names);
    }
    // With OCR its pictures were read, and their readings say what they gave.
    if reader.pictures && !reader.words && !reader.ocr {
        crate::without_text::pictures(reader.out, "the body of the message");
    }
    if reader.unread > 0 {
        let n = reader.unread;
        let noun = if n == 1 { "attachment" } else { "attachments" };
        reader.out.warn(format!("{n} {noun} named but not read."));
    }
    if reader.deep {
        reader
            .out
            .warn("Messages attached deeper than six levels are only named".into());
    }
    if reader.cut {
        reader.out.warn(
            "A part of the message ends early or does not decode, so its text may be incomplete"
                .into(),
        );
    }
    Ok(())
}

/// A part of a web archive that is a page or a style sheet.
pub(super) struct Part {
    pub address: String,
    pub text: String,
    /// Whether it is a style sheet
    pub style: bool,
}

/// The pages and style sheets of a web archive in their order, and whether one ends early.
pub(super) fn archived(bytes: &[u8], limits: Limits) -> Result<(Vec<Part>, bool)> {
    let (message, cut, _) = mime::parse(bytes, limits)?;
    let parts = message.parts.iter().filter_map(|part| {
        let (text, style) = match &part.body {
            PartType::Html(text) => (text, false),
            PartType::Text(text) if is(part, "text", "css") => (text, true),
            _ => return None,
        };
        Some(Part {
            address: part.content_location().unwrap_or_default().to_owned(),
            text: text.clone().into_owned(),
            style,
        })
    });
    Ok((parts.collect(), cut))
}

struct Reader<'a, 's> {
    out: &'a mut Builder,
    /// What reads the pictures shown in or attached to a message, or gives them to the caller.
    session: Option<&'a mut Session<'s>>,
    ocr: bool,
    /// A part ended without its boundary.
    cut: bool,
    /// A message was attached too deep to be written.
    deep: bool,
    unread: usize,
    /// A body has words, beside the subjects and senders.
    words: bool,
    /// A picture is attached or shown.
    pictures: bool,
}

impl Reader<'_, '_> {
    /// Write a message, and return the names of its attachments. An attached
    /// message is written after the message that holds it, one level deeper,
    /// and its blocks point at the part that holds it: `place`.
    fn message(
        &mut self,
        message: &Message,
        level: u8,
        place: Option<usize>,
        name: Option<&str>,
    ) -> Result<Vec<String>> {
        let source = |part: usize| Source::Element {
            element: place.unwrap_or(part + 1),
        };
        let at = place.map_or(Source::Document, |element| Source::Element { element });
        let subject = message.subject().map(str::trim).filter(|s| !s.is_empty());
        let title = match (name, subject) {
            (Some(file), Some(subject)) if file != subject => {
                Some(format!("{} — {}", clean(file), clean(subject)))
            }
            (_, Some(subject)) => Some(subject.to_owned()),
            (file, None) => file.map(clean),
        };
        if let Some(title) = title {
            let mark = marks::own(&("#".repeat(usize::from(level)) + " "));
            self.out
                .prose(&(mark + &title), Kind::Heading, at.clone(), Some(level))?;
        }
        let lines = headers(message);
        if !lines.is_empty() {
            self.out.prose(&lines, Kind::Text, at.clone(), None)?;
        }
        let pictures = pictures(message);
        let mut names = vec![];
        let mut attached = vec![];
        let mut versions = html::Versions::new(self.out.limits);
        let (parts, duplicates) = selected(message, self.out, &mut versions)?;
        // OCR and image extraction use a different HTML converter with picture slots.
        let mut prepared = versions.into_prepared().filter(|_| self.session.is_none());
        if place.is_none() {
            self.out.field(
                "attachment_count",
                message.attachment_count().saturating_sub(duplicates),
            );
        }
        for id in parts {
            let part = &message.parts[id];
            match &part.body {
                PartType::Message(inner) => {
                    attached.push(id);
                    if let Some(name) = part.attachment_name() {
                        names.push(name.to_owned());
                    } else if level >= MAX_LEVEL {
                        // A message too deep to be written is named all the
                        // same, by its subject.
                        let subject = inner.subject().map(clean).filter(|s| !s.is_empty());
                        names.extend(subject.or_else(|| label(part)));
                    }
                }
                PartType::Text(text) | PartType::Html(text) if shown(part) => {
                    if let Some(name) = part.attachment_name().map(clean)
                        && !name.is_empty()
                    {
                        let name = marks::own("**") + &name + &marks::own("**");
                        self.out.prose(&name, Kind::Text, source(id), None)?;
                    }
                    let parent = if place.is_some() { level } else { 0 };
                    let page = if prepared.as_ref().is_some_and(|(at, _)| *at == id) {
                        prepared.take().map(|(_, page)| page)
                    } else {
                        None
                    };
                    self.text(part, text, source(id), parent, page)?;
                }
                PartType::Text(_) | PartType::Html(_) if readable(part) => {
                    names.extend(label(part));
                    attached.push(id);
                }
                _ => {
                    // Pictures shown inside of the text are no attachments.
                    let picture = part
                        .content_type()
                        .is_some_and(|kind| kind.ctype().eq_ignore_ascii_case("image"));
                    self.pictures |= picture;
                    let shown = picture
                        && !part
                            .content_disposition()
                            .is_some_and(|d| d.is_attachment())
                        && part.content_id().is_some_and(|id| pictures.contains(id));
                    if !shown {
                        names.extend(label(part));
                    }
                    // With OCR, a picture is read where its part stands.
                    if let Some(session) = self.session.as_deref_mut()
                        && let PartType::Binary(data) | PartType::InlineBinary(data) = &part.body
                        && holds_picture(part, data)
                    {
                        crate::media::embedded(self.out, session, source(id), data)?;
                    } else if !shown {
                        self.unread += 1;
                    }
                }
            }
        }
        let names: Vec<String> = names
            .iter()
            .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|name| !name.is_empty())
            .collect();
        if !names.is_empty() {
            let text = format!("Attachments: {}", names.join(", "));
            self.out.prose(&text, Kind::Text, at, None)?;
        }
        for id in attached {
            if level >= MAX_LEVEL {
                self.deep = true;
                self.unread += 1;
                continue;
            }
            let part = &message.parts[id];
            match &part.body {
                PartType::Message(inner) => {
                    let fallback = if inner.subject().is_none() {
                        label(part)
                    } else {
                        None
                    };
                    self.message(
                        inner,
                        level + 1,
                        Some(place.unwrap_or(id + 1)),
                        part.attachment_name().or(fallback.as_deref()),
                    )?;
                }
                PartType::Text(text) | PartType::Html(text) => {
                    let title = label(part)
                        .map(|s| clean(&s))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "text/plain".into());
                    let mark = marks::own(&("#".repeat(usize::from(level + 1)) + " "));
                    self.out
                        .prose(&(mark + &title), Kind::Heading, source(id), Some(level + 1))?;
                    self.text(part, text, source(id), level + 1, None)?;
                }
                _ => {}
            }
        }
        Ok(names)
    }

    fn text(
        &mut self,
        part: &MessagePart,
        raw: &str,
        source: Source,
        parent: u8,
        prepared: Option<html::Page>,
    ) -> Result<()> {
        if is(part, "text", "html") {
            let start = self.out.doc.blocks.len();
            let shows = if let Some(page) = prepared {
                page.note_unseen(self.out);
                let shows = page.shows();
                page.write(self.out)?;
                shows
            } else {
                html_reading(self.out, self.session.as_deref_mut(), raw)?
            };
            match shows {
                html::Shows::Words => self.words = true,
                html::Shows::Pictures | html::Shows::Described => self.pictures = true,
                html::Shows::Nothing => {}
            }
            // An HTML heading inside an attachment belongs under its file
            // name, so a passage cut beneath it still names the attachment.
            if parent > 0 {
                for block in &mut self.out.doc.blocks[start..] {
                    block.source = source.clone();
                    if let Some(level) = &mut block.level {
                        *level = (*level + parent).min(MAX_LEVEL);
                    }
                }
            }
        } else {
            let mut text = Cow::Borrowed(raw);
            if let Some(kind) = part.content_type()
                && kind.attribute("format").is_some_and(flowed)
            {
                let delete = kind
                    .attribute("delsp")
                    .is_some_and(|d| d.eq_ignore_ascii_case("yes"));
                text = Cow::Owned(unflow(raw, delete));
            } else if is(part, "text", "calendar") {
                text = Cow::Owned(calendar(raw));
            } else if is(part, "text", "vcard") || is(part, "text", "x-vcard") {
                text = Cow::Owned(vcard(raw));
            } else if is(part, "text", "enriched") {
                text = Cow::Owned(enriched(raw, false));
            } else if is(part, "text", "richtext") {
                text = Cow::Owned(enriched(raw, true));
            } else if raw.contains('\r') {
                text = Cow::Owned(raw.replace("\r\n", "\n").replace('\r', "\n"));
            }
            let text = text.trim();
            if !text.is_empty() {
                self.words = true;
                self.out.prose(text, Kind::Text, source, None)?;
            }
        }
        Ok(())
    }
}

/// Delivery and disposition reports include structured text (RFC 3462,
/// RFC 3464, RFC 3798 and RFC 6533), iMIP invitations carry `text/calendar`
/// events (RFC 5545 and RFC 6047), and plain-text formats such as CSV, TSV
/// and Markdown read directly.
fn readable(part: &MessagePart) -> bool {
    is(part, "text", "plain")
        || is(part, "text", "html")
        || is(part, "text", "enriched")
        || is(part, "text", "richtext")
        || is(part, "text", "calendar")
        || is(part, "text", "vcard")
        || is(part, "text", "x-vcard")
        || is(part, "text", "csv")
        || is(part, "text", "tab-separated-values")
        || is(part, "text", "markdown")
        || is(part, "text", "rfc822-headers")
        || is(part, "message", "delivery-status")
        || is(part, "message", "global-delivery-status")
        || is(part, "message", "disposition-notification")
        || is(part, "message", "global-disposition-notification")
        || is(part, "message", "global-headers")
}

/// Render RFC 1896 `text/enriched` (and RFC 1341 `text/richtext` when `richtext`
/// is true) into plain text: unescape `<<` (or `<lt>`), strip formatting commands
/// along with `<param>` and `<comment>` bodies, honor `<nofill>`/`<nl>`/`<np>`,
/// and fold soft line breaks.
fn enriched(raw: &str, richtext: bool) -> String {
    let text = if raw.contains('\r') {
        Cow::Owned(raw.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(raw)
    };
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut param_depth = 0usize;
    let mut comment_depth = 0usize;
    let mut nofill_depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        let visible = param_depth == 0 && comment_depth == 0;
        if bytes[i] == b'<' {
            if !richtext && bytes.get(i + 1) == Some(&b'<') {
                if visible {
                    out.push('<');
                }
                i += 2;
                continue;
            }
            let end_limit = (i + 63).min(bytes.len());
            if let Some(rel_end) = bytes[i + 1..end_limit].iter().position(|&b| b == b'>') {
                let inner = &text[i + 1..i + 1 + rel_end];
                let closing = inner.starts_with('/');
                let name = inner.strip_prefix('/').unwrap_or(inner);
                if !name.is_empty()
                    && name.len() <= 60
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    if name.eq_ignore_ascii_case("param") {
                        if closing {
                            param_depth = param_depth.saturating_sub(1);
                        } else {
                            param_depth = param_depth.saturating_add(1);
                        }
                    } else if name.eq_ignore_ascii_case("comment") {
                        if closing {
                            comment_depth = comment_depth.saturating_sub(1);
                        } else {
                            comment_depth = comment_depth.saturating_add(1);
                        }
                    } else if name.eq_ignore_ascii_case("nofill")
                        || (richtext && name.eq_ignore_ascii_case("verbatim"))
                    {
                        if closing {
                            nofill_depth = nofill_depth.saturating_sub(1);
                        } else {
                            nofill_depth = nofill_depth.saturating_add(1);
                        }
                    } else if richtext && !closing && visible {
                        if name.eq_ignore_ascii_case("lt") {
                            out.push('<');
                        } else if name.eq_ignore_ascii_case("nl") {
                            out.push('\n');
                        } else if name.eq_ignore_ascii_case("np") {
                            out.push_str("\n\n");
                        }
                    }
                    i += rel_end + 2;
                    continue;
                }
            }
            if visible {
                out.push('<');
            }
            i += 1;
        } else if bytes[i] == b'\n' {
            let mut count = 0usize;
            while i < bytes.len() && bytes[i] == b'\n' {
                count += 1;
                i += 1;
            }
            if visible {
                if nofill_depth > 0 {
                    for _ in 0..count {
                        out.push('\n');
                    }
                } else if richtext || count == 1 {
                    if !out.is_empty() && !out.ends_with([' ', '\t', '\n']) {
                        out.push(' ');
                    }
                } else {
                    for _ in 0..(count - 1).min(2) {
                        out.push('\n');
                    }
                }
            }
        } else {
            let rest = &text[i..];
            let next = rest.find(['<', '\n']).unwrap_or(rest.len());
            if visible {
                out.push_str(&rest[..next]);
            }
            i += next;
        }
    }
    out
}

/// Unfold RFC 6350 `text/vcard` / `text/x-vcard` cards and extract human-readable
/// contact fields while skipping binary payloads (`PHOTO`, `KEY`, `LOGO`, `SOUND`).
fn vcard(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        if let Some(rest) = line.strip_prefix([' ', '\t'])
            && let Some(prev) = lines.last_mut()
        {
            prev.push_str(rest);
        } else {
            lines.push(line.to_owned());
        }
    }
    let mut cards: Vec<String> = Vec::new();
    let mut in_card = false;
    let mut fields: Vec<String> = Vec::new();
    let mut has_fn = false;
    let mut fallback_name: Option<String> = None;
    let flush = |cards: &mut Vec<String>,
                 fields: &mut Vec<String>,
                 has_fn: &mut bool,
                 fallback_name: &mut Option<String>| {
        if !*has_fn && let Some(name) = fallback_name.take() {
            fields.insert(0, format!("Name: {name}"));
        }
        *has_fn = false;
        *fallback_name = None;
        if !fields.is_empty() {
            cards.push(fields.join("\n"));
            fields.clear();
        }
    };
    let split_semicolons = |val: &str| {
        let mut out = Vec::new();
        let mut start = 0;
        let mut escaped = false;
        for (i, b) in val.bytes().enumerate() {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b';' {
                out.push(unescape_ics(val[start..i].trim()));
                start = i + 1;
            }
        }
        out.push(unescape_ics(val[start..].trim()));
        out
    };
    let join_structured = |val: &str| {
        split_semicolons(val)
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    };
    for line in &lines {
        let Some((head, value)) = split_ics_property(line) else {
            continue;
        };
        let mut parts = split_ics_params(head).into_iter();
        let raw_name = parts.next().unwrap_or_default().trim();
        let name = raw_name.rsplit('.').next().unwrap_or(raw_name);
        let params: Vec<&str> = parts.collect();
        if name.eq_ignore_ascii_case("BEGIN") && value.trim().eq_ignore_ascii_case("VCARD") {
            flush(&mut cards, &mut fields, &mut has_fn, &mut fallback_name);
            in_card = true;
            continue;
        }
        if name.eq_ignore_ascii_case("END") && value.trim().eq_ignore_ascii_case("VCARD") {
            flush(&mut cards, &mut fields, &mut has_fn, &mut fallback_name);
            in_card = false;
            continue;
        }
        if !in_card {
            continue;
        }
        let binary = params.iter().any(|p| {
            let p = p.trim();
            p.eq_ignore_ascii_case("ENCODING=B")
                || p.eq_ignore_ascii_case("ENCODING=BASE64")
                || p.eq_ignore_ascii_case("BASE64")
        });
        if binary {
            continue;
        }
        let val = value.trim();
        if val.is_empty() {
            continue;
        }
        match name.to_ascii_uppercase().as_str() {
            "FN" => {
                has_fn = true;
                fields.push(format!("Name: {}", unescape_ics(val)));
            }
            "N" if fallback_name.is_none() => {
                let parts = split_semicolons(val);
                let family = parts.first().map(String::as_str).unwrap_or("");
                let given = parts.get(1).map(String::as_str).unwrap_or("");
                let additional = parts.get(2).map(String::as_str).unwrap_or("");
                let combined: Vec<&str> = [given, additional, family]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                if !combined.is_empty() {
                    fallback_name = Some(combined.join(" "));
                }
            }
            "ORG" => {
                let org = join_structured(val);
                if !org.is_empty() {
                    fields.push(format!("Organization: {org}"));
                }
            }
            "TITLE" => fields.push(format!("Title: {}", unescape_ics(val))),
            "ROLE" => fields.push(format!("Role: {}", unescape_ics(val))),
            "EMAIL" => fields.push(format!("Email: {}", unescape_ics(val))),
            "TEL" => fields.push(format!("Phone: {}", unescape_ics(val))),
            "ADR" => {
                let addr = join_structured(val);
                if !addr.is_empty() {
                    fields.push(format!("Address: {addr}"));
                }
            }
            "URL" => fields.push(format!("URL: {}", unescape_ics(val))),
            "NOTE" => fields.push(format!("Note: {}", unescape_ics(val))),
            "BDAY" => fields.push(format!("Birthday: {}", unescape_ics(val))),
            _ => {}
        }
    }
    flush(&mut cards, &mut fields, &mut has_fn, &mut fallback_name);
    cards.join("\n\n")
}

/// Unfold RFC 5545 §3.1 lines and extract readable fields from VEVENT, VTODO,
/// and VJOURNAL components without VTIMEZONE/VALARM boilerplate.
fn calendar(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        if let Some(rest) = line.strip_prefix([' ', '\t'])
            && let Some(prev) = lines.last_mut()
        {
            prev.push_str(rest);
        } else {
            lines.push(line.to_owned());
        }
    }
    let mut events: Vec<String> = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut attendees: Vec<String> = Vec::new();
    let flush =
        |events: &mut Vec<String>, fields: &mut Vec<String>, attendees: &mut Vec<String>| {
            if !attendees.is_empty() {
                fields.push(format!("Attendees: {}", attendees.join(", ")));
                attendees.clear();
            }
            if !fields.is_empty() {
                events.push(fields.join("\n"));
                fields.clear();
            }
        };
    for line in &lines {
        let Some((head, value)) = split_ics_property(line) else {
            continue;
        };
        let mut parts = split_ics_params(head).into_iter();
        let name = parts.next().unwrap_or_default().trim();
        let params: Vec<&str> = parts.collect();
        if name.eq_ignore_ascii_case("BEGIN") {
            let kind = value.trim().to_ascii_uppercase();
            if matches!(kind.as_str(), "VEVENT" | "VTODO" | "VJOURNAL") {
                flush(&mut events, &mut fields, &mut attendees);
            }
            stack.push(kind);
            continue;
        }
        if name.eq_ignore_ascii_case("END") {
            let kind = value.trim().to_ascii_uppercase();
            if matches!(kind.as_str(), "VEVENT" | "VTODO" | "VJOURNAL") {
                flush(&mut events, &mut fields, &mut attendees);
            }
            if stack.last().is_some_and(|top| top == &kind) {
                stack.pop();
            }
            continue;
        }
        if !matches!(
            stack.last().map(String::as_str),
            Some("VEVENT" | "VTODO" | "VJOURNAL")
        ) {
            continue;
        }
        let val = value.trim();
        if val.is_empty() {
            continue;
        }
        let param = |key: &str| {
            params.iter().find_map(|p| {
                let (k, v) = p.split_once('=')?;
                k.trim()
                    .eq_ignore_ascii_case(key)
                    .then(|| v.trim().trim_matches('"'))
                    .filter(|v| !v.is_empty())
            })
        };
        match name.to_ascii_uppercase().as_str() {
            "SUMMARY" => fields.push(format!("Summary: {}", unescape_ics(val))),
            key @ ("DTSTART" | "DTEND" | "DUE") => {
                let label = match key {
                    "DTSTART" => "Start",
                    "DTEND" => "End",
                    _ => "Due",
                };
                let zone = param("TZID").map_or(String::new(), |tz| format!(" ({tz})"));
                fields.push(format!("{label}: {}{zone}", ics_date(val)));
            }
            "DURATION" => fields.push(format!("Duration: {}", ics_duration(val))),
            "RRULE" => fields.push(format!("Repeats: {}", ics_repeats(val))),
            "LOCATION" => fields.push(format!("Location: {}", unescape_ics(val))),
            "STATUS" => fields.push(format!("Status: {}", unescape_ics(val))),
            "ORGANIZER" => fields.push(format!("Organizer: {}", ics_person(val, param("CN")))),
            "ATTENDEE" => attendees.push(ics_person(val, param("CN"))),
            "DESCRIPTION" => fields.push(format!("Description: {}", unescape_ics(val))),
            _ => {}
        }
    }
    flush(&mut events, &mut fields, &mut attendees);
    if events.is_empty() {
        lines.join("\n")
    } else {
        events.join("\n\n")
    }
}

fn split_ics_property(line: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    for (i, b) in line.bytes().enumerate() {
        match b {
            b'"' => quoted = !quoted,
            b':' if !quoted => return Some((&line[..i], &line[i + 1..])),
            _ => {}
        }
    }
    None
}

fn split_ics_params(head: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (i, b) in head.bytes().enumerate() {
        match b {
            b'"' => quoted = !quoted,
            b';' if !quoted => {
                parts.push(&head[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&head[start..]);
    parts
}

fn ics_person(value: &str, cn: Option<&str>) -> String {
    let addr = if value
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("mailto:"))
    {
        &value[7..]
    } else {
        value
    }
    .trim();
    match cn {
        Some(name) if !addr.is_empty() && !name.eq_ignore_ascii_case(addr) => {
            format!("{name} <{addr}>")
        }
        Some(name) => name.to_owned(),
        None => addr.to_owned(),
    }
}

/// `20240307T090000Z` as `2024-03-07 09:00 UTC` (RFC 5545 §3.3.4 and §3.3.5). Any other text stays.
fn ics_date(value: &str) -> String {
    let (moment, zone) = match value.strip_suffix(['Z', 'z']) {
        Some(moment) => (moment, " UTC"),
        None => (value, ""),
    };
    let (date, time) = match moment.split_once(['T', 't']) {
        Some((date, time)) => (date, Some(time)),
        None => (moment, None),
    };
    let digits = |text: &str, n| text.len() == n && text.bytes().all(|b| b.is_ascii_digit());
    if !digits(date, 8) || !time.is_none_or(|time| digits(time, 6)) {
        return value.to_owned();
    }
    let mut out = format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..]);
    if let Some(time) = time {
        out += &format!(" {}:{}", &time[..2], &time[2..4]);
        if &time[4..] != "00" {
            out += &format!(":{}", &time[4..]);
        }
        out += zone;
    }
    out
}

/// `P1DT2H30M` as `1 d 2 h 30 min` (RFC 5545 §3.3.6). Any other text stays.
fn ics_duration(value: &str) -> String {
    let mut parts = vec![];
    let mut number = String::new();
    let mut time = false;
    for c in value.trim_start_matches('+').chars() {
        let unit = match c.to_ascii_uppercase() {
            'P' if parts.is_empty() && number.is_empty() => continue,
            'T' if number.is_empty() => {
                time = true;
                continue;
            }
            '0'..='9' => {
                number.push(c);
                continue;
            }
            'W' => "weeks",
            'D' => "d",
            'H' => "h",
            'M' if time => "min",
            'S' => "s",
            _ => return value.to_owned(),
        };
        if number.is_empty() {
            return value.to_owned();
        }
        if number.bytes().any(|b| b != b'0') {
            parts.push(format!("{number} {unit}"));
        }
        number.clear();
    }
    match parts.is_empty() || !number.is_empty() {
        true => value.to_owned(),
        false => parts.join(" "),
    }
}

/// `FREQ=WEEKLY;INTERVAL=2;BYDAY=MO;COUNT=5` as `every 2 weeks, on Monday, 5 times` (RFC 5545
/// §3.3.10). Parts that a calendar seldom has stay as they are.
fn ics_repeats(value: &str) -> String {
    let parts = value.split(';').filter_map(|part| part.split_once('='));
    let parts: Vec<_> = parts
        .map(|(key, value)| (key.trim().to_ascii_uppercase(), value.trim()))
        .collect();
    let find = |name: &str| parts.iter().find(|(key, _)| key == name).map(|part| part.1);
    let every = find("INTERVAL").filter(|n| *n != "1");
    let often = |word: &str, unit: &str| match every {
        Some(n) => format!("every {n} {unit}"),
        None => word.to_owned(),
    };
    let mut out = vec![];
    for (key, value) in &parts {
        out.push(match (&**key, value.to_ascii_uppercase().as_str()) {
            ("FREQ", "DAILY") => often("daily", "days"),
            ("FREQ", "WEEKLY") => often("weekly", "weeks"),
            ("FREQ", "MONTHLY") => often("monthly", "months"),
            ("FREQ", "YEARLY") => often("yearly", "years"),
            // Which day begins a week says nothing on its own.
            ("INTERVAL" | "WKST", _) => continue,
            ("BYDAY", days) => {
                let days = days.split(',').map(|day| {
                    let at = day.len().saturating_sub(2);
                    let (place, day) = day.split_at_checked(at).unwrap_or(("", day));
                    let names = [
                        ("MO", "Monday"),
                        ("TU", "Tuesday"),
                        ("WE", "Wednesday"),
                        ("TH", "Thursday"),
                        ("FR", "Friday"),
                        ("SA", "Saturday"),
                        ("SU", "Sunday"),
                    ];
                    let name = names.iter().find(|(short, _)| *short == day);
                    let name = name.map_or(day, |name| name.1);
                    match place.trim_start_matches('+') {
                        "" => name.to_owned(),
                        "1" => format!("first {name}"),
                        "2" => format!("second {name}"),
                        "3" => format!("third {name}"),
                        "4" => format!("fourth {name}"),
                        "-1" => format!("last {name}"),
                        place => format!("{name} number {place}"),
                    }
                });
                format!("on {}", days.collect::<Vec<_>>().join(", "))
            }
            ("COUNT", n) => format!("{n} times"),
            ("UNTIL", _) => format!("until {}", ics_date(value)),
            _ => format!("{key}={value}"),
        });
    }
    match out.is_empty() {
        true => value.to_owned(),
        false => out.join(", "),
    }
}

/// RFC 5545 §3.3.11 text unescaping (`\n`/`\N`, `\,`, `\;`, `\\`).
fn unescape_ics(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether a part holds a picture: by its type, or by its first bytes when
/// its type says only that it is data.
fn holds_picture(part: &MessagePart, data: &[u8]) -> bool {
    match part.content_type() {
        Some(kind) if kind.ctype().eq_ignore_ascii_case("image") => true,
        Some(kind) if !kind.ctype().eq_ignore_ascii_case("application") => false,
        _ => crate::pictures::identify(data).is_some(),
    }
}

/// Whether a date names a moment that exists. The parser keeps the numbers
/// that a message writes, such as 29 February 2021 or 25 o'clock, and checks
/// each of them only on its own.
fn exists(date: &DateTime) -> bool {
    let year = date.year;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match date.month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    date.is_valid() && date.day <= days
}

/// Whether a part has the given type, where no type or bare `text` without a
/// subtype means plain text (RFC 2045 §5.2).
fn is(part: &MessagePart, kind: &str, subtype: &str) -> bool {
    match part.content_type() {
        Some(found) => {
            found.ctype().eq_ignore_ascii_case(kind)
                && match found.subtype() {
                    Some(sub) => sub.eq_ignore_ascii_case(subtype),
                    None => kind == "text" && subtype == "plain",
                }
        }
        None => kind == "text" && subtype == "plain",
    }
}

/// Whether a part is text that a reader sees in the message, not a file
/// attached to it: a file is shown only when the message says so.
fn shown(part: &MessagePart) -> bool {
    let disposition = part.content_disposition();
    let attached = disposition.is_some_and(|d| d.is_attachment());
    let inline = disposition.is_some_and(|d| d.is_inline());
    let named = part.attachment_name().is_some();
    (is(part, "text", "plain")
        || is(part, "text", "html")
        || is(part, "text", "enriched")
        || is(part, "text", "richtext"))
        && !attached
        && (inline || !named)
}

/// How a reader knows a part that is not read: by its file name, else by its
/// type.
fn label(part: &MessagePart) -> Option<String> {
    if let Some(name) = part.attachment_name() {
        return Some(name.to_owned());
    }
    let kind = part.content_type()?;
    Some(match kind.subtype() {
        Some(subtype) => format!("{}/{subtype}", kind.ctype()),
        None => kind.ctype().to_owned(),
    })
}

/// The content ids that the text of a message points at with `cid:`
/// addresses (RFC 2392): the pictures it shows.
fn pictures(message: &Message) -> HashSet<String> {
    let mut found = HashSet::new();
    for part in &message.parts {
        let (PartType::Text(text) | PartType::Html(text)) = &part.body else {
            continue;
        };
        addresses_in(text, &mut found);
    }
    found
}

fn addresses_in(text: &str, found: &mut HashSet<String>) {
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(start) = memchr::memchr_iter(b':', &bytes[at..])
        .map(|colon| at + colon + 1)
        .find(|&start| start >= at + 4 && bytes[start - 4..start].eq_ignore_ascii_case(b"cid:"))
    {
        let end = bytes[start..]
            .iter()
            .position(|&byte| byte.is_ascii_whitespace() || b"\"'<>()[]".contains(&byte))
            .map_or(bytes.len(), |offset| start + offset);
        // The address starts a word: "acid:" names nothing.
        let word = start == 4 || !bytes[start - 5].is_ascii_alphanumeric();
        if word && end > start {
            found.insert(unescape(&bytes[start..end]));
        }
        at = end;
    }
}

/// RFC 2046 alternatives replace one another's words. A related or mixed
/// container inside an alternative can also hold pictures, files and mail.
/// Read those after the chosen body, before the next sibling attachment.
fn selected(
    message: &Message,
    out: &mut Builder,
    versions: &mut html::Versions,
) -> Result<(Vec<usize>, usize)> {
    let mut pending = vec![(0, false, false)];
    let mut leaves = Vec::new();
    while let Some((id, other, version)) = pending.pop() {
        let Some(part) = message.parts.get(id) else {
            continue;
        };
        if let PartType::Multipart(children) = &part.body {
            let alternative = is(part, "multipart", "alternative");
            let chosen = alternative
                .then(|| choose(message, children, versions))
                .flatten();
            // A program that shows the HTML version hides these.
            let missing = chosen.map_or(0, |(_, missing)| missing);
            crate::visibility::left_out(out, "words", missing);
            let chosen = chosen.map(|(id, _)| id);
            for &child in children.iter().rev() {
                let child = child as usize;
                if child > id && Some(child) != chosen {
                    pending.push((child, other || alternative, alternative));
                }
            }
            if let Some(child) = chosen.filter(|&child| child > id) {
                pending.push((child, other, alternative));
            }
            continue;
        }
        // A text/calendar or AMP sibling is itself a version. Within a
        // mixed part only the plain and HTML body fragments are.
        if other
            && matches!(part.body, PartType::Text(_) | PartType::Html(_))
            && (version || shown(part))
            && part.attachment_name().is_none()
            && !part
                .content_disposition()
                .is_some_and(|d| d.is_attachment())
        {
            continue;
        }
        leaves.push((id, other));
    }
    let sheets = hidden_sheets(message);
    leaves.retain(|(id, _)| !sheets.contains(id));
    html::note_hidden(out, &[("sheets", sheets.len())]);
    let hidden = hidden_pictures(message, &leaves, &sheets, out)?;
    let mut seen = HashSet::new();
    let mut duplicates = 0;
    let mut parts = Vec::new();
    for (id, other) in leaves {
        let part = &message.parts[id];
        let mut name = part.attachment_name();
        let bytes = match &part.body {
            PartType::Text(_) | PartType::Html(_) if shown(part) && name.is_none() => {
                parts.push(id);
                continue;
            }
            PartType::Text(text) | PartType::Html(text) => text.as_bytes(),
            PartType::Binary(data) | PartType::InlineBinary(data) => {
                if holds_picture(part, data) {
                    if hidden.contains(&id) {
                        continue;
                    }
                    name = None;
                }
                data.as_ref()
            }
            PartType::Message(inner) => inner.raw_message.as_ref(),
            PartType::Multipart(_) => continue,
        };
        // Two different pictures can share a Content-ID. Compare bytes.
        if !seen.insert((name, bytes)) && other {
            duplicates += 1;
        } else {
            parts.push(id);
        }
    }
    Ok((parts, duplicates))
}

/// The pages of a web archive that its first page names as hidden sheets of a workbook.
fn hidden_sheets(message: &Message) -> HashSet<usize> {
    let mut pages = message.parts.iter().enumerate().filter_map(|(id, part)| {
        let PartType::Html(text) = &part.body else {
            return None;
        };
        Some((id, text, part.content_location()))
    });
    let Some((_, main, _)) = pages.next() else {
        return HashSet::new();
    };
    let mut pages = pages.peekable();
    if pages.peek().is_none() {
        return HashSet::new();
    }
    let hidden = super::workbooks::hidden_sheets(main);
    let within = |place: &str| hidden.contains(super::workbooks::file_name(place));
    pages
        .filter(|(_, _, place)| place.is_some_and(within))
        .map(|(id, ..)| id)
        .collect()
}

/// Content-IDs and Content-Locations belong to this message only.
/// Do not inspect the markup if there is no picture to resolve.
/// What only the hidden `sheets` of a workbook show is hidden too.
fn hidden_pictures(
    message: &Message,
    selected: &[(usize, bool)],
    sheets: &HashSet<usize>,
    out: &mut Builder,
) -> Result<HashSet<usize>> {
    let pictures: Vec<_> = selected
        .iter()
        .filter_map(|&(id, _)| {
            let part = &message.parts[id];
            part.content_id().or_else(|| part.content_location())?;
            let (PartType::Binary(data) | PartType::InlineBinary(data)) = &part.body else {
                return None;
            };
            (holds_picture(part, data)
                && !part
                    .content_disposition()
                    .is_some_and(|d| d.is_attachment()))
            .then_some(id)
        })
        .collect();
    if pictures.is_empty() {
        return Ok(HashSet::new());
    }
    let stored: HashSet<_> = pictures
        .iter()
        .filter_map(|&i| message.parts[i].content_location())
        .collect();
    let locations = Locations {
        names: stored.iter().map(|address| file_name(address)).collect(),
        stored,
    };
    let mut bases = vec![None; message.parts.len()];
    for (i, part) in message.parts.iter().enumerate() {
        if let PartType::Multipart(children) = &part.body {
            let base = part.content_location().or(bases[i]);
            for &child in children {
                if let Some(entry) = bases.get_mut(child as usize) {
                    *entry = base;
                }
            }
        }
    }
    let mut hidden = HashSet::new();
    let selected: HashSet<_> = selected.iter().map(|&(id, _)| id).collect();
    let mut visible = HashSet::new();
    let mut counted = HashSet::new();
    let parser = htmd::HtmlToMarkdown::builder()
        .scripting_enabled(false)
        .build();
    for (index, part) in message.parts.iter().enumerate() {
        let base = part
            .content_location()
            .or(bases[index])
            .and_then(Base::parse);
        if is(part, "text", "css")
            && let PartType::Text(css) = &part.body
        {
            addresses_in(css, &mut visible);
            locations.collect(css, base.as_ref(), &mut visible);
        }
        let PartType::Html(text) = &part.body else {
            continue;
        };
        let (text, changes) = shallow::prepare(text);
        let tree = parser.html_to_tree(&text)?;
        let source = changes.styled.then_some(&*text);
        let mut unseen = unseen::Unseen::find(&tree.root(), source);
        let _page = unseen.enter();
        let mut pending = vec![Node::Html(tree.root())];
        let mut refs = HashSet::new();
        while let Some(node) = pending.pop() {
            let Node::Html(element) = &node else { continue };
            // A comment or template is no evidence of a hidden placement.
            // Style sheets can name visible backgrounds even from the head.
            if matches!(node.tag(), "template" | "script") || element.comment().is_some() {
                continue;
            }
            for (key, value) in &element.attrs() {
                addresses_in(value, &mut refs);
                if matches!(
                    key,
                    "style"
                        | "srcset"
                        | "src"
                        | "data-src"
                        | "href"
                        | "background"
                        | "data"
                        | "poster"
                        | "xlink:href"
                ) {
                    locations.collect(value, base.as_ref(), &mut refs);
                }
            }
            let style = element
                .parent()
                .is_some_and(|p| p.tag_name() == Some("style"));
            if let Some(text) = element.text() {
                addresses_in(&text, &mut refs);
                if style {
                    locations.collect(&text, base.as_ref(), &mut refs);
                }
            }
            if !refs.is_empty() {
                if sheets.contains(&index) || !style && (unseen::within(element) || node.copy()) {
                    if (node.tag() == "img" || super::elements::image_button(element))
                        && selected.contains(&index)
                        && unseen.counts.iter().any(|c| c.0 == "pictures")
                    {
                        counted.extend(refs.iter().cloned());
                    }
                    hidden.extend(refs.drain());
                } else {
                    visible.extend(refs.drain());
                }
            }
            pending.extend(node.children());
        }
    }
    let mut omitted = HashSet::new();
    let mut notices = 0;
    for id in pictures {
        let part = &message.parts[id];
        let location = part.content_location().map(|s| format!("location:{s}"));
        let matches = |set: &HashSet<String>| {
            part.content_id().is_some_and(|cid| set.contains(cid))
                || location.as_ref().is_some_and(|loc| set.contains(loc))
        };
        if matches(&hidden) && !matches(&visible) {
            omitted.insert(id);
            notices += usize::from(!matches(&counted));
        }
    }
    html::note_hidden(out, &[("pictures", notices)]);
    Ok(omitted)
}

/// RFC 2557 references can name a location as stored, or a relative
/// path from the containing page. These are string comparisons only.
struct Locations<'a> {
    stored: HashSet<&'a str>,
    names: HashSet<&'a str>,
}

fn file_name(address: &str) -> &str {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    path.rsplit('/').next().unwrap_or_default()
}

impl Locations<'_> {
    fn collect(&self, value: &str, base: Option<&Base>, refs: &mut HashSet<String>) {
        if self.stored.is_empty() {
            return;
        }
        let value = value.trim();
        let separator = |c: char| c.is_ascii_whitespace() || "\"'(),".contains(c);
        for raw in
            std::iter::once(value).chain(value.split(separator).filter(|s| s.len() < value.len()))
        {
            let word = raw.split_once('#').map_or(raw, |(path, _)| path);
            if word.is_empty() || !self.names.contains(file_name(word)) {
                continue;
            }
            if self.stored.contains(word) {
                refs.insert(format!("location:{word}"));
            }
            if let Some(joined) = base.and_then(|b| b.join(word))
                && self.stored.contains(joined.as_str())
            {
                refs.insert(format!("location:{joined}"));
            }
        }
    }
}

/// An address in every attribute or CSS token must not multiply the work
/// of parsing a long header. Longer bases still allow exact matches.
struct Base<'a> {
    scheme: &'a str,
    origin: &'a str,
    directory: &'a str,
}

impl<'a> Base<'a> {
    fn parse(base: &'a str) -> Option<Self> {
        if base.len() > 2048 {
            return None;
        }
        let (scheme, rest) = base.split_once("://")?;
        if !matches!(scheme, "file" | "http" | "https") {
            return None;
        }
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        if scheme != "file" && host.is_empty() {
            return None;
        }
        let origin = &base[..scheme.len() + 3 + host.len()];
        let directory = path
            .split(['?', '#'])
            .next()?
            .rsplit_once('/')
            .map_or("", |(dir, _)| dir);
        Some(Self {
            scheme,
            origin,
            directory,
        })
    }

    fn join(&self, reference: &str) -> Option<String> {
        if reference.contains('\\') || reference.starts_with('?') {
            return None;
        }
        if reference.starts_with("//") {
            return Some(format!("{}:{reference}", self.scheme));
        }
        if reference.contains(':') {
            return None;
        }
        let mut path = self.origin.to_owned();
        if !reference.starts_with('/') && !self.directory.is_empty() {
            path.push('/');
            path.push_str(self.directory);
        }
        let (relative, query) = reference.split_at(reference.find('?').unwrap_or(reference.len()));
        for part in relative.trim_start_matches('/').split('/') {
            match part {
                "." => (),
                ".." => {
                    if path.len() > self.origin.len() {
                        path.truncate(path.rfind('/')?);
                    }
                }
                _ => {
                    path.push('/');
                    path.push_str(part);
                }
            }
        }
        path.push_str(query);
        Some(path)
    }
}

/// A `cid:` address as the content id it names: `%` and two hexadecimal
/// digits stand for a byte.
fn unescape(address: &[u8]) -> String {
    let mut bytes = Vec::with_capacity(address.len());
    let mut at = 0;
    while at < address.len() {
        let digits = address
            .get(at + 1..at + 3)
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        match (address[at], digits) {
            (b'%', Some(byte)) => {
                bytes.push(byte);
                at += 3;
            }
            (byte, _) => {
                bytes.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The alternative to read: the first plain text that says something, as
/// the plain text is what the sender wrote for every reader, unless a table
/// makes sense only in the HTML version; otherwise the last part with
/// something to show, as RFC 2046 puts the richest last. With the number of
/// words that a plain version has beyond the HTML version read for a table.
fn choose(
    message: &Message,
    children: &[u32],
    versions: &mut html::Versions,
) -> Option<(usize, usize)> {
    let parts: Vec<(usize, &MessagePart)> = children
        .iter()
        .filter_map(|&id| Some((id as usize, message.parts.get(id as usize)?)))
        .collect();
    let blank = |part: &MessagePart| match &part.body {
        PartType::Text(text) | PartType::Html(text) => text.trim().is_empty(),
        PartType::Multipart(children) => children.is_empty(),
        _ => true,
    };
    let readable = |part: &MessagePart| {
        let text = matches!(
            part.body,
            PartType::Multipart(_) | PartType::Text(_) | PartType::Html(_)
        );
        text && !blank(part)
    };
    let plain = parts
        .iter()
        .find(|(_, part)| is(part, "text", "plain") && shown(part) && !blank(part));
    if let Some((_, part)) = plain
        && let PartType::Text(said) = &part.body
    {
        let rich = parts
            .iter()
            .rev()
            .map(|&(id, _)| (id, pages(message, id)))
            .find(|(_, pages)| !pages.is_empty());
        if let Some((id, pages)) = rich
            && let Some(missing) = versions.tell_more(&pages, said)
        {
            return Some((id, missing));
        }
    }
    plain
        .or_else(|| parts.iter().rev().find(|(_, part)| readable(part)))
        .map(|(id, _)| (*id, 0))
}

/// The HTML texts that a part shows, in order and with their numbers. It can hold them with their
/// pictures.
fn pages<'a>(message: &'a Message, id: usize) -> Vec<(usize, &'a str)> {
    let (mut pages, mut pending) = (vec![], vec![id]);
    while let Some(id) = pending.pop() {
        let Some(part) = message.parts.get(id) else {
            continue;
        };
        match &part.body {
            PartType::Html(text) if shown(part) => pages.push((id, &**text)),
            // A part stands behind the one that holds it.
            PartType::Multipart(children) => {
                let children = children.iter().rev().map(|&child| child as usize);
                pending.extend(children.filter(|&child| child > id));
            }
            _ => (),
        }
    }
    pages
}

fn flowed(format: &str) -> bool {
    format.eq_ignore_ascii_case("flowed")
}

/// The text of a `format=flowed` part with its soft line breaks joined, as
/// RFC 3676 defines them: a line that ends in a space goes on in the next
/// line of the same quote depth, and with `DelSp=yes` that space is no part
/// of the text. A space that guards the start of a line is removed.
fn unflow(text: &str, delete: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut open: Option<usize> = None;
    for line in text.lines() {
        let body = line.trim_start_matches('>');
        let depth = line.len() - body.len();
        let body = body.strip_prefix(' ').unwrap_or(body);
        if open != Some(depth) || body.is_empty() || body == "-- " {
            if open.is_some() || !out.is_empty() {
                out.push('\n');
            }
            if depth > 0 {
                out.push_str(&">".repeat(depth));
                out.push(' ');
            }
        }
        let soft = body.ends_with(' ') && body != "-- ";
        out.push_str(if soft && delete {
            &body[..body.len() - 1]
        } else {
            body
        });
        open = soft.then_some(depth);
    }
    out
}

/// The lines that say who wrote to whom and when, as the message says it.
fn headers(message: &Message) -> String {
    let mut lines = vec![];
    for (label, address) in [
        ("From", message.from()),
        ("To", message.to()),
        ("Cc", message.cc()),
    ] {
        if let Some(text) = address.map(addresses).filter(|text| !text.is_empty()) {
            lines.push(format!("{label}: {text}"));
        }
    }
    if let Some(date) = message.header_raw(HeaderName::Date) {
        let date = date.split_whitespace().collect::<Vec<_>>().join(" ");
        if !date.is_empty() {
            lines.push(format!("Date: {date}"));
        }
    }
    lines.join(&marks::own("  \n"))
}

/// Addresses as people write them: `Name <address>`, and groups as
/// `Group: members;`.
fn addresses(address: &Address) -> String {
    let list = |list: &[Addr]| {
        list.iter()
            .map(person)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match address {
        Address::List(people) => list(people),
        Address::Group(groups) => groups
            .iter()
            .map(|group| match group.name.as_deref().map(clean) {
                Some(name) if !name.is_empty() => format!("{name}: {};", list(&group.addresses)),
                _ => list(&group.addresses),
            })
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
    }
}

fn person(person: &Addr) -> String {
    let name = person.name.as_deref().map(clean).filter(|n| !n.is_empty());
    let address = person
        .address
        .as_deref()
        .map(clean)
        .filter(|a| !a.is_empty());
    match (name, address) {
        (Some(name), Some(address)) if name != address => format!("{name} <{address}>"),
        (_, Some(address)) => address,
        (Some(name), None) => name,
        (None, None) => String::new(),
    }
}

/// Text on one line, without control signs.
fn clean(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flowed_lines_join_at_their_soft_breaks() {
        assert_eq!(
            unflow(
                "one \r\ntwo\r\n> a \r\n> b\r\n>> c\r\n\r\n-- \r\nsig",
                false
            ),
            "one two\n> a b\n>> c\n\n-- \nsig"
        );
        assert_eq!(unflow("日本 \n語", true), "日本語");
        assert_eq!(unflow(" From here", false), "From here");
    }

    #[test]
    fn pictures_are_found_by_their_addresses() {
        let text = "CID:a:b cid:cid: acid:no <img src=\"cid:p%20q\"> :cid:x\ncid:";
        let mut found = HashSet::new();
        addresses_in(text, &mut found);
        let mut found: Vec<String> = found.into_iter().collect();
        found.sort();
        assert_eq!(found, ["a:b", "cid:", "p q", "x"]);
        for text in ["", ":", "id:x", "cid:", "cid"] {
            let mut found = HashSet::new();
            addresses_in(text, &mut found);
            assert!(found.is_empty(), "{text}");
        }
    }

    #[test]
    fn calendars_write_dates_as_people_do() {
        for (value, text) in [
            ("20240307T090000Z", "2024-03-07 09:00 UTC"),
            ("20240307T090015", "2024-03-07 09:00:15"),
            ("20240307", "2024-03-07"),
            ("7 March", "7 March"),
            ("2024é307", "2024é307"),
            ("20240307T09é0", "20240307T09é0"),
        ] {
            assert_eq!(ics_date(value), text);
        }
        for (value, text) in [
            ("PT1H", "1 h"),
            ("P1DT2H30M0S", "1 d 2 h 30 min"),
            ("P2W", "2 weeks"),
            ("P1M", "P1M"),
            ("PT", "PT"),
            ("-PT5M", "-PT5M"),
        ] {
            assert_eq!(ics_duration(value), text);
        }
        for (value, text) in [
            ("FREQ=DAILY;WKST=SU;COUNT=3;INTERVAL=1", "daily, 3 times"),
            (
                "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;UNTIL=20240401T220000Z",
                "every 2 weeks, on Monday, Wednesday, until 2024-04-01 22:00 UTC",
            ),
            (
                "FREQ=MONTHLY;BYDAY=-1FR,2TU,é",
                "monthly, on last Friday, second Tuesday, é",
            ),
            ("FREQ=YEARLY;BYMONTH=5", "yearly, BYMONTH=5"),
            ("often", "often"),
        ] {
            assert_eq!(ics_repeats(value), text);
        }
    }
}
