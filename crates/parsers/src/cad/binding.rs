//! Which space holds each top-level object of a drawing: model space, one of
//! the sheets, or none that the file proves.
//!
//! The decoder places each object in the space whose block record owns it.
//! A file can say otherwise: an ASCII DXF states, for each object, the owner
//! it names, its paper-space flag (group 67) and the block it is written in,
//! and for each layout the record it reads. Where the file binds an object
//! to a space by its own statements, that binding is read; where its
//! statements contradict each other, or name nothing it defines, the object
//! is read without a sheet.

use std::collections::{HashMap, HashSet};

use acadrust::{BlockRecord, CadDocument, Handle, objects::ObjectType};

/// The layout name under which objects are read whose space the file does
/// not prove.
pub(super) const NOT_STATED: &str = "(sheet not stated)";

fn hex(value: &[u8]) -> Option<u64> {
    u64::from_str_radix(std::str::from_utf8(value).ok()?, 16)
        .ok()
        .filter(|&h| h != 0)
}

/// Model space or a sheet, by the name of its block.
fn space(name: &str) -> bool {
    name.eq_ignore_ascii_case("*Model_Space") || paper(name)
}

fn paper(name: &str) -> bool {
    name.get(.."*Paper_Space".len())
        .is_some_and(|p| p.eq_ignore_ascii_case("*Paper_Space"))
}

/// Where a top-level object is written: in the ENTITIES section, or in the
/// block of model space or of a sheet, by its place among the blocks.
enum Written {
    Entities,
    Block(usize),
}

/// What the file writes about one top-level object: its handle, where it is
/// written, the owner it names and its paper-space flag.
struct Statement {
    handle: Option<u64>,
    written: Written,
    owner: Option<u64>,
    flag: Option<bool>,
}

/// What an ASCII DXF states about where its top-level objects are.
#[derive(Default)]
pub(super) struct Stored {
    /// The name of each block record by handle, from the table of records
    /// and from the BLOCK that writes the objects of each record.
    records: HashMap<u64, String>,
    /// Name, tab order and record handle of each layout.
    layouts: Vec<(String, i16, u64)>,
    /// Names of the spaces the objects are bound to, each once.
    spaces: Vec<String>,
    /// Each top-level object with the space the file proves for it.
    owners: Vec<(u64, Option<usize>)>,
    /// Top-level objects written without a handle.
    unhandled: usize,
    /// Objects whose owner names no record: their paper-space flag places them.
    pub(super) unnamed: usize,
    /// Objects whose owner, flag and block contradict each other.
    pub(super) contradicted: usize,
}

/// A space as the file binds it: its block, its layout and its objects.
pub(super) struct Placed {
    pub(super) space: String,
    pub(super) layout: Option<(String, i16)>,
    pub(super) handles: Vec<Handle>,
}

/// How the drawing is read when the file binds it otherwise than the
/// decoder: each space with its objects, and the objects of no proved space.
pub(super) struct Plan {
    pub(super) spaces: Vec<Placed>,
    pub(super) unplaced: Vec<Handle>,
    /// Objects read in another layout than the decoder holds them in, or in
    /// none.
    pub(super) moved: usize,
}

/// The layout name of a space without a layout object.
fn unnamed_layout(space: &str) -> String {
    if space.eq_ignore_ascii_case("*Model_Space") {
        "Model".to_owned()
    } else {
        space.to_owned()
    }
}

/// The layout of a block record as the decoder holds it.
pub(super) fn held_layout(doc: &CadDocument, def: &BlockRecord) -> Option<(String, i16)> {
    match doc.objects.get(&def.layout) {
        Some(ObjectType::Layout(l)) if !l.name.is_empty() => Some((l.name.clone(), l.tab_order)),
        _ => None,
    }
}

