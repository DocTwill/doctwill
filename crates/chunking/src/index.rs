//! Text for an encoder or a term index, kept apart from the text a reader cites.
//!
//! A pipe, a rule row or a bold mark draws a page. It says nothing about the subject, yet an
//! encoder gives each one a share of the vector, so wide tables start to resemble each other.
//! The amounts in the cells of a table do the same. Only marks whose role is proved by their own
//! syntax are dropped, and amounts only where they fill a cell. Code, JSON, logs, formulas and
//! everything unrecognized come back unchanged.
use doctwill_core::{is_amount, is_covered, plain, scripts, silent::without_forms};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

/// Between two cells. A boundary for encoders that read spacing, free for those that do not.
pub(super) const GAP: &str = "  ";

/// Returns a passage without its layout marks and amounts, in linear time.
///
/// - Markdown table rows become their cells. Rule rows and empty cells are dropped, and the
///   escapes a table needs (`\|`, `\*`, `<br>`) are undone.
/// - A cell that only holds an amount or a dash is dropped, and so is `←` or `↑`, the sign that a
///   merged cell covers it. The names of the columns stay, and so do years, dates, codes such as
///   `007` and a whole number that opens a row. A passage that has nothing else keeps its amounts.
/// - The flat `<tr>` rows DocTwill writes for merged tables are treated the same way.
/// - Paired `**strong**` marks are dropped where no formula or path could use them.
/// - Raised and lowered text stands as people type it, whether a tag or a character says so: `m2`,
///   `CO2`, but `10^3` and `1,234^2`, as a number must not run into its exponent or the mark of a note.
/// - The sign that chooses one form of an ideograph is dropped. It does not show, and nobody types it.
///
/// A passage can start or end inside a row. Fenced code is never edited, and neither is a
/// passage whose fences do not show where the code is. Apart from raised and lowered text and the
/// escapes, tags and amounts of a table, only mark characters go: every other character stays, in
/// order. The result is never blank unless the input is. A second pass changes nothing, except in
/// malformed fragments where a removed mark lets another one read differently. Keep the original for
/// display, citations, offsets and for a search by keywords, which can ask for a number.
pub fn index_text(text: &str) -> Cow<'_, str> {
    prose(text, Written::Markdown)
}

/// The same for the text of a passage. There a cell of a table stands as the file has it, and only
/// a bar inside it has a backslash: `&lt;` is what the file says, and stays.
pub fn plain_index_text(text: &str) -> Cow<'_, str> {
    prose(text, Written::Plain)
}

pub(super) fn prose(text: &str, written: Written) -> Cow<'_, str> {
    let text = match without_forms(text) {
        Cow::Borrowed(text) => text,
        Cow::Owned(text) => return prose(&text, written).into_owned().into(),
    };
    let marks = ["|", "**", "<t", "</t", "<su"];
    let star = written == Written::Plain && text.contains("\\*");
    if !star
        && !marks.iter().any(|s| text.contains(s))
        && !scripts::signed(text)
        && !text.contains('μ')
    {
        return Cow::Borrowed(text);
    }
    let lines: Vec<&str> = text.split('\n').collect();
    match fences(&lines) {
        Some(code) => {
            let roles = tables(&lines, &code, written);
            unless_blank(words(&lines, &roles, false, written), text)
        }
        None => Cow::Borrowed(text),
    }
}

/// The same for a passage cut from a table that DocTwill wrote. A long row can lose both of its
/// edges there, so a line with spaced pipes is a row, and a last line without any is the middle
/// of a cell. A title repeated above the rows is read as prose. Without a filled cell nothing
/// changes, since a bare title would answer for a table that says nothing.
pub fn index_rows(text: &str) -> Cow<'_, str> {
    unless_blank(rows(text, Written::Markdown), text)
}

/// The same for the text of a passage, as [`plain_index_text`] reads it.
pub fn plain_index_rows(text: &str) -> Cow<'_, str> {
    unless_blank(plain_rows(text), text)
}

/// The column names and complete rows of a single table, keeping the amounts that distinguish
/// otherwise identical indexes. A loose line, an incomplete row or a second table is ambiguous.
/// `text` is that of a passage.
#[doc(hidden)]
pub fn table_values(text: &str) -> Option<(String, Vec<String>)> {
    let written = Written::Plain;
    let pipes = |line: &str| Pipes::new(line, written);
    let lines: Vec<_> = text.split('\n').collect();
    let rule = lines.iter().position(|line| pipes(line).rule)?;
    let head = *lines.get(rule.checked_sub(1)?)?;
    let header = pipes(head);
    if !header.framed() || header.count != pipes(lines[rule]).count {
        return None;
    }
    let mut names = String::new();
    row(&mut names, head, Keep::All, written);
    if names.is_empty() {
        return None;
    }
    let mut rows = Vec::new();
    let mut amounts = false;
    for line in &lines[rule + 1..] {
        let pipes = pipes(line);
        if !pipes.framed() || pipes.rule || pipes.count != header.count {
            return None;
        }
        let mut full = String::new();
        row(&mut full, line, Keep::All, written);
        if full.is_empty() {
            return None;
        }
        amounts |= cells(line, written).skip(1).enumerate().any(|(i, text)| {
            let value = text.trim();
            is_amount(value, i == 0) && value.chars().any(char::is_numeric)
        });
        rows.push(full);
    }
    (amounts && rows.len() > 1).then_some((names, rows))
}

