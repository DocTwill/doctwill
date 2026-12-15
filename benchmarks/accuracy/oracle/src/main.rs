//! Independent comparison of visible, top-level primitives only.
use cadkit_core::{EntityKind, Point3, ReadOptions};
use serde_json::json;
use std::{fs, path::PathBuf};

fn xyz(v: &Point3) -> [f64; 3] {
    [v.x, v.y, v.z]
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(std::env::args_os().nth(1).ok_or("drawing required")?);
    let bytes = fs::read(&path)?;
    let options = ReadOptions::default();
    let doc = if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("dwg"))
    {
        cadkit_dwg::read(&bytes, &options)?
    } else {
        cadkit_dxf::read(&bytes, &options)?
    };
    let mut rows = vec![];
    for model in &doc.models {
        for e in &model.entities {
            let Some(id) = e.id else { continue };
            let layer = e.layer.as_deref().unwrap_or("0");
            if !e.visible || doc.layer(layer).is_some_and(|l| l.frozen || !l.visible) {
                continue;
            }
            let (kind, v) = match &e.kind {
                EntityKind::Line { start, end } => ("LINE", json!([xyz(start), xyz(end)])),
                EntityKind::Point { position } => ("POINT", json!([xyz(position)])),
                EntityKind::Circle { center, radius, .. } => {
                    ("CIRCLE", json!([xyz(center), [radius]]))
                }
                EntityKind::Arc { center, radius, .. } => ("ARC", json!([xyz(center), [radius]])),
                _ => continue,
            };
            rows.push(json!([format!("{id:X}"), kind, layer, v]));
        }
    }
    serde_json::to_writer(std::io::stdout(), &rows)?;
    Ok(())
}
