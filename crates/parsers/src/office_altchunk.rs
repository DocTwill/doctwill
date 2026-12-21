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
use doctwill_core::{Builder, Error, Limits, ParentCell, Result, Source};
use memchr::memmem;
use roxmltree::Node;
use std::{borrow::Cow, collections::HashMap, io::Read};

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ChunkKind {
    Html,
    Mhtml,
    Rtf,
    Plain,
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
        if memmem::find(xml.as_bytes(), b"altChunk").is_none() {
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
        let b_start = out.doc.blocks.len();
        let t_start = out.doc.tables.len();
        let res = match chunk.kind {
            ChunkKind::Html => {
                let html = decode_html(&chunk.bytes);
                crate::markup::html(out, &html).map(|_| ())
            }
            ChunkKind::Mhtml => emit_mhtml(&chunk.bytes, out),
            ChunkKind::Rtf => crate::markup::rtf(out, session, &chunk.bytes),
            ChunkKind::Plain => {
                let text = decode_plain(&chunk.bytes);
                let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                doctwill_layout::text(out, &normalized, false)
            }
        };
        for block in &mut out.doc.blocks[b_start..] {
            block.source = source.clone();
        }
        for table in &mut out.doc.tables[t_start..] {
            table.source = source.clone();
            if table.parent_cell.is_none() {
                table.parent_cell = parent.as_ref().map(|p| ParentCell {
                    table_index: p.table_index,
                    row: p.row,
                    column: p.column,
                });
            }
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
                // Nested OOXML/binary packages stay outside inline altChunk expansion.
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
        doctwill_layout::text(out, &normalized, false)?;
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