/// The same, but empty where no cell is filled.
pub(super) fn plain_rows(text: &str) -> String {
    rows(text, Written::Plain)
}

fn rows(text: &str, written: Written) -> String {
    let text = &without_forms(text);
    let lines: Vec<&str> = text.split('\n').collect();
    let last = lines.iter().rposition(|line| !line.trim().is_empty());
    let pipes: Vec<_> = lines.iter().map(|line| Pipes::new(line, written)).collect();
    // The rows of a Markdown file can have bars without spaces: the names above its rule, and
    // the rows below it until a line has no bar.
    let mut tight = false;
    let role = |(i, line): (usize, &&str)| {
        let p = pipes[i];
        tight = p.count > 0 && (tight || p.rule || pipes.get(i + 1).is_some_and(|p| p.rule));
        match p.rule || line.chars().all(|c| c == '|' || c.is_whitespace()) {
            true => Role::Rule,
            false if p.count > 0 && (p.spaced || tight) => Role::Row,
            false if p.spaced && Some(i) == last => Role::Row,
            false => Role::Other,
        }
    };
    let roles: Vec<Role> = lines.iter().enumerate().map(role).collect();
    match roles.contains(&Role::Row) {
        true => words(&lines, &roles, true, written),
        false => String::new(),
    }
}

/// Without the amounts, if anything is left then.
fn words(lines: &[&str], roles: &[Role], table: bool, written: Written) -> String {
    let out = read(lines, roles, table, Keep::Words, written);
    match out.trim().is_empty() {
        true => read(lines, roles, table, Keep::All, written),
        false => out,
    }
}

/// Which cells an index reads.
#[derive(Clone, Copy, PartialEq)]
enum Keep {
    All,
    /// No amounts.
    Words,
    /// The same for the cell that opens a row, where a whole number can be the key.
    Key,
}

fn unless_blank(out: String, text: &str) -> Cow<'_, str> {
    if out == text || out.trim().is_empty() {
        return Cow::Borrowed(text);
    }
    Cow::Owned(out)
}

fn read(lines: &[&str], roles: &[Role], table: bool, keep: Keep, written: Written) -> String {
    let mut out = String::new();
    let mut first = true;
    // The lines before it are read.
    let mut next = 0;
    for (i, (line, role)) in lines.iter().zip(roles).enumerate() {
        if i < next {
            continue;
        }
        let end = out.len();
        if !first {
            out.push('\n');
        }
        let start = out.len();
        let cut = (table || i == 0, table || i + 1 == lines.len());
        let kept = match role {
            Role::Code => {
                out.push_str(line);
                true
            }
            Role::Rule => false,
            _ if frame(line) => false,
            _ if markup(&mut out, line, cut, keep, written) => out.len() > start,
            Role::Row => {
                out.truncate(start);
                // The names of the columns stay, also those that look like amounts.
                let names = roles.get(i + 1) == Some(&Role::Rule);
                row(
                    &mut out,
                    line,
                    if names { Keep::All } else { keep },
                    written,
                );
                out.len() > start
            }
            Role::Other => {
                out.truncate(start);
                // Marked text can go on behind a line break of its paragraph.
                let goes_on = |at: &usize| {
                    let below = lines.get(at + 1).filter(|below| !below.starts_with('<'));
                    lines[*at].ends_with("  ") && below.is_some() && roles[at + 1] == Role::Other
                };
                let more = match line.contains("**") {
                    true => (i..lines.len()).take_while(goes_on).count(),
                    false => 0,
                };
                next = i + 1 + more;
                let text = match more {
                    0 => Cow::Borrowed(*line),
                    _ => lines[i..next].join("\n").into(),
                };
                inline(&mut out, &text, &[], written);
                true
            }
        };
        if kept {
            first = false;
        } else {
            out.truncate(end);
        }
    }
    out
}

/// Marks the lines of fenced code. None if a cut passage leaves the sides of a fence uncertain.
fn fences(lines: &[&str]) -> Option<Vec<bool>> {
    let mut open: Option<(u8, usize, bool)> = None;
    let mut code = Vec::with_capacity(lines.len());
    for line in lines {
        let line = line.trim();
        let mark = line.bytes().next().unwrap_or_default();
        let size = line.bytes().take_while(|b| *b == mark).count();
        let info = line.get(size..).unwrap_or_default().trim();
        let fence = matches!(mark, b'`' | b'~') && size >= 3 && !info.contains('`');
        code.push(fence || open.is_some());
        match open {
            _ if !fence => {}
            None => open = Some((mark, size, !info.is_empty())),
            Some((m, n, _)) if m == mark && size >= n && info.is_empty() => open = None,
            // A language cannot follow a bare opening fence, so that one closed earlier code.
            Some((_, _, false)) if !info.is_empty() => return None,
            Some(_) => {}
        }
    }
    (!matches!(open, Some((_, _, false)))).then_some(code)
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Other,
    Code,
    Row,
    Rule,
}

