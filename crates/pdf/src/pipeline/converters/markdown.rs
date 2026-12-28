// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! Markdown output converter.
//!
//! Converts ordered text spans to Markdown format.

use crate::error::Result;
use crate::extractors::forms::{has_box, is_field, is_labels};
use crate::layout::FontWeight;
use crate::pipeline::{
    OrderedTextSpan, ReadingOrderSource, StructRole, TextPipelineConfig, TextSpan,
};
use crate::structure::table_extractor::Table;
use crate::text::emphasis;
use crate::text::ideographs::{line_runs_on, runs_on_below};
use crate::text::HyphenationHandler;
use doctwill_core::letters::Letter;
use doctwill_core::titles::{caption, caption_number};
use memchr::memmem;
use regex::Regex;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use super::paragraphs::{self, Place, Turn};
use super::tagged::{has_item_role, in_one_item};
use super::{lists, marks, sections, OutputConverter};

static RE_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(https?://[^\s<>\[\]]*[^\s<>\[\].,!?;:])").unwrap());
static RE_EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,})").unwrap());

/// Added by DocTwill: a printed address without the brackets, quotation marks and stops behind it that belong
/// to the text around it, as in "(see https://example.org/a)". A bracket that the address opens stays.
fn address(text: &str) -> &str {
    let mut address = text;
    loop {
        let closed = |open: char, close: char| {
            let count = |sign: char| address.matches(sign).count();
            address.ends_with(close) && count(close) > count(open)
        };
        let shorter = if closed('(', ')') || closed('{', '}') {
            &address[..address.len() - 1]
        } else {
            address.trim_end_matches(['.', ',', ';', ':', '!', '?', '"', '\'', '”', '’', '»'])
        };
        if shorter.len() == address.len() || shorter.ends_with('/') && shorter.len() < 9 {
            return address;
        }
        address = shorter;
    }
}

/// The text with every whitespace character removed.
///
/// Used to compare what a table rendered against what a span carries when the
/// two sides disagree only about spacing.
fn squash_whitespace(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Modified by DocTwill: the glyphs of a table as it is rendered. Its runs come in the order of the table
/// for the most part, so each is looked for near the last one before the whole table is searched.
struct Shown {
    glyphs: String,
    at: usize,
}

impl Shown {
    /// How far around the last find, in bytes.
    const NEAR: usize = 2048;

    fn of(rendered: &str) -> Self {
        Self {
            glyphs: squash_whitespace(rendered),
            at: 0,
        }
    }

    fn holds(&mut self, glyphs: &str) -> bool {
        let (all, glyphs) = (self.glyphs.as_bytes(), glyphs.as_bytes());
        let from = self.at.saturating_sub(Self::NEAR);
        let near = from..all.len().min(self.at + Self::NEAR);
        let whole = near.len() == all.len();
        let mut found = memmem::find(&all[near], glyphs).map(|at| from + at);
        if found.is_none() && !whole {
            found = memmem::find(all, glyphs);
        }
        self.at = found.unwrap_or(self.at);
        found.is_some()
    }
}

/// A source line may supply several cells. The detector receives separate
/// word spans whose sequence numbers do not identify their source line.
/// Only take ownership when every line has a complete row at its own
/// position, and each row is consumed once. This preserves repeated values.
fn complete_rows(table: &Table, mut lines: Vec<&TextSpan>) -> bool {
    if lines.len() != table.rows.len() {
        return false;
    }
    lines.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    table.rows.iter().zip(lines).all(|(row, line)| {
        if row
            .cells
            .iter()
            .filter(|c| !c.spans.is_empty())
            .nth(1)
            .is_none()
        {
            return false;
        }
        let mut words: Vec<_> = row.cells.iter().flat_map(|c| &c.spans).collect();
        if line.rtl_place.is_some() {
            words.sort_by_key(|word| word.rtl_place);
        }
        let b = line.bbox;
        // Every word must be on this line and within its printed measure.
        let mut glyphs = line.text.chars().filter(|c| !c.is_whitespace());
        for word in words {
            if !b.contains_point(&word.bbox.center()) {
                return false;
            }
            for c in word.text.chars().filter(|c| !c.is_whitespace()) {
                if glyphs.next() != Some(c) {
                    return false;
                }
            }
        }
        glyphs.next().is_none()
    })
}

/// The words that the cells of a table hold, from the top of the page down.
///
/// Modified by DocTwill: several cells can share the words of one run, such as the values of a row
/// that a producer paints at once.
struct CellWords<'a>(Vec<&'a TextSpan>);

impl<'a> CellWords<'a> {
    fn of(table: &'a Table) -> Self {
        let cells = table.rows.iter().flat_map(|row| &row.cells);
        let mut words: Vec<_> = cells.flat_map(|cell| &cell.spans).collect();
        words.sort_by(|a, b| b.bbox.center().y.total_cmp(&a.bbox.center().y));
        Self(words)
    }

    /// Whether every letter of a run is in a cell, at its place on the page.
    fn hold(&self, run: &TextSpan) -> bool {
        let b = run.bbox;
        let from = (self.0).partition_point(|word| word.bbox.center().y > b.y + b.height);
        let line = self.0[from..]
            .iter()
            .take_while(|word| word.bbox.center().y >= b.y);
        let mut words: Vec<_> = line
            .filter(|word| b.contains_point(&word.bbox.center()))
            .collect();
        match run.rtl_place {
            Some(_) => words.sort_by_key(|word| word.rtl_place),
            None => words.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x)),
        }
        let letters = |text: &'a str| text.chars().filter(|c| !c.is_whitespace());
        let run = run.text.chars().filter(|c| !c.is_whitespace());
        run.eq(words.iter().flat_map(|word| letters(&word.text)))
    }
}

#[test]
fn the_same_label_elsewhere_cannot_supply_a_missing_row() {
    use crate::geometry::Rect;
    use crate::structure::table_extractor::{TableCell, TableRow};

    let span = |x, y, text: &str| TextSpan {
        bbox: Rect::new(x, y, 6. * text.len() as f32, 10.),
        text: text.into(),
        ..Default::default()
    };
    let mut table = Table::new();
    for y in [80., 60.] {
        let mut row = TableRow::new(false);
        for (x, word) in [(40., "Cost"), (70., "22")] {
            let mut cell = TableCell::new(word.into(), false);
            cell.spans.push(span(x, y, word));
            row.add_cell(cell);
        }
        table.add_row(row);
    }
    let line = |y, text| span(40., y, text);
    let top = line(80., "Cost 22");
    let bottom = line(60., "Cost 22");
    assert!(complete_rows(&table, vec![&bottom, &top]));
    assert!(!complete_rows(&table, vec![&top, &top]));
    assert!(!complete_rows(
        &table,
        vec![&top, &line(60., "Cost 22 net")]
    ));
    assert!(!complete_rows(&table, vec![&top, &bottom, &bottom]));
}

/// Close any open bold/italic markers on `line`.
///
/// CommonMark forbids whitespace adjacent to closing emphasis markers
/// (e.g. `**bold **` is rendered as literal asterisks): it stays behind
/// the markers.
fn close_formatting(line: &mut String, bold: &mut bool, italic: &mut bool) {
    close_before(line, None, bold, italic);
}

/// Modified by DocTwill: the same where `next` follows. No marker between a sign and a letter closes
/// anything, so it goes before the sign: `**Open Access**.Dieser`, not `**Open Access.**Dieser`.
fn close_before(line: &mut String, next: Option<char>, bold: &mut bool, italic: &mut bool) {
    // Close in reverse order of opening: italic first, then bold.
    let marker = match (*bold, *italic) {
        (true, true) => "***",
        (true, false) => "**",
        (false, true) => "*",
        (false, false) => return,
    };
    line.insert_str(emphasis::closes(line, next), marker);
    (*bold, *italic) = (false, false);
}

/// Modified by DocTwill: end the look of `line` and begin that of `words`, which follow it. What stands
/// before the first place where a reader takes a marker for one goes on to the line: `it *must* be`,
/// not `it* must* be`, and `Peace, *The Sea*`, not `Peace*, The Sea*`.
fn change_formatting(
    line: &mut String,
    words: &mut String,
    look: (bool, bool),
    bold: &mut bool,
    italic: &mut bool,
) {
    close_before(line, words.chars().next(), bold, italic);
    // Signs alone have no weight that anyone could see.
    if look == (false, false) || !words.contains(char::is_alphanumeric) {
        return;
    }
    if let Some(at) = emphasis::opens(line, words) {
        line.extend(words.drain(..at));
        line.push_str(if look.0 { "**" } else { "" });
        line.push_str(if look.1 { "*" } else { "" });
        (*bold, *italic) = look;
    }
}

/// Put `out` at the start of a line before a block-level marker is written
/// into it.
///
/// A heading prefix only opens a heading at the start of a line. Written after
/// text it is three literal `#` characters welded to the preceding word, and
/// the heading it was meant to open is lost as well as the word boundary — a
/// form's reset-button label came out as `au Luxembourg### Réinitialiser`.
///
/// This is only ever additive: it inserts a newline that CommonMark requires
/// and never removes one, so a caller that already ended its line is
/// unaffected.
fn begin_block(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

/// Detect markdown table separator rows like `|---|---|` or
/// `| :--- | ---: |`. A line qualifies if every `|`-delimited cell is
/// a sequence of `-` (with optional surrounding `:` for alignment) and
/// optional spaces. At least two cells required so single-pipe lines
/// (which are the very pattern we're trying to escape) do not match.
fn is_table_separator_line(line: &str) -> bool {
    let Some(inner) = line
        .trim()
        .strip_prefix('|')
        .and_then(|s| s.strip_suffix('|'))
    else {
        return false;
    };
    inner.contains('|')
        && inner.split('|').all(|cell| {
            let c = cell.trim();
            !c.is_empty() && c.bytes().all(|ch| matches!(ch, b'-' | b':'))
        })
}

/// Issue #10 band-aid. Walk the rendered markdown line by line; for any
/// line that starts with `|` but is *not* part of a markdown table block
/// (defined as the line itself being a separator, or the next line being
/// a separator, or the previous line already classified as in-table),
/// escape the leading `|` as `\|`. Without this, stray header/footer
/// fragments leak into prose and downstream markdown parsers misread
/// them as malformed table rows, fragmenting subsequent text.
/// Modified by DocTwill: so is a line with nothing but a bar.
fn escape_stray_leading_pipes(s: &str) -> String {
    let lines: Vec<&str> = s.split('\n').collect();
    let mut in_table = vec![false; lines.len()];

    // First pass: classify separator lines and the lines immediately
    // above (header) and below (data rows) that are clearly part of
    // the same table block.
    for (i, line) in lines.iter().enumerate() {
        if is_table_separator_line(line) {
            in_table[i] = true;
            if i > 0 && lines[i - 1].trim_start().starts_with('|') {
                in_table[i - 1] = true;
            }
            // Mark contiguous downstream data rows that also start with `|`.
            let mut j = i + 1;
            while j < lines.len() && lines[j].trim_start().starts_with('|') {
                in_table[j] = true;
                j += 1;
            }
        }
    }

    let mut out = String::with_capacity(s.len());
    for (i, line) in lines.iter().enumerate() {
        if !in_table[i] {
            let leading_ws_len = line.len() - line.trim_start().len();
            let trimmed = &line[leading_ws_len..];
            if let Some(rest) = trimmed.strip_prefix('|') {
                out.push_str(&line[..leading_ws_len]);
                out.push_str("\\|");
                out.push_str(rest);
            } else {
                out.push_str(line);
            }
        } else {
            out.push_str(line);
        }
        if i + 1 < lines.len() {
            out.push('\n');
        }
    }
    out
}

/// Adjacent headings can be one title where the first ends with continuation
/// punctuation or the second starts in lower case.
fn looks_like_heading_wrap(first: &str, second: &str) -> bool {
    let first_trim = first.trim_end();
    if let Some(last) = first_trim.chars().last() {
        // Sentence terminators (Latin + CJK + Arabic).
        if matches!(last, '.' | '?' | '!' | '。' | '？' | '！' | '\u{061F}') {
            return false;
        }
        // Continuation punctuation (Latin comma/semicolon + CJK + middle dot).
        if matches!(last, ',' | ';' | '、' | '；' | '·') {
            return true;
        }
    }
    second
        .trim_start()
        .chars()
        .next()
        .is_some_and(doctwill_core::parts::small_letter)
}

/// Is `line` a Markdown list-item marker line (`- `, `* `, `+ `, or an ordered
/// `N.`/`N)` marker)? Used to tighten lists.
fn is_md_list_item_line(line: &str) -> bool {
    let t = lists::bare(line);
    if let Some(rest) = t
        .strip_prefix("- ")
        .or_else(|| t.strip_prefix("* "))
        .or_else(|| t.strip_prefix("+ "))
    {
        return !rest.trim().is_empty() || rest.is_empty();
    }
    // Ordered marker: leading ASCII digits then '.' or ')' then a space.
    let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0
        && matches!(t.as_bytes().get(digits), Some(b'.') | Some(b')'))
        && t.as_bytes().get(digits + 1) == Some(&b' ')
        && !super::names_part(t)
}

/// Collapse blank lines that sit between two consecutive list-item marker lines
/// so the list renders tight (CommonMark §5.3) rather than loose. The span
/// flush in [`MarkdownOutputConverter::convert`] always appends a blank line
/// after each item, which would otherwise wrap every item in its own `<p>` and
/// fragment the document's list structure. Blank lines that separate a list
/// item from non-list content (the end of the list) are preserved.
fn tighten_list_items(s: &str) -> String {
    let lines: Vec<&str> = s.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        out.push(lines[i].to_string());
        if is_md_list_item_line(lines[i]) {
            // Look past blank lines to the next content line.
            let mut j = i + 1;
            while j < lines.len() && lines[j].trim().is_empty() {
                j += 1;
            }
            // Only collapse when the next content line is also a list item AND
            // at least one blank line separated them (so we actually tighten).
            if j > i + 1 && j < lines.len() && is_md_list_item_line(lines[j]) {
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out.join("\n")
}

/// Join adjacent lines of a wrapped heading. Word count alone does not show
/// a wrap, particularly in scripts that use no spaces between words.
fn merge_consecutive_same_level_headings(s: &str) -> String {
    fn heading(line: &str) -> Option<(usize, &str)> {
        let line = line.trim_start();
        let level = line.bytes().take_while(|&b| b == b'#').count();
        if !(1..=6).contains(&level) {
            return None;
        }
        Some((level, line[level..].strip_prefix(' ')?.trim()))
    }

    let lines: Vec<_> = s.split('\n').collect();
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        let Some((level, mut first)) = heading(line) else {
            out.push(line.to_owned());
            continue;
        };
        let mut merged = String::new();
        let short = |text: &str| text.split_whitespace().nth(2).is_none();
        let mut all_short = short(first);
        loop {
            let mut j = i;
            while j < lines.len() && lines[j].trim().is_empty() {
                j += 1;
            }
            let Some((next_level, next)) = lines.get(j).and_then(|line| heading(line)) else {
                break;
            };
            // Only short fragments can run over more than two lines. A new
            // section or a chapter of a law always begins a heading.
            all_short &= short(next);
            if level != next_level
                || !looks_like_heading_wrap(first, next)
                || !merged.is_empty() && !all_short
                || next.split_whitespace().nth(15).is_some()
                || sections::depth(next).is_some()
                || sections::law(next).is_some()
            {
                break;
            }
            if merged.is_empty() {
                merged = format!("{} {first}", "#".repeat(level));
            }
            merged.push(' ');
            merged.push_str(next);
            first = next;
            i = j + 1;
        }
        out.push(if merged.is_empty() {
            line.to_owned()
        } else {
            merged
        });
    }
    out.join("\n")
}

/// Issue #11 (partial) band-aid. Detect runs of 2+ consecutive numeric-only
/// H1/H2 headings (e.g. `# 23,500`, `# 99.2%`, `# 87%`, `# 4.2 days`)
/// produced when a KPI dashboard's large numbers were spatially read as
/// stand-alone headings. Convert the run into a bulleted list so the
/// values render as data instead of as section titles. Conservative:
/// every heading in the run must match the numeric pattern; if any one
/// fails, the run is left alone.
fn collapse_numeric_heading_runs(s: &str) -> String {
    // Matches a heading line whose body is a short numeric/percentage/
    // currency/duration value. Allowed: digits, comma/period/colon/dash/
    // slash, `%`, `$`, `£`, `€`, optional letters for "K"/"M"/"B"/"days"/
    // "hrs"/"min"/"sec". Capped length keeps real numeric headings
    // (e.g. "# 2024 Annual Report") from matching by accident.
    static RE_NUMERIC_HEADING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(#{1,2})\s+([\$£€]?\d[\d,.:\-/]*\s*(?:%|K|M|B|days|day|hrs|hr|min|sec)?)\s*$")
            .unwrap()
    });
    let lines: Vec<&str> = s.split('\n').collect();
    // Modified by DocTwill: the pattern is built only for a text with a heading
    // that begins with a number, which nearly no page has.
    let may_match = |line: &&str| {
        let body = line.strip_prefix('#').unwrap_or_default();
        let body = body.trim_start_matches('#').trim_start();
        let body = body.trim_start_matches(['$', '£', '€']);
        body.starts_with(char::is_numeric)
    };
    if !lines.iter().any(may_match) {
        return s.to_owned();
    }
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        // Skip blank lines normally.
        if !RE_NUMERIC_HEADING.is_match(lines[i]) {
            out.push(lines[i].to_string());
            i += 1;
            continue;
        }
        // Found one — look ahead for more numeric headings of the same
        // level, allowing blank-line separators.
        let level = lines[i]
            .trim_start()
            .bytes()
            .take_while(|&b| b == b'#')
            .count();
        let mut values: Vec<String> = Vec::new();
        let mut last_match_idx = i;
        let mut j = i;
        while j < lines.len() {
            if lines[j].trim().is_empty() {
                j += 1;
                continue;
            }
            let trim = lines[j].trim_start();
            let l = trim.bytes().take_while(|&b| b == b'#').count();
            if l != level {
                break;
            }
            if let Some(caps) = RE_NUMERIC_HEADING.captures(lines[j]) {
                let v = caps
                    .get(2)
                    .map(|m| m.as_str().trim().to_string())
                    .unwrap_or_default();
                if v.chars().count() > 20 {
                    break;
                }
                values.push(v);
                last_match_idx = j;
                j += 1;
            } else {
                break;
            }
        }
        if values.len() < 2 {
            out.push(lines[i].to_string());
            i += 1;
            continue;
        }
        // Emit as a bulleted list.
        for v in &values {
            out.push(format!("- {}", v));
        }
        out.push(String::new()); // trailing blank line
        i = last_match_idx + 1;
    }
    out.join("\n")
}

/// Issue #12 (narrow) band-aid. Within a single bold block `**...**`,
/// detect the CamelCase fragmentation pattern produced when a word
/// rendered with mixed fonts (e.g. bold first letter, regular rest) is
/// emitted as space-separated fragments inside one bold span. The
/// canonical example from the reporter's corpus is `**S alesF orce**`
/// (intended: `**SalesForce**`).
///
/// Match criteria: a single uppercase ASCII letter followed by a space,
/// then a lowercase chunk that itself contains a later uppercase letter
/// (the CamelCase indicator), then a space and another lowercase chunk.
/// All three pieces must live inside the same `**...**` pair. Replacing
/// `**A bcD efg**` with `**AbcDefg**`.
///
/// Conservative on purpose: matching mid-prose "I am Bob" or "USB Type C"
/// would corrupt legitimate text, so the regex requires the CamelCase
/// signal to be unambiguous (lowercase+uppercase within a single inner
/// fragment).
fn coalesce_camelcase_bold_fragments(s: &str) -> String {
    // Unicode-aware (script-agnostic): `\p{Lu}` matches any
    // uppercase letter in Unicode, `\p{Ll}` matches any lowercase
    // letter. The CamelCase signal — a lowercase-letter run
    // containing a later uppercase letter inside one fragment — is
    // unambiguous across Latin, Cyrillic, Greek, Armenian, Coptic,
    // and other cased scripts. Non-cased scripts (CJK, Arabic,
    // Hebrew) lack CamelCase entirely so the pattern can never
    // match — that's correct behavior.
    //
    // Pass 1 — inline form: `**A bcD ef**` (closing `**` after the
    // lowercase tail). Three fragments inside one bold pair.
    static RE_CAMELCASE_BOLD_INLINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\*\*(\p{Lu})\s+(\p{Ll}+\p{Lu}\p{Ll}*)\s+(\p{Ll}+)\*\*").unwrap()
    });
    // Pass 2 — bound form: `**A bcD** ef` (closing `**` mid-CamelCase,
    // lowercase tail outside the bold). Two fragments inside the bold
    // pair, tail immediately (or after one optional space) after.
    static RE_CAMELCASE_BOLD_BOUND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\*\*(\p{Lu})\s+(\p{Ll}+\p{Lu}\p{Ll}*)\*\*\s*(\p{Ll}+)").unwrap()
    });
    // Modified by DocTwill: both patterns begin with a capital by itself in bold
    // type. To build them costs more than to read a small page, and nearly no
    // page has one.
    let is_lone_capital = |rest: &str| {
        let mut signs = rest.trim_start_matches('*').chars();
        signs.next().is_some_and(char::is_uppercase)
            && signs.next().is_some_and(char::is_whitespace)
    };
    if !s.split("**").skip(1).any(is_lone_capital) {
        return s.to_owned();
    }
    let pass1 = RE_CAMELCASE_BOLD_INLINE
        .replace_all(s, |caps: &regex::Captures| {
            format!("**{}{}{}**", &caps[1], &caps[2], &caps[3])
        })
        .to_string();
    RE_CAMELCASE_BOLD_BOUND
        .replace_all(&pass1, |caps: &regex::Captures| {
            format!("**{}{}{}**", &caps[1], &caps[2], &caps[3])
        })
        .to_string()
}

/// Markdown output converter.
///
/// Converts ordered text spans to Markdown format with optional formatting:
/// - Bold text using `**text**` markers
/// - Italic text using `*text*` markers
/// - Heading detection based on font size (when enabled)
/// - Paragraph separation based on vertical gaps
/// - Table detection and formatting
/// - Layout preservation with whitespace
/// - URL/Email linkification
/// - Whitespace normalization
pub struct MarkdownOutputConverter {
    /// Line spacing threshold ratio for paragraph detection.
    paragraph_gap_ratio: f32,
    /// Modified by DocTwill: the fonts in which the pages of the file show programs.
    program_fonts: std::sync::Arc<HashSet<String>>,
}

impl MarkdownOutputConverter {
    /// When every printed line is one run and every proposed row has
    /// words inside a cell separated just like those across cells, the
    /// repeated word starts alone cannot establish where the columns are.
    pub(crate) fn ordinary_lines(table: &Table, spans: &[TextSpan]) -> bool {
        let lines: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
        lines.len() == table.rows.len()
            && lines.iter().all(|s| {
                let mut space = false;
                s.text.trim().chars().all(|c| {
                    let last = std::mem::replace(&mut space, c.is_whitespace());
                    !space || c == ' ' && !last
                })
            })
            && table.rows.iter().all(|row| {
                row.cells
                    .iter()
                    .any(|cell| cell.text.split_whitespace().nth(1).is_some())
            })
            && complete_rows(table, lines)
    }

