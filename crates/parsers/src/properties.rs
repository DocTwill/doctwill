//! Document properties: what a file states about itself beside its pages.
//!
//! A scan, a drawing or a template can have a title and no text at all. The
//! values are copied as stored into the metadata. They are never content.
use doctwill_core::{Builder, Format};
use doctwill_pdf::{PdfDocument, object::Object, optional_content::decode_pdf_text_string};
use serde_json::Map;
use std::io::{Cursor, Read, Seek};
use zip::ZipArchive;

/// Characters kept of one value.
const LONGEST: usize = 2_000;
/// Embedded files that are named, and nodes of their tree that are visited.
const ATTACHMENTS: usize = 100;

/// Inventory only. Never expand a nested package or copy arbitrary member names
/// into the warning. File types describe the container's declarations.
#[derive(Default)]
pub(crate) struct Embedded(std::collections::BTreeMap<&'static str, usize>);

impl Embedded {
    pub fn member(&mut self, format: Format, path: &[u8]) {
        if format == Format::Ods {
            if path.ends_with(b"/content.xml") && path != b"./content.xml" {
                self.add("OpenDocument object");
            }
        } else if let Some(name) = Self::name(format, path) {
            self.file(name);
        }
    }

    /// The name of a file that the package of an Office document embeds.
    fn name(format: Format, path: &[u8]) -> Option<&[u8]> {
        let prefix = match format {
            Format::Docx => b"word/embeddings/".as_slice(),
            Format::Pptx => b"ppt/embeddings/",
            Format::Xlsx | Format::Xlsm => b"xl/embeddings/",
            _ => return None,
        };
        let (head, name) = path.split_at_checked(prefix.len())?;
        let inside = !name.is_empty() && !name.contains(&b'/');
        (head.eq_ignore_ascii_case(prefix) && inside).then_some(name)
    }

    fn file(&mut self, name: &[u8]) {
        const TYPES: &[&str] = &[
            "doc", "docx", "docm", "xls", "xlsx", "xlsb", "xlsm", "ppt", "pptx", "pptm", "pdf",
            "rtf", "csv", "txt", "xml", "odt", "ods", "odp", "zip",
        ];
        let ext = name.rsplit(|b| *b == b'.').next().unwrap_or_default();
        let kind = TYPES
            .iter()
            .copied()
            .find(|kind| ext.eq_ignore_ascii_case(kind.as_bytes()));
        self.add(kind.unwrap_or_else(|| {
            if ext.eq_ignore_ascii_case(b"bin") {
                "binary"
            } else {
                "other"
            }
        }));
    }

    pub fn add(&mut self, kind: &'static str) {
        *self.0.entry(kind).or_default() += 1;
    }

    pub fn publish(&self, out: &mut Builder) {
        if self.0.is_empty() {
            return;
        }
        out.field("embedded_packages_omitted", true);
        out.field("embedded_package_count", self.0.values().sum::<usize>());
        out.field("embedded_package_types", serde_json::json!(self.0));
    }
}

/// Where the types of the workbooks of charts wait for the notice. Never published.
const OF_CHARTS: &str = "embedded_workbooks_of_charts";

/// These workbooks hold the values of charts, and the values stand in the text. They count
/// as embedded files like all others, but a notice would say that something is missing.
pub(crate) fn charted<'a>(out: &mut Builder, parts: impl IntoIterator<Item = &'a str>) {
    let mut read = Embedded::default();
    for part in parts {
        if let Some(name) = Embedded::name(out.doc.metadata.format, part.as_bytes()) {
            read.file(name);
        }
    }
    out.field(OF_CHARTS, serde_json::json!(read.0));
}

