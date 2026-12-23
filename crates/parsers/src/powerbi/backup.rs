//! The MS-XLDM §2.1 header, virtual directory and log identify the catalogue.
//! Only byte ranges are used. The server paths in the log are never opened.
use super::*;
use crate::tree::Node;
use std::{io::Read, ops::Range};

const SIGNATURE: &str = "STREAM_STORAGE_SIGNATURE_)!@#$%^&*(";
const X9: &str = "This backup was created using XPress9 compression.\0";

fn bad() -> Error {
    invalid("invalid Power BI backup directory")
}

fn field<'a>(node: Node<'a, '_>, name: &str) -> Result<&'a str> {
    let mut nodes = node.children().filter(|n| n.has_tag_name(name));
    let text = nodes.next().and_then(|n| n.text()).ok_or_else(bad)?;
    if nodes.next().is_some() {
        return Err(bad());
    }
    Ok(text)
}

fn number(node: Node<'_, '_>, name: &str) -> Result<usize> {
    field(node, name)?.parse().map_err(|_| bad())
}

fn range(node: Node<'_, '_>, end: usize) -> Result<std::ops::Range<usize>> {
    let offset = number(node, "m_cbOffsetHeader")?;
    let size = number(
        node,
        if node.has_tag_name("BackupLog") {
            "DataSize"
        } else {
            "Size"
        },
    )?;
    if offset < 4096
        || offset > end
        || size > end - offset
        || (size == 0 && node.has_tag_name("BackupLog"))
    {
        return Err(bad());
    }
    Ok(offset..offset + size)
}

fn check_flags(node: Node<'_, '_>) -> Result<()> {
    if !node.has_tag_name("BackupLog") {
        return Err(bad());
    }
    for child in node.children().filter(Node::is_element) {
        let name = child.tag_name().name();
        if matches!(
            name,
            "EncryptionFlag" | "Fault" | "ApplyCompression" | "CompressionFlag" | "ErrorCode"
        ) && !matches!(child.text(), Some("false" | "0"))
        {
            return Err(if name == "EncryptionFlag" {
                protected()
            } else {
                bad()
            });
        }
    }
    Ok(())
}

/// DataModel is usually a stored member, but a deflated one is also
/// allowed. Stream it once into a private seekable file.
fn stream(
    package: &mut Package<'_>,
    limit: usize,
    accept: impl FnMut(usize, &[u8]) -> Result<()>,
) -> Result<usize> {
    let mut part = package.zip.by_name("DataModel").map_err(invalid)?;
    let size = usize::try_from(part.size()).map_err(invalid)?;
    let mut header = [0u8; 102];
    part.read_exact(&mut header).map_err(|_| bad())?;
    let compressed = header
        .iter()
        .copied()
        .eq(X9.encode_utf16().flat_map(u16::to_le_bytes));
    if !compressed {
        return Err(invalid("unrecognized Power BI binary model encoding"));
    }
    let total = xpress::stream(
        &mut part,
        size.checked_sub(header.len()).ok_or_else(bad)?,
        limit,
        accept,
    )?;
    if part.read(&mut [0]).map_err(|_| bad())? != 0 {
        return Err(bad());
    }
    Ok(total)
}

fn header(bytes: &[u8], limits: &mut Limits) -> Result<(usize, Range<usize>, bool)> {
    let head = decode(bytes)?;
    let head = head
        .strip_prefix(SIGNATURE)
        .ok_or_else(bad)?
        .trim_end_matches('\0');
    let header = tree::parse(head).map_err(|_| bad())?;
    let root = header.root_element();
    check_flags(root)?;
    if number(root, "m_cbOffsetData")? != 4096 {
        return Err(bad());
    }
    let count = number(root, "Files")?;
    let limit = office::package_limit(limits);
    if count > limit {
        return Err(Error::Limit("max_entries", limit));
    }
    limits.max_package_entries = Some(limit - count);
    // The package version can change independently of the storage format.
    let rows_supported = field(root, "BackupRestoreSyncVersion").ok() == Some("140");
    Ok((count, range(root, usize::MAX)?, rows_supported))
}

pub(super) struct Directory {
    pub(super) rows_supported: bool,
    file: std::fs::File,
    paths: BTreeMap<String, Option<Range<usize>>>,
}