/// The unescaped pipes of one line.
#[derive(Clone, Copy, Default)]
struct Pipes {
    count: usize,
    head: bool,
    tail: bool,
    spaced: bool,
    rule: bool,
}

impl Pipes {
    fn new(line: &str, written: Written) -> Self {
        let line = line.trim();
        let bytes = line.as_bytes();
        let blank = |at: Option<usize>| {
            at.and_then(|i| bytes.get(i))
                .is_none_or(|b| matches!(b, b' ' | b'\t'))
        };
        let mut p = Self {
            spaced: true,
            ..Self::default()
        };
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' if written.takes(bytes.get(i + 1)) => i += 1,
                b'|' => {
                    p.count += 1;
                    p.head |= i == 0;
                    p.tail = i + 1 == bytes.len();
                    p.spaced &= blank(i.checked_sub(1)) && blank(Some(i + 1));
                }
                _ => {}
            }
            i += 1;
        }
        p.rule = p.count > 0
            && line.contains("---")
            && bytes
                .iter()
                .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'));
        p
    }
    /// `| a |`, the way DocTwill writes a row. `|x|` and `a || b` are not rows.
    fn framed(&self) -> bool {
        self.head && self.tail && self.count > 1 && self.spaced
    }
    /// Supplies the edge of a row that lies outside the passage.
    fn complete(&mut self) {
        self.count += usize::from(self.head != self.tail);
        self.head |= self.tail;
        self.tail = self.head;
    }
}

/// Finds table rows in one pass. A rule row proves the header above it and the rows below it.
/// Without one, the first row has to be framed and hold two cells. A table lasts until a line
/// without a pipe, or without the leading pipe that its other rows have.
fn tables(lines: &[&str], code: &[bool], written: Written) -> Vec<Role> {
    let mut roles: Vec<Role> = code
        .iter()
        .map(|code| match code {
            true => Role::Code,
            false => Role::Other,
        })
        .collect();
    let mut pipes: Vec<Pipes> = lines
        .iter()
        .zip(code)
        .map(|(line, code)| match code {
            true => Pipes::default(),
            false => Pipes::new(line, written),
        })
        .collect();
    // A passage can begin or end inside a row. The next line then starts a row or is blank,
    // unlike a shell pipeline that goes on after `cat a | grep b |`.
    let last = lines.len() - 1;
    if last > 0 {
        let blank = |i: usize| lines[i].trim().is_empty();
        if pipes[0].tail && (pipes[1].head || blank(1)) {
            pipes[0].complete();
        }
        if pipes[last].head && (pipes[last - 1].tail || blank(last - 1)) {
            pipes[last].complete();
        }
    }
    let mut inside = false;
    let mut edged = true;
    let mut ruled = false;
    for (i, &p) in pipes.iter().enumerate() {
        let below = pipes.get(i + 1).copied().unwrap_or_default();
        inside &= p.count > 0 && (p.head || !edged);
        if p.rule || below.rule && p.count > 0 {
            edged = if p.rule { p.head } else { below.head };
            ruled = true;
        } else if !inside {
            let alone = below.count == 0 && (i == 0 || pipes[i - 1].count == 0);
            if !p.framed() || p.count < 3 || alone && comparison(lines[i]) {
                continue;
            }
            (edged, ruled) = (true, false);
        }
        if !inside {
            // A title in a single cell can stand above the header.
            let above = |i: &usize| roles[*i] == Role::Other && pipes[*i].framed();
            let top = (0..i).rev().take_while(above).last().unwrap_or(i);
            roles[top..i].fill(Role::Row);
            inside = true;
        }
        if p.rule {
            roles[i] = Role::Rule;
        } else if p.spaced || ruled {
            roles[i] = Role::Row;
        }
    }
    roles
}

/// `| x | + | y |` on its own is an equation about magnitudes.
fn comparison(line: &str) -> bool {
    line.split('|').any(|cell| {
        let cell = cell.trim();
        !cell.is_empty() && cell.chars().all(|c| "+=<>≤≥≠≈×÷*/^±∓∝≡".contains(c))
    })
}

/// How a text writes the cells of a table.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Written {
    /// As Markdown needs them: the rendered document, and the lines of a text file.
    Markdown,
    /// As the file has them, with a backslash before a bar alone: the text of a passage.
    Plain,
}

impl Written {
    /// Whether a backslash makes the sign after it text.
    fn takes(self, next: Option<&u8>) -> bool {
        self == Self::Markdown || next == Some(&b'|')
    }

    fn escapes(self) -> Escapes {
        match self {
            Self::Markdown => CELL,
            Self::Plain => &[("\\|", "|"), ("<br>", " ")],
        }
    }
}

type Escapes = &'static [(&'static str, &'static str)];
const CELL: &[(&str, &str); 14] = &[
    ("\\\\", "\\"),
    ("\\|", "|"),
    ("\\*", "*"),
    ("\\_", "_"),
    ("\\`", "`"),
    ("\\~", "~"),
    ("\\[", "["),
    ("\\]", "]"),
    ("\\<", "<"),
    ("\\&", "&"),
    ("&lt;", "<"),
    ("&gt;", ">"),
    ("&amp;", "&"),
    ("<br>", " "),
];
const HTML: Escapes = &[("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&"), ("<br>", " ")];