    /// Create a new Markdown converter with default settings.
    pub fn new() -> Self {
        Self {
            paragraph_gap_ratio: 1.5,
            program_fonts: Default::default(),
        }
    }

    /// Modified by DocTwill: the fonts in which the pages of the file show programs.
    pub(crate) fn with_program_fonts(mut self, fonts: std::sync::Arc<HashSet<String>>) -> Self {
        self.program_fonts = fonts;
        self
    }

    /// Check if a span should be rendered as bold.
    fn is_bold(&self, span: &OrderedTextSpan, config: &TextPipelineConfig) -> bool {
        use crate::pipeline::config::BoldMarkerBehavior;

        match span.span.font_weight {
            FontWeight::Bold | FontWeight::Black | FontWeight::ExtraBold | FontWeight::SemiBold => {
                match config.output.bold_marker_behavior {
                    BoldMarkerBehavior::Aggressive => true,
                    BoldMarkerBehavior::Conservative => {
                        // Only apply bold to content-bearing text
                        span.span.text.chars().any(|c| !c.is_whitespace())
                    }
                }
            }
            _ => false,
        }
    }

    /// Check if a span should be rendered as italic.
    fn is_italic(&self, span: &OrderedTextSpan) -> bool {
        span.span.is_italic && span.span.text.chars().any(|c| !c.is_whitespace())
    }

    /// Apply linkification to text (URLs and emails).
    fn linkify(&self, text: &str) -> String {
        // Quick pre-check: skip regex for spans that can't contain URLs or emails.
        // This avoids regex overhead for ~95% of regular text spans.
        let might_have_url = text.contains("://") || text.contains("www.");
        let might_have_email = text.contains('@');

        if !might_have_url && !might_have_email {
            return text.to_string();
        }

        let mut result = if might_have_url {
            RE_URL
                .replace_all(text, |caps: &regex::Captures| {
                    // Modified by DocTwill: what closes the sentence around it stands behind the link.
                    let (url, rest) = caps[0].split_at(address(&caps[0]).len());
                    format!("[{}]({}){}", url, url, rest)
                })
                .to_string()
        } else {
            text.to_string()
        };

        if might_have_email {
            result = RE_EMAIL
                .replace_all(&result, |caps: &regex::Captures| {
                    let email = &caps[0];
                    format!("[{}](mailto:{})", email, email)
                })
                .to_string();
        }

        result
    }

    /// Normalize whitespace in text.
    fn normalize_whitespace(&self, text: &str) -> String {
        // Replace multiple spaces with single space
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Detect paragraph breaks between spans based on vertical spacing.
    ///
    /// Two break signals:
    /// 1. Vertical gap larger than `paragraph_gap_ratio × line_height`
    ///    (the classic geometric heuristic).
    /// 2. The current line begins with a list marker (bullet glyph or
    ///    ordered marker) while the previous line did not — list-items
    ///    must always start a fresh paragraph regardless of how tightly
    ///    they sit under the preceding paragraph (issue #377 D4: many
    ///    untagged docs use a sub-1.5× line gap before lists, which
    ///    glues the first item to the intro sentence).
    ///
    /// Modified by DocTwill: the first test is for lines whose column does not show the usual step.
    fn is_paragraph_break(
        &self,
        current: &OrderedTextSpan,
        previous: &OrderedTextSpan,
        turn: Turn,
    ) -> bool {
        let line_height = current.span.font_size.max(previous.span.font_size);
        let gap = super::baseline_distance(&previous.span, &current.span);
        if turn == Turn::Far || turn == Turn::Open && gap > line_height * self.paragraph_gap_ratio {
            return true;
        }
        // List-prefix transition guard. Bullet glyph or `1.` / `a)` /
        // `i.` ordered marker at the start of the current line, with
        // the previous line on a different baseline and not itself a
        // list item. The ordered-marker detection is conservative
        // (single digit/letter at line start) so figure captions
        // ("1.1 Foo") and years ("1986") are not promoted to lists.
        let line_changed = gap > current.span.font_size * 0.5;
        if line_changed {
            // Modified by DocTwill: no line goes on behind a box to tick.
            if crate::extractors::forms::ends_in_box(&previous.span.text) {
                return true;
            }
            let cur_text = current.span.text.trim_start();
            let cur_starts_list = Self::is_bullet_span(cur_text)
                || Self::starts_with_bullet(cur_text)
                || Self::is_ordered_list_marker(cur_text).is_some();
            let prev_text = previous.span.text.trim_start();
            let prev_starts_list = Self::is_bullet_span(prev_text)
                || Self::starts_with_bullet(prev_text)
                || Self::is_ordered_list_marker(prev_text).is_some();
            if cur_starts_list && !prev_starts_list {
                return true;
            }
        }
        false
    }

    /// Detect a markdown ordered-list marker at the start of `text`.
    /// Recognises `1.`, `12.`, `a.`, `iv.`, `1)`, `a)` followed by a
    /// space. Returns the (1-based) position number when known
    /// (Roman numerals coerced to position 1 for now), or `None`.
    ///
    /// Conservative on purpose — only single digit/letter tokens at
    /// the very start of the trimmed text qualify, so figure captions
    /// like "1.1 Foo" and years like "1986" are not falsely promoted
    /// to numbered lists. See issue #377 D3.
    fn is_ordered_list_marker(text: &str) -> Option<u32> {
        super::is_ordered_list_marker(text)
    }

    /// Check if a span consists of a single bullet character.
    ///
    /// Common bullet characters used in PDF documents:
    /// ► • ▪ ▸ ‣ ◦ ● ■ ◆ ○ □ ❍ ❖ ✓ ✔ ➢ ➤ 
    fn is_bullet_span(text: &str) -> bool {
        super::is_bullet_span(text)
    }

    /// A percent, currency, plus or minus sign at a number of a right-to-left
    /// line.
    ///
    /// The face of the line often has no such sign, so it is painted from
    /// another one. On a left-to-right line the sign is part of its number by
    /// now. On a page with tags the order of the tags joins them.
    fn is_rtl_unit(spans: &[&OrderedTextSpan], idx: usize) -> bool {
        let unit = |c| {
            matches!(
                c,
                '%' | '$' | '£' | '¥' | '٪' | '‰' | '﷼' | '\u{20a0}'..='\u{20cf}'
            )
        };
        let sign = &spans[idx].span;
        let gap = match sign.text.trim() {
            // A dash with a blank beside it stands between words.
            "+" | "-" | "−" => 0.1,
            text if text.chars().all(unit) => 0.35,
            _ => return false,
        } * sign.font_size;
        if sign.mcid.is_some() {
            return false;
        }
        let line = || {
            let around = &spans[idx.saturating_sub(4)..spans.len().min(idx + 5)];
            let level = |s: &&TextSpan| (s.bbox.y - sign.bbox.y).abs() <= sign.font_size * 0.1;
            around.iter().map(|s| &s.span).filter(level)
        };
        let touches = |s: &TextSpan| {
            (s.bbox.x + s.bbox.width - sign.bbox.x).abs() <= gap
                || (sign.bbox.x + sign.bbox.width - s.bbox.x).abs() <= gap
        };
        line().any(|s| crate::text::bidi::looks_rtl(&s.text))
            && line().any(|s| touches(s) && s.text.contains(char::is_numeric))
    }

    /// Check if text starts with a bullet character (for inline bullets).
    fn starts_with_bullet(text: &str) -> bool {
        super::starts_with_bullet(text)
    }

    /// Validate that a string looks like a heading (not a paragraph or noise).
    ///
    /// Content-based guards only — no language/locale-specific keyword lists.
    fn is_valid_heading_text(text: &str) -> bool {
        Self::can_be_heading(text, 20) && !Self::mostly_small(text)
    }

    /// Modified by DocTwill: all of these guards but the one for long lines in small letters, for a
    /// text with `most` words.
    fn can_be_heading(text: &str, most: usize) -> bool {
        // Modified by DocTwill: the number of a section is neither a value nor the end of a
        // sentence. The words behind it are judged.
        let trimmed = super::numbered_title(text).unwrap_or(text.trim());
        let text_len = trimmed.chars().count();
        // Headings must be non-trivial but also not full paragraphs.
        // 200 chars is ~35 words, which safely accommodates long wrapped titles
        // while excluding paragraph-length runs that share a larger font.
        if !(2..=10 * most).contains(&text_len) {
            return false;
        }
        // A line with a box to tick or with several labels asks for something, however large its
        // letters are.
        if has_box(trimmed) || is_labels(trimmed) {
            return false;
        }
        // Reject a bare ordinal suffix (`st`/`nd`/`rd`/`th`) left stranded when a
        // superscript ordinal is split from its number ("May 5th" → "May 5" +
        // superscript "th"). On its own it is never a heading; promoting it emits
        // a stray "#### th" that fragments the document outline.
        if matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "st" | "nd" | "rd" | "th"
        ) {
            return false;
        }
        // Modified by DocTwill: a title says something in a longer word or begins with a capital.
        // Words of up to three small letters alone are syllables of a song or a part of a formula.
        let small = |word: &str| word.chars().count() < 4 && word.chars().all(char::is_lowercase);
        if trimmed.split_whitespace().all(small) || sections::heads_nothing(trimmed) {
            return false;
        }
        // Sentence-length guards: a heading rarely exceeds 20 words and
        // almost never contains a full stop followed by more text (that's
        // a paragraph, even if it happens to be set in a larger font).
        let word_count = trimmed.split_whitespace().count();
        if word_count > most {
            return false;
        }
        // Exclude runs with mid-sentence punctuation ("foo. Bar baz") —
        // real headings don't contain sentence boundaries.
        // Modified by DocTwill: the day of a date ("Meeting of 4. January") is none, but the number of
        // a table can be the start of its caption.
        let bytes = trimmed.as_bytes();
        for i in 0..bytes.len().saturating_sub(2) {
            if bytes[i] == b'.' && bytes[i + 1] == b' ' {
                let next = bytes[i + 2];
                let digits = bytes[..i].iter().rev().take_while(|b| b.is_ascii_digit());
                let counts = (1..=2).contains(&digits.take(3).count());
                if next.is_ascii_alphabetic() && !(counts && !caption(trimmed)) {
                    return false;
                }
            }
        }

        // Reject if dominated by digits/punctuation (KPI numbers, page numbers,
        // "$100", "23.5K"). Require a minimum alphabetic ratio that scales:
        // very short strings need at least 2 letters; longer strings need
        // >=30% alphabetic characters.
        let alpha_count = trimmed.chars().filter(|c| c.is_alphabetic()).count();
        if text_len <= 8 {
            if alpha_count < 2 {
                return false;
            }
        } else if alpha_count * 10 < text_len * 3 {
            return false;
        }

        // Reject KPI-style values ("4.2 days", "+15% QoQ", "$1.2M Total"):
        // strings that LEAD with a number/sign/currency symbol are almost
        // always data values, not headings, even in a larger font. A real
        // heading leads with a word.
        let first = trimmed.chars().next().unwrap_or(' ');
        if first.is_ascii_digit() || matches!(first, '+' | '-' | '$' | '€' | '£' | '¥' | '%') {
            return false;
        }

        // Reject leader/rule/separator artifacts: a run of 4+ identical fill
        // characters (dot leaders, dashed rules, table separators) is TOC/table
        // furniture, never a heading — e.g. a font-listing row
        // "Embedded font--------------------Bavhavs" that a font-size tier would
        // otherwise promote (172 spurious `#` observed on one font-sample doc).
        {
            let mut run = 1usize;
            let mut prev = '\0';
            for c in trimmed.chars() {
                run = if c == prev && matches!(c, '-' | '_' | '.' | '·' | '—' | '=' | '*') {
                    run + 1
                } else {
                    1
                };
                if run >= 4 {
                    return false;
                }
                prev = c;
            }
        }

        // Reject a run that reads as a piece of a sentence rather than a
        // title — one ending on a function word, or opening lowercase and
        // closing on a full stop. See `reads_as_a_sentence_fragment`.
        if super::reads_as_a_sentence_fragment(trimmed) {
            return false;
        }

        // Reject a line ending in a hyphen: that is a mid-word line break
        // ("...three categories: com-"), i.e. a wrapped body line, not a heading.
        if trimmed.ends_with('-') {
            return false;
        }

        // Reject a lowercase-initial multi-word run: a real multi-word heading
        // leads with a capital; a lowercase start on 5+ words is a body
        // continuation wrongly caught by a font-size tier. (CJK/Arabic have no
        // case, so `is_lowercase()` is false there and those headings pass.)
        if word_count >= 5 {
            if let Some(f) = trimmed.chars().find(|c| c.is_alphabetic()) {
                if f.is_lowercase() {
                    return false;
                }
            }
        }

        true
    }

    /// Whether a line is long and most of its words begin with a small letter.
    fn mostly_small(text: &str) -> bool {
        let trimmed = super::numbered_title(text).unwrap_or(text.trim());
        // Title-case vs sentence-case: this is the line-shape signal that a
        // pure font-size heuristic (pymupdf4llm) lacks and an ML layout model
        // (marker) captures. A long line whose Latin-script words are mostly
        // lowercase is flowing prose — body text glued onto a promoted span —
        // not a heading, however large the font. Real multi-word headings are
        // title-cased (or short, <=8 words, which are exempt). Only cased-script
        // words are counted, so CJK/Arabic/numeric headings are unaffected.
        if trimmed.split_whitespace().count() > 8 {
            let cased: Vec<char> = trimmed
                .split_whitespace()
                .filter_map(|w| w.chars().next())
                .filter(|c| c.is_uppercase() || c.is_lowercase())
                .collect();
            if !cased.is_empty() {
                let upper = cased.iter().filter(|c| c.is_uppercase()).count();
                // < 40% of cased words capitalised → sentence-case body.
                return upper * 5 < cased.len() * 2;
            }
        }
        false
    }

