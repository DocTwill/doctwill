//! The text around the ruled tables of a page, as the first view reads it.
//!
//! Such a page is read in the order of its painting. Where that reading breaks a printed line, or the
//! painting has no order, each run around the tables was a block of its own: every line of a paragraph,
//! and every word of a line that is set wide. The first view reads what stands outside the tables as it
//! reads a page without any.
use super::{
    Desk, Positions, clean_key,
    compose::{Links, displayed},
    level::{mispaired, tears},
    links, paint, row_order,
};
use crate::pdf_numbers::Values;
use doctwill_core::quietly;
use doctwill_pdf::{PdfDocument, geometry::Rect, layout::TextSpan};
use std::{borrow::Cow, collections::HashMap};

/// A small table may draw only its horizontal rules or the outside
/// border. When the page turns a neighboring list into a wide cell,
/// use the drawn extent to read the table and notes independently.
pub(super) fn instructions(
    spans: &[TextSpan],
    ctx: &super::compose::Context,
    reading: Option<&super::compose::Better>,
) -> Option<Vec<super::compose::Part>> {
    use super::compose::{self, Better, Body, Part};
    use crate::pdf_sheet::Area;
    let mark = |s: &TextSpan| {
        s.text
            .trim_start()
            .starts_with(|c| compose::bullet(c) || matches!(c, '-' | '–' | '—'))
    };
    if !(8..=128).contains(&spans.len())
        || !(1..=64).contains(&ctx.boxes.len())
        || ctx.view.is_some_and(|v| v.contains("]("))
        || spans.iter().filter(|s| mark(s)).nth(1).is_none()
    {
        return None;
    }
    let frame = ctx.boxes.iter().copied().reduce(Area::join)?;
    let em = spans.iter().map(|s| s.font_size).reduce(f32::max)?;
    if em <= 0. || frame.width() < 4. * em || frame.height() < 1.5 * em {
        return None;
    }
    let mut cells = Vec::new();
    let mut notes = Vec::new();
    let mut left = None;
    for s in spans.iter().filter(|s| !s.text.trim().is_empty()) {
        if s.rotation_degrees != 0.
            || s.wmode != 0
            || s.is_invisible
            || s.text.contains(['\n', '|', '\t'])
        {
            return None;
        }
        let r = s.bbox;
        if frame.x0 <= r.x && r.right() <= frame.x1 && (frame.y0..=frame.y1).contains(&r.y) {
            cells.push(s);
            continue;
        }
        let before = r.right() + 0.5 * em < frame.x0;
        if !before && r.x < frame.x1 + 0.5 * em || *left.get_or_insert(before) != before {
            return None;
        }
        notes.push(s.clone());
    }
    let count = notes.iter().filter(|s| mark(s)).count();
    if count < 2
        || !notes.iter().any(|s| s.font_weight.is_bold())
        || !notes
            .iter()
            .any(|s| (frame.y0..=frame.y1).contains(&s.bbox.y))
    {
        return None;
    }
    let line = |a: &TextSpan, b: &TextSpan| (a.bbox.y - b.bbox.y).abs() < 0.25 * a.font_size;
    cells.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut anchors = Vec::new();
    for row in cells.chunk_by_mut(|a, b| line(a, b)) {
        if !(2..=6).contains(&row.len()) {
            return None;
        }
        row.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        if row
            .windows(2)
            .any(|w| w[0].bbox.right() + 0.5 * em > w[1].bbox.x)
        {
            return None;
        }
        if rows.is_empty() {
            anchors.extend(row.iter().map(|s| s.bbox.x));
        } else if anchors.len() != row.len()
            || row
                .iter()
                .zip(&anchors)
                .any(|(s, x)| (s.bbox.x - x).abs() > em)
        {
            return None;
        }
        rows.push(row.iter().map(|s| s.text.trim().to_owned()).collect());
    }
    if rows.len() < 2 || !rows[0].iter().all(|s| s.contains(char::is_alphabetic)) {
        return None;
    }
    let items = |text: &str| {
        text.lines()
            .filter(|s| s.trim_start().starts_with("- "))
            .count()
    };
    notes.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    for row in notes.chunk_by_mut(line) {
        row.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
    }
    for (i, s) in notes.iter_mut().enumerate() {
        s.sequence = i;
    }
    // A table can also be added to the first view, whose items have
    // already been grouped correctly. Leave that list intact.
    let intact = reading.and_then(|reading| match reading {
        Better::Page(parts) => Some((parts, compose::text_of(parts))),
        Better::View(text, tables) => {
            // Having a candidate grid is insufficient if the first
            // reading cannot put it back over its printed fields.
            let view = text.as_deref().or(ctx.view)?;
            super::grow::place(view, tables, false).map(|(shown, _)| (tables, shown))
        }
    });
    if let Some((parts, shown)) = intact
        && parts
            .iter()
            .filter_map(Part::table)
            .any(|table| table == rows)
        && items(&shown) == count
        && notes
            .iter()
            .filter(|s| s.font_weight.is_bold())
            .all(|title| {
                shown
                    .lines()
                    .any(|line| line.trim_matches(['#', '*', ' ']) == title.text.trim())
            })
        && clean_key(&shown).contains(&notes.iter().map(|s| clean_key(&s.text)).collect::<String>())
    {
        return None;
    }
    let separate = compose::Context {
        view: None,
        boxes: &[],
        regions: &[],
        ..*ctx
    };
    let (mut parts, _) = compose::read(&notes, &separate)?;
    let text = compose::text_of(&parts);
    if !parts.iter().any(|p| matches!(p.body, Body::Heading(..)))
        || parts.iter().any(|p| p.text().is_none())
        || items(&text) != count
    {
        return None;
    }
    let rect = Rect::from_points(frame.x0, frame.y0, frame.x1, frame.y1);
    let table = Part {
        rect,
        body: Body::Table(rows, Vec::new()),
    };
    let at = if left? { parts.len() } else { 0 };
    parts.insert(at, table);
    let original: String = spans.iter().map(|s| s.text.as_str()).collect();
    let letters = super::side_by_side::letters;
    (letters(&original) == letters(&displayed(&compose::text_of(&parts)))).then_some(parts)
}

