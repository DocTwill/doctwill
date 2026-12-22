//! DOCX `<w:altChunk>` (ECMA-376 §17.17.2.1) resolution via DocTwill's native
//! HTML, MHTML, RTF and plain-text readers.
//!
//! `office_oxide`'s built-in `parse_alt_chunk` strips HTML tags into flat lines
//! (destroying tables, headings, links, emphasis and CSS hidden-text rules) and
//! skips `.mht`/`.rtf` chunks completely. Replace each supported `<w:altChunk>`
//! element with a unique marker paragraph before `office_oxide` parses the XML,
//! then splice the native parsed blocks at that exact document position.
use super::package::{self, Edits, Package};
use crate::services::Session;
use base64::{Engine, engine::general_purpose::STANDARD};
use doctwill_core::{Block, Builder, Error, Format, Limits, ParentCell, Result, Source};
use memchr::memmem;
use quick_xml::escape::escape;
use roxmltree::Node;
use serde_json::Value;
use std::{
    borrow::Cow,
    cell::Cell,
    collections::{HashMap, HashSet},
    io::{Cursor, Read, Write},
    path::Path,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const FLAT_OPC: &str = "http://schemas.microsoft.com/office/2006/xmlPackage";
const WORDML_2003: &str = "http://schemas.microsoft.com/office/word/2003/wordml";
const MAX_DEPTH: usize = 4;

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

struct DepthGuard;

impl DepthGuard {
    fn enter() -> Option<Self> {
        let cur = DEPTH.get();
        if cur >= MAX_DEPTH {
            return None;
        }
        DEPTH.set(cur + 1);
        Some(Self)
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get().saturating_sub(1));
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ChunkKind {
    Html,
    Mhtml,
    Rtf,
    Plain,
    Xml,
    Docx,
}

struct Chunk {
    kind: ChunkKind,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Chunks {
    mark: String,
    items: Vec<Chunk>,
    used: usize,
    types_loaded: bool,
    overrides: HashMap<String, String>,
    defaults: HashMap<String, String>,
}

impl Chunks {
    /// Replace supported `<w:altChunk>` elements in `xml` (from `part`) with
    /// marker paragraphs. Returns `Ok(None)` immediately when `xml` has no
    /// `altChunk` token.
    pub(super) fn rewrite(
        &mut self,
        package: &mut Package<'_>,
        part: &str,
        xml: &str,
        limits: &Limits,
    ) -> Result<Option<String>> {
        if DEPTH.get() >= MAX_DEPTH || memmem::find(xml.as_bytes(), b"altChunk").is_none() {
            return Ok(None);
        }
        let Ok(rels) = crate::sheet_media::links(&mut package.zip, part, "aFChunk") else {
            return Ok(None);
        };
        if rels.is_empty() {
            return Ok(None);
        }
        self.load_content_types(package);
        if self.mark.is_empty() {
            self.mark = "DTALTCHUNK".to_owned();
        }
        while xml.contains(&self.mark) {
            if !self.items.is_empty() {
                return Ok(None);
            }
            self.mark.push('X');
        }
        let doc = match crate::tree::parse(xml) {
            Ok(doc) => doc,
            Err(error @ Error::Limit(..)) => return Err(error),
            Err(_) => return Ok(None),
        };
        let mut edits = Edits::new();
        for node in doc.descendants().filter(Node::is_element) {
            if !matches!(node.tag_name().namespace(), Some(WORD | STRICT))
                || node.tag_name().name() != "altChunk"
            {
                continue;
            }
            let Some(rid) = super::names::relationship(node, "id") else {
                continue;
            };
            let Some(target) = rels.get(rid) else {
                continue;
            };
            let Some(kind) = self.classify(target) else {
                continue;
            };
            let Some(bytes) = self.read_part(package, target, limits)? else {
                continue;
            };
            let idx = self.items.len();
            self.items.push(Chunk { kind, bytes });
            let prefix = package::prefix(node);
            let marker = format!(
                "<{prefix}p><{prefix}r><{prefix}t>{}{idx};</{prefix}t></{prefix}r></{prefix}p>",
                self.mark
            );
            edits.push((node.range(), marker));
        }
        Ok((!edits.is_empty()).then(|| package::splice(xml, edits)))
    }

    /// Split rendered text around any altChunk markers, returning `(kept_text, chunk_indices)`.
    pub(super) fn cut<'a>(&self, text: &'a str) -> (Cow<'a, str>, Vec<usize>) {
        if self.items.is_empty() || !text.contains(&self.mark) {
            return (Cow::Borrowed(text), Vec::new());
        }
        let mut kept = String::with_capacity(text.len());
        let mut found = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find(&self.mark) {
            let after_mark = &rest[at + self.mark.len()..];
            let Some((digits, tail)) = after_mark.split_once(';') else {
                break;
            };
            let Ok(idx) = digits.parse::<usize>() else {
                kept.push_str(&rest[..at + self.mark.len()]);
                rest = after_mark;
                continue;
            };
            if idx >= self.items.len() {
                kept.push_str(&rest[..at + self.mark.len()]);
                rest = after_mark;
                continue;
            }
            kept.push_str(&rest[..at]);
            found.push(idx);
            rest = tail;
        }
        kept.push_str(rest);
        if !found.is_empty() && kept.trim_matches(['#', '*', '-', ' ', '\n']).is_empty() {
            kept.clear();
        }
        (Cow::Owned(kept.trim().to_owned()), found)
    }

    /// Parse chunk `index` with DocTwill's native reader and attach the
    /// resulting blocks and tables to `out` at `source` / `parent`.
    pub(super) fn emit(
        &self,
        index: usize,
        out: &mut Builder,
        session: &mut Session,
        source: &Source,
        parent: Option<ParentCell>,
    ) -> Result<()> {
        let Some(chunk) = self.items.get(index) else {
            return Ok(());
        };
        let Some(_depth) = DepthGuard::enter() else {
            return Ok(());
        };
        let mut child_limits = out.limits;
        child_limits.max_output_bytes = out
            .limits
            .max_output_bytes
            .saturating_sub(out.doc.content.len());
        child_limits.max_blocks = out.limits.max_blocks.saturating_sub(out.doc.blocks.len());
        child_limits.max_archive_bytes = out.limits.max_archive_bytes.saturating_sub(self.used);
        let child_format = match chunk.kind {
            ChunkKind::Html | ChunkKind::Mhtml => Format::Html,
            ChunkKind::Rtf => Format::Rtf,
            ChunkKind::Plain => Format::Txt,
            ChunkKind::Docx | ChunkKind::Xml => Format::Docx,
        };
        let mut child = Builder::new(Path::new("altchunk"), child_format, &[], child_limits)?;
        child.include_table_cells = out.include_table_cells;
        child.table_style = out.table_style;
        let res = match chunk.kind {
            ChunkKind::Html => {
                let html = decode_html(&chunk.bytes);
                crate::markup::html(&mut child, &html).map(|_| ())
            }
            ChunkKind::Mhtml => emit_mhtml(&chunk.bytes, &mut child),
            ChunkKind::Rtf => {
                let mut child_session = Session::new(session.services, session.options);
                crate::markup::rtf(&mut child, &mut child_session, &chunk.bytes)
            }
            ChunkKind::Plain => {
                let text = decode_plain(&chunk.bytes);
                let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                plain(&mut child, &normalized)
            }
            ChunkKind::Docx => emit_docx(chunk.bytes.clone(), &mut child, session),
            ChunkKind::Xml => emit_xml(&chunk.bytes, &mut child, session),
        };
        if res.is_ok() {
            splice_child(out, child, source, parent)?;
        }
        match res {
            Ok(()) => Ok(()),
            Err(error @ Error::Limit(..)) => Err(error),
            Err(Error::Io(err)) if err.kind() == std::io::ErrorKind::Interrupted => {
                Err(Error::Io(err))
            }
            Err(_) => {
                out.warn("An embedded alternate-content chunk could not be read.".into());
                Ok(())
            }
        }
    }

    fn load_content_types(&mut self, package: &mut Package<'_>) {
        if self.types_loaded {
            return;
        }
        self.types_loaded = true;
        let Ok(Some(xml)) = package::text(package, "[Content_Types].xml") else {
            return;
        };
        let Ok(doc) = crate::tree::parse(&xml) else {
            return;
        };
        for node in doc.descendants().filter(Node::is_element) {
            match node.tag_name().name() {
                "Override" => {
                    if let (Some(part), Some(ct)) =
                        (node.attribute("PartName"), node.attribute("ContentType"))
                    {
                        let norm = part.trim_start_matches('/').to_ascii_lowercase();
                        self.overrides.insert(norm, ct.to_ascii_lowercase());
                    }
                }
                "Default" => {
                    if let (Some(ext), Some(ct)) =
                        (node.attribute("Extension"), node.attribute("ContentType"))
                    {
                        self.defaults
                            .insert(ext.to_ascii_lowercase(), ct.to_ascii_lowercase());
                    }
                }
                _ => {}
            }
        }
    }

    fn classify(&self, part: &str) -> Option<ChunkKind> {
        let lower = part.trim_start_matches('/').to_ascii_lowercase();
        let ext = lower.rsplit('.').next().unwrap_or("");
        let ct = self
            .overrides
            .get(&lower)
            .or_else(|| self.defaults.get(ext))
            .map(|s| s.split(';').next().unwrap_or("").trim());
        if let Some(ct) = ct {
            match ct {
                "message/rfc822" | "multipart/related" => return Some(ChunkKind::Mhtml),
                "text/html" | "application/xhtml+xml" => return Some(ChunkKind::Html),
                "application/rtf" | "text/rtf" => return Some(ChunkKind::Rtf),
                "text/plain" => return Some(ChunkKind::Plain),
                "application/xml" | "text/xml" => return Some(ChunkKind::Xml),
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                | "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
                | "application/vnd.openxmlformats-officedocument.wordprocessingml.template"
                | "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml"
                | "application/vnd.ms-word.document.macroenabled.12"
                | "application/vnd.ms-word.template.macroenabled.12" => {
                    return Some(ChunkKind::Docx);
                }
                _ if ct.starts_with("application/vnd.openxmlformats-")
                    || ct.starts_with("application/vnd.ms-") =>
                {
                    return None;
                }
                _ => {}
            }
        }
        match ext {
            "mht" | "mhtml" => Some(ChunkKind::Mhtml),
            "html" | "htm" | "xhtml" => Some(ChunkKind::Html),
            "rtf" => Some(ChunkKind::Rtf),
            "txt" => Some(ChunkKind::Plain),
            "xml" => Some(ChunkKind::Xml),
            "docx" | "dotx" | "docm" | "dotm" => Some(ChunkKind::Docx),
            _ => None,
        }
    }

    fn read_part(
        &mut self,
        package: &mut Package<'_>,
        name: &str,
        limits: &Limits,
    ) -> Result<Option<Vec<u8>>> {
        let cap = limits
            .max_archive_bytes
            .saturating_sub(self.used)
            .min(limits.max_input_bytes);
        let Ok(file) = package.zip.by_name(name) else {
            return Ok(None);
        };
        let mut buf = Vec::new();
        file.take(cap as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        if buf.len() > cap {
            return Err(Error::Limit("max_archive_bytes", limits.max_archive_bytes));
        }
        self.used = self.used.saturating_add(buf.len());
        Ok(Some(buf))
    }
}

fn emit_mhtml(bytes: &[u8], out: &mut Builder) -> Result<()> {
    let Some(msg) = mail_parser::MessageParser::default().parse(bytes) else {
        return Ok(());
    };
    if let Some(html) = msg.body_html(0) {
        crate::markup::html(out, &html)?;
        return Ok(());
    }
    if let Some(text) = msg.body_text(0) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        plain(out, &normalized)?;
    }
    Ok(())
}

/// Writes a text as a whole. A document around it that ends within it would lose what follows.
fn plain(out: &mut Builder, text: &str) -> Result<()> {
    let end = doctwill_layout::text(out, text.trim_matches('\n'), false)?;
    end.map_or(Ok(()), |end| Err(end.limit))
}

fn emit_docx(bytes: Vec<u8>, out: &mut Builder, session: &Session<'_>) -> Result<()> {
    let mut child_session = Session::new(session.services, session.options);
    super::parse(out, bytes.into(), &mut child_session)
}

fn emit_xml(bytes: &[u8], out: &mut Builder, session: &Session<'_>) -> Result<()> {
    let xml = decode_html(bytes);
    let doc = crate::tree::parse(&xml)?;
    let root = doc.root_element();
    match (root.tag_name().namespace(), root.tag_name().name()) {
        (Some(FLAT_OPC), "package") => {
            if let Some(zip_bytes) = flat_opc_to_zip(root, &xml, &out.limits)? {
                emit_docx(zip_bytes, out, session)?;
            }
            Ok(())
        }
        (Some(WORDML_2003), "wordDocument") => crate::wordml::parse(out, root),
        _ => Ok(()),
    }
}

/// Pack a Word Flat OPC XML `<pkg:package>` (`http://schemas.microsoft.com/office/2006/xmlPackage`)
/// into an in-memory Stored ZIP so the standard DOCX pipeline reads it with full fidelity.
fn flat_opc_to_zip(root: Node<'_, '_>, xml: &str, limits: &Limits) -> Result<Option<Vec<u8>>> {
    let mut buf = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(&mut buf);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut seen = HashSet::new();
    let mut overrides: Vec<(String, String)> = Vec::new();
    let mut has_content_types = false;
    let mut written: usize = 0;

    for part in root.children().filter(|n| {
        n.is_element()
            && n.tag_name().namespace() == Some(FLAT_OPC)
            && n.tag_name().name() == "part"
    }) {
        let Some(raw_name) = part
            .attributes()
            .find(|a| a.name() == "name")
            .map(|a| a.value())
        else {
            continue;
        };
        let name = raw_name.trim_start_matches('/');
        if name.is_empty()
            || name.contains('\\')
            || name.split('/').any(|seg| seg.is_empty() || seg == "..")
            || !seen.insert(name.to_ascii_lowercase())
        {
            continue;
        }
        if name.eq_ignore_ascii_case("[Content_Types].xml") {
            has_content_types = true;
        }
        let ct = part
            .attributes()
            .find(|a| a.name() == "contentType")
            .map(|a| a.value())
            .unwrap_or_default();
        let data: Vec<u8> = if let Some(xml_data) = part
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "xmlData")
        {
            let mut elems = xml_data.children().filter(Node::is_element);
            let Some(first) = elems.next() else {
                continue;
            };
            let last = elems.next_back().unwrap_or(first);
            let slice = &xml[first.range().start..last.range().end];
            if slice.trim_start().starts_with("<?xml") {
                slice.as_bytes().to_vec()
            } else {
                let mut v = Vec::with_capacity(slice.len() + 56);
                v.extend_from_slice(
                    b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
                );
                v.extend_from_slice(slice.as_bytes());
                v
            }
        } else if let Some(bin_data) = part
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "binaryData")
        {
            let b64: String = bin_data
                .text()
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            let Ok(decoded) = STANDARD.decode(b64.as_bytes()) else {
                continue;
            };
            decoded
        } else {
            continue;
        };
        written = written.saturating_add(data.len());
        if written > limits.max_archive_bytes {
            return Err(Error::Limit("max_archive_bytes", limits.max_archive_bytes));
        }
        writer
            .start_file(name, opts)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        writer
            .write_all(&data)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        if !ct.is_empty() && !name.eq_ignore_ascii_case("[Content_Types].xml") {
            overrides.push((name.to_owned(), ct.to_owned()));
        }
    }

    if seen.is_empty() {
        return Ok(None);
    }
    if !has_content_types {
        let mut ct_xml = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>",
        );
        for (name, ct) in &overrides {
            ct_xml.push_str("<Override PartName=\"/");
            ct_xml.push_str(&escape(name));
            ct_xml.push_str("\" ContentType=\"");
            ct_xml.push_str(&escape(ct));
            ct_xml.push_str("\"/>");
        }
        ct_xml.push_str("</Types>");
        writer
            .start_file("[Content_Types].xml", opts)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        writer
            .write_all(ct_xml.as_bytes())
            .map_err(|e| Error::Invalid(e.to_string()))?;
    }
    writer.finish().map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(Some(buf.into_inner()))
}