    /// Re-validate every emitted heading against its COMPLETE line, demoting
    /// (dropping the `#` prefix) any that no longer reads as a heading.
    ///
    /// Heading level is decided per span (before the line's spans are
    /// concatenated), so a short span that passed [`Self::is_valid_heading_text`]
    /// can accrete a body continuation into a long, sentence-case line. This
    /// applies the same gate at line granularity — the block-level view an ML
    /// layout model would take. Demotion-only: a genuine heading always passes,
    /// so this can never remove a real heading nor create a false one.
    ///
    /// Modified by DocTwill: `titles` has the letters of the titles of several lines, which were
    /// judged by their type as well.
    fn demote_body_like_headings(md: &str, titles: &HashSet<String>) -> String {
        let mut out = String::with_capacity(md.len());
        for (i, line) in md.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let hashes = line.bytes().take_while(|&b| b == b'#').count();
            if (1..=6).contains(&hashes) && line.as_bytes().get(hashes) == Some(&b' ') {
                let text = line[hashes + 1..].trim();
                let title = Self::is_valid_heading_text(text) || titles.contains(&letters(text));
                if !title || marks::signed(text) {
                    // Demote to a plain paragraph line (keep the text verbatim).
                    out.push_str(&super::no_title(line[hashes + 1..].trim_start()));
                    continue;
                }
            }
            out.push_str(line);
        }
        out
    }

    /// Modified by DocTwill: append the list marker of an item that has a sign. A sign that is shown, such as
    /// a box to tick, tells within a line by itself that something new begins.
    fn begin_item(
        line: &mut String,
        mark: marks::Mark,
        levels: &mut lists::Levels,
        spans: &[&OrderedTextSpan],
        idx: usize,
    ) {
        if line.ends_with("- ") {
            return;
        }
        if !line.is_empty() && !line.ends_with(' ') {
            line.push(' ');
        }
        if !mark.shown || line.trim().is_empty() {
            Self::push_list_marker(line, levels, spans, idx);
        }
    }

    /// Append a `- ` list marker to `line`, after the indentation of the item when it starts a line.
    fn push_list_marker(
        line: &mut String,
        levels: &mut lists::Levels,
        spans: &[&OrderedTextSpan],
        idx: usize,
    ) {
        if line.is_empty() {
            line.push_str(&levels.item(spans, idx));
        }
        line.push_str("- ");
    }

    /// Detect heading level from the span's font size relative to the
    /// document's body size (caller-provided, typically the mode of
    /// observed sizes). Ratios: H1 >=1.8x, H2 >=1.4x, H3 >=1.2x, or
    /// H4 for bold at >=1.05x.
    ///
    /// The bold-threshold tier exists for documents whose section
    /// headings are set in the same family as body text but bumped by
    /// only a few percent of point size — common in corporate manuals
    /// (issue #377 D2: amt_handbook_sample, nougat_032, technical
    /// docs). Without the bold gate this would over-promote
    /// emphasised inline phrases.
    fn heading_level_ratio(&self, span: &TextSpan, text: &str, base_font_size: f32) -> Option<u8> {
        let level = Self::level_of_type(span, base_font_size)?;
        Self::is_valid_heading_text(text).then_some(level)
    }

    /// Modified by DocTwill: the level that the size and the weight of a run give, without its words.
    fn level_of_type(span: &TextSpan, base_font_size: f32) -> Option<u8> {
        // What somebody wrote into a form is no title of it.
        if base_font_size <= 0.0 || is_field(span) {
            return None;
        }
        let size_ratio = span.font_size / base_font_size;
        let is_bold = heavy(span);
        if size_ratio >= 1.8 {
            Some(1)
        } else if size_ratio >= 1.4 {
            Some(2)
        } else if size_ratio >= 1.2 {
            Some(3)
        } else {
            // Bold text with even slight size increase is a heading signal.
            // H4 (was H3) since the weaker signal warrants a lower level.
            (is_bold && size_ratio >= 1.05).then_some(4)
        }
    }

    /// Two short calls in the same display face can stand closer than
    /// separate paragraphs. Each must be complete, and one a question
    /// or an exclamation. A longer group may be a verse.
    fn separate_calls(spans: &[&OrderedTextSpan], places: &mut [Option<Place>], body: f32) {
        let short = |text: &str| {
            let text = text.trim();
            text.starts_with(char::is_uppercase)
                && text.ends_with(['.', '!', '?'])
                && (2..=7).contains(&text.split_whitespace().count())
        };
        for (i, pair) in spans.windows(2).enumerate() {
            let (a, b) = (&pair[0].span, &pair[1].span);
            let em = a.font_size;
            if em < 1.45 * body
                || (em - b.font_size).abs() > 0.1 * em
                || (a.bbox.x - b.bbox.x).abs() > 0.5 * em
                || !(0.8..1.6).contains(&((a.bbox.y - b.bbox.y) / em))
                || !heavy(a)
                || !heavy(b)
                || !short(&a.text)
                || !short(&b.text)
                || ![a, b]
                    .iter()
                    .any(|s| s.text.trim_end().ends_with(['?', '!']))
                || pair.iter().any(|s| s.struct_role.is_some())
                || places[i].is_none()
            {
                continue;
            }
            let same = |line: &TextSpan, j: usize| {
                spans.get(j).is_some_and(|s| {
                    (line.bbox.y - s.span.bbox.y).abs() < 1.8 * em
                        && (s.span.font_size - em).abs() < 0.1 * em
                        && !s.span.text.trim().is_empty()
                })
            };
            if i > 0 && same(a, i - 1) || same(b, i + 2) {
                continue;
            }
            if let Some(place) = &mut places[i + 1] {
                place.turn = Turn::Entry;
                place.on = false;
                place.second = false;
            }
        }
    }

    /// Modified by DocTwill: the end of the lines that go on from each other from the run `at` on.
    /// The writer can end the lines of a title anywhere, so there a short line ends nothing.
    fn end_of_lines(
        &self,
        spans: &[&OrderedTextSpan],
        places: &[Option<Place>],
        own_lines: &HashSet<usize>,
        left_out: impl Fn(usize) -> bool,
        at: usize,
        body: f32,
    ) -> usize {
        fn differ<T: PartialEq>(a: Option<T>, b: Option<T>) -> bool {
            a.zip(b).is_some_and(|(a, b)| a != b)
        }
        let level = |run: &OrderedTextSpan| Self::level_of_type(&run.span, body);
        let mut last = spans[at];
        for i in at + 1..spans.len() {
            let run = spans[i];
            if left_out(i) || run.span.text.trim().is_empty() {
                continue;
            }
            if let Some(place) = places[i] {
                let short = place.turn == Turn::Edge
                    && place.alike
                    && level(run).is_some_and(|this| level(last) == Some(this));
                let turn = if short { Turn::Open } else { place.turn };
                let free = turn == Turn::Open;
                if !(place.on || short)
                    || self.is_paragraph_break(run, last, turn)
                    || free && (differ(run.group_id, last.group_id) || is_column_gap(last, run))
                    || place.turn != Turn::Sure && differ(run.block_id, last.block_id)
                    || own_lines.contains(&i)
                    || sections::opens(spans, i)
                {
                    return i;
                }
            }
            last = run;
        }
        spans.len()
    }

    /// Modified by DocTwill: the words and the level of the title that some lines are together. The
    /// first line of a title can end with a small word and the last one begin with one, so none of
    /// them tells alone what it is, and a long title can have few words with a capital. All of its
    /// letters are larger than the text, and it does not end as a sentence does. In much larger
    /// letters it can be as long as the title of a paper. A script without capitals tells less about
    /// its words, so there the letters are much larger too.
    ///
    /// Lines in larger letters that are no title together have no level, and none of them is one.
    /// `own` tells whether a line has the letters of the text of its page.
    fn title_of_lines(
        &self,
        spans: &[&OrderedTextSpan],
        places: &[Option<Place>],
        runs: impl Iterator<Item = usize> + Clone,
        body: f32,
        own: impl Fn(&str, &TextSpan) -> bool,
    ) -> Option<(String, Option<u8>)> {
        let (mut level, mut lines) = (0, 0);
        let mut largest: Option<&TextSpan> = None;
        let (mut least, mut bold) = (f32::MAX, true);
        for i in runs.clone() {
            let run = &spans[i].span;
            if alphabetic(&run.text) > 1 {
                level = level.max(Self::level_of_type(run, body)?);
                least = least.min(run.font_size);
                if largest.is_none_or(|largest| run.font_size > largest.font_size) {
                    largest = Some(run);
                }
                bold &= heavy(run);
            }
            lines += usize::from(places[i].is_some());
        }
        if lines < 2 || level == 0 {
            return None;
        }

        let text = words(spans, places, runs);
        let bare = paragraphs::mostly_caseless(&text);
        let most = match level {
            1 | 2 if !bare => 40,
            3 | 4 if bare => 0,
            _ => 20,
        };
        // In very large letters the lines are a title too if its rest stands elsewhere.
        let words = match text.trim().rsplit_once(' ') {
            Some((words, _)) if level == 1 && super::reads_as_a_sentence_fragment(&text) => words,
            _ => &text,
        };
        // A stop behind words in capitals, or behind a short form such as "e.V.", ends no sentence.
        let capitals = !bare && !text.contains(char::is_lowercase);
        let last = text.split_whitespace().next_back().unwrap_or_default();
        let parts = last.strip_suffix('.').filter(|parts| parts.contains('.'));
        let short = parts.is_some_and(|p| p.split('.').all(|part| part.chars().count() < 4));
        // Bold letters tell a title without their size.
        let title = most > 0
            && (capitals || short || !sections::stops(&text))
            && Self::can_be_heading(words, most)
            && (bold || !own(&text, largest?));
        // A title above a text in large letters has its own size.
        (title || largest?.font_size <= LIKE * least).then(|| (text, title.then_some(level)))
    }

    /// Modified by DocTwill: the level of the heading that a run begins, by its type. A run can
    /// hold the number of a section alone, which then has the level of the title beside it.
    fn printed_level(
        &self,
        spans: &[&OrderedTextSpan],
        at: usize,
        body: f32,
        own: impl Fn(&str, &TextSpan) -> bool,
        in_row: impl Fn(usize) -> bool,
        labelled: impl Fn(usize) -> bool,
    ) -> Option<u8> {
        let span = &spans[at].span;
        let (run, line) = match sections::beside(spans, at) {
            Some((title, line)) => {
                sections::numbered_title(&line)?;
                // The words of a step can begin in bold. A number far from its title has none.
                let words = spans[title].span.font_size < 1.2 * body && !lists::bold(spans, title);
                if words || is_column_gap(spans[at], spans[title]) {
                    return None;
                }
                (&spans[title].span, Cow::Owned(line))
            }
            None => (span, Cow::Borrowed(span.text.as_str())),
        };
        if let Some(level) = self.heading_level_ratio(run, &line, body) {
            // Bold words before others in the letters of the text are a label if that text runs on, and so
            // is the number of an article: the first page of a law can have most of its letters in small
            // print.
            let label = |words: &TextSpan| {
                own(&words.text, words) && labelled(at) || lists::bold_article(spans, at)
            };
            if lists::beside_bold(spans, at).is_some_and(label) {
                return None;
            }
            if by_outline(run, body) && in_row(at) {
                return None;
            }
            // The number of a section tells a title in any letters, unless a sentence follows.
            let text = match sections::numbered_title(&line) {
                Some(_) => sections::sentence(spans, at),
                None => own(&line, run),
            };
            return (!text).then_some(level);
        }
        let (line, level) = sections::bold(spans, at)?;
        Self::is_valid_heading_text(&line).then_some(level)
    }

    /// Render a Table as a markdown table string.
    ///
    /// Normalizes column counts so every row has the same number of pipe-delimited
    /// cells. Without this, markdown parsers silently drop trailing cells from
    /// short rows, which causes data loss (e.g. "CERTIFICATE NO.: 403852" missing
    /// from converted output).
    fn render_table_markdown(&self, table: &Table, config: &TextPipelineConfig) -> String {
        if table.rows.is_empty() {
            return String::new();
        }

        let mut output = String::new();

        // The rows that the file calls a header, or the first one: Markdown
        // needs a header row.
        let header_end = table.rows.iter().take_while(|r| r.is_header).count();
        let header_end = header_end.max(1);

        // Find the maximum effective column count across all rows.
        // Each cell contributes `colspan` columns (default 1).
        let max_cols = table
            .rows
            .iter()
            .map(|row| {
                row.cells
                    .iter()
                    .map(|c| c.colspan.max(1) as usize)
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);

        for (row_idx, row) in table.rows.iter().enumerate() {
            output.push('|');
            let mut cols_written: usize = 0;
            for cell in &row.cells {
                output.push(' ');

                // Render bold/italic from span metadata when available;
                // fall back to plain text for cells without span info.
                let cell_text = if !cell.spans.is_empty() {
                    let mut cell_md = String::new();
                    let mut active_bold = false;
                    let mut active_italic = false;
                    let edges = cell.spans.iter().map(|s| s.bbox.right());
                    let edge = edges.fold(f32::MIN, f32::max);
                    // The last run that is no blank.
                    let mut last: Option<&TextSpan> = None;

                    // Order per-span emit: close-old-markers → inter-span
                    // space → open-new-markers → text. This keeps whitespace
                    // OUTSIDE emphasis delimiters, which CommonMark requires
                    // (`** text**` and `**text **` are both rejected as
                    // literal asterisks by strict renderers). Modified by
                    // DocTwill: also the blanks at the ends of a run.
                    for (i, span) in cell.spans.iter().enumerate() {
                        // A Markdown header row is already rendered bold by
                        // readers (via the `|---|` separator beneath it), so
                        // explicit `**` in a header cell is redundant and
                        // diverges from the conventional rendering
                        // ("| Region |", not "| **Region** |"). Suppress bold
                        // in the header row ONLY when the table actually has
                        // data rows beneath it — a single-row table is all
                        // "header", so its emphasis is real content and must be
                        // kept. Data cells always keep their bold.
                        let has_data_rows = table.rows.len() > header_end;
                        let is_header = row_idx < header_end && has_data_rows;
                        // The style of a blank does not show, so it does not end a run.
                        let blank = span.text.trim().is_empty();
                        let styled = |own: bool, active: bool| if blank { active } else { own };
                        let is_bold =
                            !is_header && styled(self.is_bold_raw(span, config), active_bold);
                        let is_italic = styled(span.is_italic, active_italic);

                        if i > 0 {
                            let prev = &cell.spans[i - 1];
                            // Insert an inter-span space when there is a visible
                            // gap OR when the word-boundary detector already
                            // determined this span begins a new word (splitting a
                            // fused run). The cell path previously used the gap
                            // alone and so glued tight-set word pairs like
                            // "Value"+"Aktien" -> "ValueAktien" that the main text
                            // path separates via that same boundary metadata.
                            let on = last.is_some_and(|last| {
                                super::spans_are_stacked(last, span)
                                    && runs_on_below(last, span, edge)
                            });
                            let has_gap = if on {
                                cell_md.truncate(cell_md.trim_end().len());
                                false
                            } else if super::spans_are_stacked(prev, span) {
                                !super::divided(&prev.text, &span.text)
                            } else {
                                super::has_horizontal_gap(prev, span) || span.split_boundary_before
                            };
                            let already_has_space =
                                cell_md.ends_with(' ') || span.text.starts_with(' ');
                            if has_gap && !already_has_space {
                                cell_md.push(' ');
                            }
                        }

                        let mut processed_text = String::new();
                        crate::document::PdfDocument::push_span_text(&mut processed_text, span);
                        let mut text = processed_text.replace('|', "\\|").replace('\n', " ");
                        if is_bold != active_bold || is_italic != active_italic {
                            // One blank parts two words as well as several.
                            if cell_md.ends_with(' ') {
                                text.drain(..text.len() - text.trim_start().len());
                            }
                            change_formatting(
                                &mut cell_md,
                                &mut text,
                                (is_bold, is_italic),
                                &mut active_bold,
                                &mut active_italic,
                            );
                        }
                        cell_md.push_str(&text);
                        if !blank {
                            last = Some(span);
                        }
                    }

                    // Final close: CommonMark forbids whitespace adjacent
                    // to closing markers; it stays behind them.
                    close_formatting(&mut cell_md, &mut active_bold, &mut active_italic);

                    cell_md
                } else {
                    cell.text.replace('|', "\\|").replace('\n', " ")
                };

                output.push_str(cell_text.trim());
                output.push(' ');
                // Handle colspan by adding extra | separators
                let span = cell.colspan.max(1) as usize;
                for _ in 1..span {
                    output.push_str("| ");
                }
                output.push('|');
                cols_written += span;
            }
            // Pad short rows with empty cells so every row has `max_cols` columns.
            for _ in cols_written..max_cols {
                output.push_str(" |");
            }
            output.push('\n');

            // Markdown has one header row. A rule below the second one would
            // leave the first outside the table, and a part of a table without
            // its header would get no rule at all.
            if row_idx == 0 {
                output.push('|');
                // Separator must also match max_cols
                let header_cols: usize = row.cells.iter().map(|c| c.colspan.max(1) as usize).sum();
                for _ in 0..max_cols.max(header_cols) {
                    output.push_str("---|");
                }
                output.push('\n');
            }
        }

        output
    }

    /// Resolve bold emphasis for a raw TextSpan honoring config.
    fn is_bold_raw(&self, span: &crate::layout::TextSpan, config: &TextPipelineConfig) -> bool {
        use crate::pipeline::config::BoldMarkerBehavior;
        match span.font_weight {
            FontWeight::Bold | FontWeight::Black | FontWeight::ExtraBold | FontWeight::SemiBold => {
                match config.output.bold_marker_behavior {
                    BoldMarkerBehavior::Aggressive => true,
                    BoldMarkerBehavior::Conservative => {
                        span.text.chars().any(|c| !c.is_whitespace())
                    }
                }
            }
            _ => false,
        }
    }

    /// Core rendering logic shared between convert() and convert_with_tables().
    fn render_spans(
        &self,
        spans: &[OrderedTextSpan],
        tables: &[Table],
        config: &TextPipelineConfig,
    ) -> Result<String> {
        if spans.is_empty() && tables.is_empty() {
            return Ok(String::new());
        }

        // Sort by reading order
        let mut sorted: Vec<_> = spans.iter().collect();
        sorted.sort_by_key(|s| s.reading_order);
        if tables.is_empty() {
            super::tagged::keep_line_ends(&mut sorted);
        }
        marks::lead(&mut sorted);
        marks::follow(&mut sorted);
        // Modified by DocTwill: a paragraph goes on at the head of the next column, whatever stands
        // between the two on the page.
        let artifacts = config.output.include_artifacts;
        let owners = super::Owners::of(tables);
        paragraphs::clear(&mut sorted, |s| {
            let left_out = !artifacts && s.span.artifact_type.is_some();
            (!left_out).then(|| owners.owner(&s.span).is_none())
        });

        // Body-font size for the heading-ratio reference. Span-count
        // mode bucketed to 0.5pt, with smaller-bucket tiebreak so body
        // text wins over headings when counts are close. Capped at 12pt
        // so that heading-only documents still produce sensible ratios.
        let base_font_size = super::base_heading_font_size(&sorted, config.output.detect_headings);

        // Footnote detection (WS2.7). Conservative, high-precision: an
        // inline superscript marker is only rewritten to `[^N]` when a
        // matching page-bottom definition block starting with the SAME
        // token is also present, and vice-versa. When either half is
        // missing the plan is empty and rendering is byte-identical to
        // before. See `detect_footnotes` for the heuristics.
        let footnote_plan = detect_footnotes(&sorted, base_font_size);

        // Per-block margins: the rightmost edge and the leftmost edge any span
        // sharing a paragraph `block_id` reaches. A *wrapped* prose line runs to
        // the column margin (the right edge for left-to-right text, the LEFT
        // edge for right-to-left text); a deliberately short line (a shell
        // command, a record row, a paragraph's last line) stops well short of
        // it. Used to gate the structure-authoritative paragraph reflow below.
        let mut block_right_max: std::collections::HashMap<u32, f32> =
            std::collections::HashMap::new();
        let mut block_left_min: std::collections::HashMap<u32, f32> =
            std::collections::HashMap::new();
        for s in &sorted {
            if let Some(b) = s.block_id {
                let right = s.span.bbox.x + s.span.bbox.width;
                let e = block_right_max.entry(b).or_insert(f32::MIN);
                if right > *e {
                    *e = right;
                }
                let l = block_left_min.entry(b).or_insert(f32::MAX);
                if s.span.bbox.x < *l {
                    *l = s.span.bbox.x;
                }
            }
        }

        // Track which tables have been rendered
        let mut tables_rendered = vec![false; tables.len()];
        // Pre-render table markdown so we can check for orphaned spans.
        let table_mds: Vec<String> = tables
            .iter()
            .map(|t| self.render_table_markdown(t, config))
            .collect();
        // Collect spans skipped because they fall inside a table region.
        let mut table_skipped_spans: Vec<Vec<&OrderedTextSpan>> = vec![Vec::new(); tables.len()];

        let mut result = String::new();
        let mut prev_span: Option<&OrderedTextSpan> = None;
        // Modified by DocTwill: the last words of the line are those of a link.
        let mut after_link = false;
        let mut current_line = String::new();
        // Track open inline formatting to consolidate adjacent bold/italic spans.
        // When consecutive same-line spans share the same bold or italic style,
        // we keep the markers open and only close them when the style changes or
        // the line is flushed, producing e.g. **ACME GLOBAL LTD.** instead
        // of **ACME** **GLOBAL** **LTD.**.
        let mut active_bold = false;
        let mut active_italic = false;
        let mut current_heading_level: Option<u8> = None;
        // Whether every non-blank span accumulated into `current_line` so far is
        // monospace (a fixed-pitch / code font). A plain paragraph that is all
        // monospace is a code line; consecutive ones are fused into a fenced
        // block by `fence_monospace_blocks` after rendering.
        // Modified by DocTwill: and part of a program, as `programs` tells it.
        let mut current_line_all_mono = true;
        // Modified by DocTwill: how many blanks stand before a line of a program, and how many letters
        // and blanks it has so far.
        let (mut indent, mut column) = (0, 0);
        // Modified by DocTwill: whether it is a running head, a running foot
        // or a page number, by a tag of the file or by the guess of the
        // header pass.
        let mut current_line_aside = true;
        // Modified by DocTwill: whether it is a note behind its number.
        let mut current_line_note = false;

        // Strip markdown emphasis markers (**bold**, *italic*) from a line.
        // Used when emitting heading lines, where the `#` prefix already
        // provides emphasis and nested markers (e.g. `# **Title**`) are
        // redundant and can confuse strict CommonMark renderers.
        fn strip_emphasis(s: &str) -> String {
            let mut out = String::with_capacity(s.len());
            let chars: Vec<char> = s.chars().collect();
            let mut i = 0;
            while i < chars.len() {
                if chars[i] == '*' {
                    // Skip one or two asterisks
                    i += 1;
                    if i < chars.len() && chars[i] == '*' {
                        i += 1;
                    }
                    continue;
                }
                out.push(chars[i]);
                i += 1;
            }
            out
        }

        /// Modified by DocTwill: write a title. A tag can make one of a blank alone, which is none.
        fn push_title(result: &mut String, line: &str, level: u8) {
            let title = strip_emphasis(line.trim());
            if !title.is_empty() {
                begin_block(result);
                result.push_str(&format!("{} {title}\n\n", "#".repeat(level.into())));
            }
        }

        // Modified by DocTwill: an item is indented under the item that it stands in.
        let mut levels = lists::Levels::default();
        let marks = marks::Marks::of(&sorted);
        let mut item_line = None;
        let items = match config.output.detect_headings {
            true => sections::Items::of(&sorted, base_font_size),
            false => sections::Items::default(),
        };
        let own_lines = match config.output.detect_headings {
            true => sections::own_lines(&sorted),
            false => Default::default(),
        };
        // Modified by DocTwill: the lines of a column show where its paragraphs begin.
        let in_table: Vec<Option<usize>> = if tables.is_empty() {
            Vec::new()
        } else {
            sorted.iter().map(|s| owners.owner(&s.span)).collect()
        };
        let in_table = |idx: usize| in_table.get(idx).copied().flatten();
        let left_out = |i: usize| {
            let artifact = sorted[i].span.artifact_type.is_some();
            !config.output.include_artifacts && artifact
                || footnote_plan.definition_spans.contains(&i)
        };
        let mut places =
            paragraphs::places(&sorted, |i| (!left_out(i)).then(|| in_table(i).is_none()));
        if config.output.detect_headings {
            Self::separate_calls(&sorted, &mut places, base_font_size);
        }
        let programs = super::programs::Programs::of(&sorted, &places, &self.program_fonts);
        let of_program = |idx: usize| programs.has(idx);
        let loose = super::tagged::loose_blanks(&sorted, |at| marks.at(&sorted, at).is_some());
        let mut turn = Turn::Open;
        let mut alike = false;
        let mut second = false;
        let mut running = false;
        // The end of the lines that go on from each other, the level of the title that they are,
        // whether they are none, whether they are an item, whether a tag calls it a heading,
        // whether tags call the title of a section an item, and whether they can head nothing.
        let mut lines_end = 0;
        let mut title_end = 0;
        let mut title = None;
        let mut untitled = false;
        let mut item = false;
        let mut misnamed = false;
        let mut section = false;
        let mut nothing = false;
        let mut last_was_list_item = false;
        let mut titles = HashSet::new();
        let sizes = std::cell::OnceCell::new();
        let own = |line: &str, run: &TextSpan| {
            let sizes = sizes.get_or_init(|| Sizes::of(&sorted, &places));
            sizes.of_the_text(line, run)
        };
        let bold_rows = std::cell::OnceCell::new();
        let in_row = |run: usize| {
            let rows = bold_rows.get_or_init(|| sections::bold_rows(&sorted));
            rows.contains(&run)
        };
        let labels = std::cell::OnceCell::new();
        let labelled = |run: usize| {
            let labels = labels.get_or_init(|| sections::labels(&sorted));
            labels.contains(&run)
        };

        for (idx, span) in sorted.iter().enumerate() {
            // The first run of a line can be left out below.
            let within = title.is_some() && idx < title_end;
            if let Some(place) = places[idx] {
                let first = idx >= lines_end;
                let parted = first && (own_lines.contains(&idx) || sections::opens(&sorted, idx));
                let named = matches!(span.struct_role, Some(StructRole::Heading(_)));
                // Tags that call an item a heading can do so with each of its lines.
                let rest = first && misnamed && named && place.on && !parted;
                if first && config.output.detect_headings {
                    let body = base_font_size;
                    lines_end =
                        self.end_of_lines(&sorted, &places, &own_lines, left_out, idx, body);
                    let runs = (idx..lines_end).filter(|&i| !left_out(i));
                    let shown =
                        |i: &usize| !left_out(*i) && !sorted[*i].span.text.trim().is_empty();
                    section = has_item_role(span) && !items.contains(idx) && {
                        let text = |i: &usize| shown(i) && in_table(*i).is_none();
                        let below = || (lines_end..sorted.len()).find(text);
                        let below = || below().map(|i| &sorted[i].span);
                        let own = |size, bold| {
                            let sizes = sizes.get_or_init(|| Sizes::of(&sorted, &places));
                            sizes.most(size, bold)
                        };
                        sections::titled(runs.clone().map(|i| &sorted[i].span), below, own)
                    };
                    // An item of a list is no title, however large its letters are.
                    item = rest
                        || has_item_role(span) && !section
                        || marks::signed(&span.span.text)
                        || marks.at(&sorted, idx).is_some()
                        || lists::behind_sign(&sorted, idx)
                        || levels.sign(&sorted, idx).is_some();
                    misnamed = item && named;
                    nothing =
                        named && sections::heads_nothing(&words(&sorted, &places, runs.clone()));
                    let amid = place.amid && current_heading_level.is_none();
                    let row = by_outline(&span.span, body) && in_row(idx);
                    let found = (!item && !amid && !row && !items.contains(idx))
                        .then(|| self.title_of_lines(&sorted, &places, runs, body, own))
                        .flatten();
                    untitled = item || found.as_ref().is_some_and(|(_, level)| level.is_none());
                    // Tags can give each line of a title a level of its own. The first one counts.
                    let tagged = (idx..lines_end).find_map(|i| match sorted[i].struct_role {
                        Some(StructRole::Heading(level)) => Some(level.clamp(1, 6)),
                        _ => None,
                    });
                    title = found.and_then(|(text, level)| {
                        titles.extend(level.map(|_| letters(&text)));
                        level.map(|level| tagged.unwrap_or(level))
                    });
                    // Blanks behind its last word belong to the next line.
                    title_end = (idx..lines_end).rev().find(shown).map_or(0, |i| i + 1);
                }
                // A line that goes on from one that is no title is none either.
                running = place.running
                    || untitled
                    || (place.on || place.amid) && !parted && current_heading_level.is_none();
                turn = if rest { Turn::Sure } else { place.turn };
                alike = place.alike;
                second = place.second;
            }

            // Skip artifacts (pagination, headers, footers) unless the
            // caller opted in via `config.output.include_artifacts`
            // (default true).
            if !config.output.include_artifacts && span.span.artifact_type.is_some() {
                continue;
            }

            // Suppress spans that make up a confirmed page-bottom footnote
            // definition block: they are re-emitted as `[^N]: …` lines at
            // the end of the document instead of appearing inline as body
            // text. (Empty set when no footnotes were confirmed.)
            if footnote_plan.definition_spans.contains(&idx) {
                continue;
            }

            // Modified by DocTwill: a blank without a mark does not end the item around it.
            if loose[idx] && in_table(idx).is_none() {
                let beside = |prev: &OrderedTextSpan| {
                    super::baseline_distance(&prev.span, &span.span) < 0.5 * span.span.font_size
                };
                let parts =
                    !current_line.is_empty() && !current_line.ends_with(char::is_whitespace);
                if parts && prev_span.is_some_and(beside) {
                    current_line.push(' ');
                }
                continue;
            }

            // Whether this span is a confirmed inline footnote marker
            // (a raised superscript token with a matching bottom def).
            let footnote_marker_label = footnote_plan.inline_markers.get(&idx);

            // Modified by DocTwill: the sign that begins an item, also a dash or star before an item
            // inside another one.
            let mark = marks.at(&sorted, idx).or_else(|| {
                let skip = levels.sign(&sorted, idx)?;
                Some(marks::Mark { skip, shown: false })
            });
            if mark.is_some() {
                item_line = Some(marks.line(idx));
            }

            // Skip "noise" spans: isolated single-character fragments that
            // are purely punctuation/symbol (e.g. a bare "|" or "—" on its
            // own baseline from a decorative PDF separator). These add no
            // semantic value but pollute output as lone-line paragraphs.
            // Bullet characters are excluded from this filter since they
            // are meaningful list markers handled downstream.
            //
            // EXCEPTION: a space-bearing punctuation span (" ," / " .") that is
            // FLANKED by right-to-left text on its own baseline is a
            // producer-drawn inter-word separator, not decoration. RTL scripts
            // emit the comma/period between two words as its own span, so
            // dropping it glues the words ("הטורפים, ממשפחת" → "הטורפיםממשפחת").
            // The RTL-context gate is deliberate: a lone decorative mark, or an
            // isolated punctuation fragment in a left-to-right data region,
            // has no RTL neighbour on its line and is still dropped (keeping it
            // there would fragment the line into one paragraph per mark).
            {
                let t = span.span.text.trim();
                let char_count = t.chars().count();
                if char_count > 0
                    && char_count <= 2
                    && !t.chars().any(|c| c.is_letter_or_digit())
                    && !(Self::starts_with_bullet(t) && !marks.idle(&sorted, idx))
                    && !marks.leads(&sorted, idx)
                    && mark.is_none()
                    && footnote_marker_label.is_none()
                    // Modified by DocTwill: a box to tick asks for an answer or gives one.
                    && !crate::extractors::forms::has_box(t)
                {
                    let carries_space = span.span.text.chars().any(|c| c.is_whitespace());
                    let rtl_separator = carries_space && {
                        let y = span.span.bbox.y;
                        let tol = span.span.font_size.max(1.0) * 1.5;
                        sorted.iter().enumerate().any(|(j, other)| {
                            j != idx
                                && (other.span.bbox.y - y).abs() <= tol
                                && crate::text::bidi::looks_rtl(&other.span.text)
                        })
                    };
                    // Modified by DocTwill: a sign of a line that was put in
                    // reading order from the right belongs to its words.
                    let of_line = span.span.rtl_place.is_some_and(|(line, _)| {
                        let near = [idx.checked_sub(1), Some(idx + 1)];
                        let near = near.into_iter().flatten();
                        let mut near = near.filter_map(|j| sorted.get(j));
                        near.any(|o| {
                            o.span.rtl_place.is_some_and(|place| place.0 == line)
                                && o.span.text.chars().any(char::is_letter_or_digit)
                        })
                    });
                    // A separately painted numeric separator (decimal point in a
                    // math font such as CMMI10, thousands comma, date hyphen/slash,
                    // time colon) is ink between contiguous digit groups.
                    // Structural order can traverse physical neighbours either way.
                    let numeric_separator = matches!(t, "." | "," | "-" | "/" | ":")
                        && idx > 0
                        && idx + 1 < sorted.len()
                        && {
                            let a = &sorted[idx - 1].span;
                            let b = &span.span;
                            let c = &sorted[idx + 1].span;
                            let touches =
                                |left: &crate::layout::TextSpan,
                                 right: &crate::layout::TextSpan| {
                                    (left.bbox.y - right.bbox.y).abs() <= left.font_size * 0.05
                                        && left.bbox.x < right.bbox.x
                                        && (left.bbox.x + left.bbox.width - right.bbox.x).abs()
                                            <= left.font_size * 0.08
                                };
                            b.wmode == 0
                                && b.rotation_degrees == 0.
                                && !b.mirrored
                                && b.bbox.width > 0.
                                && b.artifact_type.is_none()
                                && a.text.ends_with(char::is_numeric)
                                && c.text.starts_with(char::is_numeric)
                                && ((touches(a, b) && touches(b, c))
                                    || (touches(c, b) && touches(b, a)))
                        };
                    // Operators and punctuation inside monospace or preformatted
                    // code lines (e.g. a syntax-highlighted '*' in `rpm * 0.42`)
                    // are literal source tokens when flanked on the same baseline.
                    let inline_code_symbol = (span.span.is_monospace || span.preformatted) && {
                        let b = &span.span;
                        let em = b.font_size.max(1.0);
                        let b_right = b.bbox.x + b.bbox.width;
                        let start = idx.saturating_sub(3);
                        let end = (idx + 4).min(sorted.len());
                        (start..end).any(|j| {
                            if j == idx {
                                return false;
                            }
                            let o = &sorted[j].span;
                            if o.text.trim().is_empty() || (o.bbox.y - b.bbox.y).abs() > em * 0.5 {
                                return false;
                            }
                            let o_right = o.bbox.x + o.bbox.width;
                            let gap = (b.bbox.x - o_right).max(o.bbox.x - b_right);
                            gap <= em * 2.0
                        })
                    };
                    // Standalone closing/opening code-block delimiters (`}`, `{`,
                    // `};`, `);`, `];`, etc.) on their own monospace line inside
                    // a code listing are structural source tokens, not noise.
                    let standalone_code_brace = (span.span.is_monospace || span.preformatted)
                        && matches!(
                            t,
                            "{" | "}" | "};" | "}," | ");" | ")," | "];" | "]," | "]" | ")"
                        )
                        && {
                            let b = &span.span;
                            let em = b.font_size.max(1.0);
                            let near_mono = |other: &OrderedTextSpan| {
                                (other.span.is_monospace || other.preformatted)
                                    && !other.span.text.trim().is_empty()
                                    && (other.span.bbox.y - b.bbox.y).abs() <= em * 3.5
                            };
                            (idx > 0 && near_mono(sorted[idx - 1]))
                                || (idx + 1 < sorted.len() && near_mono(sorted[idx + 1]))
                        };
                    // Inline punctuation (`.`, `,`, `;`, `:`, `?`, `!`, `-`,
                    // brackets, quotes/apostrophes) that physically touches an
                    // adjacent alphanumeric span on the same baseline after a
                    // font or size switch (e.g. small-caps `SOCIO` + `-` +
                    // `ECONOMIQUE`, or body `.`/`,` after inline code) is
                    // literal text, not an isolated decorative rule.
                    let touching_inline_punct =
                        char_count == 1
                            && span.span.wmode == 0
                            && !span.span.mirrored
                            && span.span.bbox.width > 0.0
                            && span.span.artifact_type.is_none()
                            && {
                                let b = &span.span;
                                let em = b.font_size.max(1.0);
                                let same_row = |o: &crate::layout::TextSpan| {
                                    (o.rotation_degrees - b.rotation_degrees).abs() <= 0.5
                                        && super::baseline_distance(o, b) <= em * 0.25
                                        && o.text.chars().any(char::is_alphanumeric)
                                };
                                let along_gap = |left: &crate::layout::TextSpan,
                                             right: &crate::layout::TextSpan| {
                                if left.rotation_degrees.abs() > 0.5 {
                                    let (sin, cos) = left.rotation_degrees.to_radians().sin_cos();
                                    let along = (right.bbox.x - left.bbox.x) * cos
                                        + (right.bbox.y - left.bbox.y) * sin;
                                    along - left.bbox.width
                                } else {
                                    right.bbox.x - (left.bbox.x + left.bbox.width)
                                }
                            };
                                let after_word = matches!(
                                    t,
                                    "." | ","
                                        | ";"
                                        | ":"
                                        | "?"
                                        | "!"
                                        | "-"
                                        | "\u{2010}"
                                        | "\u{2011}"
                                        | "\u{2013}"
                                        | ")"
                                        | "]"
                                        | "}"
                                        | "'"
                                        | "\u{2019}"
                                        | "\""
                                        | "\u{201D}"
                                        | "、"
                                        | "。"
                                        | "，"
                                        | "．"
                                        | "；"
                                        | "："
                                        | "？"
                                        | "！"
                                        | "）"
                                        | "」"
                                        | "』"
                                        | "】"
                                        | "〉"
                                        | "》"
                                ) && idx > 0
                                    && {
                                        let prev = &sorted[idx - 1].span;
                                        let gap = along_gap(prev, b);
                                        !prev.text.ends_with(char::is_whitespace)
                                            && !b.text.starts_with(char::is_whitespace)
                                            && same_row(prev)
                                            && (-em * 0.18..=em * 0.18).contains(&gap)
                                    };
                                let before_word = matches!(
                                    t,
                                    "(" | "["
                                        | "{"
                                        | "-"
                                        | "\u{2010}"
                                        | "\u{2011}"
                                        | "\u{2013}"
                                        | "'"
                                        | "\u{2018}"
                                        | "\u{2019}"
                                        | "\""
                                        | "\u{201C}"
                                        | "（"
                                        | "「"
                                        | "『"
                                        | "【"
                                        | "〈"
                                        | "《"
                                ) && idx + 1 < sorted.len()
                                    && {
                                        let next = &sorted[idx + 1].span;
                                        let gap = along_gap(b, next);
                                        !b.text.ends_with(char::is_whitespace)
                                            && !next.text.starts_with(char::is_whitespace)
                                            && same_row(next)
                                            && (-em * 0.18..=em * 0.18).contains(&gap)
                                    };
                                after_word || before_word
                            };
                    let sign_beside_word = sign_beside_word(&sorted, idx);
                    if !rtl_separator
                        && !of_line
                        && !numeric_separator
                        && !inline_code_symbol
                        && !standalone_code_brace
                        && !touching_inline_punct
                        && !sign_beside_word
                        && !Self::is_rtl_unit(&sorted, idx)
                    {
                        continue;
                    }
                }
            }

            // Check if this span belongs to a table region
            if !tables.is_empty() {
                if let Some(table_idx) = in_table(idx) {
                    if !tables_rendered[table_idx] {
                        // Flush current line
                        close_formatting(&mut current_line, &mut active_bold, &mut active_italic);
                        if !current_line.is_empty() {
                            push_plain_paragraph(
                                &mut result,
                                current_line.trim(),
                                current_line_all_mono.then_some(indent),
                                standing(current_line_aside, current_line_note),
                            );
                            current_line.clear();
                        }

                        // Render the table
                        result.push_str(&table_mds[table_idx]);
                        result.push('\n');
                        tables_rendered[table_idx] = true;
                        prev_span = None;
                    }
                    // Track span for orphan recovery
                    table_skipped_spans[table_idx].push(span);
                    // Skip this span (it's part of a table)
                    continue;
                }
            }

            // Heading level: structure-tree role takes precedence over
            // font-size heuristics when the source PDF is tagged. This
            // is the issue #377 D1 unlock — Word/Acrobat tagged PDFs
            // that set body and heading text in the same point size
            // would otherwise lose all heading hierarchy.
            let span_heading_level = match span.struct_role {
                // Modified by DocTwill: an item with a sign is no title, and neither is a line of a
                // longer text, whatever its letters. Programs that write the tags by themselves call
                // the items of a list in large letters headings.
                _ if item || nothing || item_line == Some(marks.line(idx)) => None,
                Some(StructRole::Heading(level)) if !within => Some(level.clamp(1, 6)),
                _ if title.is_some() && (within || !span.span.text.trim().is_empty()) => title,
                _ if config.output.detect_headings && !running && !items.contains(idx) => {
                    self.printed_level(&sorted, idx, base_font_size, own, in_row, labelled)
                }
                _ => None,
            };

            // List-item role from the structure tree. When set, we emit
            // a markdown `- ` bullet at the start of the line for this
            // span (mirroring `is_bullet_span`/`starts_with_bullet`
            // detection used for untagged docs).
            let is_list_item_role = has_item_role(span) && !section;
            let prev_was_list_item = std::mem::replace(&mut last_was_list_item, is_list_item_role);

            // Whether this span's own text already carries an ordered marker
            // (`1.`, `a)`, `(a)`). Ordered items must not also get a `- ` prefix.
            // Tagged <Lbl> spans often contain only the marker (`"1."`) without
            // trailing space, so accept standalone markers inside list roles.
            // Modified by DocTwill: a number behind other words of its line, as in a date, begins
            // no item, and neither does one that a sentence has at the begin of a line.
            let in_sentence = places[idx].is_some_and(|place| place.in_sentence);
            let span_is_ordered = (is_list_item_role || marks.begins(idx) && !in_sentence)
                && Self::is_ordered_list_marker(span.span.text.trim_start()).is_some()
                || (is_list_item_role
                    && super::is_standalone_ordered_list_marker(span.span.text.trim_start())
                        .is_some())
                || lists::number(&sorted, idx);

            // Modified by DocTwill: a line without a sign goes on with the item that a tag makes of it
            // and the line before, however far below that one it stands.
            let is_bullet = mark.is_some();
            let same_item = is_list_item_role
                && !is_bullet
                && !span_is_ordered
                && prev_span.is_some_and(|prev| in_one_item(prev, span));
            // A line of blanks is no item, also where a tag calls it one.
            let unsigned = is_list_item_role
                && !same_item
                && !span_is_ordered
                && lists::has_words(&sorted, idx);

            // Force-flush an open heading before a list item begins, so a bullet
            // or ordered marker never glues onto the heading line.
            let span_starts_list = is_list_item_role && !same_item || is_bullet || span_is_ordered;
            // Modified by DocTwill: a blank painted behind the last word of a title makes no title of
            // the item that begins then.
            if is_bullet && current_line.trim().is_empty() {
                current_heading_level = None;
            }
            // Modified by DocTwill: a tag can make the number of a section the label of an item,
            // and its title the body.
            let titled = || {
                sections::is_number(&strip_emphasis(&current_line))
                    && prev_span.is_some_and(|prev| {
                        super::baseline_distance(&prev.span, &span.span) < span.span.font_size * 0.5
                    })
            };
            if span_starts_list && !current_line.trim().is_empty() {
                if let Some(level) = current_heading_level.filter(|_| !titled()) {
                    close_formatting(&mut current_line, &mut active_bold, &mut active_italic);
                    push_title(&mut result, &current_line, level);
                    current_line.clear();
                    current_heading_level = None;
                }
            }

            // Check for paragraph break or line break
            // Modified by DocTwill: the number of a note can be raised in the letters of its text.
            let note = places[idx].is_none() && marks::is_note(&span.span.text);
            let most = if note { 0.65 } else { 0.5 };
            let mut same_line = prev_span
                .map(|prev| {
                    super::baseline_distance(&prev.span, &span.span) < span.span.font_size * most
                })
                .unwrap_or(true);

            // Modified by DocTwill: a text without blanks has none before the first word of a line
            // either, where the file sets it in with them.
            if !same_line && span.span.text.trim().is_empty() {
                let next = sorted[idx..].iter().take(8).map(|s| s.span.text.as_str());
                let next = next.into_iter().find(|text| !text.trim().is_empty());
                if next.is_some_and(|next| line_runs_on(&current_line, next)) {
                    continue;
                }
            }

            // Close a soft-hyphen wrap, using the same geometry the text
            // assembler uses. §14.8.2.2.3 makes U+00AD a break offered *inside*
            // a word, and §9.4.2 leaves the glyph positions as the only evidence
            // of where the line ended — evidence that is gone once the markdown
            // is a string, which is why the downstream pass cannot decide this.
            //
            // Two signals must coincide: the baseline drops by a line, at most
            // a double-spaced one, and the continuation returns left of where
            // the previous run ended.
            // Over the corpus that accepts genuine wraps and rejects the false
            // joins a re-ordered scan offers, whose baseline "drop" is band
            // jitter rather than a line advance.
            let mut wrap_closed = false;
            let mut word_goes_on = false;
            if let Some(prev) = prev_span {
                let em = prev.span.font_size.max(span.span.font_size).max(6.0);
                let drop = prev.span.bbox.y - span.span.bbox.y;
                let seam_gap = span.span.bbox.x - (prev.span.bbox.x + prev.span.bbox.width);
                // Modified by DocTwill: the rest of a word begins with a capital only
                // in a word of capitals, and no other line stands before it.
                let seam = current_line
                    .strip_suffix('\u{00AD}')
                    .and_then(|t| t.chars().next_back())
                    .zip(span.span.text.chars().next());
                let one_word = |(last, first): (char, char)| {
                    last.is_alphabetic()
                        && first.is_alphabetic()
                        && (last.is_uppercase() || !first.is_uppercase())
                };
                let wraps = drop >= em * 0.6
                    && (drop <= em * 1.6 || drop <= em * 2.6 && !line_between(&sorted, idx, prev))
                    && seam_gap < -em;
                if wraps && seam.is_some_and(one_word) {
                    current_line.pop();
                    same_line = true;
                    wrap_closed = true;
                }
                // Modified by DocTwill: no paragraph ends inside a word that a plain hyphen
                // divides. Whether the hyphen belongs to the word is decided for the whole file.
                // A word has letters of one size. Below the last line of a page stand its notes.
                let sizes = (prev.span.font_size - span.span.font_size).abs();
                word_goes_on =
                    wraps && sizes <= 0.05 * em && divides(&current_line, &span.span.text);
                // A bold word at its start makes no title of a line that goes on in the next one.
                if word_goes_on && span_heading_level.is_none() {
                    current_heading_level = None;
                }
            }

            if let Some(prev) = prev_span {
                // Group boundary: when group_id changes, insert a paragraph break
                // to keep spatially partitioned regions (e.g. columns) contiguous.
                let group_changed = match (span.group_id, prev.group_id) {
                    (Some(a), Some(b)) => a != b,
                    _ => false,
                };

                let heading_changed = current_heading_level != span_heading_level;

                // A reading-order group change only forces a paragraph break
                // when the visual line also changes — this keeps horizontally
                // split elements (e.g. multi-span footer lines) together.
                let group_flush = group_changed && !same_line;

                let list_item_changed = is_list_item_role != prev_was_list_item;

                // Tagged-PDF block boundary (issue #377 D5): adjacent
                // spans whose nearest paragraph-level structure ancestor
                // differs are explicitly separate paragraphs even when
                // the geometric gap is small (pdfa_049 has body-tight
                // inter-paragraph gaps that the gap heuristic never
                // catches).
                //
                // D5b refinement: gate this on `!same_line` so a tagged
                // form whose horizontal heading band is split into
                // multiple /P sub-elements on one line (irs_f1040 has
                // `Form` + `1040` + `U.S. Individual Income Tax Return`
                // as three sibling /P blocks at the same y) does not
                // become three separate `# Form` / `# 1040` / ... lines.
                //
                // D5c refinement: when same_line is true but a
                // multi-column gutter separates the spans (large
                // horizontal gap), restore the break. Newspapers
                // (IA_0047) and other multi-column tagged docs
                // otherwise produce concatenated tokens like
                // `andmight` from adjacent-column content sharing a
                // baseline.
                // A tab between a list item's <Lbl> and its <LBody> on the same
                // baseline is list indentation, never a column gutter.
                let label_to_body = same_line
                    && prev.struct_role == Some(StructRole::ListItemLabel)
                    && span.struct_role == Some(StructRole::ListItemBody);
                // Modified by DocTwill: a line that its column places below the one before is no
                // other column, also where the lines are two sizes of the letters apart.
                let step = std::mem::replace(&mut turn, Turn::Open);
                // So is the rest of a word that a soft hyphen divides.
                let column_gap = !label_to_body
                    && !wrap_closed
                    // The words of a program can stand far apart.
                    && !(same_line && current_line_all_mono && of_program(idx))
                    && !word_goes_on
                    && !(same_line && dash_in_row(&sorted, idx))
                    && matches!(step, Turn::Open | Turn::Far)
                    && is_column_gap(prev, span);
                let line_truly_continuous = same_line && !column_gap;
                let block_changed = match (span.block_id, prev.block_id) {
                    (Some(a), Some(b)) => a != b,
                    _ => false,
                } && !line_truly_continuous;

                // For heading transitions: same logic — visual line
                // continuity wins over structure-tree fragmentation.
                // For list-item transitions: ALWAYS break because a
                // bullet `- ` needs its own markdown line regardless
                // of whether the source PDF rendered the marker
                // inline with a leading caption.
                //
                // Modified by DocTwill: a line that goes on with an item is part of it, unless a
                // tag makes it a heading.
                let below_item =
                    !same_line && !span_starts_list && is_md_list_item_line(&current_line);
                let goes_on = below_item
                    && current_heading_level.is_none()
                    && !matches!(span.struct_role, Some(StructRole::Heading(_)))
                    && levels.goes_on(&sorted, idx);
                let heading_changed_break = heading_changed && !line_truly_continuous && !goes_on;

                // Structure-authoritative paragraph reflow (ISO 32000-1 §14.8.3:
                // one `<P>` BLSE is a single paragraph that "can be split
                // between lines of text"). When two spans share a paragraph
                // block, the *geometric* gap heuristic must not split a wrapped
                // line — but only when this is genuinely a mid-sentence wrap.
                // The continuation signals (cheap, language-neutral) keep
                // intentional same-block line breaks intact: form fields and
                // record rows start with a capitalised label, code is tagged
                // preformatted, and a sentence end is a hard boundary.
                let same_block = matches!(
                    (span.block_id, prev.block_id),
                    (Some(a), Some(b)) if a == b
                );
                // Its column, a tag or a list tells that the text goes on with this line.
                let told = same_block || goes_on || places[idx].is_none_or(|place| place.on);
                let full = places[idx].is_none_or(|place| place.full);
                let plain_para = current_heading_level.is_none()
                    && span_heading_level.is_none()
                    && (same_item || !is_list_item_role && !prev_was_list_item)
                    && !span.preformatted
                    && !prev.preformatted;
                // The next line continues the sentence when it starts lowercase
                // (`…downtown by\nnine…`), with a caseless-script letter
                // (Hebrew/Arabic/CJK/Indic have no capitalisation, so a letter
                // at the line start is always a continuation, never a new
                // sentence/field), or with a number that is not an ordered-list
                // marker (`…downtown by\n2028`). An ordered marker (`2.` / `3)`)
                // is a deliberate new item and must not merge. Modified by DocTwill: a
                // number behind a larger step than the usual one begins an entry.
                let next_trim = span.span.text.trim_start();
                let next_continues_lowercase = next_trim.chars().next().is_some_and(|c| {
                    c.is_lowercase()
                        || (c.is_alphabetic() && !c.is_uppercase())
                        || (c.is_ascii_digit()
                            && step != Turn::Far
                            && super::is_ordered_list_marker(next_trim).is_none())
                });
                let prev_trimmed = current_line.trim_end();
                let prev_unterminated = prev_trimmed
                    .chars()
                    .last()
                    .is_none_or(|c| !matches!(c, '.' | '!' | '?' | ':' | ';'));
                // A line broken mid-word at a hyphen (`…three sub-\nNeptune…`)
                // is always a wrap, even when the continuation is capitalised (a
                // proper noun) — the trailing hyphen is the continuation signal.
                let next_continues_lowercase =
                    next_continues_lowercase || prev_trimmed.ends_with('-');
                // The previous line must have run to the column margin — a
                // genuine wrap. A short ragged line (shell command, mis-tagged
                // code, a record value) is a deliberate break and is preserved.
                // Left-to-right lines fill toward the RIGHT margin; right-to-left
                // lines (Arabic/Hebrew) start at the right and fill toward the
                // LEFT margin, so the test is mirrored for them.
                let tol = prev.span.font_size.max(8.0) * 1.5;
                let prev_is_rtl = crate::text::bidi::looks_rtl(&prev.span.text);
                let prev_fills_column = prev.block_id.is_some_and(|b| {
                    if prev_is_rtl {
                        block_left_min
                            .get(&b)
                            .is_some_and(|&lo| prev.span.bbox.x <= lo + tol)
                    } else {
                        block_right_max
                            .get(&b)
                            .is_some_and(|&hi| prev.span.bbox.x + prev.span.bbox.width >= hi - tol)
                    }
                });
                let merge_wrapped_line = same_block
                    && plain_para
                    && next_continues_lowercase
                    && prev_unterminated
                    && prev_fills_column;
                // A genuine intra-paragraph wrap (same block, plain body text,
                // previous line filled the column margin, next line continues)
                // is one paragraph, so it suppresses every *soft* break — the
                // geometric gap, a reading-order group change, and a structure
                // block change (the same `<P>` re-entered). It does NOT override
                // a list-item transition or a real column gutter.
                let ends_item = below_item
                    && !same_item
                    && (levels.over(&sorted, idx) || levels.apart(&sorted, idx, base_font_size));
                // Modified by DocTwill: a tag that makes one paragraph of two lines, and the sign of
                // an item, say more than a step that is a little larger than the usual one.
                let turn = match step {
                    Turn::Far if same_block || span_starts_list => Turn::Open,
                    turn => turn,
                };
                // Where all lines are equally far apart, a heading, an item of a list and the number
                // or the title of a picture can have short lines as well. The lines of a heading have
                // one size.
                let begins = !same_line
                    && turn == Turn::Edge
                    && !same_block
                    && !span_starts_list
                    && (current_heading_level.is_none() || !alike)
                    && !(below_item && levels.goes_on(&sorted, idx))
                    && !(second && caption_goes_on(&current_line))
                    && !vertical_neighbors(prev, span);
                // The order of reading and the tags of a file can part each line from the next.
                let block_changed = block_changed && turn != Turn::Sure;
                let parted = group_flush && !matches!(turn, Turn::Sure | Turn::On)
                    || begins
                    || !in_sentence && self.is_paragraph_break(span, prev, turn)
                    || is_bullet && !same_line && !is_md_list_item_line(&current_line);
                let soft_break = ends_item
                    || parted && !(goes_on && lists::wraps(&sorted, idx))
                    || heading_changed_break
                    || block_changed;
                // Modified by DocTwill: the title of a section can stand right above the title of
                // its first part.
                let numbered = span_heading_level.is_some() && sections::opens(&sorted, idx);
                let section = numbered && !same_line || own_lines.contains(&idx);
                // Modified by DocTwill: an item with a number that is known here keeps its own way.
                // A blank can stand before the first word of a line.
                let entry = turn == Turn::Entry || turn == Turn::Next && !span_is_ordered;
                // Modified by DocTwill: a soft hyphen says that its word goes on.
                let soft_break = soft_break && !merge_wrapped_line && !wrap_closed && !word_goes_on;
                // Modified by DocTwill: the sign of an item waits for the words beside it, also where
                // a tag or a wide gap parts them.
                let waits = lists::bare(&current_line).trim_end() == "-"
                    && !is_bullet
                    && !span_is_ordered
                    && levels.beside(&sorted, idx);
                // Modified by DocTwill: a program ends its lines where they are printed.
                let coded = !same_line && current_line_all_mono && of_program(idx);
                let parts = soft_break || list_item_changed || section || entry || coded;
                // The lines of a title are one, also where a blank stands between them.
                let ends = column_gap || parts && !(within && current_heading_level == title);
                if waits {
                    // The words follow the sign.
                } else if ends {
                    close_formatting(&mut current_line, &mut active_bold, &mut active_italic);
                    if !current_line.is_empty() {
                        if let Some(level) = current_heading_level {
                            push_title(&mut result, &current_line, level);
                            // Modified by DocTwill: only what stands on its line can be a value of a title.
                            if same_line && result.ends_with("\n\n") {
                                result.insert(result.len() - 2, super::BESIDE_SENTINEL);
                            }
                        } else {
                            push_plain_paragraph(
                                &mut result,
                                current_line.trim(),
                                current_line_all_mono.then_some(indent),
                                standing(current_line_aside, current_line_note),
                            );
                        }
                        current_line.clear();
                    }
                    current_heading_level = span_heading_level;
                    if !span_starts_list {
                        levels.paragraph(&sorted, idx);
                    }
                    if unsigned && !numbered {
                        Self::push_list_marker(&mut current_line, &mut levels, &sorted, idx);
                    }
                } else if !same_line {
                    // Different visual line but within paragraph spacing.
                    // Check if a bullet or ordered-marker item starts here
                    // — if so, start a new line. Issue #377 D3 guards
                    // numbered lists (`1. Foo` / `2. Bar` / `3. Baz`) at
                    // the same X across consecutive baselines: the items
                    // must not concatenate into one line of running text.
                    //
                    // Only fire on a list-item *transition* (the body of
                    // a wrapped LI keeps the same role across visual
                    // lines and must NOT emit a fresh bullet on each
                    // wrapped line).
                    let is_ordered = span_is_ordered;
                    // Tagged docs: each /LI gets its own `block_id`,
                    // so wrapped multi-line items share the same id
                    // and we should only fire on a TRANSITION
                    // (different block_id or list_item_changed).
                    // Untagged docs (block_id None on both): can't
                    // tell which body lines are wrapped vs which are
                    // new items, so fall back to "any list-role on a
                    // new baseline starts a new item".
                    let starts_new_list_item = if span.block_id.is_some() && prev.block_id.is_some()
                    {
                        is_list_item_role && (list_item_changed || block_changed)
                    } else {
                        is_list_item_role
                    };
                    if is_bullet || is_ordered || starts_new_list_item {
                        // Bullet on new line → flush current line and start list item
                        close_formatting(&mut current_line, &mut active_bold, &mut active_italic);
                        if !current_line.is_empty() {
                            if let Some(level) = current_heading_level {
                                push_title(&mut result, &current_line, level);
                            } else {
                                result.push_str(&super::no_title(current_line.trim()));
                                result.push('\n');
                            }
                            current_line.clear();
                        }
                        current_heading_level = span_heading_level;
                        if starts_new_list_item && unsigned {
                            Self::push_list_marker(&mut current_line, &mut levels, &sorted, idx);
                        }
                    } else {
                        // Different visual line within the same paragraph. A bold or
                        // italic run goes on with the new line: closed here, it would
                        // part a word that the end of the line divides.
                        let goes_on = !config.output.preserve_layout
                            && self.is_bold(span, config) == active_bold
                            && self.is_italic(span) == active_italic;
                        let runs_on = told && full && line_runs_on(&current_line, &span.span.text);
                        if !goes_on {
                            close_before(
                                &mut current_line,
                                span.span.text.chars().next().filter(|_| runs_on),
                                &mut active_bold,
                                &mut active_italic,
                            );
                        }
                        if config.output.preserve_layout {
                            let spacing = (span.span.bbox.x - prev.span.bbox.x).max(0.0) as usize;
                            for _ in 0..spacing.min(20) {
                                current_line.push(' ');
                            }
                        } else if runs_on {
                            current_line.truncate(current_line.trim_end().len());
                        } else if !current_line.trim_end().ends_with('-')
                            && !current_line.ends_with(' ')
                            && !vertical_neighbors(prev, span)
                        {
                            // A line wrapped mid-word at a hyphen (`frozen-` /
                            // `thawed`) joins WITHOUT a space — `frozen- thawed`
                            // (a space after the hyphen) is never correct. Whether
                            // to also DROP the hyphen is genuinely ambiguous (a real
                            // compound `frozen-thawed` keeps it), so leave the hyphen
                            // and only suppress the spurious space. A line that
                            // ends with a painted space has its space already.
                            current_line.push(' ');
                        }
                    }
                }
            } else {
                current_heading_level = span_heading_level;
                if unsigned {
                    Self::push_list_marker(&mut current_line, &mut levels, &sorted, idx);
                }
            }

            // A blank before a title may have opened its line without
            // a level. The first visible run can be the one that
            // established the heading in this iteration.
            if (within || span_heading_level.is_some()) && current_line.trim().is_empty() {
                current_heading_level = span_heading_level;
            }

            // The indentation of an ordered item goes before its number.
            let ordered_line = span_is_ordered
                && !is_bullet
                && current_line.is_empty()
                && current_heading_level.is_none();
            if ordered_line {
                current_line = levels.item(&sorted, idx);
                if current_line.is_empty() && lists::lettered(&sorted, idx) {
                    current_line.push_str("- ");
                }
            }

            // Standalone bullet-glyph span → markdown list marker.
            if let Some(mark) = mark.filter(|m| m.skip >= span.span.text.chars().count()) {
                Self::begin_item(&mut current_line, mark, &mut levels, &sorted, idx);
                if mark.shown {
                    current_line.push_str(span.span.text.trim());
                    current_line.push(' ');
                }
                prev_span = Some(span);
                continue;
            }
            // The star of a note needs a blank before bold words, or it becomes one of their marks.
            let marked = |s: &&OrderedTextSpan| self.is_bold(s, config) || self.is_italic(s);
            if span.span.text.trim() == "*"
                && marks.leads(&sorted, idx)
                && sorted.get(idx + 1).is_some_and(marked)
            {
                if !current_line.is_empty() && !current_line.ends_with(' ') {
                    current_line.push(' ');
                }
                current_line.push_str("* ");
                prev_span = Some(span);
                continue;
            }

            // Apply the char_widths-boundary split, as `push_span_text` does
            // in the text extractor.
            let mut text_str = String::new();
            crate::document::PdfDocument::push_span_text(&mut text_str, &span.span);
            // Modified by DocTwill: the star of a note is no mark of emphasis, and no more is one between two
            // letters or digits, "45*10". A heading loses the marks of emphasis alone.
            if span.span.text_rise.abs() >= 0.1 || current_heading_level.is_some() {
                text_str = text_str.replace('*', super::STAR_SENTINEL);
            } else if text_str.contains('*') {
                text_str = super::inner_stars(&text_str, super::STAR_SENTINEL);
            }

            // Confirmed inline footnote marker: replace the raw superscript
            // token (e.g. "1" / "*") with markdown footnote-reference
            // syntax `[^N]`. It then flows through the normal same-line
            // append path and glues onto the preceding body text.
            if let Some(label) = footnote_marker_label {
                text_str = label.clone();
            }

            // Normalize known mis-extracted bullet glyphs (DEL from Zapf
            // Dingbats mappings) to U+2022.
            //
            // POSITION-AWARE (issue #13 / user-content-preservation
            // principle): only replace the FIRST occurrence when it
            // sits at the very start of the span (a bullet position).
            // Mid-prose DEL must survive verbatim — if the
            // source PDF actually contains those codepoints in body
            // text, rewriting them is content corruption. Bullet
            // detection at line start is intact; arbitrary text-stream
            // codepoints are no longer mutated. Modified by DocTwill: the
            // shadowed circle between words is one.
            let trim_start = text_str.trim_start();
            if let Some(first) = trim_start.chars().next() {
                if first == '\x7f' {
                    let leading_ws_len = text_str.len() - trim_start.len();
                    // Replace just this leading char, leave any later
                    // occurrences inside the same span verbatim.
                    let bullet_byte_len = first.len_utf8();
                    text_str = format!(
                        "{}•{}",
                        &text_str[..leading_ws_len],
                        &text_str[leading_ws_len + bullet_byte_len..]
                    );
                }
            }

            // Pipe characters are only markdown-syntactic inside table
            // cells; in paragraph flow they are just text. Pipe escaping
            // for tables is handled in render_table_markdown. Leaving `|`
            // alone in flow avoids showing `&#124;` in user-visible prose.

            let mut text = text_str.as_str();

            // Handle inline bullets (text starts with bullet char)
            if let Some(mark) = mark {
                let words = text.trim_start();
                let stripped = match words.chars().next().filter(|_| !mark.shown) {
                    Some(sign) => words.trim_start_matches(sign).trim_start(),
                    None => words,
                };
                Self::begin_item(&mut current_line, mark, &mut levels, &sorted, idx);
                text = stripped;
            }

            let normalized;
            if !config.output.preserve_layout {
                // In PDFs, adjacent spans on the same line often have slightly
                // overlapping bboxes (negative horizontal gap) with the inter-span
                // whitespace encoded as leading/trailing spaces in the span text
                // itself.  normalize_whitespace collapses internal runs of spaces
                // but would also strip these boundary spaces, causing words from
                // neighbouring spans to merge (e.g. "visitwww.example.comto").
                // Preserve a leading space when a same-line predecessor exists and
                // a trailing space unconditionally so the next span can abut
                // correctly.  The plain-text converter avoids this problem by
                // skipping per-span normalization entirely.
                let had_leading_space =
                    same_line && prev_span.is_some() && text.starts_with(char::is_whitespace);
                let had_trailing_space = text.ends_with(char::is_whitespace);
                // Modified by DocTwill: the blanks of a program are a part of it.
                let program = of_program(idx) && (current_line_all_mono || current_line.is_empty());
                let mut norm = match program {
                    true => text.replace(char::is_whitespace, " "),
                    false => self.normalize_whitespace(text),
                };
                if had_leading_space && !norm.starts_with(' ') {
                    norm.insert(0, ' ');
                }
                if had_trailing_space && !norm.ends_with(' ') && !norm.is_empty() {
                    norm.push(' ');
                }
                normalized = norm;
                text = &normalized;
            }

            // A span inside a /Link annotation becomes a markdown link
            // `[text](uri)` — but only for safe schemes (reject javascript:,
            // data:, … to avoid injecting active content). Otherwise fall back
            // to autolinking bare URLs in the text.
            let linkified = match span.link_uri.as_deref() {
                Some(uri) if super::is_safe_link_uri(uri) => {
                    let words = text.trim();
                    // Modified by DocTwill: a bracket or a blank of the address
                    // would end the link for a reader of Markdown (CommonMark 6.3).
                    let link = format!("[{words}]({})", doctwill_core::marks::address(uri));
                    // Modified by DocTwill: the spaces at the ends of the run stay
                    // outside the link, where they part its words from the words
                    // beside it ("visit [cancer.org.au](...)", not "visitcancer").
                    let lead = if text.starts_with(char::is_whitespace) {
                        " "
                    } else {
                        ""
                    };
                    let trail = if text.ends_with(char::is_whitespace) {
                        " "
                    } else {
                        ""
                    };
                    if words.is_empty() {
                        link
                    } else {
                        format!("{lead}{link}{trail}")
                    }
                }
                _ => self.linkify(text),
            };

            // The style of a blank does not show, so it does not end a run, and
            // one space parts two words as well as several.
            let mut linkified = linkified;
            let blank = linkified.trim().is_empty() && !config.output.preserve_layout;
            if current_line.ends_with(' ') && !config.output.preserve_layout {
                let words = linkified.trim_start().len();
                linkified.drain(..linkified.len() - words);
            }
            // Modified by DocTwill: programs that write a link as a field of its
            // own leave a blank between it and the sign that ends the clause, or
            // the bracket that opens before it. No language has one there.
            let tight = !blank
                && !config.output.preserve_layout
                && match span.link_uri {
                    Some(_) => current_line.trim_end().ends_with(['(', '[']),
                    None => {
                        let line = current_line.trim_end().trim_end_matches('*');
                        after_link
                            && line.ends_with(')')
                            && super::ends_clause(linkified.trim_start())
                    }
                };
            if tight {
                current_line.truncate(current_line.trim_end().len());
                let words = linkified.trim_start().len();
                linkified.drain(..linkified.len() - words);
            }
            if !blank {
                after_link = span.link_uri.is_some();
            }
            let has_word_char = linkified.chars().any(char::is_letter_or_digit);
            let styled = |own: bool, active: bool| match blank {
                true => active,
                false => own && (has_word_char || active),
            };
            let is_bold = styled(self.is_bold(span, config), active_bold);
            let is_italic = styled(self.is_italic(span), active_italic);

            // Issue #260: Detect horizontal gaps between same-line spans and
            // insert a space.  PDFs generated by PDFKit.NET (and similar) place
            // each word in its own BT/ET block with absolute positioning.  The
            // spans carry no leading/trailing whitespace so the PR #273
            // whitespace-preservation logic above cannot help.  We replicate the
            // same gap heuristic used by extract_text()'s should_insert_space():
            // gap > 15% of font size → space, but not if > 5× font size (column
            // boundary).
            // Modified by DocTwill: the words of a program stand in the columns of its letters.
            let begun = same_line && !lists::bare(&current_line).trim().is_empty();
            let place = programs
                .column(&sorted, idx)
                .filter(|_| begun && current_line_all_mono && !blank);
            if let Some(place) = place {
                let words = linkified.trim_start().len();
                let gap = prev_span.is_some_and(|p| super::has_horizontal_gap(&p.span, &span.span));
                let apart = !current_line.ends_with(' ') && (linkified.len() > words || gap);
                linkified.drain(..linkified.len() - words);
                let blanks = usize::max(place.saturating_sub(column), apart.into());
                current_line.extend(std::iter::repeat_n(' ', blanks));
                column += blanks;
            } else if same_line && !lists::bare(&current_line).is_empty() {
                if let Some(prev) = prev_span {
                    let no_existing_ws =
                        !current_line.ends_with(' ') && !linkified.starts_with(' ');
                    // Visual gap heuristic (issue #260).
                    let visual_gap = super::has_horizontal_gap(&prev.span, &span.span);
                    // Punctuation/case heuristic: when prev ends in a sentence
                    // boundary (`.`, `,`, `;`, `:`, `?`, `!`) and the next span
                    // begins with an uppercase letter or digit, it's overwhelmingly
                    // likely a missing space — even if the bbox gap is below the
                    // visual threshold (tightly typeset academic PDFs are common
                    // offenders, producing text like "methods.The financial...").
                    // Never inject a space inside a touching decimal/thousands/time
                    // number (`0.` + `8`, `1,` + `500`, `12:` + `30`), even when
                    // an italic/bold marker intervened around the digit or sign.
                    let prev_last = current_line.chars().last();
                    let mut plain_rev = current_line.chars().rev().filter(|&c| c != '*');
                    let plain_last = plain_rev.next();
                    let plain_before_last = plain_rev.next();
                    let next_first = linkified.chars().next();
                    let numeric_punct = matches!(plain_last, Some('.' | ',' | ':'))
                        && plain_before_last.is_some_and(|c| c.is_ascii_digit())
                        && next_first.is_some_and(|c| c.is_ascii_digit());
                    // Touching `.` / `:` in code or qualified identifiers
                    // (`bufio.NewReader`, `ctx.AES4Strings`, `std::Vec`,
                    // `0:indLF`) sits at zero horizontal gap across a font
                    // switch; never inject a sentence-break space inside it.
                    let touching_code_punct = {
                        let em = prev.span.font_size.max(span.span.font_size).max(1.0);
                        let raw_gap = span.span.bbox.x - (prev.span.bbox.x + prev.span.bbox.width);
                        matches!(plain_last, Some('.' | ':'))
                            && (-em * 0.25..=em * 0.03).contains(&raw_gap)
                            && (prev.span.is_monospace
                                || span.span.is_monospace
                                || prev.span.text.trim() == "."
                                || prev.span.text.trim() == ":")
                    };
                    let punct_boundary = !numeric_punct
                        && !touching_code_punct
                        && prev_last
                            .is_some_and(|c| matches!(c, '.' | ',' | ';' | ':' | '?' | '!'))
                        && next_first.is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
                    // A closed wrap joins its halves directly — the marker was
                    // the hyphenation point, not a word boundary.
                    // A footnote marker sits at the base word's advance edge,
                    // so `has_horizontal_gap` declines it; the base being a
                    // prose word rather than a subscript host is what separates
                    // it from `H2O`.
                    let marker_boundary =
                        super::is_reference_marker_boundary(&prev.span, &span.span)
                            || super::leads_a_note(&prev.span, &span.span);
                    if !wrap_closed
                        && !tight
                        && no_existing_ws
                        && (visual_gap || punct_boundary || marker_boundary)
                    {
                        current_line.push(' ');
                    }
                }
            }

            // Consolidate adjacent spans with the same formatting style into
            // a single bold/italic block instead of wrapping each span
            // individually (e.g. **ACME GLOBAL LTD.** not
            // **ACME** **GLOBAL** **LTD.**).
            //
            // When the formatting changes we close the old markers and open
            // new ones.  When it stays the same we just append the text.
            if is_bold != active_bold || is_italic != active_italic {
                change_formatting(
                    &mut current_line,
                    &mut linkified,
                    (is_bold, is_italic),
                    &mut active_bold,
                    &mut active_italic,
                );
            }

            // Track whether the line being built is entirely monospace. At this
            // point `current_line` reflects the post-flush state (a break above
            // cleared it), so an empty / bullet-only line re-arms the flag before
            // this span's content lands; each non-blank span then narrows it.
            if lists::bare(&current_line)
                .trim_start_matches("- ")
                .trim()
                .is_empty()
            {
                current_line_all_mono = true;
                current_line_aside = true;
                // The next entry of a list is no value of the one above it.
                current_line_note = places[idx].is_some_and(|place| place.turn == Turn::Next);
                indent = programs.indent(&sorted, idx);
                column = indent;
            }
            // Modified by DocTwill: a short note is no value of the text that ends above it.
            let number = lists::bare(&current_line).trim().trim_matches('*');
            if !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()) {
                // Before a text that stands apart from its number is a blank of its own.
                let mut before = sorted[..idx].iter().rev().take(4);
                let number = before.find(|run| !run.span.text.trim().is_empty());
                current_line_note |=
                    number.is_some_and(|number| super::numbers_a_note(&number.span, &span.span));
            }
            if span.span.text.chars().any(|c| !c.is_whitespace()) {
                // Modified by DocTwill: a text can be set in typewriter letters, too. Behind the words
                // of a program on a line of text one blank is enough.
                let program = of_program(idx);
                if current_line_all_mono && !program && current_line.contains("  ") {
                    current_line = one_blank(&current_line);
                }
                current_line_all_mono &= program;
                current_line_aside &= matches!(
                    span.span.artifact_type,
                    Some(crate::extractors::text::ArtifactType::Pagination(_))
                );
            }

            // Modified by DocTwill: a star of the page stays in a heading, whose marks fall away.
            if current_heading_level.is_some() && linkified.contains('*') {
                linkified = linkified.replace('*', super::STAR_SENTINEL);
            }
            current_line.push_str(&linkified);
            column += match blank {
                true if begun => linkified.len(),
                true => 0,
                false => text.trim_start().chars().count(),
            };

            prev_span = Some(span);
        }

        // Close any open formatting before final flushes
        close_formatting(&mut current_line, &mut active_bold, &mut active_italic);

        // Recover orphaned spans: spans inside a table region whose text does
        // not appear in the rendered table output.
        for (table_idx, skipped) in table_skipped_spans.iter().enumerate() {
            if !tables_rendered[table_idx] || skipped.is_empty() {
                continue;
            }
            let rendered = &table_mds[table_idx];
            // Compare on the glyph sequence, not on the spacing. The cell
            // builder joins its member spans with a space while the flow
            // assembler joins the same glyphs with none, so a span the table
            // already renders can fail a literal substring test purely on
            // whitespace and be re-emitted beside the table. Whitespace is a
            // rendering choice of each side; the glyphs are the content. The
            // row's `|` delimiters are not whitespace and so survive the
            // squash, which keeps a span that straddles two cells from
            // matching the concatenation of their texts.
            let mut rendered_glyphs = Shown::of(rendered);
            let mut orphans: Vec<&&OrderedTextSpan> = skipped
                .iter()
                .filter(|s| {
                    let trimmed = s.span.text.trim();
                    if trimmed.is_empty() {
                        return false;
                    }
                    let glyphs = squash_whitespace(trimmed);
                    !glyphs.is_empty() && !rendered_glyphs.holds(&glyphs)
                })
                .collect();
            if !orphans.is_empty() {
                let words = CellWords::of(&tables[table_idx]);
                orphans.retain(|s| !words.hold(&s.span));
            }
            if !orphans.is_empty()
                && !complete_rows(
                    &tables[table_idx],
                    skipped.iter().map(|s| &s.span).collect(),
                )
            {
                orphans.sort_by_key(|s| s.reading_order);
                for orphan in orphans {
                    if !result.ends_with(' ') && !result.ends_with('\n') {
                        result.push(' ');
                    }
                    let mut processed = String::new();
                    crate::document::PdfDocument::push_span_text(&mut processed, &orphan.span);
                    result.push_str(&processed);
                }
                // Modified by DocTwill: a table or the last line of the page follows.
                result.push_str("\n\n");
            }
        }

        // Render any tables that weren't matched to spans (e.g., all spans were in tables)
        for (i, table) in tables.iter().enumerate() {
            if !tables_rendered[i] && !table.is_empty() {
                if !current_line.is_empty() {
                    if let Some(level) = current_heading_level {
                        push_title(&mut result, &current_line, level);
                    } else {
                        push_plain_paragraph(
                            &mut result,
                            current_line.trim(),
                            current_line_all_mono.then_some(indent),
                            standing(current_line_aside, current_line_note),
                        );
                    }
                    current_line.clear();
                }
                result.push_str(&table_mds[i]);
                result.push('\n');
            }
        }

        // Flush remaining content
        if !current_line.is_empty() {
            if let Some(level) = current_heading_level {
                push_title(&mut result, &current_line, level);
            } else if current_line_all_mono {
                // Trailing monospace paragraph — sentinel-wrap so the fence pass
                // fuses it with any preceding code lines.
                push_program_line(&mut result, current_line.trim(), indent);
                result.push('\n');
            } else {
                let sign = standing(current_line_aside, current_line_note);
                push_line_sign(&mut result, current_line.trim(), sign);
                result.push_str(&super::no_title(current_line.trim()));
                result.push('\n');
            }
        }

        // Final whitespace normalization
        let mut final_result = if config.output.preserve_layout {
            result
        } else {
            let cleaned = result
                .split("\n\n")
                .map(|para| para.trim())
                .filter(|para| !para.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");

            if result.ends_with('\n') && !cleaned.ends_with('\n') {
                format!("{}\n", cleaned)
            } else {
                cleaned
            }
        };

        // Merge key-value pairs that were split across lines due to column-based
        // reading order (e.g. "Grand Total\n$750.00" → "Grand Total $750.00").
        final_result = super::merge_key_value_pairs(&final_result);
        for sign in [super::ASIDE_SENTINEL, super::NOTE_SENTINEL] {
            if final_result.contains(sign) {
                final_result = final_result.replace(sign, "");
            }
        }
        if final_result.contains(super::BESIDE_SENTINEL) {
            final_result = final_result.replace(super::BESIDE_SENTINEL, "");
        }
        if final_result.contains(super::STAR_SENTINEL) {
            final_result = final_result.replace(super::STAR_SENTINEL, "*");
        }

        // Band-aid post-processing for known extraction-quality issues
        // reported against v0.3.51/v0.3.52 markdown output. The deeper
        // fixes (root-cause changes to the spatial-table detector,
        // heading-fragmentation prevention upstream, font-CMap recovery)
        // happen on follow-up branches; these post-process steps remove
        // the most damaging surface symptoms so downstream consumers
        // (LLM ingestion, RAG pipelines) get usable text now.
        //
        // Step order is deliberate:
        //   1. Pipe escape — clean up stray pipes BEFORE table-block
        //      detection runs again in subsequent steps.
        //   2. Degenerate-table simplification (#3, #6, partial #11).
        //   3. Heading merge (#1, #4) — only after degenerate tables
        //      have been collapsed so leftover heading fragments are
        //      contiguous and visible to the merger.
        //   4. Page-number filter (#9).
        //   5. Bullet glyph normalization (#13).
        //
        // SPEC-ALIGNMENT GATE (ISO 32000-1:2008 §14.8.4). When the
        // document carries an explicit structure tree — any span has a
        // resolved `struct_role` — the heading levels, table cells, and
        // block boundaries are AUTHORITATIVE per the spec
        // (§14.8.4.3.2: each H/H1-H6 is a distinct heading element).
        // In that case we must NOT apply the layout-recovery heuristics
        // that guess at structure, because they could override correct,
        // author-specified tagging (e.g. fuse three legitimately-
        // distinct H1 sections). The heuristic structure recovery is
        // ONLY valid for UNTAGGED documents, where the markdown
        // structure was itself derived heuristically (font-size ratios,
        // spatial grouping) and is therefore fair game to refine.
        let is_tagged = sorted.iter().any(|s| s.struct_role.is_some());

        // Always-safe steps (no semantic structure change): markdown
        // escaping, whitespace-only bold-fragment recovery, and
        // exact-duplicate paragraph dedup. These run for both tagged
        // and untagged documents.
        final_result = escape_stray_leading_pipes(&final_result);
        final_result = coalesce_camelcase_bold_fragments(&final_result);
        // Fuse consecutive monospace (fixed-pitch / code-font) paragraphs into a
        // fenced code block. A `Code` element renders its lines monospace even
        // when the producer left the block untagged.
        final_result = fence_monospace_blocks(&final_result);
        // Tight lists: drop blank lines between consecutive list-item markers.
        // The span flush always appends a blank line, which turns every list
        // into a Markdown "loose" list (each item wrapped in <p>); the golden
        // corpus and most renderers expect a "tight" list. CommonMark §5.3.
        // Modified by DocTwill: a number in bold type begins its item all the same.
        final_result = lists::unmarked(&final_result);
        final_result = lists::indented(&tighten_list_items(&final_result));

        // Structure-recovery heuristics — UNTAGGED documents only.
        // For tagged PDFs the structure tree is authoritative (§14.8.4)
        // so these are skipped.
        if !is_tagged {
            final_result = collapse_numeric_heading_runs(&final_result);
            final_result = merge_consecutive_same_level_headings(&final_result);
            // Line-level heading re-validation: the level is decided per span,
            // before the line's spans are concatenated, so a short promoted span
            // can accrete a body continuation into a long, sentence-like line.
            // Re-apply the heading gate to each COMPLETE line and demote body
            // text back to a paragraph (marker-style block-level classification).
            // Tagged PDFs are skipped — their `/H` tags are authoritative.
            final_result = Self::demote_body_like_headings(&final_result, &titles);
        }
        // INTENTIONALLY NOT INVOKED — these would damage legitimate
        // content and were removed after a 70-PDF baseline-vs-HEAD
        // regression sweep proved real-world breakage:
        //
        //  * simplify_degenerate_tables — flattened a REAL country-
        //    data table (google_doc_document.pdf: countries × Continent
        //    / Capital / Currency / Population) into one prose line,
        //    because legitimate tables can be mostly single-word. A
        //    markdown-layer heuristic cannot reliably tell a spurious
        //    multi-column-prose "table" from a real sparse one. The
        //    correct fix is upstream: stop the spatial-table detector
        //    from firing on prose columns in the first place.
        //  * dedup_consecutive_paragraphs — removed DISTINCT form
        //    widgets that share a label (annotation-button-widget.pdf:
        //    several real radio buttons all labelled "Radio button,
        //    unselected") and collapsed legitimately-repeated headings
        //    (ArabicCIDTrueType.pdf). "Looks duplicated" != "is an
        //    extraction artifact". The correct fix is upstream: stop
        //    the structured + plaintext paths from double-emitting.
        //  * filter_page_number_lines — dropped real "Page N" text;
        //    correct fix is `/Artifact` handling (§14.8.2.2).
        //  * normalize_bullet_glyphs — rewrote codepoints; correct fix
        //    is ToUnicode-CMap fallback (§9.10).
        //
        // dedup_identical_header_cells is also retired from the active
        // path: blanking "duplicate" header cells assumes the
        // duplication is an artifact, which the same content-
        // preservation principle rejects without upstream certainty.

        // Apply hyphenation reconstruction if enabled
        if config.enable_hyphenation_reconstruction {
            let handler = HyphenationHandler::new();
            final_result = handler.process_text(&final_result);
        }

        // RTL emphasis cleanup (#377 D7-fix). The original D7 also
        // unconditionally re-ordered each RTL line via
        // `reorder_visual_to_logical`, on the assumption that PDF
        // content streams always emit RTL runs in *visual* order. In
        // practice some PDFs (notably the pdfium hebrew_mirrored.pdf
        // test fixture and Arabic CID-TrueType samples) already store
        // text in *logical* order and our blanket reorder reversed
        // them again, breaking previously-correct output (`בנימין` →
        // `ןימינב`, `# heading` → `heading #`). Without a reliable
        // way to detect which order the source uses we drop the
        // reorder step. The other half of D7 — stripping spurious
        // `**bold**` / `*italic*` markers that the font-weight
        // detector emits around Arabic contextual glyph forms — is
        // safe and stays.
        if crate::text::bidi::looks_rtl(&final_result) {
            // `str::lines()` strips trailing newlines, so `join("\n")` would
            // silently drop a terminal `\n` (or `\n\n`) that the whitespace
            // normalisation step above carefully preserved.  Restore the
            // suffix after reassembly so callers see a consistent document.
            let trailing_newlines: String = final_result
                .chars()
                .rev()
                .take_while(|&c| c == '\n')
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            final_result = final_result
                .lines()
                .map(|line| {
                    if crate::text::bidi::looks_rtl(line) {
                        strip_inline_emphasis_in_rtl(line)
                    } else {
                        line.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            if !trailing_newlines.is_empty() {
                final_result.push_str(&trailing_newlines);
            }
        }

        // Modified by DocTwill: no isolates (U+2066 to U+2069) are written around runs of
        // the other direction. The text is what the file says, and these signs would part a
        // name from the word beside it in every search.

        // Append confirmed footnote definitions as a trailing block of
        // `[^N]: text` lines, separated from the body by a blank line.
        // Emitted after all body post-processing so the definition
        // markers are never mistaken for table/list syntax. Empty when
        // no footnotes were confirmed (byte-identical output).
        if !footnote_plan.definitions.is_empty() {
            let trailing_nl = final_result
                .chars()
                .rev()
                .take_while(|&c| c == '\n')
                .count();
            for _ in trailing_nl..2 {
                final_result.push('\n');
            }
            for def in &footnote_plan.definitions {
                final_result.push_str(def);
                final_result.push('\n');
            }
        }

        Ok(final_result)
    }
}

/// A footnote reference token: either a run of digits (`1`, `12`) or a
/// single footnote symbol (`*`, `†`, `‡`, `§`, `¶`). Markers and
/// definitions are matched by the equality of these tokens.
#[derive(Clone, PartialEq, Eq, Hash)]
enum FootnoteToken {
    /// Numeric marker; stored as the raw digit string so `[^12]` keeps
    /// the author's number.
    Number(String),
    /// Symbol marker (`*`/`†`/`‡`/`§`/`¶`).
    Symbol(char),
}

impl FootnoteToken {
    /// String used to match a marker against a definition (`"1"`, `"*"`).
    fn key(&self) -> String {
        match self {
            FootnoteToken::Number(s) => s.clone(),
            FootnoteToken::Symbol(c) => c.to_string(),
        }
    }
}

/// The result of footnote detection over one page's spans.
///
/// All index fields are positions into the `sorted` slice passed to
/// `detect_footnotes` (which is exactly the enumeration index used by
/// the render loop). Every collection is empty when no footnote was
/// confirmed, in which case rendering is byte-for-byte unchanged.
#[derive(Default)]
struct FootnotePlan {
    /// span index → inline replacement text (`"[^1]"`).
    inline_markers: std::collections::HashMap<usize, String>,
    /// span indices belonging to a confirmed definition block (suppressed
    /// from normal body rendering).
    definition_spans: std::collections::HashSet<usize>,
    /// assembled definition lines (`"[^1]: Smith et al. 2019"`), ordered.
    definitions: Vec<String>,
}

/// Parse a whole span's text as a footnote *marker* token. Accepts a run
/// of 1–3 digits or a single footnote symbol; anything else (letters, an
/// ordinal suffix like `th`, multi-symbol runs) yields `None`.
fn parse_footnote_marker_token(text: &str) -> Option<FootnoteToken> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if t.chars().count() == 1 {
        let c = t.chars().next().unwrap();
        if matches!(c, '*' | '†' | '‡' | '§' | '¶') {
            return Some(FootnoteToken::Symbol(c));
        }
    }
    if t.len() <= 3 && t.chars().all(|c| c.is_ascii_digit()) {
        return Some(FootnoteToken::Number(t.to_string()));
    }
    None
}

/// Parse a page-bottom definition line: a leading footnote token, an
/// optional single `.`/`)`/`:` separator, then the definition text. The
/// marker must be followed by whitespace or a separator (so `1st` or
/// `12x` do not falsely parse), and the remaining definition must be
/// non-empty.
fn split_leading_footnote_def(line: &str) -> Option<(FootnoteToken, String)> {
    let t = line.trim_start();
    let first = t.chars().next()?;
    let (token, consumed) = if matches!(first, '*' | '†' | '‡' | '§' | '¶') {
        (FootnoteToken::Symbol(first), first.len_utf8())
    } else if first.is_ascii_digit() {
        let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() > 3 {
            return None;
        }
        let len = digits.len();
        (FootnoteToken::Number(digits), len)
    } else {
        return None;
    };
    let after = &t[consumed..];
    // Boundary: marker must be delimited from the definition text.
    if !(after.starts_with(char::is_whitespace) || after.starts_with(['.', ')', ':'])) {
        return None;
    }
    let rest = after.strip_prefix(['.', ')', ':']).unwrap_or(after);
    let def = rest.trim();
    if def.is_empty() {
        return None;
    }
    // A footnote definition is prose (a citation or note), not a stray numeric
    // run. Require a few letters so a math/table row like "2 2 1 2" — which
    // happens to lead with a digit token — is not mistaken for a definition.
    // Because a footnote is only emitted when a marker has a MATCHING
    // definition, rejecting the garbage def also suppresses the spurious inline
    // `[^n]` marker (the false-positive seen on math-heavy arXiv text).
    if def.chars().filter(|c| c.is_alphabetic()).count() < 3 {
        return None;
    }
    Some((token, def.to_string()))
}

/// Runs on each side of a divided word that are looked through for a line between
/// its two parts.
const MAX_RUNS_BETWEEN: usize = 64;

/// Whether another line of the column stands between a run and the one read before
/// it. Between the lines of a double-spaced text there is none; where a page is
/// read out of order, the run is not the rest of the word before it.
fn line_between(sorted: &[&OrderedTextSpan], idx: usize, before: &OrderedTextSpan) -> bool {
    let (above, below) = (&before.span.bbox, &sorted[idx].span.bbox);
    let room = (above.y - below.y) * 0.3;
    let near = idx.saturating_sub(MAX_RUNS_BETWEEN)..(idx + MAX_RUNS_BETWEEN).min(sorted.len());
    sorted[near].iter().any(|run| {
        let line = &run.span.bbox;
        line.y < above.y - room
            && line.y > below.y + room
            && line.x < below.right()
            && line.right() > below.x
            && !run.span.text.trim().is_empty()
    })
}

/// Runs of a line that are looked through for the word that a sign belongs to,
/// and for the other end of the line.
const MAX_SIGNS_BESIDE_WORD: usize = 8;
/// A sign and the next run of its line stand at most this many ems apart, as
/// the dash and the text of an item do.
const SIGN_REACH: f32 = 3.0;
/// Between a bar and a word that it belongs to lies a blank at most, also the wide
/// one of a font whose letters are all alike.
const BAR_REACH: f32 = 0.7;
/// Between a number and its sign of money or of percent lies one blank at most.
const VALUE_REACH: f32 = 0.35;
/// The words of a sentence stand closer than this, also in a line set wide.
const SENTENCE_REACH: f32 = 1.0;

/// The size of the smaller letters. A speck that a reader of scans takes for a
/// sign can be nine times as large as the words, and it reaches no word of theirs.
fn small_em(a: &crate::layout::TextSpan, b: &crate::layout::TextSpan) -> f32 {
    a.font_size.min(b.font_size).max(1.0)
}

/// The room between a sign and the run beside it, in ems. A run can end or begin
/// with blanks, which are part of that room.
fn apart(sign: &crate::layout::TextSpan, run: &crate::layout::TextSpan, step: isize) -> f32 {
    let gap = (sign.bbox.x - run.bbox.right()).max(run.bbox.x - sign.bbox.right());
    let (before, after) = if step < 0 { (run, sign) } else { (sign, run) };
    let blanks = before.text.len() - before.text.trim_end_matches(' ').len() + after.text.len()
        - after.text.trim_start_matches(' ').len();
    gap / small_em(sign, run) + 0.25 * blanks as f32
}

/// Whether a run stands in a line of text: a word is near it, with other runs at
/// most between them that follow each other as the words of a sentence do.
fn in_text(sorted: &[&OrderedTextSpan], idx: usize) -> bool {
    [-1, 1].into_iter().any(|step| {
        let mut at = idx;
        for _ in 0..MAX_SIGNS_BESIDE_WORD {
            let Some(next) = on_line(sorted, &sorted[at].span, at, step) else {
                return false;
            };
            let run = &sorted[next].span;
            if apart(&sorted[at].span, run, step) > SENTENCE_REACH {
                return false;
            }
            if has_word(&run.text) {
                return true;
            }
            at = next;
        }
        false
    })
}

/// Whether the tags put a sign of money, its number in run `at` and a word into one paragraph, as in the row of a
/// menu. They stay together then, however wide the gaps between them are.
fn in_tagged_text(sorted: &[&OrderedTextSpan], idx: usize, at: usize) -> bool {
    let tag = |run: &OrderedTextSpan| {
        run.block_id
            .filter(|_| run.order_info.source == ReadingOrderSource::StructureTree)
    };
    let Some(block) = tag(sorted[idx]) else {
        return false;
    };
    let near = idx.saturating_sub(MAX_RUNS_BETWEEN)..(idx + MAX_RUNS_BETWEEN).min(sorted.len());
    tag(sorted[at]) == Some(block)
        && sorted[near]
            .iter()
            .any(|run| tag(run) == Some(block) && has_word(&run.span.text))
}

/// Whether a text has a word of two letters and more.
fn has_word(text: &str) -> bool {
    let word = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count() > 1;
    text.split_whitespace().any(word)
}

/// A price that touches its sign of money stands closer to it than this.
const PRICE_REACH: f32 = 0.12;
/// Lines above and below a price that are looked through for another amount. The sum
/// of a column stands below a rule or an empty line.
const LINES_OF_COLUMN: f32 = 6.0;
/// Runs before and behind a price that are looked through for them.
const MAX_RUNS_OF_COLUMN: usize = 512;

/// Whether a price stands alone, as in an advertisement: its sign touches the
/// number in run `at`, and no other amount is above or below the two. Small print
/// below a price is no part of a column.
fn price_alone(sorted: &[&OrderedTextSpan], idx: usize, at: usize) -> bool {
    let (sign, number) = (&sorted[idx].span, &sorted[at].span);
    let step = if at < idx { -1 } else { 1 };
    if apart(sign, number, step).abs() > PRICE_REACH {
        return false;
    }
    let em = sign.font_size.max(number.font_size);
    let from = sign.bbox.x.min(number.bbox.x) - em;
    let to = sign.bbox.right().max(number.bbox.right()) + em;
    let near = idx.saturating_sub(MAX_RUNS_OF_COLUMN)..sorted.len().min(idx + MAX_RUNS_OF_COLUMN);
    !sorted[near].iter().any(|run| {
        let run = &run.span;
        let rise = (run.bbox.y - sign.bbox.y).abs();
        let amount = |c: char| c.is_numeric() || "$€£¥".contains(c);
        (em * 0.3..=em * LINES_OF_COLUMN).contains(&rise)
            && (0.5..=2.0).contains(&(run.font_size / em))
            && run.bbox.x < to
            && run.bbox.right() > from
            && run.text.contains(amount)
            && !run.text.contains(char::is_alphabetic)
    })
}

/// The next run on the line of a sign that is not blank, seen from run `at`.
fn on_line(
    sorted: &[&OrderedTextSpan],
    sign: &crate::layout::TextSpan,
    at: usize,
    step: isize,
) -> Option<usize> {
    let mut n = at;
    for _ in 0..MAX_SIGNS_BESIDE_WORD {
        n = n.checked_add_signed(step).filter(|&n| n < sorted.len())?;
        let run = &sorted[n].span;
        let em = small_em(sign, run);
        if run.rotation_degrees != 0.0 || (run.bbox.y - sign.bbox.y).abs() > em * 0.1 {
            return None;
        }
        if !run.text.trim().is_empty() {
            return Some(n);
        }
    }
    None
}

/// The same run, if it stands near.
fn beside(
    sorted: &[&OrderedTextSpan],
    sign: &crate::layout::TextSpan,
    at: usize,
    step: isize,
) -> Option<usize> {
    let n = on_line(sorted, sign, at, step)?;
    let (from, run) = (&sorted[at].span.bbox, &sorted[n].span.bbox);
    let em = small_em(sign, &sorted[n].span);
    let gap = (from.x - run.right()).max(run.x - from.right());
    // A dash over a word strikes it out, and an accent there is part of a letter.
    // The box of a point can lie in that of a digit, whose run ends with a move
    // to the left.
    let over = matches!(
        sign.text.trim(),
        "." | "," | ":" | ";" | "=" | "+" | "\u{2212}"
    );
    (gap <= em * SIGN_REACH && (over || gap >= -em * 0.25)).then_some(n)
}

/// Whether a run is the dash before a number, or a number behind a dash. In the
/// row of a menu or a list of prices the dash stands for another number, so the
/// row goes on with it across a gap. At the start of a line it would open an item.
fn dash_in_row(sorted: &[&OrderedTextSpan], idx: usize) -> bool {
    let text = |at: usize| sorted[at].span.text.trim();
    let dash = |at: usize| matches!(text(at), "-" | "\u{2010}" | "–" | "—" | "\u{2212}");
    let number = |at: usize| {
        let bare = text(at).trim_start_matches(['(', '$', '€', '£', '¥']);
        bare.starts_with(char::is_numeric)
    };
    let next = |step: isize| on_line(sorted, &sorted[idx].span, idx, step);
    dash(idx) && next(1).is_some_and(number) || number(idx) && next(-1).is_some_and(dash)
}

/// Three dots of a formula, and the point that ends its sentence.
const MAX_DOTS: usize = 4;

/// Whether a dot stands in a short row of them, as in "x1, . . . , xn": a few close
/// dots tell that something is left out, and those that lead to a number are more.
fn ellipsis(
    sorted: &[&OrderedTextSpan],
    idx: usize,
    text: &str,
    same: impl Fn(usize, isize) -> Option<usize>,
) -> bool {
    let (mut dots, mut close) = (1, true);
    for step in [-1, 1] {
        let mut at = idx;
        while let Some(next) = same(at, step).filter(|_| dots <= MAX_DOTS) {
            let (from, to) = (&sorted[at].span.bbox, &sorted[next].span.bbox);
            let gap = (from.x - to.right()).max(to.x - from.right());
            close &= gap <= small_em(&sorted[at].span, &sorted[next].span);
            (at, dots) = (next, dots + 1);
        }
    }
    matches!(text, "." | "·") && dots <= MAX_DOTS && close
}

/// Whether a sign stands in formulas only. Dots, stars, dashes, bars and circled
/// signs of formulas adorn pages as well, and a piece of a large bracket says
/// nothing by itself.
fn of_formula(c: char) -> bool {
    let adorns = matches!(
        c,
        '−' | '∕'..='∙' | '∣'..='∦' | '∶' | '∷' | '∼' | '⊕'..='⊡' | '⋄'..='⋆' | '⋮'..='⋱'
    );
    let formula = matches!(
        c,
        '±' | '←'..='↔' | '↦' | '⇐'..='⇔' | '∀'..='⋿' | '⌈'..='⌋' | '⟦'..='⟯' | '⨀'..='⫿'
    );
    formula && !adorns
}

/// Runs before and behind a sign that are looked through for the rest of its
/// formula. Every glyph of a formula can be a run of its own.
const MAX_RUNS_OF_FORMULA: usize = 64;

/// The runs near a sign, with the sign itself.
fn around(sorted: &[&OrderedTextSpan], idx: usize) -> std::ops::Range<usize> {
    idx.saturating_sub(MAX_RUNS_OF_FORMULA)..(idx + MAX_RUNS_OF_FORMULA + 1).min(sorted.len())
}

/// The nearest run on one side of a sign, on its line. The columns of a page are read
/// one after the other, and a column can begin or end at the "=" of formulas that
/// stand below each other: the next run on the line is not the next one then.
fn level(sorted: &[&OrderedTextSpan], idx: usize, step: isize) -> Option<usize> {
    let sign = &sorted[idx].span;
    let gap = |at: usize| {
        let (run, em) = (&sorted[at].span, small_em(sign, &sorted[at].span));
        let gap = match step < 0 {
            true => sign.bbox.x - run.bbox.right(),
            false => run.bbox.x - sign.bbox.right(),
        };
        let on_line = run.rotation_degrees == 0.0 && (run.bbox.y - sign.bbox.y).abs() <= em * 0.1;
        (on_line && (-0.25..=SIGN_REACH).contains(&(gap / em))).then_some(gap)
    };
    let runs =
        around(sorted, idx).filter(|&at| at != idx && !sorted[at].span.text.trim().is_empty());
    let near = runs.filter_map(|at| Some((gap(at)?, at)));
    near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, at)| at)
}