/// Report once, after package repair and after warnings about the outer document.
pub(crate) fn embedded_notice(out: &mut Builder) {
    let fields = &mut out.doc.metadata.fields;
    let charts = fields.remove(OF_CHARTS).unwrap_or_default();
    let kinds = fields
        .get("embedded_package_types")
        .and_then(|v| v.as_object());
    let unread = kinds.into_iter().flatten().filter_map(|(kind, all)| {
        let read = charts[kind].as_u64().unwrap_or(0);
        let left = all.as_u64()?.saturating_sub(read);
        (left > 0).then(|| format!("{left} {kind}"))
    });
    let unread: Vec<_> = unread.collect();
    if !unread.is_empty() {
        out.warn(format!(
            "Embedded files were not read separately ({}).",
            unread.join(", ")
        ));
    }
}

/// Publish the values that are set. The order of the first argument decides
/// when a file states a property twice.
pub(crate) fn publish<'a>(
    out: &mut Builder,
    stated: impl IntoIterator<Item = (&'static str, &'a str)>,
) {
    let mut fields = Map::new();
    for (key, value) in stated {
        let clean = value.replace(|c: char| c.is_control(), " ");
        let clean = clean.trim();
        if !clean.is_empty() && !fields.contains_key(key) {
            let mut text: String = clean.chars().take(LONGEST).collect();
            if text.len() < clean.len() {
                text.push('…');
            }
            fields.insert(key.into(), text.into());
        }
    }
    if !fields.is_empty() {
        out.field("properties", fields);
    }
}

/// What a Markdown file says about itself at its beginning, in values of one line.
pub(crate) fn front_matter(out: &mut Builder, text: &str) {
    let Some((sign, lines)) = doctwill_layout::front_matter(text) else {
        return;
    };
    let stated = lines.filter_map(|line| {
        let (key, value) = line.split_once(sign)?;
        let key = match key.trim_end().to_ascii_lowercase().as_str() {
            "title" => "title",
            "author" | "authors" => "author",
            "description" => "description",
            "date" => "created",
            "lastmod" | "updated" => "modified",
            "keywords" => "keywords",
            "category" => "category",
            _ => return None,
        };
        Some((key, scalar(value.trim())?))
    });
    let stated: Vec<_> = stated.collect();
    let stated = stated.iter().map(|(key, value)| (*key, value.as_str()));
    publish(out, stated);
}

/// A text of YAML or TOML in one line. None for lists and for texts that go on below.
fn scalar(value: &str) -> Option<String> {
    if let Some(text) = value.strip_prefix('\'') {
        let text = text.replace("''", "\u{0}");
        let (text, _) = text.split_once('\'')?;
        return Some(text.replace('\u{0}', "'"));
    }
    if let Some(text) = value.strip_prefix('"') {
        let (mut out, mut signs) = (String::new(), text.chars());
        loop {
            match signs.next()? {
                '"' => return Some(out),
                '\\' => out.push(signs.next().map(|c| if c == 'n' { ' ' } else { c })?),
                c => out.push(c),
            }
        }
    }
    let text = value.split(" #").next().unwrap_or_default().trim_end();
    (!text.starts_with(['|', '>', '[', '{', '&', '*', '!', '#'])).then(|| text.to_owned())
}

/// An Office Open XML or OpenDocument package.
pub(crate) fn package<R: Read + Seek>(out: &mut Builder, package: &mut ZipArchive<R>) -> bool {
    let mut check = false;
    let core = core_part(out, package, &mut check).unwrap_or_else(|| "docProps/core.xml".into());
    properties(out, package, &core);
    check
}

