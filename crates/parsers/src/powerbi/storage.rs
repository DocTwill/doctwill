//! A storage reference is usable only through a visible model object,
//! with matching forward and reverse IDs all the way to the segment map.
use super::*;
use sqlite::{Catalog, Row};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

type Id = i64;
#[derive(Clone, Copy)]
pub(super) struct Map {
    pub rows: usize,
    pub segments: usize,
    pub per_segment: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Encoding {
    pub kind: i64,
    pub ty: i64,
    pub base: i64,
    pub last: Option<i64>,
    pub flags: Option<i64>,
    pub magnitude: f64,
}

pub(super) struct Stored {
    pub data: Range<usize>,
    pub meta: Range<usize>,
    pub dictionary: Option<Range<usize>>,
    pub encoding: Encoding,
}
pub(super) struct Column {
    pub name: String,
    pub ty: i64,
    id: Id,
    storage: Option<Id>,
    pub stored: Option<Stored>,
}
pub(super) struct Table {
    pub name: String,
    pub columns: Vec<Column>,
    parts: Vec<(Id, Id, bool)>,
    pub map: Option<Map>,
    pub total: Option<usize>,
    pub calculated: bool,
}
pub(super) struct Plan {
    pub tables: BTreeMap<Id, Table>,
    pub directory: backup::Directory,
    pub permissions: bool,
}

fn count(row: &Row<'_>, key: &str) -> Result<usize> {
    usize::try_from(row.number(key)?).map_err(|_| invalid("invalid stored row count"))
}

fn index<T>(
    db: &mut Catalog<'_>,
    table: &str,
    mut value: impl FnMut(&Row<'_>) -> Result<T>,
) -> Result<HashMap<Id, T>> {
    let mut map = HashMap::new();
    db.visit(table, |row| {
        let key = row.number("ID")?;
        if key <= 0 || map.insert(key, value(&row)?).is_some() {
            return Err(invalid("duplicate Power BI storage ID"));
        }
        Ok(())
    })?;
    Ok(map)
}

impl Plan {
    pub fn new(directory: backup::Directory) -> Self {
        Self {
            tables: BTreeMap::new(),
            directory,
            permissions: false,
        }
    }
    pub fn table(&mut self, id: Id, name: &str) {
        self.tables.insert(
            id,
            Table {
                name: name.to_owned(),
                columns: Vec::new(),
                parts: Vec::new(),
                map: None,
                total: None,
                calculated: false,
            },
        );
    }
    pub fn column(&mut self, parent: Id, name: &str, ty: i64, row: &Row<'_>) -> Result<()> {
        if let Some(table) = self.tables.get_mut(&parent) {
            let ready = row.optional("State")? == Some(1);
            table.columns.push(Column {
                name: name.to_owned(),
                ty,
                id: row.number("ID")?,
                storage: row.optional("ColumnStorageID")?.filter(|_| ready),
                stored: None,
            });
        }
        Ok(())
    }
    pub fn partition(&mut self, parent: Id, row: &Row<'_>) -> Result<()> {
        if let Some(table) = self.tables.get_mut(&parent)
            && let (Some(id), Some(storage)) =
                (row.optional("ID")?, row.optional("PartitionStorageID")?)
            && storage > 0
            && (row.optional("Mode")? == Some(0)
                || (row.optional("Mode")? == Some(2) && row.optional("Type")? == Some(2)))
        {
            table
                .parts
                .push((id, storage, row.optional("State")? == Some(1)));
            table.calculated |= row.optional("Type")? == Some(2);
        }
        Ok(())
    }
    pub fn resolve(&mut self, db: &mut Catalog<'_>, selected: Option<&str>) -> Result<()> {
        for permission in ["TablePermission", "ColumnPermission"] {
            db.visit(permission, |_| {
                self.permissions = true;
                Ok(())
            })?;
        }
        let parts = index(db, "PartitionStorage", |r| {
            Ok((r.number("PartitionID")?, r.number("SegmentMapStorageID")?))
        })?;
        let maps = index(db, "SegmentMapStorage", |r| {
            // Desktop uses type 3 for a single segment and type 1 for
            // multiple segments with a fixed capacity and a short tail.
            let segments = count(r, "SegmentCount")?;
            let supported = matches!(
                (r.optional("Type")?, segments),
                (Some(3), 1) | (Some(1), 2..)
            );
            Ok((
                r.number("PartitionStorageID")?,
                supported,
                Map {
                    rows: count(r, "RecordCount")?,
                    segments,
                    per_segment: count(r, "RecordsPerSegment")?,
                },
            ))
        })?;
        let columns = index(db, "ColumnStorage", |r| {
            Ok((
                r.number("ColumnID")?,
                r.number("DictionaryStorageID")?,
                r.optional("Statistics_MinDataID")?,
            ))
        })?;
        let dicts = index(db, "DictionaryStorage", |r| {
            Ok((
                r.number("ColumnStorageID")?,
                r.number("StorageFileID")?,
                Encoding {
                    kind: r.number("Type")?,
                    ty: r.number("DataType")?,
                    base: r.number("BaseId")?,
                    last: r.optional("LastId")?,
                    flags: r.optional("DictionaryFlags")?,
                    magnitude: r.real("Magnitude")?,
                },
            ))
        })?;
        let mut segments = HashMap::new();
        db.visit("ColumnPartitionStorage", |r| {
            let key = (
                r.number("ColumnStorageID")?,
                r.number("PartitionStorageID")?,
            );
            let ids = (
                r.number("ID")?,
                r.number("SegmentStorageID")?,
                r.number("StorageFileID")?,
                r.optional("State")? == Some(1),
            );
            if segments.insert(key, ids).is_some() {
                return Err(invalid("ambiguous column partition"));
            }
            Ok(())
        })?;
        let meta = index(db, "SegmentStorage", |r| {
            Ok((
                r.number("ColumnPartitionStorageID")?,
                count(r, "SegmentCount")?,
                r.number("StorageFileID")?,
            ))
        })?;
        let files = index(db, "StorageFile", |r| {
            Ok((
                r.text("FileName")?.to_owned(),
                r.optional("OwnerID")?,
                r.optional("OwnerType")?,
            ))
        })?;
        let mut names = HashSet::new();
        let mut ambiguous = HashSet::new();
        for (name, _, _) in files.values() {
            if !names.insert(name) {
                ambiguous.insert(name);
            }
        }
        let mut used = HashSet::new();
        for table in self.tables.values_mut() {
            if selected.is_some_and(|s| s != table.name) {
                continue;
            }
            let matching = |&(id, storage, ready): &(Id, Id, bool)| -> Option<(Map, bool)> {
                let &(owner, map_id) = parts.get(&storage)?;
                let &(back, supported, map) = maps.get(&map_id)?;
                (owner == id && back == storage).then_some((map, ready && supported))
            };
            if !table.parts.is_empty() {
                table.total = table
                    .parts
                    .iter()
                    .try_fold(0usize, |sum, p| sum.checked_add(matching(p)?.0.rows));
            }
            let [part] = table.parts.as_slice() else {
                continue;
            };
            let Some((map, true)) = matching(part) else {
                continue;
            };
            table.map = Some(map);
            for col in &mut table.columns {
                col.stored = col.storage.and_then(|key| {
                    let &(owner, dict_id, first) = columns.get(&key)?;
                    let &(back, file, encoding) = dicts.get(&dict_id)?;
                    // Empty hash dictionaries have only the null ID.
                    if encoding.kind == 1 && first != Some(if file == 0 { 2 } else { 3 }) {
                        return None;
                    }
                    let &(cp, seg, data, ready) = segments.get(&(key, part.1))?;
                    let &(parent, n, meta_id) = meta.get(&seg)?;
                    if !ready || owner != col.id || key != back || parent != cp || n != map.segments
                    {
                        return None;
                    }
                    let mut span = |id, owner, kind, ext: &str| {
                        let (name, owner_id, owner_type) = files.get(&id)?;
                        if *owner_id != Some(owner)
                            || *owner_type != Some(kind)
                            || ambiguous.contains(name)
                        {
                            return None;
                        }
                        let range = self.directory.span(name)?;
                        if !name.ends_with(ext) || !used.insert(range.start) {
                            return None;
                        }
                        Some(range)
                    };
                    Some(Stored {
                        data: span(data, cp, 23, ".idf")?,
                        meta: span(meta_id, seg, 24, ".idfmeta")?,
                        dictionary: if file == 0 {
                            None
                        } else {
                            Some(span(file, dict_id, 22, ".dictionary")?)
                        },
                        encoding,
                    })
                });
            }
        }
        Ok(())
    }
}
