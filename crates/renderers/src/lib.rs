//! Markdown emitted directly into the document's bounded output buffer.
use doctwill_core::{Builder, Kind, Result, Source};

fn cell(out: &mut Builder, text: &str) -> Result<()> {
    let mut at = 0;
    for (i, ch) in text.char_indices() {
        let replacement = match ch {
            '\\' => "\\\\",
            '|' => "\\|",
            '<' => "&lt;",
            '&' => "&amp;",
            '\r' if text[i + 1..].starts_with('\n') => "",
            '\r' | '\n' => "<br>",
            _ => continue,
        };
        out.append(&text[at..i])?;
        out.append(replacement)?;
        at = i + ch.len_utf8();
    }
    out.append(&text[at..])
}

/// Emit one record at a time. The separator belongs to the header's span.
pub fn table_row<'a>(
    out: &mut Builder,
    fields: impl Iterator<Item = &'a str>,
    width: usize,
    header: bool,
    source: Source,
) -> Result<()> {
    if !out.doc.content.is_empty() {
        out.append(if header { "\n\n" } else { "\n" })?;
    }
    let start = out.doc.content.len();
    out.append("|")?;
    let mut n = 0;
    for text in fields {
        out.append(" ")?;
        cell(out, text)?;
        out.append(" |")?;
        n += 1;
    }
    for _ in n..width {
        out.append("  |")?;
    }
    if header {
        out.append("\n|")?;
        for _ in 0..width {
            out.append(" --- |")?;
        }
    }
    out.finish_block(
        start,
        if header {
            Kind::TableHeader
        } else {
            Kind::TableRow
        },
        source,
        None,
    )
}