/// If the grid already has its own part, only the positions of the notes
/// matter. An author can paint all section headings after their lists.
pub(super) fn order_notes(parts: &mut [super::compose::Part], table: Rect) {
    use super::compose::Body;
    if !(5..=128).contains(&parts.len()) {
        return;
    }
    let mut left = None;
    let (mut headings, mut items) = (0, 0);
    let mut last = f32::MAX;
    let mut misplaced = false;
    for p in parts.iter() {
        match &p.body {
            Body::Region(_) => continue,
            Body::Heading(..) => {
                headings += 1;
                misplaced |= p.rect.y > last;
            }
            Body::Text(text) => {
                // A second column of its own is not one set of notes.
                if p.rect.y > last {
                    return;
                }
                last = p.rect.y;
                items += text
                    .lines()
                    .filter(|s| s.trim_start().starts_with("- "))
                    .count()
            }
            Body::Table(..) => return,
        }
        let before = p.rect.right() < table.x;
        if !before && p.rect.x <= table.right() || *left.get_or_insert(before) != before {
            return;
        }
    }
    if misplaced
        && headings >= 2
        && items >= 2
        && let Some(left) = left
    {
        parts.sort_by(|a, b| {
            let group = |p: &super::compose::Part| matches!(p.body, Body::Region(_)) == left;
            group(a)
                .cmp(&group(b))
                .then_with(|| b.rect.y.total_cmp(&a.rect.y))
        });
    }
}

/// Some paragraphs of the page, one of its tables, or a line of its furniture.
#[derive(Debug, PartialEq)]
pub(super) enum Piece {
    Text(String),
    Table(usize),
    Line(Rect, String),
}

/// The text of these pieces.
pub(super) fn text(pieces: &[Piece]) -> String {
    let texts = pieces.iter().filter_map(|piece| match piece {
        Piece::Text(text) | Piece::Line(_, text) => Some(text.as_str()),
        Piece::Table(_) => None,
    });
    texts.collect::<Vec<_>>().join("\n\n")
}

/// So many headings are the labels of a drawing where hardly any running text stands among them.
const LABELS: usize = 10;
/// So many signs of money that are lost stood in a table. One or two stand alone in a form as well.
const AMOUNTS: usize = 5;
/// How often tables are compared with the runs and paragraphs of one page.
const MAX_PAIRS: usize = 1 << 22;