/// What stands between the pipes of a row. The first and the last are empty in a framed one.
fn cells(line: &str, written: Written) -> impl Iterator<Item = &str> {
    let mut rest = Some(line);
    std::iter::from_fn(move || {
        let text = rest?;
        let mut escaped = false;
        let pipe = text.bytes().position(|b| {
            let pipe = b == b'|' && !escaped;
            escaped = b == b'\\' && !(escaped && written == Written::Markdown);
            pipe
        });
        rest = pipe.map(|at| &text[at + 1..]);
        Some(pipe.map_or(text, |at| &text[..at]))
    })
}

/// Appends the filled cells of a line already known to belong to a table.
fn row(out: &mut String, line: &str, keep: Keep, written: Written) {
    let start = out.len();
    let first = usize::from(line.trim_start().starts_with('|'));
    for (column, text) in cells(line, written).enumerate() {
        let keep = match keep {
            Keep::Words if column == first => Keep::Key,
            keep => keep,
        };
        cell(out, start, text, written.escapes(), keep, written);
    }
}

/// Appends one cell of a Markdown row to the others of its row.
pub(super) fn field(out: &mut String, text: &str, first: bool) {
    let keep = if first { Keep::Key } else { Keep::Words };
    cell(out, 0, text, CELL, keep, Written::Markdown);
}

/// A cell of a Markdown row without its escapes.
pub(super) fn plain(text: &str) -> String {
    let mut out = String::new();
    unescape(&mut out, 0, text.trim(), CELL);
    out.truncate(out.trim_end_matches(' ').len());
    out
}

/// The same with the line breaks of the cell.
pub(super) fn plain_lines(text: &str) -> String {
    let mut out = String::new();
    let mut lines = *CELL;
    lines[CELL.len() - 1] = ("<br>", "\n");
    unescape(&mut out, 0, text.trim(), &lines);
    out.truncate(out.trim_end_matches([' ', '\n']).len());
    out
}

/// A text as a cell of a Markdown row, with the tags of raised and lowered text. No reader of Markdown
/// gets it: `plain` and `plain_rows` undo the rest.
pub(super) fn escape(text: &str) -> String {
    let text = scripts::untagged(text);
    let text = text.replace('\\', "\\\\").replace('|', "\\|");
    let text = text.replace('&', "\\&").replace('<', "\\<");
    scripts::tagged(&text).into_owned()
}

/// A line of prose in a passage.
pub(super) fn line(text: &str) -> String {
    let mut out = String::new();
    inline(&mut out, text, &[], Written::Plain);
    out
}

/// Appends a cell, and tells whether it is filled. The sign that a merged cell covers it is no text.
fn cell(
    out: &mut String,
    start: usize,
    text: &str,
    escapes: Escapes,
    keep: Keep,
    written: Written,
) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return false;
    }
    // HTML uses row and column spans for covered cells. An arrow in
    // such a cell belongs to the document, even on a line of its own.
    let keep = if is_covered(text) {
        if escapes != HTML {
            return false;
        }
        Keep::All
    } else {
        keep
    };
    let end = out.len();
    if end > start {
        out.push_str(GAP);
    }
    let at = out.len();
    inline(out, text, escapes, written);
    if keep != Keep::All && is_amount(&out[at..], keep == Keep::Key) {
        out.truncate(end);
    }
    true
}

/// The lines around DocTwill's own merged tables. They hold no cell.
fn frame(line: &str) -> bool {
    matches!(
        line.trim(),
        "<table>"
            | "</table>"
            | "<tr></tr>"
            | "<table border=\"1\" style=\"border-collapse: collapse; width: 100%;\">"
    ) || line.starts_with("<!-- Merged: R") && line.trim_end().ends_with(" -->")
}

/// The writer puts links inside HTML cells. Remove just their wrappers before
/// reading the row so labels, including scripts and line breaks, stay in one cell.
/// A malformed link, or one crossing a cell boundary, is not our markup.
fn link_labels(mut row: &str) -> Option<String> {
    let mut out = String::with_capacity(row.len());
    let mut inside = false;
    while row.contains(plain::ANCHOR) {
        let (before, _, label, after) = plain::html_link(row)?;
        for (i, _) in before.match_indices('<') {
            let tag = &before[i..];
            if tag.starts_with("<td") || tag.starts_with("<th") {
                inside = true;
            } else if tag.starts_with("</td>") || tag.starts_with("</th>") {
                inside = false;
            }
        }
        if !inside || label.trim().is_empty() {
            return None;
        }
        if label.match_indices('<').any(|(i, _)| {
            let rest = &label[i..];
            rest.as_bytes()
                .get(1)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/')
                && !INSIDE.iter().any(|tag| rest.starts_with(tag))
        }) {
            return None;
        }
        out.push_str(before);
        out.push_str(label);
        row = after;
    }
    out.push_str(row);
    Some(out)
}