fn properties<R: Read + Seek>(out: &mut Builder, package: &mut ZipArchive<R>, core: &str) {
    let found = [core, "meta.xml"]
        .into_iter()
        .find_map(|name| Some((name, text(out, package, name)?)));
    let Some((name, xml)) = found else {
        return;
    };
    let tree = crate::tree::parse(&xml);
    crate::tree::warn(out, name, &tree);
    let Ok(tree) = tree else {
        return;
    };
    let mut stated = Vec::new();
    for node in tree.descendants().filter(|n| n.is_element()) {
        let key = match node.tag_name().name() {
            "title" => "title",
            "subject" => "subject",
            // In OpenDocument the plain creator is the last editor.
            "initial-creator" => "author",
            "creator" => "creator",
            "keywords" | "keyword" => "keywords",
            "description" => "description",
            "category" => "category",
            "created" | "creation-date" => "created",
            "modified" | "date" => "modified",
            _ => continue,
        };
        stated.push((key, node.text().unwrap_or_default().to_owned()));
    }
    let first = stated.iter().any(|(key, _)| *key == "author");
    let words: Vec<_> = stated
        .iter()
        .filter(|(k, _)| *k == "keywords")
        .map(|(_, v)| v.trim())
        .collect();
    let words = words.join(", ");
    publish(
        out,
        stated
            .iter()
            .filter(|(key, _)| *key != "keywords" && !(first && *key == "creator"))
            .map(|(key, value)| {
                (
                    if *key == "creator" { "author" } else { key },
                    value.as_str(),
                )
            })
            .chain([("keywords", words.as_str())]),
    );
}

// The package names the part. Most writers use the conventional path.
fn core_part<R: Read + Seek>(
    out: &mut Builder,
    package: &mut ZipArchive<R>,
    check: &mut bool,
) -> Option<String> {
    const RELS: &str = "_rels/.rels";
    *check = true;
    let xml = text(out, package, RELS)?;
    let tree = crate::tree::parse(&xml);
    crate::tree::warn(out, RELS, &tree);
    let tree = tree.ok()?;
    // The root relationship table is already open. An unusual main
    // target needs the same spelling in both Office readers.
    *check = tree.root_element().children().any(|n| {
        n.attribute("Type")
            .is_some_and(|kind| kind.ends_with("/officeDocument"))
            && n.attribute("Target").is_some_and(|target| {
                !matches!(
                    target.trim_start_matches('/'),
                    "word/document.xml" | "ppt/presentation.xml" | "xl/workbook.xml"
                )
            })
    });
    tree.descendants()
        .find(|n| {
            n.attribute("Type")
                .is_some_and(|t| t.ends_with("/core-properties"))
        })
        .and_then(|n| n.attribute("Target"))
        .map(|target| target.trim_start_matches('/').to_owned())
}

fn text<R: Read + Seek>(
    out: &mut Builder,
    package: &mut ZipArchive<R>,
    name: &str,
) -> Option<String> {
    package.index_for_name(name)?;
    let bytes = crate::tree::bytes(package, name);
    crate::tree::warn(out, name, &bytes);
    let bytes = bytes.ok()?;
    if name != "_rels/.rels" && crate::office::encoding::needs_conversion(&bytes) {
        crate::office::encoding::convert(out, name, &bytes)
    } else {
        String::from_utf8(bytes).ok()
    }
}

/// A binary Office file.
pub(crate) fn compound(out: &mut Builder, bytes: &[u8]) {
    let Ok(mut file) = office_oxide::cfb::CfbReader::new(Cursor::new(bytes)) else {
        return;
    };
    let Some(stated) = office_oxide::cfb::read_document_properties(&mut file) else {
        return;
    };
    let fields = [
        ("title", &stated.title),
        ("subject", &stated.subject),
        ("author", &stated.author),
        ("keywords", &stated.keywords),
        ("description", &stated.comments),
        ("category", &stated.category),
        ("created", &stated.created),
        ("modified", &stated.modified),
    ];
    publish(
        out,
        fields
            .into_iter()
            .filter_map(|(key, value)| Some((key, value.as_deref()?))),
    );
}