/// Whether a sign of formulas that is alone on its line, as the limit of a sum is,
/// has another one near it. An ornament stands among words, and the arrows of a
/// drawing stand among arrows.
fn in_company(sorted: &[&OrderedTextSpan], idx: usize) -> bool {
    around(sorted, idx).any(|at| {
        let sign = |c: char| {
            matches!(c, '=' | '+' | '−' | '×') || of_formula(c) && !matches!(c, '←'..='⇿')
        };
        at != idx && sorted[at].span.text.chars().take(256).any(sign)
    })
}

/// Whether a fraction or two rows of a matrix stand on one side of a sign: one
/// part a little higher than the sign, one a little lower, and one of the two so
/// close that no more than the blank of a sign lies between. The lower part of a
/// raised fraction can have been set down to the line of its letter.
fn beside_fraction(sorted: &[&OrderedTextSpan], idx: usize, step: isize) -> bool {
    let sign = &sorted[idx].span;
    let em = sign.font_size.max(1.0);
    // The gap of the next part above and below.
    let mut gaps = [f32::MAX; 2];
    for run in &sorted[around(sorted, idx)] {
        let run = &run.span;
        let rise = (run.bbox.y - sign.bbox.y) / em;
        if !(0.3..=1.0).contains(&rise) && !(-1.5..=-0.3).contains(&rise)
            || !(0.6..=1.3).contains(&(run.font_size / em))
            || run.rotation_degrees != 0.0
            || run.text.trim().is_empty()
        {
            continue;
        }
        let gap = match step < 0 {
            true => sign.bbox.x - run.bbox.right(),
            false => run.bbox.x - sign.bbox.right(),
        };
        let least = &mut gaps[usize::from(rise < 0.0)];
        if gap >= -0.3 * em && gap < *least {
            *least = gap;
        }
    }
    gaps[0].min(gaps[1]) <= 0.7 * em && gaps[0].max(gaps[1]) <= 8.0 * em
}