pub(super) fn catalogue(package: &mut Package<'_>) -> Result<(Vec<u8>, Directory)> {
    let mut limits = package.remaining;
    use std::io::Write;
    let mut backup = Directory {
        rows_supported: false,
        file: tempfile::tempfile()?,
        paths: BTreeMap::new(),
    };
    let total = stream(package, limits.max_archive_bytes, |_, chunk| {
        backup.file.write_all(chunk)?;
        Ok(())
    })?;
    let (count, dir, rows_supported) = header(&backup.bytes(&(0..4096))?, &mut limits)?;
    backup.rows_supported = rows_supported;
    if dir.end > total {
        return Err(bad());
    }
    limits.max_archive_bytes -= total;
    package.remaining = limits;
    let raw = decode(&backup.bytes(&dir)?)?;
    let directory = tree::parse(&raw)?;
    let root = directory.root_element();
    if !root.has_tag_name("VirtualDirectory") {
        return Err(bad());
    }
    let mut files = BTreeMap::new();
    let mut spans = Vec::new();
    for node in root.children().filter(Node::is_element) {
        if files.len() >= count
            || !node.has_tag_name("BackupFile")
            || field(node, "Delete")? != "false"
        {
            return Err(bad());
        }
        let name = field(node, "Path")?;
        let span = range(node, dir.start)?;
        if name.len() > 1024 || files.insert(name, span.clone()).is_some() {
            return Err(bad());
        }
        if !span.is_empty() {
            spans.push(span);
        }
    }
    spans.sort_unstable_by_key(|s| s.start);
    if files.len() != count || spans.windows(2).any(|p| p[0].end > p[1].start) {
        return Err(bad());
    }
    let log = decode(&backup.bytes(files.get("LOG").ok_or_else(bad)?)?)?;
    let doc = tree::parse(&log).map_err(|_| bad())?;
    let root = doc.root_element();
    check_flags(root)?;
    let mut db = None;
    let mut paths = BTreeMap::new();
    let mut used = std::collections::HashSet::new();
    for file in root.descendants().filter(|n| n.has_tag_name("BackupFile")) {
        let path = field(file, "Path")?;
        let leaf = path.rsplit(['\\', '/']).next().ok_or_else(bad)?;
        let key = field(file, "StoragePath")?;
        let Some(part) = files.get(key) else {
            continue;
        };
        if leaf.eq_ignore_ascii_case("metadata.sqlitedb") {
            if number(file, "Size")? != part.len() || db.replace(part).is_some() {
                return Err(bad());
            }
        } else if leaf.ends_with(".idf")
            || leaf.ends_with(".idfmeta")
            || leaf.ends_with(".dictionary")
        {
            // Never choose between two identical basenames, even when
            // the log puts them in different folders.
            if !used.insert(key) {
                return Err(bad());
            }
            let span = (number(file, "Size")? == part.len()).then(|| part.clone());
            paths
                .entry(leaf.to_owned())
                .and_modify(|v| *v = None)
                .or_insert(span);
        }
    }
    backup.paths = paths;
    Ok((backup.bytes(db.ok_or_else(bad)?)?, backup))
}

impl Directory {
    pub(super) fn span(&self, name: &str) -> Option<Range<usize>> {
        self.paths.get(name)?.clone()
    }

    pub(super) fn bytes(&mut self, span: &Range<usize>) -> Result<Vec<u8>> {
        use std::io::{Seek, SeekFrom};
        self.file.seek(SeekFrom::Start(span.start as u64))?;
        let mut bytes = Vec::new();
        self.file
            .by_ref()
            .take(span.len() as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() != span.len() {
            return Err(bad());
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn row_counts_follow_table_names_even_if_the_dictionary_order_differs() {
        let mut out = Builder::new(
            std::path::Path::new("x.pbix"),
            Format::Pbix,
            &[],
            Limits::default(),
        )
        .unwrap();
        out.field(
            "powerbi_model",
            serde_json::json!({"tables":[{"name":"B"},{"name":"A"}]}),
        );
        let mut plan = storage::Plan::new(Directory {
            rows_supported: true,
            file: tempfile::tempfile().unwrap(),
            paths: BTreeMap::new(),
        });
        plan.table(1, "A");
        plan.tables.get_mut(&1).unwrap().total = Some(7);
        rows::render(&mut out, plan, false, 1000).unwrap();
        let tables = &out.doc.metadata.fields["powerbi_model"]["tables"];
        assert_eq!(tables[1]["row_count"], 7);
        assert!(tables[0].get("row_count").is_none());
    }

    #[test]
    fn backup_offsets_and_counts_are_checked() {
        for (offset, count) in [(0, 2), (usize::MAX, 2), (4096, usize::MAX)] {
            let text = format!(
                "\u{feff}{SIGNATURE}<BackupLog><m_cbOffsetData>4096</m_cbOffsetData><Files>{count}</Files><DataSize>2</DataSize><m_cbOffsetHeader>{offset}</m_cbOffsetHeader></BackupLog>"
            );
            let mut bytes: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            bytes.resize(4098, 0);
            assert!(header(&bytes[..4096], &mut Limits::default()).is_err());
        }
    }
}