/// Appends the cells of one `<tr>` line, which can lack its start or end where `cut` allows it.
/// Returns false for any other markup. Cell text is escaped, so a `<` before a letter or a slash
/// can only belong to a tag of the table or to one [`INSIDE`] a cell. A row whose cells are all left
/// out adds nothing.
fn markup(
    out: &mut String,
    line: &str,
    (first, last): (bool, bool),
    keep: Keep,
    written: Written,
) -> bool {
    let line = line.trim();
    let head = line.starts_with("<tr><t");
    let tail = line.ends_with("</tr>")
        && (head
            || line.contains("<td")
            || line.contains("<th")
            || line.ends_with("</td></tr>")
            || line.ends_with("</th></tr>"));
    let inner = || line.contains("</td><td") || line.contains("</th><t");
    if !(head || first) || !(tail || last) || !(head || tail || inner()) {
        return false;
    }
    let labels;
    let line = if line.contains(plain::ANCHOR) {
        let Some(text) = link_labels(line) else {
            return false;
        };
        labels = text;
        &labels
    } else {
        line
    };
    let start = out.len();
    let keep = |filled: bool| match keep {
        Keep::Words if line.starts_with("<tr><th") => Keep::All,
        Keep::Words if head && !filled => Keep::Key,
        keep => keep,
    };
    let mut filled = false;
    let mut at = 0;
    let mut from = 0;
    while let Some(open) = line[at..].find('<').map(|i| at + i) {
        let after = line.as_bytes().get(open + 1);
        if after.is_some_and(|b| !b.is_ascii_alphabetic() && *b != b'/') {
            // `p < 0.05`
            at = open + 1;
            continue;
        }
        let Some(close) = line[open..].find('>').map(|i| open + i + 1) else {
            // The end of the passage cuts this tag.
            cell(out, start, &line[from..open], HTML, keep(filled), written);
            return last;
        };
        if !INSIDE.contains(&&line[open..close]) {
            if !tag(&line[open + 1..close - 1]) {
                return false;
            }
            let mut text = &line[from..open];
            if from == 0
                && let Some((cut, rest)) = text.split_once('>')
                && ends_tag(cut)
            {
                // The passage begins inside a tag.
                text = rest;
            }
            filled |= cell(out, start, text, HTML, keep(filled), written);
            from = close;
        }
        at = close;
    }
    // A complete empty row is still a row. Sending it back to the
    // prose reader would make its cell tags into search terms.
    filled |= cell(out, start, &line[from..], HTML, keep(filled), written);
    filled || head && tail
}

/// The tags of the text of a cell.
const INSIDE: [&str; 5] = ["<br>", "<sup>", "</sup>", "<sub>", "</sub>"];

/// Whether a text before a `>` can be what a cut leaves of a tag: `d`, `/td`, `colspan="3"`.
fn ends_tag(text: &str) -> bool {
    let spans = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b" =\"".contains(&b);
    let name = text.strip_prefix('/').unwrap_or(text);
    matches!(
        name,
        "d" | "h" | "r" | "td" | "th" | "tr" | "br" | "sup" | "sub"
    ) || text.ends_with('"') && text.bytes().all(spans)
}

fn tag(name: &str) -> bool {
    let cell = name.strip_prefix("td").or(name.strip_prefix("th"));
    matches!(name, "tr" | "/tr" | "/td" | "/th")
        || cell.is_some_and(|spans| {
            spans.split_terminator('"').enumerate().all(|(i, part)| {
                if i % 2 == 0 {
                    matches!(part, " rowspan=" | " colspan=")
                } else {
                    !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
                }
            })
        })
}

/// Stands for a star of the file beside a mark of ours, which has a backslash in a passage: `**4\***`.
const STAR: char = '\u{fdd8}';

/// Copies one line or cell without paired strong marks. Text in backticks stays as it is.
fn inline(out: &mut String, text: &str, escapes: Escapes, written: Written) {
    let normalized;
    let text = if text.contains('μ') {
        normalized = outside_code(text, micro_units);
        &*normalized
    } else {
        text
    };
    if written == Written::Plain && text.contains("\\*") {
        let mut words = String::with_capacity(text.len());
        unmarked(&mut words, &outside_code(text, starred), escapes);
        return out.push_str(&words.replace(STAR, "*"));
    }
    unmarked(out, text, escapes);
}

/// Normalize only the micro prefix of a complete unit symbol. Greek text,
/// identifiers and code stay intact. The original is still used for citation.
fn micro_units(text: &str) -> Cow<'_, str> {
    const UNITS: &[&str] = &[
        "m", "g", "s", "l", "L", "A", "F", "mol", "Hz", "Ω", "V", "W", "J", "N", "Pa", "C", "T",
        "H", "S", "Bq", "Gy", "Sv", "kat", "K", "cd", "rad", "bar", "M",
    ];
    let mut out = String::new();
    let mut done = 0;
    for (at, _) in text.match_indices('μ') {
        if text[..at].ends_with(|c: char| c.is_alphabetic() || c == '_') {
            continue;
        }
        let rest = &text[at + 'μ'.len_utf8()..];
        let symbol = rest
            .split(|c: char| !c.is_alphabetic() && c != '_')
            .next()
            .unwrap_or_default();
        if UNITS.contains(&symbol) {
            out.push_str(&text[done..at]);
            out.push('µ');
            done = at + 'μ'.len_utf8();
        }
    }
    if done == 0 {
        text.into()
    } else {
        out.push_str(&text[done..]);
        out.into()
    }
}