/// Whether a sign that need not be one of a formula, as "=" or a bracket, stands
/// in one: a sign of formulas is beside it on its line, or a fraction is.
fn in_formula(sorted: &[&OrderedTextSpan], idx: usize) -> bool {
    let sign = &sorted[idx].span;
    [-1, 1].into_iter().any(|step| {
        if level(sorted, idx, step).is_some_and(|at| sorted[at].span.text.chars().any(of_formula)) {
            return true;
        }
        // Signs that follow each other, as in "= −", have the fraction in common.
        let mut at = idx;
        for _ in 0..MAX_SIGNS_BESIDE_WORD {
            let Some(next) = beside(sorted, sign, at, step) else {
                break;
            };
            let (from, to) = (&sorted[at].span.bbox, &sorted[next].span.bbox);
            let text = &sorted[next].span.text;
            if text.chars().any(of_formula) {
                return true;
            }
            let gap = (from.x - to.right()).max(to.x - from.right());
            if gap > 0.7 * sign.font_size || text.chars().any(char::is_letter_or_digit) {
                break;
            }
            at = next;
        }
        beside_fraction(sorted, at, step)
    })
}

/// Whether a sign of money is much smaller than the number that it touches, as in the prices of a
/// poster, where it often stands higher as well. The amounts of a table and their signs have one size.
fn of_price(sorted: &[&OrderedTextSpan], idx: usize) -> bool {
    let sign = &sorted[idx].span;
    let near = [idx.checked_sub(1), Some(idx + 1)].into_iter().flatten();
    near.filter_map(|at| sorted.get(at)).any(|number| {
        let number = &number.span;
        let em = number.font_size;
        let gap = (sign.bbox.x - number.bbox.right()).max(number.bbox.x - sign.bbox.right());
        sign.font_size < 0.8 * em
            && number.rotation_degrees == 0.0
            && number.text.contains(|c: char| c.is_ascii_digit())
            && (-0.1 * em..em).contains(&(sign.bbox.y - number.bbox.y))
            && gap.abs() <= VALUE_REACH * sign.font_size
    })
}