fn splice_child(
    out: &mut Builder,
    mut child: Builder,
    source: &Source,
    parent: Option<ParentCell>,
) -> Result<()> {
    let raw = &child.doc.content;
    let lead = raw.len() - raw.trim_start_matches('\n').len();
    let trimmed = raw[lead..].trim_end_matches('\n');
    // Where each block of the chunk went, for the tables that count them.
    let mut places = Vec::with_capacity(child.doc.blocks.len() + 1);
    if !trimmed.is_empty() {
        if !out.doc.content.is_empty() {
            out.append("\n\n")?;
        }
        let base = out.start_block()?;
        out.append(trimmed)?;
        for (old_idx, block) in child.doc.blocks.into_iter().enumerate() {
            let start = block.start.saturating_sub(lead).min(trimmed.len()) + base;
            let end = block.end.saturating_sub(lead).min(trimmed.len()) + base;
            places.push(out.doc.blocks.len());
            if end <= start {
                continue;
            }
            if out.doc.blocks.len() >= out.limits.max_blocks {
                return Err(Error::Limit("max_blocks", out.limits.max_blocks));
            }
            out.doc.blocks.push(Block {
                start,
                end,
                kind: block.kind,
                level: block.level,
                source: source.clone(),
                reading: out.reading,
            });
            if let Some(plain) = child.doc.unescaped.remove(&old_idx) {
                out.doc.unescaped.insert(out.doc.blocks.len() - 1, plain);
            }
        }
    }
    places.push(out.doc.blocks.len());
    let place = |block: usize| places[block.min(places.len() - 1)];
    let t_base = out.doc.tables.len();
    for mut table in child.doc.tables {
        table.source = source.clone();
        table.start_block = place(table.start_block);
        table.end_block = place(table.end_block);
        table.header_table = table.header_table.map(|table| table + t_base);
        match &mut table.parent_cell {
            Some(inner) => inner.table_index += t_base,
            None => {
                table.parent_cell = parent.as_ref().map(|p| ParentCell {
                    table_index: p.table_index,
                    row: p.row,
                    column: p.column,
                });
            }
        }
        out.doc.tables.push(table);
    }
    out.doc.images.append(&mut child.doc.images);
    for warning in child.doc.warnings {
        out.warn(warning);
    }
    if let Some(Value::Object(counts)) = child.doc.metadata.fields.remove("hidden_content") {
        for (kind, count) in counts {
            crate::visibility::left_out(out, &kind, count.as_u64().unwrap_or(0) as usize);
        }
    }
    Ok(())
}

fn decode_html(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(enc) = crate::markup::declared(bytes) {
        let (decoded, _, _) = enc.decode(bytes);
        return decoded.into_owned();
    }
    decode_plain(bytes)
}

fn decode_plain(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if bytes.starts_with(b"\xff\xfe") {
        let (decoded, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        return decoded.into_owned();
    }
    if bytes.starts_with(b"\xfe\xff") {
        let (decoded, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        return decoded.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}
