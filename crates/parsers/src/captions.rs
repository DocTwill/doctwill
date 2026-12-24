//! The titles of tables and pictures where only their words tell them.
use doctwill_core::{
    Block, Document, Format, Kind, Source,
    comments::Comments,
    titles::{self, Named},
};

/// Marks each line that begins as the title of a table or a picture does, such as `Table 3: Boats`.
/// The readers of the other formats know a title by its style, or by its place on the page.
pub fn mark(doc: &mut Document) {
    use Format::{Eml, Html, Md, Odt, Rtf, Txt};
    // Of a picture that was read, only its words stand in the text.
    let picture = |block: &Block| block.kind == Kind::Image || block.reading.is_some();
    let shown = !doc.tables.is_empty() || doc.blocks.iter().any(picture);
    if !shown || !matches!(doc.metadata.format, Eml | Html | Md | Odt | Rtf | Txt) {
        return;
    }
    // Only the next line or the first paragraph after a grid can caption it.
    let below_table = |at: usize| {
        let Some(before) = at.checked_sub(1).map(|i| &doc.blocks[i]) else {
            return false;
        };
        matches!(before.kind, Kind::TableHeader | Kind::TableRow)
            && matches!((&before.source, &doc.blocks[at].source),
                (Source::Lines { last, .. }, Source::Lines { first, .. }) if *first <= last + 2)
    };
    let markdown = doc.metadata.format == Md;
    let is_title = |at: &usize| {
        let block = &doc.blocks[*at];
        block.kind == Kind::Text
            && !matches!(block.source, Source::Header { .. } | Source::Footer { .. })
            && doc.plain_text(*at).is_some_and(|text| {
                !text.contains('\n')
                    && (titles::title(&text).is_some_and(|(named, _)| named != Named::Text)
                        || markdown && below_table(*at) && titles::table_caption(&text))
            })
    };
    let mut comments = Comments::new(if markdown { &doc.content } else { "" });
    let mut shown = |at: &usize| {
        let block = &doc.blocks[*at];
        !markdown
            || block.kind != Kind::Text
            || comments.shown(block.start..block.end).start == block.start
    };
    let blocks = 0..doc.blocks.len();
    let found: Vec<_> = blocks.filter(|at| shown(at) && is_title(at)).collect();
    for at in found {
        doc.blocks[at].kind = Kind::Caption;
    }
}