/// Whether the signs of a span belong to the text: a sign that stands on a line
/// with a word is read with it. An ornament stands alone on its line, or is
/// part of a drawn row of the same sign, or stands on both sides of a page
/// number or a title, as in "— 3 —". A control character or one for private use,
/// as many fonts give their bullets, tells a reader nothing.
fn sign_beside_word(sorted: &[&OrderedTextSpan], idx: usize) -> bool {
    let sign = &sorted[idx].span;
    let text = sign.text.trim();
    if sign.wmode != 0
        || sign.mirrored
        || sign.rotation_degrees != 0.0
        || sign.bbox.width <= 0.0
        || text.chars().any(|c| {
            c.is_control()
                || crate::text::is_unseen_mark(c)
                || matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{fffd}')
        })
    {
        return false;
    }
    // The mark of a note or of trade, raised at its word.
    if sign.text_rise.abs() >= 0.1 {
        return true;
    }
    // The sign of a root is the tick of a form as well.
    if text.contains('√') || text.chars().any(of_formula) && in_company(sorted, idx) {
        return true;
    }
    // Dots and dashes also stand beside the lines of a slanted text, and bars beside those of a
    // form.
    if text.chars().all(|c| "=+−×÷<>()[]{}/".contains(c)) && in_formula(sorted, idx) {
        return true;
    }
    // A soft hyphen shows behind the first half of a word, and between two numbers.
    if text == "\u{ad}" {
        return beside(sorted, sign, idx, -1).is_some_and(|n| {
            let word = &sorted[n].span;
            word.text.ends_with(char::is_alphanumeric)
                && (sign.bbox.x - word.bbox.right()).abs() <= sign.font_size * 0.25
        });
    }
    // A sign of money or of percent belongs to the number right beside it. Signs of
    // money also head a column of amounts, and stand at its sum. Their loss there is
    // what calls for the reading of the page that keeps the rows of a table.
    if text.chars().all(|c| "$€£¥%".contains(c)) {
        if of_price(sorted, idx) {
            return true;
        }
        let number = [-1, 1].into_iter().find_map(|step| {
            beside(sorted, sign, idx, step).filter(|&n| {
                let run = &sorted[n].span;
                let number = if step < 0 {
                    run.text.trim_end().ends_with(char::is_numeric)
                } else {
                    run.text.trim_start().starts_with(char::is_numeric)
                };
                number && apart(sign, run, step) <= VALUE_REACH
            })
        });
        return number.is_some_and(|at| {
            text.starts_with('%')
                || in_text(sorted, idx)
                || in_tagged_text(sorted, idx, at)
                || price_alone(sorted, idx, at)
        });
    }
    let of_word = |at: &usize| sorted[*at].span.text.chars().any(char::is_letter_or_digit);
    let sums = text.chars().all(|c| "=+−×÷<>≤≥".contains(c));
    let word = |step: isize| {
        let mut at = idx;
        for _ in 0..MAX_SIGNS_BESIDE_WORD {
            let Some(next) = beside(sorted, sign, at, step) else {
                break;
            };
            at = next;
            if of_word(&at) {
                return Some(at);
            }
        }
        let near = sums.then(|| level(sorted, idx, step)).flatten();
        near.filter(of_word)
    };
    let (left, right) = (word(-1), word(1));
    if !text
        .chars()
        .all(|c| "|-\u{2010}\u{2011}\u{2012}–—―_~*•·.=".contains(c))
    {
        return left.is_some() || right.is_some();
    }
    // A row of the same sign is a line that is drawn, or leads to a number.
    let same = |at: usize, step: isize| {
        beside(sorted, sign, at, step).filter(|&n| sorted[n].span.text.trim() == text)
    };
    if (same(idx, -1).is_some() || same(idx, 1).is_some()) && !ellipsis(sorted, idx, text, same) {
        return false;
    }
    let (mut at, step) = match (left, right) {
        (Some(_), Some(_)) => return true,
        (Some(at), None) => (at, -1),
        (None, Some(at)) => (at, 1),
        (None, None) => return false,
    };
    if matches!(text, "_" | "~" | "..") || text.starts_with("--") || text.starts_with("__") {
        return false;
    }
    // A bar at the end of a line parts its last word from the first one of the next
    // line, or ends a value as in "|x|". The edge of a box stands farther from words.
    if text.starts_with('|') {
        let Some(next) = beside(sorted, sign, idx, step).map(|n| &sorted[n].span) else {
            return false;
        };
        let gap = apart(sign, next, step);
        if gap > BAR_REACH {
            return false;
        }
        if gap <= 0.12 {
            return true;
        }
    }
    // The same sign at the other end of the line.
    for _ in 0..2 * MAX_SIGNS_BESIDE_WORD {
        match beside(sorted, sign, at, step) {
            Some(next) => at = next,
            None => break,
        }
    }
    let end = sorted[at].span.text.trim();
    !(if step < 0 {
        end.starts_with(text)
    } else {
        end.ends_with(text)
    })
}

