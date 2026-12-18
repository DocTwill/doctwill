//! A placement index over the existing occurrence stream. Handles identify source
//! entities, not placements: every reused child and every array cell has its own id.
use super::{handle, xyz};
use acadrust::{
    BlockRecord, CadDocument, Handle,
    entities::{AttributeDefinition, AttributeEntity},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn units(code: i16) -> Value {
    let raw = code.to_string();
    // Keep the public short labels for common codes. In particular, never
    // merge US survey units with their international counterparts.
    let label = match code {
        3 => "mi",
        8 => "microinch",
        9 => "mil",
        10 => "yd",
        11 => "angstrom",
        12 => "nm",
        15 => "dam",
        16 => "hm",
        17 => "Gm",
        18 => "au",
        19 => "ly",
        20 => "pc",
        21 => "US survey ft",
        22 => "US survey in",
        23 => "US survey yd",
        24 => "US survey mi",
        _ => super::super::dxf::units(&raw),
    };
    json!({"code":code, "label":(!label.is_empty()).then_some(label)})
}

fn reference(h: Handle) -> Option<String> {
    (h.value() != 0).then(|| handle(h))
}

#[derive(Default)]
struct Group {
    roots: usize,
    ids: Vec<usize>,
    dynamic: Value,
}

#[derive(Default)]
struct Layout {
    roots: Vec<usize>,
    blocks: BTreeMap<String, Group>,
}

#[derive(Default)]
pub(super) struct Assembly {
    instances: Vec<Value>,
    // Zero-based slots in instances, not occurrence IDs.
    path: Vec<usize>,
    current: Layout,
    layouts: Vec<Value>,
    attribute_count: usize,
    pub truncated: bool,
}

impl Assembly {
    pub fn begin(&mut self, id: usize, source: &Value, child: Option<&BlockRecord>) {
        let block = source["block"].as_str().unwrap();
        // CAD names can be case-insensitive. Preserve the placed spelling in
        // each instance but group references under the resolved record name.
        let name = child.map_or(block, |v| &v.name);
        let group = self.current.blocks.entry(name.to_owned()).or_default();
        group.ids.push(id);
        group.dynamic = source["dynamic"]["block"].clone();
        if let Some(&parent) = self.path.last() {
            self.instances[parent]["children"]
                .as_array_mut()
                .unwrap()
                .push(json!(id));
        } else {
            self.current.roots.push(id);
            group.roots += 1;
        }
        self.path.push(self.instances.len());
        self.instances.push(json!({
            "id":id,"parent":source["parent"],"children":[],
            "layout":source["layout"],"layer":source["layer"],"array":source["array"],
            "definition":source["definition"],"handle":source["handle"],"block":block,
            "block_handle":child.and_then(|v|reference(v.handle)),
            "dynamic_block":source["dynamic"]["block"],
            "block_units":child.map(|v|units(v.units)),
            "resolution":match child {
                None => "unresolved",
                Some(v) if v.flags.is_xref || v.flags.is_xref_overlay => "external",
                Some(_) => "internal",
            },
            "attributes":[],
        }));
    }

    pub fn end(&mut self) {
        self.path.pop();
    }

    // Preserve stored coordinates, not a guessed world point. ATTRIB is in
    // the owner's space (before array offsets). ATTDEF is definition-local.
    // An absent variable ATTRIB is not evidence for its definition's default.
    pub fn attribute(&mut self, record: Attribute<'_>, layer: &str, visible: bool, limit: usize) {
        let Some(&slot) = self.path.last() else {
            return;
        };
        if self.attribute_count >= limit {
            self.truncated = true;
            return;
        }
        self.attribute_count += 1;
        let mut attr = match record {
            Attribute::Attached(a) => json!({
                "entity":"ATTRIB", "handle":reference(a.common.handle),
                "owner_handle":reference(a.common.owner_handle),
                "definition_handle":reference(a.attdef_handle),
                "tag":a.tag, "value":a.value, "source_layer":a.common.layer,
                "space":"owner_ocs", "position":xyz(a.insertion_point), "normal":xyz(a.normal),
                "mtext":a.embedded_mtext.as_ref().map(|v| &v.value),
            }),
            Attribute::Constant(a) => json!({
                "entity":"ATTDEF", "handle":reference(a.common.handle),
                "owner_handle":reference(a.common.owner_handle),
                "definition_handle":reference(a.common.handle),
                "tag":a.tag, "value":a.default_value, "source_layer":a.common.layer,
                "space":"definition_ocs", "position":xyz(a.insertion_point), "normal":xyz(a.normal),
                "mtext":a.embedded_mtext.as_ref().map(|v| &v.value),
            }),
        };
        attr["layer"] = json!(layer);
        attr["visible"] = json!(visible);
        self.instances[slot]["attributes"]
            .as_array_mut()
            .unwrap()
            .push(attr);
    }

    /// Close a layout. `definition` and `model_space` are `None` for objects
    /// whose space the file does not prove.
    pub fn finish_layout(
        &mut self,
        definition: Option<&str>,
        model_space: Option<bool>,
        layout: &str,
    ) {
        debug_assert!(self.path.is_empty());
        let Layout { roots, blocks } = std::mem::take(&mut self.current);
        let count: usize = blocks.values().map(|group| group.ids.len()).sum();
        let groups = blocks
            .into_iter()
            .map(|(name, group)| {
                let total = group.ids.len();
                json!({"block":name,"dynamic_block":group.dynamic,"count":total,
                "root_count":group.roots,"nested_count":total-group.roots,"instances":group.ids})
            })
            .collect::<Vec<_>>();
        self.layouts.push(json!({
            "name":layout, "definition":definition, "model_space":model_space,
            "roots":roots, "instance_count":count, "blocks":groups,
        }));
    }

    pub fn finish(self, doc: &CadDocument, partial: bool) -> Value {
        let mut output = json!({"schema":"doctwill.cad.assembly.v1",
            "units":units(doc.header.insertion_units), "partial":partial || self.truncated,
            "attributes_truncated":self.truncated, "instance_count":self.instances.len()});
        output["layouts"] = Value::Array(self.layouts);
        output["instances"] = Value::Array(self.instances);
        output
    }
}

pub(super) enum Attribute<'a> {
    Attached(&'a AttributeEntity),
    Constant(&'a AttributeDefinition),
}