/// The text with [`STAR`] for each star with a backslash in a row that has others without one: only there
/// does a passage need the backslash.
fn starred(text: &str) -> Cow<'_, str> {
    let mut out = String::new();
    // Everything before `done` is written.
    let (mut done, mut at) = (0, 0);
    while let Some(next) = text[at..].find("\\*").map(|next| at + next) {
        let begin = at + text[at..next].trim_end_matches('*').len();
        let mut row = String::new();
        at = begin;
        while let Some((sign, star)) = [("\\*", STAR), ("*", '*')]
            .into_iter()
            .find(|(sign, _)| text[at..].starts_with(sign))
        {
            row.push(star);
            at += sign.len();
        }
        if row.contains('*') {
            let ends = [row.trim_start_matches('*'), row.trim_end_matches('*')];
            let typed = row.trim_matches('*');
            // Nothing else is marked in `Name**\***`.
            let alone = ends[0].len() == ends[1].len() && typed.chars().all(|c| c == STAR);
            out.push_str(&text[done..begin]);
            out.push_str(if alone { typed } else { &row });
            done = at;
        }
    }
    match done {
        0 => text.into(),
        _ => (out + &text[done..]).into(),
    }
}

fn unmarked(out: &mut String, text: &str, escapes: Escapes) {
    // Most cells have none of the signs that mean something, and stay as they are.
    let sign = |b: &u8| matches!(b, b'\\' | b'`' | b'*' | b'&' | b'<');
    if !text.as_bytes().iter().any(sign) && !scripts::signed(text) {
        return out.push_str(text);
    }
    match scripted(text) {
        Cow::Borrowed(text) => marked(out, text, escapes),
        Cow::Owned(text) => {
            let mut words = String::with_capacity(text.len());
            marked(&mut words, &text, escapes);
            out.push_str(&scripts::typed(&words));
        }
    }
}

/// The text with marks around its raised and lowered figures. In code a tag or sign is text.
fn scripted(text: &str) -> Cow<'_, str> {
    match text.contains("<su") || scripts::signed(text) {
        true => outside_code(text, scripts::raised),
        false => scripts::raised(text),
    }
}

/// The text with all but its code `edited`.
fn outside_code(text: &str, edited: fn(&str) -> Cow<'_, str>) -> Cow<'_, str> {
    if !text.contains('`') {
        return edited(text);
    }
    let ticks = Ticks::new(text);
    let mut out = String::with_capacity(text.len());
    // Everything before `done` is written.
    let (mut done, mut at) = (0, 0);
    while let Some((next, _)) = ticks.next(at) {
        let code;
        (at, code) = ticks.end(next);
        if code {
            out.push_str(&edited(&text[done..next]));
            out.push_str(&text[next..at]);
            done = at;
        }
    }
    out.push_str(&edited(&text[done..]));
    out.into()
}

/// The backticks of a text. Those that no others of their number follow open no code: people write
/// Oahu with one.
struct Ticks<'t> {
    text: &'t str,
    /// Where the last ones of each number stand, so that none looks through the rest in vain.
    last: HashMap<usize, usize>,
}

impl<'t> Ticks<'t> {
    fn new(text: &'t str) -> Self {
        let mut ticks = Self {
            text,
            last: HashMap::new(),
        };
        let mut end = 0;
        while let Some((at, size)) = ticks.next(end) {
            ticks.last.insert(size, at);
            end = at + size;
        }
        ticks
    }

    /// Where the next ones stand, and how many.
    fn next(&self, from: usize) -> Option<(usize, usize)> {
        let at = from + self.text[from..].find('`')?;
        let size = self.text[at..].bytes().take_while(|b| *b == b'`').count();
        Some((at, size))
    }

    /// The end of the code that the ones at `at` open, or their own end if they open none.
    fn end(&self, at: usize) -> (usize, bool) {
        let mut ticks = std::iter::successors(self.next(at), |(at, size)| self.next(at + size));
        let Some((_, size)) = ticks.next() else {
            return (at, false);
        };
        let closing = match self.last.get(&size) {
            Some(last) if *last > at => ticks.find(|(_, n)| *n == size),
            _ => None,
        };
        closing.map_or((at + size, false), |(at, size)| (at + size, true))
    }
}

/// A mark of strong text that is open.
struct Open {
    at: usize,
    stars: usize,
    /// Its place in the output, if it is written: text with code in it can still turn out to be strong.
    written: Option<usize>,
}

