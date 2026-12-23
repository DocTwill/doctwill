//! The titles of tables and pictures where only their words tell them.
use doctwill_core::{
    Document, Format, Kind, Source,
    titles::{self, Named},
};

/// Marks each line that begins as the title of a table or a picture does, such as `Table 3: Boats`.
/// The readers of the other formats know a title by its style, or by its place on the page.
pub fn mark(doc: &mut Document) {
    use Format::{Eml, Html, Md, Odt, Rtf, Txt};
    let shown = !doc.tables.is_empty() || doc.blocks.iter().any(|b| b.kind == Kind::Image);
    if !shown || !matches!(doc.metadata.format, Eml | Html | Md | Odt | Rtf | Txt) {
        return;
    }
    let is_title = |at: &usize| {
        let block = &doc.blocks[*at];
        block.kind == Kind::Text
            && !matches!(block.source, Source::Header { .. } | Source::Footer { .. })
            && doc.plain_text(*at).is_some_and(|text| {
                !text.contains('\n')
                    && titles::title(&text).is_some_and(|(named, _)| named != Named::Text)
            })
    };
    let found: Vec<_> = (0..doc.blocks.len()).filter(is_title).collect();
    for at in found {
        doc.blocks[at].kind = Kind::Caption;
    }
}
