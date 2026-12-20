//! A document-level evidence envelope. Preserve raw values separately from the
//! expressions that produced them and never present a cached result as recalculated.
use crate::{Document, Format, Kind, Source, Table};
use serde::Serialize;
use serde_json::{Value, json};
use std::{borrow::Cow, collections::BTreeMap};

#[derive(Serialize)]
pub struct AgentView<'a> {
    schema: &'static str,
    document: Value,
    metadata: BTreeMap<&'a str, &'a Value>,
    prose: Vec<Item<'a>>,
    data: Data<'a>,
    program: Program<'a>,
    drawing: Option<&'a Value>,
    media: Vec<Value>,
    relations: Vec<Value>,
    quality: Value,
}

#[derive(Serialize)]
struct Item<'a> {
    id: String,
    kind: Kind,
    source: &'a Source,
    level: Option<u8>,
    text: Cow<'a, str>,
}

#[derive(Serialize)]
struct Data<'a> {
    tables: Vec<TableView<'a>>,
    rows: Vec<Item<'a>>,
    records: Vec<Value>,
    annotations: Vec<Item<'a>>,
}

#[derive(Serialize)]
struct TableView<'a> {
    id: String,
    #[serde(flatten)]
    table: &'a Table,
}

#[derive(Serialize)]
struct Program<'a> {
    executed: bool,
    formulas: Option<&'a Value>,
    workflows: Option<&'a Value>,
    code: Vec<Item<'a>>,
}

impl Document {
    /// Group native extraction into typed sections. IDs are scoped by the source digest.
    pub fn to_agent(&self) -> AgentView<'_> {
        let meta = &self.metadata;
        let flows = meta.fields.get("workflows");
        let formulas = meta.fields.get("formulas");
        let mut data = Data {
            tables: self
                .tables
                .iter()
                .enumerate()
                .map(|(i, t)| TableView {
                    id: format!("table:{}", i + 1),
                    table: t,
                })
                .collect(),
            rows: vec![],
            records: vec![],
            annotations: vec![],
        };
        let mut program = Program {
            executed: false,
            formulas,
            workflows: flows,
            code: vec![],
        };
        let mut prose = vec![];
        let mut relations = vec![];
        let mut hierarchy: Vec<(u8, String)> = vec![];
        for (i, b) in self.blocks.iter().enumerate() {
            let Some(text) = self.plain_text(i) else {
                continue;
            };
            let id = format!("b{}", i + 1);
            if let Some(level) = b.level {
                while hierarchy.last().is_some_and(|(n, _)| *n >= level) {
                    hierarchy.pop();
                }
            }
            if let Some((_, owner)) = hierarchy.last() {
                relations.push(json!({"source":id,"type":"under","target":owner}));
            }
            if let Some(level) = b.level {
                hierarchy.push((level, id.clone()))
            }
            let item = Item {
                id,
                kind: b.kind,
                level: b.level,
                source: &b.source,
                text,
            };
            match b.kind {
                Kind::Code => program.code.push(item),
                Kind::Table | Kind::TableRow | Kind::TableHeader => data.rows.push(item),
                Kind::Record => {
                    let text = &*item.text;
                    let raw = if meta.format == Format::Json {
                        text.strip_prefix("```json\n")
                            .and_then(|s| s.strip_suffix("\n```"))
                            .unwrap_or(text)
                    } else {
                        text
                    };
                    data.records.push(json!({"id":item.id,"source":b.source,"text":text,"value":serde_json::from_str::<Value>(raw).ok()}))
                }
                _ if matches!(&b.source, Source::Cad { .. }) => data.annotations.push(item),
                _ => prose.push(item),
            }
        }
        for (index, t) in self.tables.iter().enumerate() {
            let id = format!("table:{}", index + 1);
            if let Some(cell) = &t.parent_cell {
                relations.push(json!({"source":id,"type":"inside","target":format!("table:{}",cell.table_index+1),"row":cell.row,"column":cell.column}));
            }
            for i in t.start_block..t.end_block {
                relations.push(json!({"source":format!("b{}",i+1),"type":"row_of","target":id}));
            }
        }
        let media=self.images.iter().enumerate().map(|(i,m)| json!({"id":format!("media:{}",i+1),"source":m.source,"width":m.width,"height":m.height,"type":m.media_type,"sha256":m.sha256})).collect();
        let partial = meta.fields.get("incomplete").and_then(Value::as_bool) == Some(true)
            || flows
                .and_then(|v| v.get("partial"))
                .and_then(Value::as_bool)
                == Some(true);
        AgentView {
            schema: "doctwill.agent.v1",
            document: json!({"filename":meta.filename,"sha256":meta.sha256,"format":meta.format,
            "size_bytes":meta.size_bytes,"blocks":self.blocks.len(),"tables":self.tables.len(),"images":self.images.len()}),
            metadata: meta
                .fields
                .iter()
                .filter(|(k, _)| !matches!(k.as_str(), "formulas" | "workflows"))
                .map(|(k, v)| (k.as_str(), v))
                .collect(),
            prose,
            data,
            program,
            drawing: self.cad.as_ref(),
            media,
            relations,
            quality: json!({"partial":partial,"warnings":self.warnings,"formula_inventory_requested":formulas.is_some(),
            "workflow_inventory_requested":flows.is_some(),"values_recalculated":false}),
        }
    }
}