/// Scan an ASCII DXF for the statements that bind its objects.
pub(super) fn scan(bytes: &[u8]) -> Stored {
    #[derive(Default)]
    struct Item {
        kind: Vec<u8>,
        handle: Option<u64>,
        name: Option<String>,
        owner: Option<u64>,
        // The paper-space flag as written: 1, another value, or none.
        flag: Option<bool>,
        layout: bool,
        tab: i16,
        record: Option<u64>,
    }
    let mut out = Stored::default();
    // Records named by the BLOCK that writes their objects; the table of
    // records, when there is one, names them first.
    let mut written_by = vec![];
    let mut raw: Vec<Statement> = vec![];
    // The names of the blocks of model space and the sheets.
    let mut blocks: Vec<String> = vec![];
    let mut section: Vec<u8> = vec![];
    let mut naming = false;
    let mut block: Option<usize> = None;
    let mut group = false;
    let mut item = Item::default();
    let mut lines = bytes.split(|&ch| ch == b'\n');
    let mut finish = |item: &mut Item, section: &[u8], block: &mut Option<usize>| {
        let item = std::mem::take(item);
        let attached = matches!(
            item.kind.as_slice(),
            b"ATTRIB" | b"SEQEND" | b"VERTEX" | b"ENDBLK" | b"ENDSEC" | b"SECTION" | b"EOF" | b""
        );
        match (section, item.kind.as_slice()) {
            (b"TABLES", b"BLOCK_RECORD") => {
                if let (Some(h), Some(name)) = (item.handle, item.name) {
                    out.records.insert(h, name);
                }
            }
            (b"BLOCKS", b"BLOCK") => {
                *block = None;
                if let Some(name) = item.name.filter(|n| space(n)) {
                    if let Some(owner) = item.owner {
                        written_by.push((owner, name.clone()));
                    }
                    blocks.push(name);
                    *block = Some(blocks.len() - 1);
                }
            }
            (b"BLOCKS", b"ENDBLK") => *block = None,
            (b"BLOCKS", _) if !attached => {
                if let Some(b) = *block {
                    raw.push(Statement {
                        handle: item.handle,
                        written: Written::Block(b),
                        owner: item.owner,
                        flag: item.flag,
                    });
                }
            }
            (b"ENTITIES", _) if !attached => {
                raw.push(Statement {
                    handle: item.handle,
                    written: Written::Entities,
                    owner: item.owner,
                    flag: item.flag,
                });
            }
            (b"OBJECTS", b"LAYOUT") => {
                if let (Some(name), Some(record)) = (item.name, item.record) {
                    out.layouts.push((name, item.tab, record));
                }
            }
            _ => (),
        }
    };
    while let (Some(code), Some(raw_value)) = (lines.next(), lines.next()) {
        let value = raw_value.trim_ascii();
        match code.trim_ascii() {
            b"0" => {
                finish(&mut item, &section, &mut block);
                if value == b"SECTION" {
                    naming = true;
                } else if value == b"ENDSEC" {
                    section.clear();
                }
                item.kind = value.to_vec();
                group = false;
            }
            b"2" if naming => {
                section = value.to_vec();
                naming = false;
            }
            b"102" => group = value.starts_with(b"{"),
            b"5" => item.handle = hex(value),
            b"2" if matches!(item.kind.as_slice(), b"BLOCK_RECORD" | b"BLOCK") => {
                item.name = Some(String::from_utf8_lossy(value).into_owned());
            }
            b"330" if !group && item.kind == b"LAYOUT" && item.layout => item.record = hex(value),
            b"330" if !group && item.owner.is_none() => item.owner = hex(value),
            b"67" => item.flag = Some(value == b"1"),
            b"100" if item.kind == b"LAYOUT" => item.layout = value == b"AcDbLayout",
            b"1" if item.kind == b"LAYOUT" && item.layout => {
                item.name = Some(String::from_utf8_lossy(value).into_owned());
            }
            b"71" if item.kind == b"LAYOUT" && item.layout => {
                item.tab = std::str::from_utf8(value)
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(i16::MAX);
            }
            _ => (),
        }
    }
    finish(&mut item, &section, &mut block);
    for (owner, name) in written_by {
        if space(&name) {
            out.records.entry(owner).or_insert(name);
        }
    }
    let mut index: HashMap<String, usize> = HashMap::new();
    for Statement {
        handle,
        written,
        owner,
        flag,
    } in raw
    {
        let Some(handle) = handle else {
            out.unhandled += 1;
            continue;
        };
        let named = owner.map(|o| out.records.get(&o));
        let proved = match (written, named) {
            // An object stands in the block it is written in, unless its
            // owner names another record or its flag says paper space in the
            // block of model space.
            (Written::Block(b), Some(Some(n))) if !n.eq_ignore_ascii_case(&blocks[b]) => None,
            (Written::Block(b), _) if flag == Some(true) && !paper(&blocks[b]) => None,
            (Written::Block(b), _) => Some(blocks[b].clone()),
            // In the ENTITIES section the owner names the space; a flag the
            // object writes must agree.
            (Written::Entities, Some(Some(n)))
                if space(n) && flag.is_none_or(|f| f == paper(n)) =>
            {
                Some(n.clone())
            }
            (Written::Entities, Some(Some(_))) => None,
            // An owner that names no record leaves the flag, which an object
            // without an owner has alone: absent or 0 is model space.
            (Written::Entities, named) => {
                out.unnamed += usize::from(named.is_some());
                Some(
                    if flag == Some(true) {
                        "*Paper_Space"
                    } else {
                        "*Model_Space"
                    }
                    .to_owned(),
                )
            }
        };
        out.contradicted += usize::from(proved.is_none());
        let proved = proved.map(|name| {
            let key = name.to_ascii_lowercase();
            *index.entry(key).or_insert_with(|| {
                out.spaces.push(name);
                out.spaces.len() - 1
            })
        });
        out.owners.push((handle, proved));
    }
    out
}