/// The runs outside the tables, which stand in `areas`, and what the first view makes of them, with the
/// tables in their places. None if it has lost a letter of `texts`, which are these runs one by one.
pub(super) fn read(
    pdf: &PdfDocument,
    page: usize,
    spans: &[TextSpan],
    areas: &[Rect],
    texts: &[String],
    desk: &Desk,
    notes: &links::Annotations,
) -> Option<(Vec<TextSpan>, Vec<Piece>)> {
    // Running heads and page numbers are no part of the paragraphs beside them.
    let lines: Vec<(Rect, bool)> = desk.lines().collect();
    let count = areas.len().max(lines.len());
    if count.checked_mul(spans.len() + count)? > MAX_PAIRS {
        return None;
    }
    let outside = |s: &TextSpan| {
        let at = paint::centre(s);
        !areas.iter().any(|r| r.contains_point(&at))
    };
    let line = |s: &TextSpan| {
        let at = paint::centre(s);
        lines.iter().position(|(r, _)| r.contains_point(&at))
    };
    // What the lines of the page do not make a table is a chart as often.
    let view = quietly(|| pdf.part_markdown(page, |s| outside(s) && line(s).is_none()));
    let view = view.ok()?.ok()?;
    let view = links::joined(&view).unwrap_or(view);
    // The runs of the page are without the points that it does not draw.
    let view = crate::pdf_points::text(pdf, page, view);
    let (mut apart, mut rest) = (vec![Vec::new(); lines.len()], Vec::new());
    for s in spans.iter().filter(|s| outside(s)) {
        match line(s) {
            Some(at) => apart[at].push(s),
            None => rest.push(s.clone()),
        }
    }
    let spans = rest;
    let view = in_rows(&spans, &view, || notes.links(pdf, page)).unwrap_or(view);
    let view = crate::pdf_signs::restore(&spans, &view).unwrap_or(view);
    let view = crate::pdf_spaces::restore(pdf, page, &spans, &view).unwrap_or(view);
    let view = unlabelled(&view).unwrap_or(view);
    if mispaired(&spans, &view) || tears(&spans, &view) {
        return None;
    }
    let furniture = lines.iter().zip(apart).map(|((rect, above), mut runs)| {
        runs.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        let words: Vec<&str> = runs.iter().map(|s| s.text.trim()).collect();
        (*above, *rect, words.join(" "))
    });
    let (heads, feet): (Vec<_>, Vec<_>) = furniture.partition(|l| l.0);
    let shown = heads.iter().chain(&feet).map(|l| l.2.as_str());
    if !complete(texts, shown.chain([view.as_str()])) {
        return None;
    }
    let mut positions = Positions::new(&spans, clean_key);
    // A paragraph without a place of its own stands behind the one before.
    let mut last = Rect::new(0., f32::MAX, 0., 0.);
    let mut paragraphs = Vec::new();
    for text in parted(&spans, &view, areas) {
        last = positions.start(&text).unwrap_or(last);
        paragraphs.push((last, text));
    }
    let places: Vec<Rect> = paragraphs.iter().map(|p| p.0).collect();
    let runs: Vec<Rect> = spans.iter().map(|s| s.bbox).collect();
    let pieces = |lines: Vec<(bool, Rect, String)>| {
        let lines = lines.into_iter().filter(|l| !l.2.is_empty());
        lines.map(|(_, rect, text)| Piece::Line(rect, text))
    };
    let mut out: Vec<Piece> = pieces(heads).collect();
    for at in order(&places, &runs, areas) {
        match (at.checked_sub(places.len()), out.last_mut()) {
            (Some(table), _) => out.push(Piece::Table(table)),
            (None, Some(Piece::Text(text))) => {
                text.push_str("\n\n");
                text.push_str(&paragraphs[at].1);
            }
            (None, _) => out.push(Piece::Text(paragraphs[at].1.to_string())),
        }
    }
    out.extend(pieces(feet));
    Some((spans, out))
}