/// Find the adjacent body span for a candidate superscript marker at
/// index `i`: the immediate predecessor or successor whose text carries a
/// letter (real prose, not another marker), preferring the larger font.
fn adjacent_body_span(spans: &[&OrderedTextSpan], i: usize) -> Option<usize> {
    let candidates = [i.checked_sub(1), (i + 1 < spans.len()).then_some(i + 1)];
    let mut best: Option<usize> = None;
    for c in candidates.into_iter().flatten() {
        if !spans[c].span.text.chars().any(|ch| ch.is_letter()) {
            continue;
        }
        best = match best {
            Some(b) if spans[b].span.font_size >= spans[c].span.font_size => Some(b),
            _ => Some(c),
        };
    }
    best
}

/// Conservative, high-precision footnote detection (WS2.7).
///
/// A footnote is only emitted when BOTH halves are found and their tokens
/// match: (a) an inline superscript marker in body text — a small, raised
/// digit/symbol span — AND (b) a page-bottom definition line starting with
/// the same token in a smaller-than-body font. Missing either half leaves
/// the text untouched (a false footnote is worse than a missed one).
///
/// Thresholds (chosen for precision): a marker font must be < 0.75× its
/// adjacent body span and its baseline raised by > 0.1× that body font;
/// the definition band is the bottom 18% of the page's baseline range and
/// its leading span must be < 0.92× the body font.
fn detect_footnotes(spans: &[&OrderedTextSpan], base_font_size: f32) -> FootnotePlan {
    use std::collections::{HashMap, HashSet};
    let mut plan = FootnotePlan::default();
    if spans.len() < 2 || base_font_size <= 0.0 {
        return plan;
    }

    // Page baseline extent. Higher y = higher on the page.
    let (mut y_min, mut y_max) = (f32::MAX, f32::MIN);
    for s in spans {
        let y = s.span.bbox.y;
        y_min = y_min.min(y);
        y_max = y_max.max(y);
    }
    let y_range = y_max - y_min;
    if y_range <= 0.0 {
        return plan;
    }
    let bottom_cut = y_min + 0.18 * y_range;

    // --- Candidate definitions from the bottom band. ---
    let mut bottom: Vec<usize> = (0..spans.len())
        .filter(|&i| spans[i].span.bbox.y <= bottom_cut)
        .collect();
    bottom.sort_by(|&a, &b| {
        crate::utils::safe_float_cmp(spans[b].span.bbox.y, spans[a].span.bbox.y).then(
            crate::utils::safe_float_cmp(spans[a].span.bbox.x, spans[b].span.bbox.x),
        )
    });
    // Group bottom-band spans into lines by baseline proximity.
    let mut def_lines: Vec<Vec<usize>> = Vec::new();
    for &i in &bottom {
        let y = spans[i].span.bbox.y;
        if let Some(last) = def_lines.last_mut() {
            let ly = spans[last[0]].span.bbox.y;
            let tol = spans[i].span.font_size.max(1.0) * 0.6;
            if (ly - y).abs() <= tol {
                last.push(i);
                continue;
            }
        }
        def_lines.push(vec![i]);
    }
    // token, member-span indices, definition text.
    let mut cand_defs: Vec<(FootnoteToken, Vec<usize>, String)> = Vec::new();
    for line in &def_lines {
        let mut ordered = line.clone();
        ordered.sort_by(|&a, &b| {
            crate::utils::safe_float_cmp(spans[a].span.bbox.x, spans[b].span.bbox.x)
        });
        // The leading (marker) span must be in a smaller-than-body font.
        if spans[ordered[0]].span.font_size >= base_font_size * 0.92 {
            continue;
        }
        let mut text = String::new();
        for &si in &ordered {
            let t = spans[si].span.text.trim();
            if t.is_empty() {
                continue;
            }
            if !text.is_empty() && !text.ends_with(' ') {
                text.push(' ');
            }
            text.push_str(t);
        }
        if let Some((token, def)) = split_leading_footnote_def(&text) {
            cand_defs.push((token, ordered, def));
        }
    }
    if cand_defs.is_empty() {
        return plan;
    }

    // --- Candidate inline markers in body text. ---
    let mut cand_markers: Vec<(usize, FootnoteToken)> = Vec::new();
    for i in 0..spans.len() {
        let s = spans[i];
        if s.span.bbox.y <= bottom_cut {
            continue; // markers live in body text, not the bottom band
        }
        let token = match parse_footnote_marker_token(&s.span.text) {
            Some(t) => t,
            None => continue,
        };
        let adj = match adjacent_body_span(spans, i) {
            Some(a) => a,
            None => continue,
        };
        let body = spans[adj];
        // Meaningfully smaller font.
        if s.span.font_size >= body.span.font_size * 0.75 {
            continue;
        }
        // Baseline raised relative to the body span (superscript).
        if s.span.bbox.y <= body.span.bbox.y + body.span.font_size * 0.1 {
            continue;
        }
        // Still on roughly the same line (inline, not a separate row).
        if (s.span.bbox.y - body.span.bbox.y).abs() > body.span.font_size * 1.2 {
            continue;
        }
        // A footnote reference attaches to the end of a WORD ("compressible¹").
        // A raised digit that immediately follows another digit (or a lone
        // variable) is a sub/superscript inside an equation, not a footnote —
        // the false positive in math-heavy academic text, where a math
        // subscript coincidentally matches a real footnote number. Suppress a
        // marker whose immediate predecessor on the same line ends in a digit.
        if let Some(prev) = i.checked_sub(1) {
            let p = spans[prev];
            let same_line =
                (p.span.bbox.y - s.span.bbox.y).abs() <= s.span.font_size.max(1.0) * 1.5;
            if same_line {
                if let Some(last) = p.span.text.trim_end().chars().next_back() {
                    if last.is_ascii_digit() {
                        continue;
                    }
                }
            }
        }
        cand_markers.push((i, token));
    }
    if cand_markers.is_empty() {
        return plan;
    }

    // --- Confirm tokens present in BOTH sets, assign labels. ---
    let def_tokens: HashSet<String> = cand_defs.iter().map(|(t, _, _)| t.key()).collect();
    // token key → label name used inside `[^ ]` (digits, or a sequential
    // id for symbols in first-appearance order).
    let mut token_name: HashMap<String, String> = HashMap::new();
    let mut symbol_counter: u32 = 0;
    for (i, token) in &cand_markers {
        let key = token.key();
        if !def_tokens.contains(&key) {
            continue;
        }
        let name = token_name
            .entry(key)
            .or_insert_with(|| match token {
                FootnoteToken::Number(s) => s.clone(),
                FootnoteToken::Symbol(_) => {
                    symbol_counter += 1;
                    symbol_counter.to_string()
                }
            })
            .clone();
        plan.inline_markers.insert(*i, format!("[^{name}]"));
    }
    if plan.inline_markers.is_empty() {
        return plan;
    }

    // --- Emit definitions for confirmed tokens (first line per token). ---
    let mut seen: HashSet<String> = HashSet::new();
    let mut ordered_defs: Vec<(u32, String)> = Vec::new();
    for (token, indices, def) in &cand_defs {
        let key = token.key();
        let name = match token_name.get(&key) {
            Some(n) => n.clone(),
            None => continue,
        };
        if !seen.insert(key) {
            continue;
        }
        for &si in indices {
            plan.definition_spans.insert(si);
        }
        let order = name.parse::<u32>().unwrap_or(u32::MAX);
        ordered_defs.push((order, format!("[^{name}]: {def}")));
    }
    ordered_defs.sort_by_key(|(o, _)| *o);
    plan.definitions = ordered_defs.into_iter().map(|(_, s)| s).collect();
    plan
}

/// Remove markdown `**` and `*` emphasis pairs that surround RTL
/// (Arabic / Hebrew) tokens. Inserted by the bold/italic detector
/// when the source PDF reports a font-weight change between
/// contextual glyph forms (initial / medial / final shapes); they
/// fragment the line into spurious emphasis spans and break bidi
/// reordering. Keeps emphasis around purely LTR runs intact.
///
/// Implementation note: the byte-position search via
/// `find_matching` is safe even on multi-byte UTF-8 because we only
/// look for ASCII `*` (0x2A) which never appears as a continuation
/// byte; matched indices always fall on a UTF-8 boundary. We then
/// build the output by appending UTF-8 string slices between the
/// matched positions, never reinterpreting individual bytes as
/// chars. (Copilot review #3108056051: the previous implementation
/// emitted `bytes[i] as char` for non-marker bytes and corrupted
/// non-ASCII content like `בנימין * world` → `×<ctrl>×<ctrl>... * world`.)
fn strip_inline_emphasis_in_rtl(line: &str) -> String {
    // Cheap path: if there are no asterisks, nothing to do.
    if !line.contains('*') {
        return line.to_string();
    }
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut last_copy = 0;
    while i < bytes.len() {
        // Try to match `**` first.
        if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'*' {
            if let Some(close) = find_matching(bytes, i + 2, b"**") {
                // Copy any text that came before this `**` token verbatim.
                if i > last_copy {
                    out.push_str(&line[last_copy..i]);
                }
                let inner = &line[i + 2..close];
                if crate::text::bidi::looks_rtl(inner) {
                    out.push_str(inner);
                } else {
                    out.push_str("**");
                    out.push_str(inner);
                    out.push_str("**");
                }
                i = close + 2;
                last_copy = i;
                continue;
            }
        }
        // Then `*` (italic).
        if bytes[i] == b'*' {
            if let Some(close) = find_matching(bytes, i + 1, b"*") {
                if i > last_copy {
                    out.push_str(&line[last_copy..i]);
                }
                let inner = &line[i + 1..close];
                if crate::text::bidi::looks_rtl(inner) {
                    out.push_str(inner);
                } else {
                    out.push('*');
                    out.push_str(inner);
                    out.push('*');
                }
                i = close + 1;
                last_copy = i;
                continue;
            }
        }
        i += 1;
    }
    if last_copy < bytes.len() {
        out.push_str(&line[last_copy..]);
    }
    out
}

fn find_matching(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    let mut i = from;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Detect a multi-column gutter between two spans on the same baseline.
///
/// Used by the markdown converter to refine its `same_line` gate: two
/// spans at the same y but separated by a large horizontal gap are
/// almost certainly in different columns (newspaper / two-column
/// academic paper). They must NOT be merged into one paragraph even
/// if their `block_id`s suggest a structural transition would be
/// suppressed by D5b.
///
/// Returns true in two distinct shapes (issue #377 D5d):
///
/// 1. **Forward column gap.** The horizontal gap from the right edge
///    of the previous span to the left edge of the current span
///    exceeds `max(3 × font_size, 30 pt)`. 3× font size catches
///    typical body-text columns (12pt body → 36pt gutter); the 30pt
///    floor catches small-font cases where a literal 36pt gap would
///    be too lenient.
///
/// 2. **Backward column wrap (x went backwards on the same baseline).**
///    LTR text on a single visual line always advances x forward; if
///    the current span starts to the left of the previous span by
///    more than `2 × font_size`, that is a column-major reading order
///    wrapping from the end of one column back to the top of the
///    next. The IA_0047 newspaper struct tree emits content this way:
///    `constitution` at x=976 ends a column, `Assailing` at x=192
///    starts the next, both at the same baseline. Without the
///    backward-wrap detection the converter joins them into the
///    nonsense token `constitutionAssailing`.
///
/// Marker wrapped around a fully-monospace plain paragraph at flush time so
/// `fence_monospace_blocks` can recognise and fuse consecutive ones. NUL never
/// occurs in extracted text, so it is unambiguous and is always removed.
const MONO_SENTINEL: char = '\u{0}';

/// Modified by DocTwill: the text of some runs, with a blank where two of them stand apart.
fn words(
    spans: &[&OrderedTextSpan],
    places: &[Option<Place>],
    runs: impl Iterator<Item = usize>,
) -> String {
    let (mut text, mut last) = (String::new(), None);
    for i in runs {
        let run = &spans[i].span;
        let apart =
            last.is_some_and(|last| places[i].is_some() || super::has_horizontal_gap(last, run));
        if apart && !text.ends_with('-') {
            text.push(' ');
        }
        text.push_str(&run.text);
        last = Some(run);
    }
    text
}

/// Modified by DocTwill: a line with one blank for each row of them.
fn one_blank(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        if c != ' ' || !out.ends_with(' ') {
            out.push(c);
        }
    }
    out
}

/// Modified by DocTwill: writes a line of a program with the blanks that stand before it.
fn push_program_line(result: &mut String, line: &str, indent: usize) {
    result.push(MONO_SENTINEL);
    result.extend(std::iter::repeat_n(' ', indent));
    result.push_str(line);
    result.push(MONO_SENTINEL);
}

/// Emit a plain (non-heading, non-list) paragraph, wrapping it in
/// [`MONO_SENTINEL`] markers when it is entirely monospace so the fence pass
/// can fuse a run of them into one code block.
///
/// Modified by DocTwill: `mono` has the blanks before a line of a program.
fn push_plain_paragraph(result: &mut String, line: &str, mono: Option<usize>, sign: Option<char>) {
    if let Some(indent) = mono.filter(|_| !line.is_empty()) {
        push_program_line(result, line, indent);
    } else {
        push_line_sign(result, line, sign);
        result.push_str(&super::no_title(line));
    }
    result.push_str("\n\n");
}