fn marked(out: &mut String, text: &str, escapes: Escapes) {
    let bytes = text.as_bytes();
    let run = |at: usize| {
        let same = |b: &&u8| **b == bytes[at];
        bytes[at..].iter().take_while(same).count()
    };
    let start = out.len();
    let mut open: Option<Open> = None;
    // The star of italic text that is open. It stays.
    let mut italic: Option<usize> = None;
    let mut ticks = None;
    // Everything before `done` is written. A pending opening mark holds back the rest.
    let mut done = 0;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'`' => {
                let (end, code) = ticks.get_or_insert_with(|| Ticks::new(text)).end(at);
                if code {
                    if let Some(open) = open.as_mut().filter(|open| open.written.is_none()) {
                        unescape(out, start, &text[done..open.at], escapes);
                        open.written = Some(out.len());
                        done = open.at;
                    }
                    unescape(out, start, &text[done..at], escapes);
                    out.push_str(&text[at..end]);
                    done = end;
                }
                at = end;
            }
            b'*' => {
                let size = run(at);
                let end = at + size;
                let before = text[..at].chars().next_back();
                let rest = &text[end..];
                // A line of a cell ends at `<br>`. The mark of a note is no index of a power: `2**3[0]`,
                // but `**Name**[^1]`.
                let line =
                    !escapes.is_empty() && rest.starts_with("<br>") || rest.starts_with("[^");
                let after = rest.chars().next().filter(|_| !line);
                let closing = |open: &Open| match (open.stars, size) {
                    // `*one, **two***` and `***one,** two*`
                    (3, 2) => true,
                    (2, 3) => italic.is_some(),
                    (stars, size) => stars == size,
                };
                match &open {
                    Some(mark)
                        if closing(mark)
                            && closes(before, after)
                            && text[mark.at + mark.stars..at].contains(char::is_alphanumeric) =>
                    {
                        // The third star of three is that of italic text.
                        let gone = mark.stars.min(size);
                        let stays = mark.stars - gone;
                        match mark.written {
                            Some(place) => out.replace_range(place + stays..place + mark.stars, ""),
                            None => {
                                unescape(out, start, &text[done..mark.at + stays], escapes);
                                done = mark.at + mark.stars;
                            }
                        }
                        unescape(out, start, &text[done..at], escapes);
                        done = at + gone;
                        if mark.stars != size {
                            italic = (mark.stars == 3).then_some(mark.at);
                        }
                        open = None;
                    }
                    _ if size == 1 => {
                        italic = match italic {
                            Some(_) if closes(before, after) => None,
                            None if opens(before, after) => Some(at),
                            open => open,
                        };
                    }
                    _ => {
                        open = (size < 4 && opens(before, after)).then_some(Open {
                            at,
                            stars: size,
                            written: None,
                        });
                    }
                }
                at = end;
            }
            _ => at += 1,
        }
    }
    unescape(out, start, &text[done..], escapes);
    if !escapes.is_empty() && !text.ends_with(' ') {
        // A line break at the end of a cell parts nothing.
        out.truncate(start + out[start..].trim_end_matches(' ').len());
    }
}

/// `2**3`, `f(x)**2`, `src/**/x` and `/**` are powers, paths and comments, not emphasis.
fn opens(before: Option<char>, after: Option<char>) -> bool {
    after.is_some_and(|c| !c.is_whitespace() && !"/*.,;:!?)]}=".contains(c))
        && before.is_none_or(|c| {
            ideograph(c) || !c.is_alphanumeric() && !")]}/\\*=+<&%@#$~^_.\"'`".contains(c)
        })
}

fn closes(before: Option<char>, after: Option<char>) -> bool {
    before.is_some_and(|c| !c.is_whitespace())
        && after.is_none_or(|c| {
            ideograph(c) || !c.is_alphanumeric() && !"([{/\\*=+<&@#$~^_\"'`".contains(c)
        })
}