/// The paragraphs of the view. It knows of no table and joins the items of a list that stand above and below one, so
/// such a list falls into the items between the tables.
fn parted<'a>(spans: &[TextSpan], view: &'a str, areas: &[Rect]) -> Vec<Cow<'a, str>> {
    let paragraphs = || view.split("\n\n").filter(|p| !p.trim().is_empty());
    let several = |p: &str| p.trim().contains('\n') && !p.contains("```");
    if !paragraphs().any(several) {
        return paragraphs().map(Cow::from).collect();
    }
    let mut positions = Positions::new(spans, clean_key);
    let mut out = Vec::new();
    for text in paragraphs() {
        let (mut from, mut at) = (0, 0);
        let mut above: Option<Rect> = None;
        for line in text.split_inclusive('\n') {
            let place = positions.start(line);
            let table = |(a, b)| areas.iter().any(|t| between(&a, t, &b));
            if several(text) && above.zip(place).is_some_and(table) {
                out.push(list(&text[from..at]));
                from = at;
            }
            above = place.or(above);
            at += line.len();
        }
        out.push(match from {
            0 => text.into(),
            _ => list(&text[from..]),
        });
    }
    out
}

/// Some items of a list as a list of their own, whose first item stands at the edge.
fn list(items: &str) -> Cow<'_, str> {
    let items = items.trim_end_matches('\n');
    let inset = |line: &str| line.len() - line.trim_start_matches(' ').len();
    let first = inset(items);
    if first == 0 {
        return items.into();
    }
    let lines = items.split_inclusive('\n');
    lines
        .map(|line| &line[inset(line).min(first)..])
        .collect::<String>()
        .into()
}

/// Whether a table stands below one line and above another one.
fn between(above: &Rect, table: &Rect, below: &Rect) -> bool {
    let middle = table.y + 0.5 * table.height;
    let beside = |r: &Rect| r.x < table.x + table.width && table.x < r.x + r.width;
    above.y >= middle && below.y + below.height <= middle && (beside(above) || beside(below))
}

/// The view with the rows of its values in order. A reading by lines that falls into more pieces than the
/// view tears its paragraphs.
fn in_rows(spans: &[TextSpan], view: &str, links: impl FnOnce() -> Links) -> Option<String> {
    let values = Values::positioned(spans, None);
    let rows = row_order::recover(spans, view, &values, || None, links)?;
    let pieces = |text: &str| text.matches("\n\n").count();
    (pieces(&rows) <= pieces(view)).then_some(rows)
}

/// The view of a drawing without its headings: the words of a map, a plan or a poster differ in size, and
/// no text stands below them.
fn unlabelled(view: &str) -> Option<String> {
    let head = |p: &&str| p.starts_with('#');
    let (heads, rest): (Vec<_>, Vec<_>) = view.split("\n\n").partition(head);
    let text = rest.iter().filter(|p| crate::pdf_titles::running(p));
    if heads.len() < LABELS || heads.len() <= 4 * text.count() {
        return None;
    }
    let words = |line: &'_ str| line.trim_start_matches('#').trim_start().to_owned();
    let plain = |p: &str| match head(&p) {
        true => p.lines().map(words).collect::<Vec<_>>().join("\n"),
        false => p.to_owned(),
    };
    Some(
        view.split("\n\n")
            .map(plain)
            .collect::<Vec<_>>()
            .join("\n\n"),
    )
}

/// Whether what is shown has all letters and digits of the texts. The letter "o" alone is the sign of an
/// item, for which it has a dash. The view leaves out the signs of money in the columns of a table that it
/// does not see, and such a table needs the other reading.
fn complete<'a>(texts: &[String], shown: impl Iterator<Item = &'a str>) -> bool {
    let is_money = |c: &char| matches!(c, '$' | '€' | '£' | '¥');
    let money = |text: &str| text.chars().filter(is_money).collect::<Vec<_>>();
    let mut left: HashMap<char, usize> = HashMap::new();
    for text in shown {
        for c in crate::pdf_lines::letters(&displayed(text)).chain(money(text)) {
            *left.entry(c).or_default() += 1;
        }
    }
    let texts = texts.iter().filter(|t| t.trim() != "o");
    let mut lost = 0;
    texts
        .flat_map(|t| crate::pdf_lines::letters(t).chain(money(t)))
        .all(|c| match left.get_mut(&c).filter(|n| **n > 0) {
            Some(n) => {
                *n -= 1;
                true
            }
            None => {
                lost += 1;
                is_money(&c) && lost < AMOUNTS
            }
        })
}