/// Modified by DocTwill: the sign of a running line of the page, or of a note,
/// for [`super::merge_key_value_pairs`]. Neither a page number nor a note is a
/// value of the text that ends above it.
fn standing(aside: bool, note: bool) -> Option<char> {
    match (aside, note) {
        (true, _) => Some(super::ASIDE_SENTINEL),
        (_, true) => Some(super::NOTE_SENTINEL),
        _ => None,
    }
}

fn push_line_sign(result: &mut String, line: &str, sign: Option<char>) {
    result.extend(sign.filter(|_| !line.is_empty()));
}

/// Fuse consecutive monospace paragraphs (each flagged with [`MONO_SENTINEL`])
/// into a single fenced code block, preserving their internal line breaks.
/// A run of one or more sentinel-marked paragraphs becomes:
/// line 1
/// line 2
/// Non-marked paragraphs pass through unchanged; the markers are always
/// stripped (so even a lone inline NUL, which never occurs anyway, is removed).
fn fence_monospace_blocks(s: &str) -> String {
    if !s.contains(MONO_SENTINEL) {
        return s.to_string();
    }
    let paras: Vec<&str> = s.split("\n\n").collect();
    let mut out: Vec<String> = Vec::with_capacity(paras.len());
    let mut code: Vec<String> = Vec::new();
    let flush_code = |code: &mut Vec<String>, out: &mut Vec<String>| {
        if !code.is_empty() {
            // Modified by DocTwill: what stands further to the left can be in a block of its own.
            let blanks = |line: &String| line.len() - line.trim_start_matches(' ').len();
            let common = code.iter().map(blanks).min().unwrap_or_default();
            let lines: Vec<&str> = code.iter().map(|line| &line[common..]).collect();
            let body = lines.join("\n");
            // A fence around whitespace-only content carries no information and,
            // on a scanned / blank page (whose only spans are stray whitespace),
            // it would make the page's Markdown non-empty — masking the empty
            // state and suppressing the `[OCR REQUIRED]` annotation. Drop it.
            if body.trim().is_empty() {
                code.clear();
                return;
            }
            out.push(format!("```\n{body}\n```"));
            code.clear();
        }
    };
    for p in paras {
        let trimmed = p.trim();
        if let Some(inner) = trimmed
            .strip_prefix(MONO_SENTINEL)
            .and_then(|t| t.strip_suffix(MONO_SENTINEL))
        {
            code.push(inner.to_string());
        } else {
            flush_code(&mut code, &mut out);
            // Defensive: strip any stray sentinel from a normal paragraph.
            if p.contains(MONO_SENTINEL) {
                out.push(p.replace(MONO_SENTINEL, ""));
            } else {
                out.push(p.to_string());
            }
        }
    }
    flush_code(&mut code, &mut out);
    out.join("\n\n")
}

fn alphabetic(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphabetic()).count()
}

/// Modified by DocTwill: letters that differ in size by less than this look alike.
const LIKE: f32 = 1.08;

fn heavy(span: &TextSpan) -> bool {
    use FontWeight::{Black, Bold, ExtraBold, SemiBold};
    matches!(span.font_weight, Bold | Black | ExtraBold | SemiBold)
}

/// How many letters stand in some paragraphs, and how many of them are small ones and capitals.
#[derive(Clone, Copy, Default)]
struct Letters {
    all: usize,
    small: usize,
    large: usize,
    /// The squares of the letters of each paragraph, added up. They tell whether one of them has
    /// most of the letters.
    squares: u64,
}

impl std::ops::Add for Letters {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            all: self.all + other.all,
            small: self.small + other.small,
            large: self.large + other.large,
            squares: self.squares + other.squares,
        }
    }
}

impl std::ops::Sub for Letters {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            all: self.all - other.all,
            small: self.small - other.small,
            large: self.large - other.large,
            squares: self.squares - other.squares,
        }
    }
}

/// Modified by DocTwill: the sizes of the paragraphs of a page in order, each with the letters of
/// all up to it, first of those that are not bold and then of those that are, and the number of the
/// letters in each font. A paragraph with letters of several looks has a part for each.
struct Sizes<'a> {
    sizes: [Vec<(f32, Letters)>; 2],
    fonts: HashMap<&'a str, usize>,
}

impl<'a> Sizes<'a> {
    fn of(spans: &[&'a OrderedTextSpan], places: &[Option<Place>]) -> Self {
        let mut sizes = [Vec::<(f32, Letters)>::new(), Vec::new()];
        let mut fonts = HashMap::new();
        // The weight of the letters before a run in its paragraph.
        let mut before = None;
        for (run, place) in spans.iter().zip(places) {
            let run = &run.span;
            if place.is_some_and(|place| !place.on) {
                before = None;
            }
            let mut own = Letters::default();
            for c in run.text.chars().filter(|c| c.is_letter()) {
                own.all += 1;
                own.small += usize::from(c.is_lowercase());
                own.large += usize::from(c.is_uppercase());
            }
            if own.all == 0 {
                continue;
            }
            *fonts.entry(font(run)).or_default() += own.all;
            let sizes = &mut sizes[usize::from(heavy(run))];
            let same = before.replace(heavy(run)) == Some(heavy(run));
            let size = run.font_size;
            let alike = |last: f32| size <= LIKE * last && last <= LIKE * size;
            match sizes.last_mut().filter(|(last, _)| same && alike(*last)) {
                Some((_, part)) => *part = *part + own,
                None => sizes.push((size, own)),
            }
        }
        for sizes in &mut sizes {
            sizes.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut sum = Letters::default();
            for (_, part) in sizes {
                part.squares = (part.all as u64).pow(2);
                sum = sum + *part;
                *part = sum;
            }
        }
        Self { sizes, fonts }
    }

    /// How many letters are smaller than `size`.
    fn up_to(&self, size: f32) -> usize {
        self.sizes.iter().map(|s| below(s, size).all).sum()
    }

    /// The letters that are about as large as `size` and as bold.
    fn alike(&self, size: f32, bold: bool) -> Letters {
        let same = &self.sizes[usize::from(bold)];
        below(same, LIKE * size) - below(same, size / LIKE)
    }

    /// Whether most of the page is about as large as `size` and as bold.
    fn most(&self, size: f32, bold: bool) -> bool {
        2 * self.alike(size, bold).all > self.up_to(f32::INFINITY)
    }

    /// Whether a line has the letters of the text of its page: most of the page is as large and as
    /// bold, and no short paragraph has nearly all of that. So the lines of one look are titles all
    /// or none. The text of a slide or of a page of a newspaper can be larger than that of the other
    /// pages, and bold. `run` is one of the line. A font that few letters have sets it apart, unless
    /// it is an italic one, as that of a caption, and so do capitals where the text has small letters.
    fn of_the_text(&self, line: &str, run: &TextSpan) -> bool {
        let [all, least] = [f32::INFINITY, LIKE * run.font_size].map(|size| self.up_to(size));
        let alike = self.alike(run.font_size, heavy(run));
        // The longest of two has less than four fifths of the letters. One that has nearly all of
        // them is a title only if it is as short as one.
        let several = 2 * (alike.all as u64).pow(2) >= 3 * alike.squares
            || alike.squares > (paragraphs::TITLE * alike.all) as u64;
        // Where nothing is larger, the page is a cover if it has few letters or most are capitals. The
        // letters of many scripts are neither capitals nor small ones.
        let cover = alike.all <= paragraphs::TITLE || 2 * alike.large > alike.all;
        let more = all > least || !cover;
        // A short form in capitals is a word as any other.
        let capitals = alphabetic(line) > 3
            && line.contains(char::is_uppercase)
            && !line.contains(char::is_lowercase);
        let font = self.fonts.get(font(run)).copied().unwrap_or(0);
        let other = 4 * font < alike.all && alphabetic(&run.text) > 0 && !run.is_italic;
        let apart = other || capitals && 2 * alike.small > alike.all;
        2 * alike.all > all && several && more && !apart
    }
}

/// Whether only the outline of its letters can make a run a title, neither its font nor its size.
fn by_outline(run: &TextSpan, body: f32) -> bool {
    run.font_weight == FontWeight::OUTLINED && run.font_size < 1.2 * body
}

/// The letters of the paragraphs that are smaller than `size`.
fn below(sizes: &[(f32, Letters)], size: f32) -> Letters {
    let last = sizes.partition_point(|s| s.0 < size).checked_sub(1);
    last.map_or(Letters::default(), |last| sizes[last].1)
}

/// The name of the font of a run without the letters that tell the parts of a font apart.
fn font(run: &TextSpan) -> &str {
    let name = run.font_name.as_str();
    name.split_once('+').map_or(name, |(_, name)| name)
}

/// The letters and digits of a line of Markdown, without the addresses of its links.
fn letters(text: &str) -> String {
    let mut parts = text.split("](");
    let first = parts.next().unwrap_or_default();
    let behind = parts.map(|part| part.split_once(')').map_or("", |(_, rest)| rest));
    let shown = std::iter::once(first).chain(behind);
    shown
        .flat_map(str::chars)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Whether the first line of a caption goes on although there is room behind it: its title can stand
/// below its number, but no sentence is open behind a full stop.
fn caption_goes_on(line: &str) -> bool {
    caption(line) && (caption_number(line) || !paragraphs::ends(line.trim_end_matches('*')))
}

/// In a vertical caption a producer can position each upright glyph
/// explicitly with Td, even in a horizontal font (ISO 32000-1 §9.4.2).
/// Consecutive Han or Kana glyphs set solid occupy adjoining em squares.
/// A new y here advances one character within the same column. Only omit
/// the wrap space, after table and paragraph boundaries have been handled.
fn vertical_neighbors(a: &OrderedTextSpan, b: &OrderedTextSpan) -> bool {
    use unicode_script::{Script, UnicodeScript};
    let (a, b) = (&a.span, &b.span);
    let cell = |s: &crate::layout::TextSpan| {
        s.font_size > 0.
            && s.font_size.is_finite()
            && s.wmode == 0
            && s.rotation_degrees == 0.
            && !s.mirrored
            && s.text_rise == 0.
            && s.bbox.width == s.font_size
            && s.text.chars().next().is_some_and(|c| {
                s.text.len() == c.len_utf8()
                    && matches!(
                        c.script(),
                        Script::Han | Script::Hiragana | Script::Katakana
                    )
            })
    };
    a.bbox.x == b.bbox.x
        && a.font_size == b.font_size
        && a.bbox.y - a.font_size == b.bbox.y
        && a.sequence.checked_add(1) == Some(b.sequence)
        && a.mcid == b.mcid
        && a.mcid_scope == b.mcid_scope
        && cell(a)
        && cell(b)
}

/// A line that ends with a hyphen behind a small letter, and one that begins with
/// a small letter: the end of the line divides a word.
///
/// Modified by DocTwill: this function is new.
fn divides(line: &str, next: &str) -> bool {
    let line = line.trim_end_matches(['*', '_']);
    let small = |c: Option<char>| c.is_some_and(char::is_lowercase);
    line.strip_suffix(['-', '\u{2010}'])
        .is_some_and(|word| small(word.chars().next_back()))
        && small(next.trim_start().chars().next())
}

pub(super) fn is_column_gap(prev: &OrderedTextSpan, current: &OrderedTextSpan) -> bool {
    if (prev.span.rotation_degrees - current.span.rotation_degrees).abs() > 0.5 {
        return true;
    }
    let font_size = current.span.font_size.max(prev.span.font_size).max(1.0);
    if prev.span.rotation_degrees.abs() > 0.5 {
        let (sin, cos) = prev.span.rotation_degrees.to_radians().sin_cos();
        let dx = current.span.bbox.x - prev.span.bbox.x;
        let dy = current.span.bbox.y - prev.span.bbox.y;
        let along = dx * cos + dy * sin;
        let perp = (-dx * sin + dy * cos).abs();
        if along + font_size * 2.0 < 0.0 {
            return !(perp > font_size * 0.5 && perp < font_size * 2.0);
        }
        let gap = along - prev.span.bbox.width;
        return gap > (font_size * 3.0).max(30.0);
    }
    let prev_right = prev.span.bbox.x + prev.span.bbox.width;
    let cur_left = current.span.bbox.x;
    if let (Some(from), Some(to)) = (prev.span.rtl_place, current.span.rtl_place) {
        // The run that is read next can stand on either side of this one, and
        // the next line begins at the other end of the column.
        let gap = (cur_left - prev_right).max(prev.span.bbox.x - current.span.bbox.right());
        let down = prev.span.bbox.y - current.span.bbox.y;
        let wraps = down > font_size * 0.5 && down < font_size * 2.0;
        return from.0 != to.0 && !wraps && gap > (font_size * 3.0).max(30.0);
    }

    // Right-to-left text reads with *decreasing* X, so the backward-X "column
    // wrap" heuristic below (which assumes left-to-right flow) is inverted for
    // it: an RTL line's spans, ordered into logical reading order, step left on
    // every word. Treating that as a column boundary splits the line into one
    // paragraph/heading per word (Arabic/Hebrew titles and prose). The RTL
    // reading-order pass has already placed these spans correctly, so skip the
    // backward-X branch when both sides are RTL.
    // A whitespace / neutral span between two RTL words is part of the RTL
    // flow (it has no direction of its own), so it must not break the RTL
    // context — otherwise every word→space→word step inside a right-to-left
    // line reads as a same-baseline column gap and the line shatters into one
    // paragraph per word. This covers both a pure-space separator and a short
    // neutral-punctuation one (e.g. " ," / " ." between two words): per UAX #9
    // such neutrals inherit the surrounding right-to-left direction, so a span
    // of ≤2 non-alphanumeric chars is RTL-friendly too.
    let rtl_friendly = |t: &str| {
        let s = t.trim();
        crate::text::bidi::looks_rtl(t)
            || s.is_empty()
            || (s.chars().count() <= 2 && !s.chars().any(|c| c.is_alphanumeric()))
    };
    let both_rtl = rtl_friendly(&prev.span.text)
        && rtl_friendly(&current.span.text)
        && (crate::text::bidi::looks_rtl(&prev.span.text)
            || crate::text::bidi::looks_rtl(&current.span.text));

    // Backward wrap: x went meaningfully backwards. This is the signature of
    // BOTH a within-column line wrap (X resets to the column's left margin) and
    // a genuine column transition (X jumps to the next column). They are told
    // apart by Y: a normal line wrap steps DOWN by about one line, whereas a
    // column transition jumps back UP to the next column's top (Y increases) or
    // drops far more than a line. Only the latter is a column boundary —
    // treating a plain wrap as one splits every wrapped line in a narrow column
    // into its own paragraph (multi-column newspaper / journal bodies).
    if !both_rtl && cur_left + font_size * 2.0 < prev.span.bbox.x {
        // A within-column line wrap drops by about ONE line; a column
        // transition either jumps back UP (Y increases), drops far more than a
        // line, or stays on roughly the SAME baseline (a balanced column whose
        // next column resumes at the same height). Only a ~one-line downward
        // step is an ordinary wrap.
        let y_drop = prev.span.bbox.y - current.span.bbox.y;
        if y_drop > font_size * 0.5 && y_drop < font_size * 2.0 {
            return false; // ordinary line wrap, not a column boundary
        }
        return true;
    }

    // Forward gutter: gap exceeds typical inter-word spacing.
    let gap = cur_left - prev_right;
    if gap <= 0.0 {
        return false;
    }
    let threshold = (font_size * 3.0).max(30.0);
    gap > threshold
}

impl Default for MarkdownOutputConverter {
    fn default() -> Self {
        Self::new()
    }
}

impl OutputConverter for MarkdownOutputConverter {
    fn convert(&self, spans: &[OrderedTextSpan], config: &TextPipelineConfig) -> Result<String> {
        self.render_spans(spans, &[], config)
    }

    fn convert_with_tables(
        &self,
        spans: &[OrderedTextSpan],
        tables: &[Table],
        config: &TextPipelineConfig,
    ) -> Result<String> {
        self.render_spans(spans, tables, config)
    }

    fn name(&self) -> &'static str {
        "MarkdownOutputConverter"
    }

    fn mime_type(&self) -> &'static str {
        "text/markdown"
    }
}

#[test]
fn a_blank_between_the_marks_of_a_cell_is_not_lost() {
    use crate::structure::table_extractor::{TableCell, TableRow};
    let mut x = 50.0;
    let mut span = |text: &str, weight, is_italic| {
        let width = 5.0 * text.chars().count() as f32;
        x += width;
        crate::layout::TextSpan {
            text: text.to_owned(),
            bbox: crate::geometry::Rect::new(x - width, 600.0, width, 10.0),
            font_size: 10.0,
            font_weight: weight,
            is_italic,
            ..Default::default()
        }
    };
    use crate::layout::FontWeight::{Bold, Normal};
    let mut cell = TableCell::new("Title of the paper in full".to_owned(), false);
    cell.spans = vec![
        span("Title", Bold, true),
        span(" ", Bold, false),
        span("of the paper ", Bold, true),
        span("in", Normal, true),
        span(" full", Bold, false),
    ];
    let mut table = Table::new();
    for (words, header) in [("Text", true), ("", false)] {
        let mut row = TableRow::new(header);
        row.add_cell(match header {
            true => TableCell::new(words.to_owned(), true),
            false => cell.clone(),
        });
        table.add_row(row);
    }
    let text = MarkdownOutputConverter::new()
        .render_table_markdown(&table, &TextPipelineConfig::default());
    assert!(
        text.ends_with("| ***Title of the paper*** *in* **full** |\n"),
        "{text}"
    );
}

#[test]
fn words_that_a_table_left_out_are_a_paragraph_of_their_own() {
    use crate::structure::table_extractor::{TableCell, TableRow};
    let table = |y: f32, words: [&str; 2]| {
        let mut table = Table::new();
        for (n, words) in words.into_iter().enumerate() {
            let mut row = TableRow::new(n == 0);
            row.add_cell(TableCell::new(words.to_owned(), n == 0));
            row.add_cell(TableCell::new("7".to_owned(), n == 0));
            table.add_row(row);
        }
        table.bbox = Some(crate::geometry::Rect::new(50.0, y, 200.0, 60.0));
        table
    };
    let span = |text: &str, x: f32, y: f32, order: usize| {
        let span = crate::layout::TextSpan {
            text: text.to_owned(),
            bbox: crate::geometry::Rect::new(x, y, 40.0, 10.0),
            font_size: 10.0,
            ..Default::default()
        };
        OrderedTextSpan::new(span, order)
    };
    let spans = [
        span("Pumps", 60.0, 640.0, 0),
        span("Aside", 160.0, 620.0, 1),
        span("The end.", 60.0, 100.0, 2),
    ];
    // Nothing of the second one is among the spans.
    let tables = [
        table(600.0, ["Pumps", "Seals"]),
        table(400.0, ["Hoses", "Belts"]),
    ];
    let text = MarkdownOutputConverter::new()
        .convert_with_tables(&spans, &tables, &TextPipelineConfig::default())
        .unwrap();
    assert!(text.contains("\n\nAside\n\n"), "{text}");
    assert!(text.contains("\n\n| Hoses |"), "{text}");
}

#[test]
fn isolate_a_single_rule_without_slicing_past_it() {
    for s in ["|", "\u{3000}|\t", "||", "|--|", "|:-|語|"] {
        assert!(!is_table_separator_line(s));
    }
    let alone = escape_stray_leading_pipes("before\n  |\nafter");
    assert_eq!(alone, "before\n  \\|\nafter");
    let table = "|A|B|\n|:-|-:|\n|1|2|";
    assert!(is_table_separator_line("|:-|-:|"));
    assert_eq!(escape_stray_leading_pipes(table), table);
    assert_eq!(escape_stray_leading_pipes(" |text"), " \\|text");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_only_continuing_fragments_of_headings() {
        let lines = "# Conditions\n\n# for\n\n# action\n\n# Equipment\n\n# Setup\n\n# Results";
        let expected = "# Conditions for action\n\n# Equipment\n\n# Setup\n\n# Results";
        assert_eq!(merge_consecutive_same_level_headings(lines), expected);
        let lines = "## Terms,\n\n## Conditions\n\n## 2.1 Duties\n\n## 2.2 Rights";
        let expected = "## Terms, Conditions\n\n## 2.1 Duties\n\n## 2.2 Rights";
        assert_eq!(merge_consecutive_same_level_headings(lines), expected);
        let lines = "# შესავალი\n\n# მეთოდი\n\n# შედეგები";
        assert_eq!(merge_consecutive_same_level_headings(lines), lines);
    }

    /// Wherever the last find was, a table shows the same runs.
    #[test]
    fn a_table_shows_the_runs_that_its_text_holds() {
        let word = |i: usize| format!("{}\u{e9}{:03}|", ["a", "bc", "def"][i % 3], i * 7919 % 1000);
        let table: String = (0..3000).map(word).collect();
        let mut shown = Shown::of(&format!(" {} \n\t", table.replace('|', " | ")));
        assert_eq!(shown.glyphs, table);
        // In the order of the table, from the end, and from anywhere to anywhere else.
        let places = (0..3000).chain((0..3000).rev());
        let mut found = [0; 2];
        for i in places.chain((0..3000).map(|i| i * 1777 % 3000)) {
            for run in [
                word(i),
                word(i + 1) + &word(i),
                "\u{e9}".into(),
                String::new(),
            ] {
                assert_eq!(shown.holds(&run), table.contains(&run), "{run}");
                found[usize::from(table.contains(&run))] += 1;
            }
        }
        assert!(found.iter().all(|n| *n > 1000), "{found:?}");
        assert!(!Shown::of("").holds("a") && Shown::of("").holds(""));
    }

    /// Both patterns are asked only for a text that can hold what they look
    /// for: a text that begins like one is still put right.
    #[test]
    fn torn_names_and_loose_numbers_are_still_found() {
        for (torn, whole) in [
            ("**S alesF orce**", "**SalesForce**"),
            ("**S alesF** orce", "**SalesForce**"),
            ("***Ä\u{a0}rzteV\u{2003}erband** x", "***ÄrzteVerband** x"),
            ("** ** **S alesF orce**", "** ** **SalesForce**"),
            ("**USB** Type **C** and I am", "**USB** Type **C** and I am"),
            ("S alesF orce", "S alesF orce"),
            ("**", "**"),
            ("", ""),
        ] {
            assert_eq!(coalesce_camelcase_bold_fragments(torn), whole);
        }
        for (loose, list) in [
            ("# 23,500\n\n# 99.2%\ntext", "- 23,500\n- 99.2%\n\ntext"),
            ("## $ 5\n## 7", "## $ 5\n## 7"),
            ("## €5 M\n## ٣", "- €5 M\n- ٣\n"),
            ("# 2024 Report\n# 2025", "# 2024 Report\n# 2025"),
            ("12\n13\r\n", "12\n13\r\n"),
            ("", ""),
        ] {
            assert_eq!(collapse_numeric_heading_runs(loose), list);
        }
    }
}