/// The information dictionary of a PDF file (ISO 32000-1, 14.3.3).
pub(crate) fn pdf(out: &mut Builder, pdf: &PdfDocument) {
    let Some(info) = pdf
        .trailer()
        .as_dict()
        .and_then(|trailer| pdf.resolve_object(trailer.get("Info")?).ok())
    else {
        return;
    };
    let read = |key: &str| {
        let value = pdf.resolve_object(info.as_dict()?.get(key)?).ok()?;
        Some(decode_pdf_text_string(value.as_string()?))
    };
    let stated = [
        ("title", read("Title")),
        ("subject", read("Subject")),
        ("author", read("Author")),
        ("keywords", read("Keywords")),
        ("created", read("CreationDate").and_then(|d| date(&d))),
        ("modified", read("ModDate").and_then(|d| date(&d))),
    ];
    publish(
        out,
        stated
            .iter()
            .filter_map(|(key, value)| Some((*key, value.as_deref()?))),
    );
}

/// Names of the files embedded in a PDF (ISO 32000-1, 7.11.4), such as the
/// members of a portfolio or the data of an electronic invoice. Their content
/// is not read.
pub(crate) fn attachments(out: &mut Builder, pdf: &PdfDocument) {
    let entry = |object: &Object, key: &str| pdf.resolve_object(object.as_dict()?.get(key)?).ok();
    let root = pdf
        .catalog()
        .ok()
        .and_then(|catalog| entry(&entry(&catalog, "Names")?, "EmbeddedFiles"));
    let mut names = Vec::new();
    let mut embedded = Embedded::default();
    let mut nodes: Vec<_> = root.into_iter().collect();
    let mut visits = 0;
    while let Some(node) = nodes.pop() {
        // A damaged tree can contain itself.
        visits += 1;
        if visits > ATTACHMENTS || names.len() >= ATTACHMENTS {
            break;
        }
        let list = |key| {
            let value = entry(&node, key);
            value
                .and_then(|v| Some(v.as_array()?.to_vec()))
                .unwrap_or_default()
        };
        for kid in list("Kids").iter().take(ATTACHMENTS).rev() {
            nodes.extend(pdf.resolve_object(kid));
        }
        // Keys and file specifications take turns.
        for file in list("Names").iter().skip(1).step_by(2).take(ATTACHMENTS) {
            let Ok(file) = pdf.resolve_object(file) else {
                continue;
            };
            let name = entry(&file, "UF").or_else(|| entry(&file, "F"));
            let name = name.and_then(|name| Some(decode_pdf_text_string(name.as_string()?)));
            // A file specification can also be an external reference. Only EF
            // identifies an embedded file, regardless of whether it has a name.
            if entry(&file, "EF").is_some_and(|ef| ef.as_dict().is_some_and(|d| !d.is_empty())) {
                embedded.file(name.as_deref().unwrap_or_default().as_bytes());
            }
            names.extend(name.filter(|name| !name.trim().is_empty()));
        }
    }
    embedded.publish(out);
    names.truncate(ATTACHMENTS);
    if !names.is_empty() {
        out.field("attachments", names);
    }
}

/// `D:20200825104328+08'00'` (ISO 32000-1, 7.9.4) as `2020-08-25T10:43:28+08:00`.
/// Everything after the year is optional. A date that cannot exist is left out.
fn date(stored: &str) -> Option<String> {
    let rest = stored.trim().trim_start_matches("D:");
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count().min(14);
    let (number, zone) = rest.split_at(digits);
    if digits < 4 || digits % 2 != 0 {
        return None;
    }
    let mut text = number[..4].to_owned();
    let parts = [
        ("-", 1, 12),
        ("-", 1, 31),
        ("T", 0, 23),
        (":", 0, 59),
        (":", 0, 59),
    ];
    for (i, (mark, least, most)) in parts.into_iter().enumerate() {
        let Some(part) = number.get(4 + 2 * i..6 + 2 * i) else {
            break;
        };
        if !(least..=most).contains(&part.parse::<u8>().ok()?) {
            return None;
        }
        text += mark;
        text += part;
    }
    let zone = zone.replace('\'', "");
    match zone.as_bytes() {
        [b'Z', ..] if digits == 14 => text.push('Z'),
        [b'+' | b'-', hour @ ..]
            if digits == 14
                && matches!(hour.len(), 2 | 4)
                && hour.iter().all(u8::is_ascii_digit) =>
        {
            text += &zone[..3];
            text.push(':');
            text += zone.get(3..5).unwrap_or("00");
        }
        _ => (),
    }
    Some(text)
}