impl Stored {
    /// Whether the statements can be matched to the objects the decoder
    /// holds: every top-level object is written with its handle.
    pub(super) fn usable(&self) -> bool {
        self.unhandled == 0
    }

    /// How the file binds the objects the decoder holds, when that is not
    /// how the decoder places them. `None` when both agree, or when the file
    /// writes objects without handles and its statements cannot be matched.
    pub(super) fn plan(&self, doc: &CadDocument, roots: &[&BlockRecord]) -> Option<Plan> {
        if self.unhandled > 0 {
            return None;
        }
        let held = |h: &Handle| doc.get_entity(*h).is_some();
        let mut placed: HashMap<u64, usize> = HashMap::new();
        for (i, def) in roots.iter().enumerate() {
            for h in def.entity_handles.iter().filter(|h| held(h)) {
                placed.entry(h.value()).or_insert(i);
            }
        }
        // Each object is read in a layout: the decoder's, by the record that
        // holds it; the file's, by the space it proves and that space's layout.
        let layouts = self.layouts_by_space();
        let held_names: Vec<String> = roots
            .iter()
            .map(|d| held_layout(doc, d).map_or_else(|| unnamed_layout(&d.name), |l| l.0))
            .collect();
        let mut root_of: HashMap<String, usize> = HashMap::new();
        for (i, r) in roots.iter().enumerate() {
            root_of.entry(r.name.to_ascii_lowercase()).or_insert(i);
        }
        let file_names: Vec<String> = self
            .spaces
            .iter()
            .map(|space| match layouts.get(&space.to_ascii_lowercase()) {
                Some((name, _)) => name.clone(),
                None => root_of
                    .get(&space.to_ascii_lowercase())
                    .map_or_else(|| unnamed_layout(space), |&i| held_names[i].clone()),
            })
            .collect();
        let moved = self
            .owners
            .iter()
            .filter(|&&(h, proved)| {
                held(&Handle::new(h))
                    && placed.get(&h).map(|&i| &held_names[i]) != proved.map(|s| &file_names[s])
            })
            .count();
        if moved == 0 {
            return None;
        }
        let known: HashSet<u64> = self.owners.iter().map(|&(h, _)| h).collect();
        let mut spaces: Vec<Placed> = roots
            .iter()
            .map(|def| Placed {
                space: def.name.clone(),
                layout: None,
                handles: vec![],
            })
            .collect();
        let mut by_name: HashMap<String, usize> = spaces
            .iter()
            .enumerate()
            .map(|(i, p)| (p.space.to_ascii_lowercase(), i))
            .collect();
        let mut unplaced = vec![];
        for &(h, proved) in &self.owners {
            let id = Handle::new(h);
            if !held(&id) {
                continue;
            }
            let Some(s) = proved else {
                unplaced.push(id);
                continue;
            };
            let name = &self.spaces[s];
            let at = *by_name.entry(name.to_ascii_lowercase()).or_insert_with(|| {
                spaces.push(Placed {
                    space: name.clone(),
                    layout: None,
                    handles: vec![],
                });
                spaces.len() - 1
            });
            spaces[at].handles.push(id);
        }
        // Objects the scan does not know stay where the decoder holds them.
        for (i, def) in roots.iter().enumerate() {
            let rest = def
                .entity_handles
                .iter()
                .filter(|h| held(h) && !known.contains(&h.value()));
            spaces[i].handles.extend(rest);
        }
        for p in &mut spaces {
            p.layout = layouts.get(&p.space.to_ascii_lowercase()).cloned();
        }
        Some(Plan {
            spaces,
            unplaced,
            moved,
        })
    }

    /// Each layout by the name of the space its record names.
    fn layouts_by_space(&self) -> HashMap<String, (String, i16)> {
        let mut out = HashMap::new();
        for (name, tab, record) in &self.layouts {
            if let Some(space) = self.records.get(record).filter(|s| space(s)) {
                out.entry(space.to_ascii_lowercase())
                    .or_insert_with(|| (name.clone(), *tab));
            }
        }
        out
    }
}

/// Without a binding of the file's own, as in a DWG: the objects whose owner
/// is not the record of the space that holds them.
pub(super) fn unfitting(doc: &CadDocument, roots: &[&BlockRecord]) -> HashSet<Handle> {
    let mut out = HashSet::new();
    for def in roots {
        for &h in &def.entity_handles {
            if let Some(e) = doc.get_entity(h) {
                let owner = e.common().owner_handle;
                if !owner.is_null() && owner != def.handle {
                    out.insert(h);
                }
            }
        }
    }
    out
}