/// Scripts written without spaces, where strong marks touch the next word.
fn ideograph(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

/// Writes a part of a cell, which begins at `start`, without its escapes.
fn unescape(out: &mut String, start: usize, mut text: &str, escapes: &[(&str, &str)]) {
    while !escapes.is_empty()
        && let Some(at) = text.find(['\\', '&', '<'])
    {
        out.push_str(&text[..at]);
        text = &text[at..];
        let (from, to) = escapes
            .iter()
            .find(|(from, _)| text.starts_with(from))
            .map_or((1, &text[..1]), |(from, to)| (from.len(), *to));
        if text.starts_with("<br>") && from > 1 {
            // However many lines of a cell are blank, two spaces would look like its end. A mark or code
            // can follow this part, so that the end of it is not yet that of the cell.
            while let Some(rest) = text.strip_prefix("<br>") {
                text = rest.trim_start_matches(' ');
            }
            if to == "\n" {
                out.truncate(start + out[start..].trim_end_matches(' ').len());
            }
            if out.len() > start && !out.ends_with([' ', '\n']) {
                out.push_str(to);
            }
            continue;
        }
        out.push_str(to);
        text = &text[from..];
    }
    out.push_str(text);
}

/// What an index reads for a passage that is still growing.
#[derive(Debug, Default)]
pub(super) struct Parts(Vec<Part>);

#[derive(Debug)]
enum Part {
    /// Adjacent prose is read together, since a Markdown table needs its rule row.
    Prose(Range<usize>),
    Ready(String),
}

impl Parts {
    /// Adds a range of the passage, with the words to index in its place if already known.
    pub fn push(&mut self, ready: Option<String>, range: Range<usize>) {
        match (ready, self.0.last_mut()) {
            (Some(value), _) => self.0.push(Part::Ready(value)),
            (None, Some(Part::Prose(text))) => text.end = range.end,
            (None, _) => self.0.push(Part::Prose(range)),
        }
    }

    /// Joins the parts below their heading path, or below the nearest heading where the path
    /// would take over half of the limit. The passage comes first: it is never cut for a
    /// heading, and one that says nothing gets none, as it would then answer for its section.
    pub fn finish(
        self,
        text: &str,
        headings: &[&str],
        max_chars: usize,
        written: Written,
    ) -> String {
        // The words of the parts, where only the `first` characters that take more room typed can be so.
        let read = |mut first: Option<usize>| {
            let mut out = String::new();
            for part in &self.0 {
                let part = match (part, &mut first) {
                    (Part::Prose(range), None) => prose(&text[range.clone()], written),
                    (Part::Prose(range), Some(first)) => {
                        let text = &text[range.clone()];
                        let here = *first;
                        *first = here.saturating_sub(scripts::costs(text));
                        let read = |text: &str| prose(text, written).into_owned();
                        scripts::partly(text, here, read).into()
                    }
                    (Part::Ready(value), _) => value.into(),
                };
                if !out.is_empty() && !part.is_empty() {
                    out.push('\n');
                }
                out.push_str(&part);
            }
            out
        };
        let fits = |text: &str| text.chars().count() <= max_chars;
        let mut out = read(None);
        if !fits(&out) {
            let some = |first| read(Some(first));
            out = scripts::fitted(scripts::costs(text), some, fits).unwrap_or_default();
        }
        if out.trim().is_empty() {
            return text.into();
        }
        let nearest = headings.len().saturating_sub(1);
        for path in [headings, &headings[nearest..]] {
            // Measured in bytes first, so a huge heading is not read again for each passage.
            if path.iter().map(|h| h.len()).sum::<usize>() > max_chars.saturating_mul(2) {
                continue;
            }
            let mut names: Vec<_> = path.iter().map(|h| prose(h, written)).collect();
            names.retain(|name| !name.is_empty());
            let Some(last) = names.last() else {
                continue;
            };
            // A passage that opens with its own heading shows it once.
            let body = match out.strip_prefix(&**last) {
                Some(rest) if rest.is_empty() || rest.starts_with('\n') => rest,
                _ => &format!("\n{out}"),
            };
            let path = names.join(" › ");
            let size = path.chars().count();
            if size <= max_chars / 2 && size + body.chars().count() <= max_chars {
                return path + body;
            }
        }
        out
    }
}

/// Column names, taken from the table itself rather than from its Markdown.
pub(super) fn labels<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for name in names {
        let name = scripts::typed_of(name);
        cell(&mut out, 0, &name, &[], Keep::All, Written::Markdown);
    }
    out.replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_beside_a_mark_of_ours_has_no_backslash_in_the_search_text() {
        for (text, wanted) in [
            (r"**Total 4\*** of 2007", "Total 4* of 2007"),
            (r"**\*Number of ships:** 2", "*Number of ships: 2"),
            (r"\*\***Pilgrimage** in May", "**Pilgrimage in May"),
            (r"**One**\* and **two\*\***", "One* and two**"),
            (r"*in favour of this\**", "*in favour of this**"),
            (r"*\* no list*", "** no list*"),
            (r"***\*Look:*** here", "*Look: here"),
            (
                r"Name**\*** and *\** or two***\*\****",
                "Name* and * or two**",
            ),
            (
                "**Gifts**[^1] and **two**[^b] or a**b[^c",
                "Gifts[^1] and two[^b] or a**b[^c",
            ),
            // Here the backslash is one of the file.
            (r"The sign \* and a**b", r"The sign \* and a**b"),
            (r"See \* there", r"See \* there"),
            (r"`a\**b` and **c**", r"`a\**b` and c"),
        ] {
            assert_eq!(plain_index_text(text), wanted, "{text}");
            // The lines of a text file are the author's own.
            let kept = index_text(text).matches('\\').count();
            assert_eq!(kept, text.matches('\\').count(), "{text}");
        }
        let rows = "| **Year\\*** | Load |\n| --- | --- |\n| **Mean\\*\\*** | 12 |";
        assert_eq!(plain_index_text(rows), "Year*  Load\nMean**");
        assert_eq!(plain_index_rows(rows), "Year*  Load\nMean**");
    }

    #[test]
    fn a_text_without_marks_is_copied_as_the_long_way_would() {
        let signs = ["a", "é", " ", "|", "*", "`", "\\", "<br>", "&amp;"];
        let mut texts = vec![String::new()];
        for from in 0..820 {
            // All texts of up to four of these signs.
            texts.extend(signs.map(|sign| format!("{}{sign}", texts[from])));
        }
        let lists: [Escapes; 4] = [&[], CELL, HTML, Written::Plain.escapes()];
        for text in texts {
            for escapes in lists {
                let (mut short, mut long) = (String::new(), String::new());
                inline(&mut short, &text, escapes, Written::Markdown);
                marked(&mut long, &text, escapes);
                assert_eq!(short, long, "{text:?}");
            }
        }
    }
}
