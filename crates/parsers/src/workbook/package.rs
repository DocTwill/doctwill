//! Parts of the package that no cell holds, each read within the limits of `tree`.
//!
//! A part that is too large or broken counts as lost, and the rest of the workbook goes on without
//! it.
use std::io::Cursor;
use zip::ZipArchive;

/// Bytes of all these parts together. The largest part of them in an ordinary workbook is the list
/// of its names, with some hundred kilobytes.
const ALL: usize = 96 << 20;

pub(super) struct Package<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    left: usize,
    /// Parts that are there and could not be read.
    pub lost: Vec<String>,
}

/// One relationship of a part.
pub(super) struct Link {
    pub id: String,
    /// The last word of its type, such as `comments`.
    pub kind: String,
    /// The path in the package, or the target as it stands when it lies outside.
    pub target: String,
    pub external: bool,
}

impl<'a> Package<'a> {
    pub fn open(bytes: &'a [u8]) -> Option<Self> {
        Some(Self {
            zip: ZipArchive::new(Cursor::new(bytes)).ok()?,
            left: ALL,
            lost: Vec::new(),
        })
    }

    pub fn text(&mut self, path: &str) -> Option<String> {
        crate::sheet_media::find(&self.zip, path)?;
        let text = crate::tree::text(&mut self.zip, path).ok();
        let text = text.filter(|text| text.len() <= self.left);
        match &text {
            Some(text) => self.left -= text.len(),
            None => self.lost.push(path.to_owned()),
        }
        text
    }

    /// Read an optional XML part (UTF-8 or UTF-16 with BOM) without marking unrelated parts lost.
    pub fn optional_xml(&mut self, path: &str) -> Option<String> {
        let index = crate::sheet_media::find(&self.zip, path)?;
        let exact = self.zip.name_for_index(index)?.ok()?.into_owned();
        let bytes = crate::tree::bytes(&mut self.zip, &exact).ok()?;
        let text = match bytes.as_slice() {
            [0xff, 0xfe, rest @ ..] => encoding_rs::UTF_16LE
                .decode_without_bom_handling_and_without_replacement(rest)?
                .into_owned(),
            [0xfe, 0xff, rest @ ..] => encoding_rs::UTF_16BE
                .decode_without_bom_handling_and_without_replacement(rest)?
                .into_owned(),
            _ => String::from_utf8(bytes).ok()?,
        };
        if text.len() > self.left {
            return None;
        }
        self.left -= text.len();
        Some(text)
    }

    pub fn has(&self, path: &str) -> bool {
        crate::sheet_media::find(&self.zip, path).is_some()
    }

    /// Whether the archive contains any worksheet comment or threaded-comment XML part.
    pub fn has_comment_parts(&self) -> bool {
        self.zip.file_names().flatten().any(|name| {
            let lower = name.trim_start_matches('/').to_ascii_lowercase();
            lower.ends_with(".xml") && !lower.contains("_rels/") && lower.contains("comment")
        })
    }

    pub fn remaining(&self) -> usize {
        self.left
    }

    /// Custom XML item parts in package order, skipping `itemProps` and `_rels`.
    pub fn custom_xml_parts(&self) -> Vec<String> {
        let mut found = Vec::new();
        for name in self.zip.file_names().flatten() {
            let clean = name.trim_start_matches('/');
            let lower = clean.to_ascii_lowercase();
            if lower.starts_with("customxml/")
                && lower.ends_with(".xml")
                && !lower.contains("_rels/")
                && !lower
                    .rsplit('/')
                    .next()
                    .is_some_and(|file| file.starts_with("itemprops"))
            {
                found.push(clean.to_owned());
            }
        }
        found
    }

    /// The relationships of a part in the order of its file.
    pub fn links(&mut self, part: &str) -> Vec<Link> {
        let Some((folder, name)) = part.rsplit_once('/') else {
            return Vec::new();
        };
        let Some(xml) = self.text(&format!("{folder}/_rels/{name}.rels")) else {
            return Vec::new();
        };
        let Ok(tree) = crate::tree::parse(&xml) else {
            return Vec::new();
        };
        let links = tree.descendants().filter_map(|node| {
            let target = node.attribute("Target")?;
            let external = node.attribute("TargetMode") == Some("External");
            let kind = node.attribute("Type").unwrap_or_default();
            Some(Link {
                id: node.attribute("Id")?.to_owned(),
                kind: kind.rsplit('/').next().unwrap_or_default().to_owned(),
                target: match external {
                    true => target.to_owned(),
                    false => crate::sheet_media::relative(part, target)?,
                },
                external,
            })
        });
        links.collect()
    }
}