/// The properties dialog of a drawing.
pub(crate) fn drawing(out: &mut Builder, stated: &acadrust::document::SummaryInfo) {
    publish(
        out,
        [
            ("title", stated.title.as_str()),
            ("subject", &stated.subject),
            ("author", &stated.author),
            ("keywords", &stated.keywords),
            ("description", &stated.comments),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Format, Limits};
    use serde_json::{Value, json};
    use std::{io::Write, path::Path};

    fn read(parts: &[(&str, &str)]) -> Value {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let mut out =
            Builder::new(Path::new("a.docx"), Format::Docx, b"x", Limits::default()).unwrap();
        package(&mut out, &mut ZipArchive::new(Cursor::new(bytes)).unwrap());
        assert!(out.doc.content.is_empty());
        out.doc
            .metadata
            .fields
            .remove("properties")
            .unwrap_or_default()
    }

    const CORE: &str = r#"<cp:coreProperties xmlns:cp="c" xmlns:dc="d" xmlns:t="t"><dc:title>Pump &amp; valve
        </dc:title><dc:creator>A</dc:creator><cp:keywords>key; word</cp:keywords><dc:subject> </dc:subject>
        <t:created>2014-12-13T22:02:00Z</t:created></cp:coreProperties>"#;

    #[test]
    fn the_package_relationship_names_the_part() {
        let expected = json!({"title":"Pump & valve","author":"A","keywords":"key; word","created":"2014-12-13T22:02:00Z"});
        assert_eq!(read(&[("docProps/core.xml", CORE)]), expected);
        let rels = r#"<Relationships><Relationship Type="x/metadata/core-properties" Target="/meta/core.xml"/></Relationships>"#;
        assert_eq!(
            read(&[("_rels/.rels", rels), ("meta/core.xml", CORE)]),
            expected
        );
    }

    #[test]
    fn open_document_names_the_first_author_and_lists_keywords() {
        let meta = r#"<o:document-meta xmlns:o="o" xmlns:dc="d" xmlns:m="m"><o:meta><dc:creator>Last</dc:creator>
            <m:initial-creator>First</m:initial-creator><m:keyword>one</m:keyword><m:keyword>two</m:keyword>
            <dc:date>2020-01-02</dc:date></o:meta></o:document-meta>"#;
        assert_eq!(
            read(&[("meta.xml", meta)]),
            json!({"author":"First","keywords":"one, two","modified":"2020-01-02"})
        );
    }

    #[test]
    fn nothing_is_invented_and_long_values_are_cut() {
        assert_eq!(read(&[("docProps/core.xml", "<broken")]), Value::Null);
        assert_eq!(
            read(&[("docProps/core.xml", "<a><title/></a>")]),
            Value::Null
        );
        let long = format!("<a><title>{}</title></a>", "值".repeat(LONGEST + 5));
        let title = read(&[("docProps/core.xml", &long)]);
        assert_eq!(
            title["title"].as_str().unwrap().chars().count(),
            LONGEST + 1
        );
    }

    #[test]
    fn pdf_dates_keep_their_precision() {
        for (stored, expected) in [
            ("D:20200825104328+08'00'", Some("2020-08-25T10:43:28+08:00")),
            ("D:20200825104328Z", Some("2020-08-25T10:43:28Z")),
            ("D:20200825104328-05", Some("2020-08-25T10:43:28-05:00")),
            ("20200825", Some("2020-08-25")),
            ("D:2020", Some("2020")),
            ("D:20201325", None),
            ("D:202", None),
            ("yesterday", None),
            ("", None),
        ] {
            assert_eq!(date(stored).as_deref(), expected, "{stored}");
        }
    }
}
