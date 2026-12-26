//! Heap storage retained by a result waiting in input order. Count capacities,
//! including encoded pictures, without serializing or cloning a document.
use super::{Document, Source};
use serde_json::Value;

fn array<T>(items: &Vec<T>) -> usize {
    items.capacity() * size_of::<T>()
}

fn strings(items: &Vec<String>) -> usize {
    array(items) + items.iter().map(String::capacity).sum::<usize>()
}

fn source(place: &Source) -> usize {
    match place {
        Source::Cad {
            layout,
            layer,
            entity,
            handle,
            block,
            ..
        } => {
            layout.capacity()
                + layer.capacity()
                + entity.capacity()
                + handle.as_ref().map_or(0, String::capacity)
                + block.as_ref().map_or(0, String::capacity)
        }
        Source::Cell { sheet, .. } | Source::Sheet { sheet, .. } => sheet.capacity(),
        _ => 0,
    }
}

fn fields<'a>(map: impl IntoIterator<Item = (&'a String, &'a Value)>) -> usize {
    map.into_iter()
        .map(|(key, value)| size_of::<(String, Value)>() + key.capacity() + json_bytes(value))
        .sum()
}

/// Storage of strings and nested entries, excluding the value itself.
pub fn json_bytes(value: &Value) -> usize {
    match value {
        Value::String(text) => text.capacity(),
        Value::Array(values) => array(values) + values.iter().map(json_bytes).sum::<usize>(),
        Value::Object(map) => fields(map),
        _ => 0,
    }
}

impl Document {
    /// Estimate of heap bytes held while this document waits in a batch.
    /// Excludes allocator overhead and spare capacity in maps.
    pub fn buffered_bytes(&self) -> usize {
        let mut bytes = self.content.capacity()
            + self.metadata.filename.capacity()
            + self.metadata.sha256.capacity()
            + fields(&self.metadata.fields)
            + self.cad.as_ref().map_or(0, json_bytes)
            + strings(&self.warnings)
            + array(&self.images)
            + array(&self.blocks)
            + array(&self.tables)
            + array(&self.readings)
            + array(&self.floating_tables)
            + self.pictures.as_ref().map_or(0, array);
        for picture in &self.images {
            bytes += picture.data.capacity()
                + picture.sha256.capacity()
                + picture.media_type.capacity()
                + picture.id.capacity()
                + picture.object.capacity()
                + picture.skip.as_ref().map_or(0, String::capacity)
                + source(&picture.source)
                + array(&picture.places);
            for place in &picture.places {
                bytes += source(&place.source)
                    + place.alt.as_ref().map_or(0, String::capacity)
                    + place.caption.as_ref().map_or(0, String::capacity)
                    + place.bbox_pt.as_ref().map_or(0, json_bytes);
            }
        }
        for block in &self.blocks {
            bytes += source(&block.source);
        }
        for text in self.unescaped.values() {
            bytes += size_of::<(usize, String)>() + text.capacity();
        }
        for table in &self.tables {
            bytes += source(&table.source)
                + strings(&table.headers)
                + array(&table.header_rows)
                + array(&table.merges)
                + table.range.as_ref().map_or(0, String::capacity);
            if let Some(cells) = &table.cells {
                bytes += array(cells);
                for cell in cells {
                    bytes += cell.text.capacity() + cell.value.as_ref().map_or(0, String::capacity);
                }
            }
        }
        for reading in &self.readings {
            bytes += source(&reading.source)
                + reading.object.capacity()
                + reading.provider.capacity()
                + reading.model.capacity()
                + reading.sha256.capacity()
                + reading.reason.as_ref().map_or(0, String::capacity)
                + array(&reading.sent);
            for sent in &reading.sent {
                bytes += sent.media_type.capacity();
            }
            let found = &reading.found;
            bytes += [&found.kind, &found.legibility]
                .into_iter()
                .flatten()
                .map(String::capacity)
                .sum::<usize>()
                + array(&found.unsure)
                + array(&found.values)
                + array(&found.links)
                + array(&found.boxes);
            let words = (found.unsure.iter())
                .flat_map(|d| [&d.read, &d.instead, &d.why])
                .chain((found.values.iter()).flat_map(|v| [&v.label, &v.value, &v.unit, &v.series]))
                .chain((found.links.iter()).flat_map(|l| [&l.from, &l.to, &l.words]))
                .chain((found.boxes.iter()).flat_map(|b| [&b.label, &b.state]));
            bytes += words.map(String::capacity).sum::<usize>();
        }
        bytes
    }
}