/// The order of paragraphs and tables on a page: the paragraphs by their number, the tables behind them.
/// A table without a run beside it parts the page: what stands above it comes before it, in the order of
/// the view, and the rest behind. A table in a column stands where the fewest paragraphs of that column
/// are on the wrong side of it. If only another table stands beside it, it is in a column where the view has all
/// paragraphs of that one in order.
fn order(paragraphs: &[Rect], runs: &[Rect], areas: &[Rect]) -> Vec<usize> {
    let top = |r: &Rect| r.y + r.height;
    let middle = |r: &Rect| r.y + 0.5 * r.height;
    let level = |a: &Rect, b: &Rect| {
        top(a).min(top(b)) - a.y.max(b.y) > 0.5 * a.height.min(b.height).max(1.)
    };
    let mut tables: Vec<usize> = (0..areas.len()).collect();
    tables.sort_by(|&a, &b| {
        let (a, b) = (&areas[a], &areas[b]);
        middle(b).total_cmp(&middle(a)).then(a.x.total_cmp(&b.x))
    });
    let next = |a: &Rect, b: &Rect| level(a, b) && (a.x >= b.x + b.width || b.x >= a.x + a.width);
    let above = |r: &Rect, table: &Rect| top(r) > middle(table);
    let sorted = |table: &Rect| {
        let own = paragraphs
            .iter()
            .filter(|r| r.x < table.x + table.width && table.x < r.x + r.width);
        own.skip_while(|r| above(r, table))
            .all(|r| !above(r, table))
    };
    let beside = |i: usize| {
        let table = &areas[i];
        runs.iter().any(|r| level(r, table))
            || areas.iter().any(|other| next(other, table)) && sorted(table)
    };
    let (parting, inner): (Vec<usize>, Vec<usize>) =
        (tables.into_iter()).partition(|&i| !beside(i));
    let band = |r: &Rect| parting.partition_point(|&i| middle(&areas[i]) > top(r));
    let mut bands: Vec<Vec<usize>> = vec![Vec::new(); parting.len() + 1];
    for (at, r) in paragraphs.iter().enumerate() {
        bands[band(r)].push(at);
    }
    let place = |at: usize| (paragraphs.get(at)).unwrap_or_else(|| &areas[at - paragraphs.len()]);
    for i in inner {
        let table = &areas[i];
        let (left, right) = (table.x, table.x + table.width);
        let list = &mut bands[band(table)];
        let mut first = None;
        // How many more paragraphs are on the wrong side than at the start of the list.
        let (mut wrong, mut fewest, mut best) = (0, 0, None);
        for (at, r) in list.iter().map(|&at| place(at)).enumerate() {
            if r.x >= right || left >= r.x + r.width {
                continue;
            }
            first = first.or(Some(at));
            wrong += if above(r, table) { -1 } else { 1 };
            if wrong < fewest {
                (fewest, best) = (wrong, Some(at + 1));
            }
        }
        let beside = || list.iter().rposition(|&at| place(at).x < left);
        let at = best.or(first).or_else(|| beside().map(|at| at + 1));
        list.insert(at.unwrap_or(0), paragraphs.len() + i);
    }
    let mut parting = parting.into_iter().map(|i| paragraphs.len() + i);
    let bands = bands.into_iter();
    bands
        .flat_map(|b| b.into_iter().chain(parting.next()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect::new(x, y, width, height)
    }

    #[test]
    fn a_table_beside_text_stands_in_its_column() {
        let left = [at(50., 700., 200., 12.), at(50., 450., 200., 12.)];
        let right = [at(300., 700., 200., 12.), at(300., 400., 200., 12.)];
        let texts = [left, right].concat();
        let table = [at(300., 440., 200., 100.)];
        assert_eq!(order(&texts, &texts, &table), [0, 1, 2, 4, 3]);
        // The same table where nothing of its column stands above it, and where the column is empty.
        let texts = [left.to_vec(), right[1..].to_vec()].concat();
        assert_eq!(order(&texts, &texts, &table), [0, 1, 3, 2]);
        assert_eq!(order(&left, &left, &table), [0, 1, 2]);
    }

    #[test]
    fn a_table_beside_another_one_stands_in_its_column() {
        // Nothing but the other table stands beside each of them.
        let left = [at(50., 700., 200., 12.), at(50., 450., 200., 12.)];
        let right = [at(300., 700., 200., 12.)];
        let texts = [&left[..], &right].concat();
        let tables = [at(50., 500., 200., 100.), at(300., 480., 200., 150.)];
        assert_eq!(order(&texts, &texts, &tables), [0, 3, 1, 2, 4]);
        // The first view has the line below the left one first, so the places decide.
        let texts = [left[1], left[0], right[0]];
        assert_eq!(order(&texts, &texts, &tables), [1, 2, 4, 3, 0]);
    }

    #[test]
    fn a_table_without_text_beside_it_parts_the_page() {
        let table = at(50., 300., 500., 100.);
        let (above, below) = (at(50., 700., 200., 12.), at(50., 200., 200., 12.));
        assert_eq!(order(&[above, below], &[above, below], &[table]), [0, 2, 1]);
        assert_eq!(order(&[below, above], &[below, above], &[table]), [1, 2, 0]);
        let second = at(50., 100., 500., 50.);
        assert_eq!(
            order(&[above, below], &[above, below], &[second, table]),
            [0, 3, 1, 2]
        );
        assert_eq!(order(&[], &[], &[second, table]), [1, 0]);
    }

    #[test]
    fn a_table_stands_between_the_line_above_it_and_the_line_below() {
        let table = at(50., 300., 500., 100.);
        let (above, below) = (at(60., 420., 200., 12.), at(60., 270., 200., 12.));
        assert!(between(&above, &table, &below));
        assert!(!between(&below, &table, &above));
        assert!(!between(&above, &table, &at(60., 402., 200., 12.)));
        // The list of another column goes on beside the table.
        let beside = |y: f32| at(560., y, 40., 12.);
        assert!(!between(&beside(420.), &table, &beside(270.)));
    }

    #[test]
    fn the_items_behind_a_table_begin_a_list_at_the_edge() {
        let items = "    - in the third level\n      - below it\n    - beside it\n- in the first\n";
        let shown = "- in the third level\n  - below it\n- beside it\n- in the first";
        assert_eq!(list(items), shown);
        assert_eq!(list("- one\n  - two\n"), "- one\n  - two");
    }

    #[test]
    fn a_page_number_that_comes_first_draws_no_table_to_it() {
        let number = at(290., 20., 10., 12.);
        let texts = [number, at(50., 700., 500., 12.), at(50., 600., 500., 12.)];
        let beside = at(20., 330., 10., 12.);
        let runs = [&texts[..], &[beside]].concat();
        assert_eq!(
            order(&texts, &runs, &[at(50., 300., 500., 100.)]),
            [0, 1, 2, 3]
        );
    }

    #[test]
    fn a_view_with_all_letters_is_complete() {
        let texts = ["1. Flour from the mill".to_owned(), "o".to_owned()];
        assert!(complete(
            &texts,
            ["# 1. **Flour** from the mill", ""].into_iter()
        ));
        assert!(complete(
            &texts,
            ["1. Flour from", "the mill and more"].into_iter()
        ));
        assert!(!complete(&texts, ["1. Flour from the mil"].into_iter()));
        assert!(!complete(&texts, ["Flour from the mill"].into_iter()));
        let amounts = |n: usize| vec!["$ 1,066".to_owned(); n];
        assert!(complete(&amounts(5), ["$ 1,066 "; 5].into_iter()));
        assert!(complete(&amounts(4), ["1,066 "; 4].into_iter()));
        assert!(!complete(&amounts(5), ["1,066 "; 5].into_iter()));
    }

    #[test]
    fn the_labels_of_a_drawing_are_no_headings() {
        let labels: Vec<String> = (0..LABELS)
            .map(|i| format!("## Way {i}\n# to the mill"))
            .collect();
        let plain = labels.join("\n\n").replace(['#'], "").replace("\n ", "\n");
        assert_eq!(
            unlabelled(&labels.join("\n\n")).as_deref(),
            Some(plain.trim())
        );
        assert_eq!(unlabelled(&labels[1..].join("\n\n")), None);
        let text = "Every baker of the town buys flour from the mill by the river, because no other mill grinds it. ";
        let page = |n: usize| format!("{}\n\n{}", labels.join("\n\n"), vec![text; n].join("\n\n"));
        assert!(unlabelled(&page(2)).is_some());
        assert_eq!(unlabelled(&page(3)), None);
    }
}
