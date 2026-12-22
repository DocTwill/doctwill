//! Markdown for Office paragraphs, headings, lists and notes.
//!
//! The shared renderer escapes every character that is markup in some place,
//! repeats an address as its own link and starts new emphasis at every run. A
//! search for `[June 2013]`, `Contact: a@b.org` or `November 7th` then fails on
//! text a reader plainly sees. Markup is written here only where it changes
//! what a Markdown reader shows.
use super::{
    notes,
    numbering::{self, BULLET, CLOSE, OPEN},
};
use doctwill_core::{
    scripts::{self, Script},
    titles::{self, Named},
};
use office_oxide::{
    DocumentIR,
    ir::{
        Element, Heading, InlineContent, List, Note, Section, TextSpan, VerticalAlign,
        inline_to_text,
    },
};
use std::{
    collections::{HashMap, HashSet, VecDeque, hash_map::Entry},
    ops::Range,
};

/// Whether a character draws nothing and is neither the end of a line nor a tab.
fn is_control(c: char) -> bool {
    c.is_ascii_control() && !matches!(c, '\n' | '\t')
}

/// Take the control characters out of the text of a Word element. DOCX files can hold the end of a
/// line as it was typed, and DOC files the end of a column, the place of a page number and damaged
/// text. Word draws no sign for them, and many databases refuse a text with a NUL. The marks around
/// raised and lowered text of a diagram become the look of its letters.
pub(super) fn drop_controls(element: &mut Element) {
    let content = match element {
        Element::Paragraph(p) => &mut p.content,
        Element::Heading(h) => &mut h.content,
        Element::List(list) => return drop_controls_of_list(list),
        Element::Table(table) => {
            let cells = table.rows.iter_mut().flat_map(|row| &mut row.cells);
            return cells
                .flat_map(|cell| &mut cell.content)
                .for_each(drop_controls);
        }
        Element::Footnote(note) | Element::Endnote(note) => {
            return note.content.iter_mut().for_each(drop_controls);
        }
        _ => return,
    };
    // Nearly every text has none. Looking at each byte lets the compiler take many at a time.
    let control = |b: u8| b.is_ascii_control() & (b != b'\n') & (b != b'\t');
    let mut raised = false;
    for item in content.iter_mut() {
        // A mark begins with 0xEF.
        if let InlineContent::Text(span) = item
            && (span.text.bytes()).fold(false, |found, b| found | control(b) | (b == 0xef))
        {
            raised |= scripts::marked(&span.text);
            if !span.text.bytes().any(control) {
                continue;
            }
            let text = span.text.replace("\r\n", "\n");
            let lines = text.split(['\r', '\u{b}', '\u{c}', '\u{e}']);
            let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
            let mut drawn = String::with_capacity(text.len());
            // Two words that only a control character parts stay two words.
            for (i, part) in lines.join("\n").split(is_control).enumerate() {
                let word = char::is_alphanumeric;
                if i > 0 && drawn.ends_with(word) && part.starts_with(word) {
                    drawn.push(' ');
                }
                drawn.push_str(part);
            }
            span.text = drawn;
        }
    }
    if raised {
        let items = std::mem::take(content).into_iter();
        content.extend(items.flat_map(|item| match item {
            InlineContent::Text(span) => scripted(span),
            item => vec![item],
        }));
    }
}

fn drop_controls_of_list(list: &mut List) {
    for item in &mut list.items {
        item.content.iter_mut().for_each(drop_controls);
        if let Some(nested) = &mut item.nested {
            drop_controls_of_list(nested);
        }
    }
}

/// The text of a span with marks around raised and lowered letters, each piece as a span of its own.
pub(crate) fn scripted(mut span: TextSpan) -> Vec<InlineContent> {
    let text = std::mem::take(&mut span.text);
    let spans = scripts::parts(&text).map(|(script, text)| TextSpan {
        text: text.into(),
        vertical_align: script.map(|script| match script {
            Script::Raised => VerticalAlign::Superscript,
            Script::Lowered => VerticalAlign::Subscript,
        }),
        ..span.clone()
    });
    spans.map(InlineContent::Text).collect()
}

/// A longer row of letters is not a word that emphasis could cut in two.
const WORD: usize = 64;

/// Renders the blocks of one document in their order.
pub(super) struct Writer {
    /// Word prints the number of an empty entry. PowerPoint shows no bullet
    /// for an empty paragraph and does not count it.
    counts_blanks: bool,
    /// The marks that the document shows for its foot and endnotes, by id.
    shown: notes::Marks,
    /// Numbers of notes without such a mark. As in Word, the text that refers
    /// to a note sets its number.
    notes: [HashMap<u32, u32>; 2],
    /// The label of each note in the Markdown, how often each mark was given,
    /// and every label given.
    labels: HashMap<(bool, u32), String>,
    given: HashMap<String, u32>,
    taken: HashSet<String>,
    /// Footnotes and comments whose text no block has referred to yet, by whether
    /// it is a comment and its id, and the references met since the last `called`.
    aside: HashMap<(bool, u32), Note>,
    calls: VecDeque<(bool, u32)>,
    pub(super) chunks: super::altchunk::Chunks,
}

impl Writer {
    pub(super) fn new(counts_blanks: bool, shown: notes::Marks) -> Self {
        Self {
            counts_blanks,
            shown,
            notes: Default::default(),
            labels: HashMap::new(),
            given: HashMap::new(),
            taken: HashSet::new(),
            aside: HashMap::new(),
            calls: VecDeque::new(),
            chunks: super::altchunk::Chunks::default(),
        }
    }

    /// Take the footnotes and comments out of `elements`, the end of the document,
    /// where the shared reader collects them. Word shows a footnote on the page of
    /// its mark and a comment beside the words it is about, so each comes back from
    /// `called` after the block that refers to it. An empty note keeps the place of
    /// one that nothing refers to. Endnotes stay where Word prints them, at the end.
    pub(super) fn set_aside(&mut self, elements: &mut [Element]) {
        for element in elements {
            let (comment, note) = match element {
                Element::Footnote(note) => (false, note),
                Element::Endnote(note) if is_comment(note) => (true, note),
                _ => continue,
            };
            // Of two notes with one id the later stays in its place.
            if let Entry::Vacant(place) = self.aside.entry((comment, note.id)) {
                let content = std::mem::take(&mut note.content);
                place.insert(Note {
                    content,
                    ..note.clone()
                });
            }
        }
    }

    /// Whether some footnote or comment still waits for its reference.
    pub(super) fn waits(&self) -> bool {
        !self.aside.is_empty()
    }

    /// The next footnote or comment that the text written so far refers to.
    pub(super) fn called(&mut self) -> Option<Element> {
        while let Some(key) = self.calls.pop_front() {
            if let Some(note) = self.aside.remove(&key) {
                return Some(match key.0 {
                    true => Element::Endnote(note),
                    false => Element::Footnote(note),
                });
            }
        }
        None
    }

    fn call(&mut self, comment: bool, id: u32) {
        if self.waits() {
            self.calls.push_back((comment, id));
        }
    }

    /// The label of a note: the mark that the document shows for it, or 1, 2
    /// for footnotes and i, ii for endnotes. Two notes can show the same mark,
    /// such as when numbers restart in each section. The later one has the
    /// mark with a count, `1-2`.
    fn mark(&mut self, endnote: bool, id: u32) -> String {
        if let Some(label) = self.labels.get(&(endnote, id)) {
            return format!("[^{label}]");
        }
        let shown = self.shown.shown[usize::from(endnote)].get(&id);
        // A label ends at a bracket and holds no space.
        let shown =
            shown.map(|mark| mark.replace(|c: char| c.is_whitespace() || "[]^".contains(c), ""));
        let mark = shown.filter(|mark| !mark.is_empty()).unwrap_or_else(|| {
            let notes = &mut self.notes[usize::from(endnote)];
            let next = notes.len() as u32 + 1;
            let number = *notes.entry(id).or_insert(next);
            numbering::number(number, if endnote { "lowerRoman" } else { "decimal" })
        });
        let count = self.given.entry(mark.clone()).or_insert(0);
        let mut label = mark.clone();
        loop {
            *count += 1;
            if *count > 1 {
                label = format!("{mark}-{count}");
            }
            if self.taken.insert(label.clone()) {
                break;
            }
        }
        self.labels.insert((endnote, id), label.clone());
        format!("[^{label}]")
    }

    /// Write the marks of notes into the text of a table cell. Like automatic
    /// numbers they are shown, but they are not part of its value.
    pub(super) fn cite(&mut self, content: &mut [Element]) {
        for element in content {
            let text = match element {
                Element::Paragraph(p) => &mut p.content,
                Element::Heading(h) => &mut h.content,
                Element::List(list) => {
                    self.cite_list(list);
                    continue;
                }
                _ => continue,
            };
            for item in text {
                let mark = match item {
                    InlineContent::FootnoteRef(r) => {
                        self.call(false, r.note_id);
                        self.mark(false, r.note_id)
                    }
                    InlineContent::EndnoteRef(r) => self.mark(true, r.note_id),
                    InlineContent::CommentRef(r) => {
                        self.call(true, r.comment_id);
                        continue;
                    }
                    _ => continue,
                };
                *item = InlineContent::Text(TextSpan::plain(format!("{OPEN}{mark}{CLOSE}")));
            }
        }
    }

    fn cite_list(&mut self, list: &mut List) {
        for item in &mut list.items {
            self.cite(&mut item.content);
            if let Some(nested) = &mut item.nested {
                self.cite_list(nested);
            }
        }
    }

    /// Render one block. Other elements keep the shared renderer's form.
    pub(super) fn markdown(&mut self, item: &mut Element) -> String {
        match item {
            Element::Paragraph(p) => {
                let label = label(&mut p.content).unwrap_or_default();
                label + &write(&self.pieces(&p.content))
            }
            Element::Heading(h) => {
                let label = label(&mut h.content).unwrap_or_default();
                let text = one_line(&write(&even(self.pieces(&h.content))));
                if text.is_empty() {
                    return text;
                }
                format!("{} {label}{text}", "#".repeat(h.clamped_level() as usize))
            }
            Element::List(list) => {
                let alone = list.items.len() == 1 && list.items[0].nested.is_none();
                let mut lines = Vec::new();
                // What the text before the list refers to belongs to no item.
                let before = std::mem::take(&mut self.calls);
                self.items(list, "", alone, &mut lines);
                let left = std::mem::replace(&mut self.calls, before);
                self.calls.extend(left);
                lines.join("\n")
            }
            Element::Footnote(note) => self.note(note, false),
            Element::Endnote(note) => self.note(note, true),
            _ => {
                let section = Section {
                    elements: vec![std::mem::replace(item, Element::PageBreak)],
                    ..Default::default()
                };
                let ir = DocumentIR {
                    sections: vec![section],
                    ..Default::default()
                };
                ir.to_markdown().replace([OPEN, CLOSE], "")
            }
        }
    }

    /// A number such as `3.` is also a Markdown marker. Any other label stays
    /// text behind a bullet, or stands `alone` like a caption or an article.
    fn items(&mut self, list: &mut List, indent: &str, alone: bool, lines: &mut Vec<String>) {
        let mut number = list.start_number.filter(|_| list.ordered).unwrap_or(1);
        let delimiter = list.ordered_delimiter();
        for item in &mut list.items {
            let label = match item.content.first_mut() {
                Some(Element::Paragraph(p)) => label(&mut p.content),
                _ => None,
            };
            let content = item.content.iter_mut().map(|e| self.markdown(e));
            let content: Vec<_> = content.filter(|text| !text.trim().is_empty()).collect();
            let blank = content.is_empty();
            let (marker, width, counted) = match label {
                Some(label) if label == BULLET => (label, 2, false),
                Some(label) if is_marker(&label) => {
                    let marker = format!("{} ", label.trim_end());
                    let width = marker.len();
                    (marker, width, true)
                }
                Some(label) if alone || label.is_empty() => {
                    let counted = !label.is_empty();
                    (label, 0, counted)
                }
                Some(label) => (format!("- {label}"), 2, !label.is_empty()),
                None if list.ordered => {
                    let marker = format!("{number}{delimiter} ");
                    let width = marker.len();
                    (marker, width, self.counts_blanks)
                }
                None => ("- ".into(), 2, false),
            };
            let mut inner = indent.to_owned();
            if !blank || counted {
                let line = format!("{indent}{marker}{}", content.join(" "));
                lines.push(line.trim_end().to_owned());
                inner.extend(std::iter::repeat_n(' ', width));
                number = number.saturating_add(1);
            }
            // A list can run over many pages, so a note stands below its item.
            while !alone && let Some(mut note) = self.called() {
                let note = self.markdown(&mut note);
                let filled = note.lines().filter(|line| !line.trim().is_empty());
                lines.extend(filled.map(|line| format!("{inner}{line}")));
            }
            if let Some(nested) = &mut item.nested {
                self.items(nested, &inner, false, lines);
            }
        }
    }

    fn note(&mut self, note: &mut Note, endnote: bool) -> String {
        let comment = endnote && is_comment(note);
        if note.content.is_empty()
            && endnote == comment
            && let Some(waiting) = self.aside.remove(&(comment, note.id))
        {
            note.content = waiting.content;
        }
        let body = note.content.iter_mut().map(|e| self.markdown(e));
        let body: Vec<_> = body.filter(|text| !text.trim().is_empty()).collect();
        if body.is_empty() {
            return String::new();
        }
        let Some(kind) = note.marker.as_deref() else {
            return self::note(&self.mark(endnote, note.id), &body.join("\n\n"));
        };
        let body = body.join("\n\n");
        // A comment says who made it. Other notes of this form carry only the
        // name of their kind.
        if note.author.is_none() && !kind.starts_with("Comment") {
            return body;
        }
        if kind.eq_ignore_ascii_case("comment") || kind.starts_with("Comment (") {
            return format!(
                "{} {body}",
                comment_marker(note.author.as_deref().unwrap_or_default())
            );
        }
        format!("{} {body}", note_marker(kind))
    }

    fn pieces(&mut self, content: &[InlineContent]) -> Vec<Piece> {
        let mut pieces = Vec::new();
        for item in content {
            let text = match item {
                InlineContent::Text(span) => {
                    push(&mut pieces, Style::of(span), &span.text);
                    continue;
                }
                InlineContent::LineBreak => "  \n".to_owned(),
                InlineContent::FootnoteRef(r) => {
                    self.call(false, r.note_id);
                    self.mark(false, r.note_id)
                }
                InlineContent::EndnoteRef(r) => self.mark(true, r.note_id),
                InlineContent::CommentRef(r) => {
                    self.call(true, r.comment_id);
                    continue;
                }
                _ => continue,
            };
            pieces.push(Piece {
                style: Style::default(),
                text,
                fixed: true,
            });
        }
        let mut pieces = whole_words(ordinals(pieces));
        pieces.retain(|piece| !piece.text.is_empty());
        pieces
    }
}

/// The shared reader gives a comment as an endnote with this label.
pub(super) fn is_comment(note: &Note) -> bool {
    note.marker
        .as_deref()
        .is_some_and(|label| label == "Comment" || label.starts_with("Comment ("))
}

/// Paragraphs of a longer row in the style of a title are text in large type, such as a form.
const TITLES: usize = 4;

/// Make headings of the paragraphs in the style that Word keeps for the title of a document. The
/// style states no outline level, as a table of contents leaves the title out, so the shared
/// reader gives plain text. Word stores its name in English, whatever the language of the user.
pub(super) fn entitle(elements: &mut [Element]) {
    let mut row = Vec::new();
    for at in 0..=elements.len() {
        match elements.get_mut(at) {
            Some(Element::Paragraph(p)) => {
                let name = p.style.as_deref().unwrap_or_default();
                let title = name.eq_ignore_ascii_case("title");
                if title || !row.is_empty() {
                    let blank = inline_to_text(&p.content).trim().is_empty();
                    if title && !blank {
                        row.push(at);
                    }
                    if title || blank {
                        continue;
                    }
                }
            }
            Some(Element::TextBox(frame)) => entitle(&mut frame.content),
            _ => {}
        }
        let titles = std::mem::take(&mut row);
        if titles.len() > TITLES {
            continue;
        }
        for title in titles {
            if let Element::Paragraph(p) = &mut elements[title] {
                elements[title] = Element::Heading(Heading {
                    level: 1,
                    content: std::mem::take(&mut p.content),
                    page_break_before: p.page_break_before,
                    ..Default::default()
                });
            }
        }
    }
}

/// Whether a paragraph names a table or a picture, where its style says so. Word has a style for
/// captions, in any language, and one for the entries of a list of figures, which repeat them.
pub(super) fn captions(element: &Element) -> Option<bool> {
    let Element::Paragraph(p) = element else {
        return None;
    };
    let style = p.style.as_deref()?;
    if style.eq_ignore_ascii_case("caption") {
        return Some(true);
    }
    (style.eq_ignore_ascii_case("table of figures")).then_some(false)
}

/// Whether a paragraph with this text names a table, a figure or the like.
pub(super) fn is_caption(text: &str) -> bool {
    titles::title(text).is_some_and(|(named, _)| named != Named::Text)
}

/// After which blocks a note has to wait: a caption, its table or picture, a short
/// line between them and the blank lines stay together. A caption between two tables
/// names the one below it. The shared reader puts a picture behind its own paragraph.
pub(super) fn holds(elements: &[Element]) -> Vec<bool> {
    #[derive(Clone, Copy, PartialEq)]
    enum Part {
        Caption,
        Shown,
        Line,
        Other,
    }
    let mut holds = vec![false; elements.len()];
    let parts: Vec<_> = (elements.iter().enumerate())
        .filter_map(|(at, element)| {
            let part = match element {
                Element::Table(_) | Element::Image(_) => Part::Shown,
                Element::Paragraph(p) => {
                    let text = inline_to_text(&p.content).replace([OPEN, CLOSE], "");
                    let text = text.trim();
                    if text.is_empty() {
                        holds[at] = matches!(elements.get(at + 1), Some(Element::Image(_)));
                        return None;
                    }
                    if captions(element).unwrap_or_else(|| is_caption(text)) {
                        Part::Caption
                    } else if titles::is_line(text) {
                        Part::Line
                    } else {
                        Part::Other
                    }
                }
                Element::PageBreak | Element::ColumnBreak => return None,
                _ => Part::Other,
            };
            Some((at, part))
        })
        .collect();
    let part = |i: usize| parts.get(i).map(|(_, part)| *part);
    let shows = |i: usize| part(i) == Some(Part::Shown);
    // Whether the caption at this place names what stands below it.
    let below = |i: usize| shows(i + 1) || part(i + 1) == Some(Part::Line) && shows(i + 2);
    for (i, pair) in parts.windows(2).enumerate() {
        let together = match (pair[0].1, pair[1].1) {
            (Part::Caption, Part::Shown) => true,
            (Part::Caption, Part::Line) => below(i),
            (Part::Line, Part::Shown) => i > 0 && part(i - 1) == Some(Part::Caption),
            (Part::Shown, Part::Caption) => !below(i + 1),
            _ => false,
        };
        if together {
            holds[pair[0].0..pair[1].0].fill(true);
        }
    }
    holds
}

/// Put the marks of `scripts` around the raised and lowered text of a table cell. The writer of the
/// table makes tags of them, and the plain form for the value of the cell.
pub(super) fn mark_scripts(elements: &mut [Element]) {
    for element in elements {
        let content = match element {
            Element::Paragraph(p) => &mut p.content,
            Element::Heading(h) => &mut h.content,
            Element::List(list) => {
                mark_list(list);
                continue;
            }
            Element::TextBox(frame) => {
                mark_scripts(&mut frame.content);
                continue;
            }
            _ => continue,
        };
        for item in content {
            if let InlineContent::Text(span) = item
                && let Some(script) = script(span)
                && !span.text.trim().is_empty()
            {
                span.text = script.mark(&span.text);
            }
        }
    }
}

fn mark_list(list: &mut List) {
    for item in &mut list.items {
        mark_scripts(&mut item.content);
        if let Some(nested) = &mut item.nested {
            mark_list(nested);
        }
    }
}

fn script(span: &TextSpan) -> Option<Script> {
    match span.vertical_align {
        Some(VerticalAlign::Superscript) => Some(Script::Raised),
        Some(VerticalAlign::Subscript) => Some(Script::Lowered),
        _ => None,
    }
}

/// Whether any element inside a table cell carries an external hyperlink.
pub(super) fn has_cell_links(elements: &[Element]) -> bool {
    let mut open: Vec<&[Element]> = vec![elements];
    let mut lists: Vec<&List> = Vec::new();
    loop {
        if let Some(list) = lists.pop() {
            for item in &list.items {
                open.push(&item.content);
                lists.extend(&item.nested);
            }
            continue;
        }
        let Some(items) = open.pop() else {
            return false;
        };
        for element in items {
            let content = match element {
                Element::Paragraph(p) => &p.content,
                Element::Heading(h) => &h.content,
                Element::List(list) => {
                    lists.push(list);
                    continue;
                }
                Element::TextBox(frame) => {
                    open.push(&frame.content);
                    continue;
                }
                _ => continue,
            };
            if content.iter().any(|item| {
                matches!(
                    item,
                    InlineContent::Text(span)
                        if span.hyperlink.as_deref().and_then(target).is_some()
                )
            }) {
                return true;
            }
        }
    }
}

/// Format external hyperlinks in a table cell as `[label](url)`, preserving
/// leading/trailing whitespace and omitting redundant self-evident URLs.
pub(super) fn link_cells(elements: &mut [Element]) {
    for element in elements {
        match element {
            Element::Paragraph(p) => link_inlines(&mut p.content),
            Element::Heading(h) => link_inlines(&mut h.content),
            Element::List(list) => link_list(list),
            Element::TextBox(frame) => link_cells(&mut frame.content),
            _ => {}
        }
    }
}

fn link_list(list: &mut List) {
    for item in &mut list.items {
        link_cells(&mut item.content);
        if let Some(nested) = &mut item.nested {
            link_list(nested);
        }
    }
}

fn link_inlines(content: &mut Vec<InlineContent>) {
    let raw: String = content
        .iter()
        .filter_map(|item| match item {
            InlineContent::Text(span) => Some(span.text.as_str()),
            InlineContent::LineBreak => Some("\n"),
            _ => None,
        })
        .collect();
    let mut out = Vec::with_capacity(content.len());
    let mut at = 0usize;
    let mut items = std::mem::take(content).into_iter().peekable();
    while let Some(item) = items.next() {
        let InlineContent::Text(mut span) = item else {
            if matches!(item, InlineContent::LineBreak) {
                at += 1;
            }
            out.push(item);
            continue;
        };
        let Some(url) = span.hyperlink.as_deref().and_then(target) else {
            at += span.text.len();
            out.push(InlineContent::Text(span));
            continue;
        };
        let start = at;
        at += span.text.len();
        while let Some(InlineContent::Text(next)) = items.peek()
            && next.hyperlink.as_deref().and_then(target).as_deref() == Some(url.as_str())
        {
            if let Some(InlineContent::Text(next)) = items.next() {
                at += next.text.len();
                span.text.push_str(&next.text);
            }
        }
        let core = span.text.trim();
        if !core.is_empty() {
            let lead = span.text.len() - span.text.trim_start().len();
            let first = start + lead;
            let last = first + core.len();
            if !evident(&raw, first..last, &url) {
                let encoded = url
                    .replace('(', "%28")
                    .replace(')', "%29")
                    .replace(' ', "%20");
                let trailing = &span.text[lead + core.len()..];
                let leading = &span.text[..lead];
                span.text = format!("{leading}[{core}]({encoded}){trailing}");
            }
        }
        span.hyperlink = None;
        out.push(InlineContent::Text(span));
    }
    *content = out;
}

/// A note in Markdown. Deeper lines belong to it, also those of a table or a list.
pub(crate) fn note(mark: &str, body: &str) -> String {
    let mut text = format!("{mark}: ");
    for (at, line) in body.trim_start().split('\n').enumerate() {
        text.push_str(match at {
            0 => "",
            _ if line.trim().is_empty() => "\n",
            _ => "\n    ",
        });
        text.push_str(line);
    }
    text
}

/// RTF and Word render a comment with the same label and escapes.
pub(crate) fn comment_marker(author: &str) -> String {
    let author = author.split_whitespace().collect::<Vec<_>>().join(" ");
    if author.is_empty() {
        note_marker("Comment")
    } else {
        note_marker(&format!("Comment ({author})"))
    }
}

fn note_marker(kind: &str) -> String {
    write(&[Piece {
        style: Style {
            bold: true,
            ..Style::default()
        },
        text: format!("{kind}:"),
        fixed: false,
    }])
}

/// Take the automatic number off the front of a Word paragraph, with the space
/// that follows it. It is empty if the list shows no number or symbol. The
/// shared reader starts a new span wherever the font may change.
fn label(content: &mut [InlineContent]) -> Option<String> {
    let mut label = String::new();
    let mut last = 0;
    let rest = loop {
        let InlineContent::Text(span) = content.get(last)? else {
            return None;
        };
        let text = match last {
            0 => span.text.strip_prefix(OPEN)?,
            _ => span.text.as_str(),
        };
        if let Some((end, rest)) = text.split_once(CLOSE) {
            label.push_str(end);
            break rest.to_owned();
        }
        label.push_str(text);
        last += 1;
    };
    for item in &mut content[..=last] {
        if let InlineContent::Text(span) = item {
            span.text.clear();
        }
    }
    if let InlineContent::Text(span) = &mut content[last] {
        span.text = rest;
    }
    Some(label)
}

/// Whether a label is a marker of an ordered list in Markdown.
pub(super) fn is_marker(label: &str) -> bool {
    let label = label.trim_end();
    label
        .strip_suffix(['.', ')'])
        .is_some_and(|n| (1..10).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Headings are bold in print. Emphasis carries meaning in them only where a
/// part of the text differs from the rest.
fn even(mut pieces: Vec<Piece>) -> Vec<Piece> {
    let shown = |p: &&Piece| !p.fixed && !p.text.trim().is_empty();
    let bold = pieces.iter().filter(shown).all(|p| p.style.bold);
    let italic = pieces.iter().filter(shown).all(|p| p.style.italic);
    for piece in &mut pieces {
        piece.style.bold &= !bold;
        piece.style.italic &= !italic;
    }
    pieces
}

/// A line break inside a heading would end the heading in Markdown.
fn one_line(text: &str) -> String {
    let lines = text.split(['\n', '\r', '\u{b}']).map(str::trim);
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    lines.join(" ")
}

#[derive(Clone, Default, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    script: Option<Script>,
    link: Option<String>,
}

impl Style {
    fn of(span: &TextSpan) -> Self {
        Self {
            bold: span.bold,
            italic: span.italic,
            strike: span.strikethrough,
            script: script(span),
            link: span.hyperlink.as_deref().and_then(target),
        }
    }
    fn emphasised(&self) -> bool {
        self.bold || self.italic || self.strike
    }
    /// Same link and script, whatever the weight and slant.
    fn continues(&self, other: &Self) -> bool {
        self.script == other.script && self.link == other.link
    }
    /// Same emphasis and link, whatever the script.
    fn outer_eq(&self, other: &Self) -> bool {
        self.bold == other.bold
            && self.italic == other.italic
            && self.strike == other.strike
            && self.link == other.link
    }
}

struct Piece {
    style: Style,
    text: String,
    /// Markup of its own, such as a line break or the mark of a note.
    fixed: bool,
}

/// Word splits a phrase into many runs. A run without a letter or digit has no
/// visible weight of its own and does not interrupt the phrase around it.
fn push(pieces: &mut Vec<Piece>, style: Style, text: &str) {
    if let Some(last) = pieces.last_mut()
        && !last.fixed
        && (last.style == style
            || text.chars().all(char::is_whitespace)
            || last.style.continues(&style) && !text.contains(char::is_alphanumeric))
    {
        last.text.push_str(text);
        return;
    }
    pieces.push(Piece {
        style,
        text: text.to_owned(),
        fixed: false,
    });
}

/// Raised and lowered text that is typography loses its mark: `7th`, `no 3`, a raised `®`, and a
/// whole paragraph in small print.
fn ordinals(mut pieces: Vec<Piece>) -> Vec<Piece> {
    if pieces.iter().all(|piece| piece.style.script.is_none()) {
        return joined(pieces);
    }
    if scripts::small_print(pieces.iter().map(|p| (p.style.script, p.text.as_str()))) {
        pieces.iter_mut().for_each(|p| p.style.script = None);
    }
    let mut out: Vec<Piece> = Vec::new();
    let mut pieces = pieces.into_iter().peekable();
    while let Some(mut piece) = pieces.next() {
        if piece.fixed {
            out.push(piece);
            continue;
        }
        if let Some(script) = piece.style.script {
            let before = out.last().map_or("", |p| &p.text);
            let below = pieces.peek().map_or("", |next| &next.text);
            let after = match piece.text.ends_with(char::is_whitespace) {
                true => None,
                false => below.chars().next(),
            };
            if scripts::customary(script, before, &piece.text, after) {
                piece.style.script = None;
            }
        }
        push(&mut out, piece.style, &piece.text);
    }
    out
}

/// Each piece joined to the one before it where [`push`] allows it.
fn joined(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        match piece.fixed {
            true => out.push(piece),
            false => push(&mut out, piece.style, &piece.text),
        }
    }
    out
}

/// Emphasis that stops inside a word or number cuts a value in two, and a
/// delimiter between punctuation and a letter is not read as emphasis at all.
/// Give the shared part to the plain side.
fn whole_words(mut pieces: Vec<Piece>) -> Vec<Piece> {
    for i in 1..pieces.len() {
        let (left, right) = pieces.split_at_mut(i);
        let Some(prev) = (0..i).rev().find(|&k| !left[k].text.is_empty()) else {
            continue;
        };
        let (a, b) = (&mut left[prev], &mut right[0]);
        let apart = a.fixed || b.fixed || !a.style.continues(&b.style);
        if apart || a.style.link.is_some() || a.style.script.is_some() {
            continue;
        }
        if a.style.emphasised() {
            if let Some(next) = b.text.chars().next() {
                let cut = a.text.len() - shared(a.text.chars().rev(), next);
                b.text.insert_str(0, &a.text[cut..]);
                a.text.truncate(cut);
            }
        } else if b.style.emphasised()
            && let Some(previous) = a.text.chars().next_back()
        {
            let cut = shared(b.text.chars(), previous);
            a.text.push_str(&b.text[..cut]);
            b.text.drain(..cut);
        }
    }
    pieces
}

/// Bytes at the near end of an emphasised text which belong with `neighbour`,
/// the first character on the other side.
fn shared(text: impl Iterator<Item = char>, neighbour: char) -> usize {
    // Scripts written without spaces have no word boundary to protect.
    let spaced =
        |c: char| c.is_alphanumeric() && matches!(c, '\0'..='\u{dff}' | '\u{1e00}'..='\u{1fff}');
    if !neighbour.is_alphanumeric() {
        return 0;
    }
    let mut text = text.peekable();
    let mut bytes = 0;
    let mut marks = 0;
    let mut point = false;
    while let Some(c) = text.next_if(|c| !c.is_alphanumeric() && !c.is_whitespace()) {
        bytes += c.len_utf8();
        marks += 1;
        point = marks == 1 && matches!(c, '.' | ',');
    }
    let number = point && neighbour.is_ascii_digit();
    let joined = text.peek().is_some_and(|&c| {
        spaced(c) && spaced(neighbour) && (marks == 0 || number && c.is_ascii_digit())
    });
    if joined {
        let mut length = 0;
        while let Some(c) = text.next_if(|&c| spaced(c) || number && matches!(c, '.' | ',')) {
            bytes += c.len_utf8();
            length += 1;
            if length > WORD {
                return 0;
            }
        }
    }
    bytes
}

/// What could pair up as markup within one paragraph.
struct Marks {
    stars: bool,
    tildes: bool,
    ticks: bool,
    brackets: bool,
    lines: bool,
}

impl Marks {
    fn of(pieces: &[Piece]) -> Self {
        let text = pieces.iter().filter(|p| !p.fixed).map(|p| p.text.as_str());
        let raw = &text.collect::<String>();
        let emphasised = pieces.iter().any(|p| p.style.bold || p.style.italic);
        Self {
            stars: emphasised || pairs(raw, '*'),
            tildes: pairs(raw, '~'),
            ticks: raw.matches('`').nth(1).is_some(),
            brackets: ["](", "][", "]:", "[^"].iter().any(|s| raw.contains(s)),
            lines: pieces.iter().any(|p| p.text.contains('\n')),
        }
    }
}

/// Whether a delimiter that can open is followed by one that can close.
fn pairs(raw: &str, mark: char) -> bool {
    if !raw.contains(mark) {
        return false;
    }
    let mut open = false;
    let mut before = None;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == mark {
            while chars.next_if_eq(&mark).is_some() {}
            let solid = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace());
            if open && solid(before) {
                return true;
            }
            open |= solid(chars.peek().copied());
        }
        before = Some(c);
    }
    false
}

/// Text with the escapes that it needs where it stands.
struct Output<'a> {
    raw: &'a str,
    marks: Marks,
    text: String,
    /// The line holds nothing but spaces so far.
    blank: bool,
}

impl Output<'_> {
    /// Add text that is written as it is.
    fn push(&mut self, text: &str) {
        self.blank = match text.rsplit_once('\n') {
            Some((_, line)) => line.trim().is_empty(),
            None => self.blank && text.trim().is_empty(),
        };
        self.text.push_str(text);
    }

    /// Add the text `between` two positions, which emphasis or a link may wrap.
    fn escape(&mut self, between: Range<usize>, wrapped: bool, linked: bool) {
        let raw = self.raw;
        // The end of the last run of stars, and whether it begins with an escape.
        let mut stars = (0, false);
        let mut at = between.start;
        while at < between.end {
            // Other characters never take an escape, so a run of them is written as it is.
            let bytes = &raw.as_bytes()[at..between.end];
            let plain = bytes.iter().position(|&b| ESCAPED[usize::from(b)]);
            let plain = plain.map_or(between.end, |length| at + length);
            if plain > at {
                self.push(&raw[at..plain]);
                at = plain;
                continue;
            }
            // Each character that may take one is a byte of ASCII.
            let c = char::from(raw.as_bytes()[at]);
            let rest = &raw[at + 1..];
            let next = rest.chars().next();
            let needed = match c {
                '\\' => {
                    next.is_some_and(|c| c.is_ascii_punctuation())
                        || wrapped && at + 1 == between.end
                }
                '`' => self.marks.ticks,
                '~' => self.marks.tildes,
                '[' | ']' => linked || self.marks.brackets,
                '|' => self.marks.lines,
                '<' => next.is_some_and(|c| c.is_ascii_alphabetic() || "/!?".contains(c)),
                '>' => self.blank,
                '*' if at < stars.0 => stars.1 && self.marks.stars,
                '*' => {
                    let rest = rest.trim_start_matches('*');
                    let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
                    let before = self.raw[..at].chars().next_back();
                    // Stars between spaces neither open nor close, yet they are
                    // a bullet or a rule at the beginning of a line.
                    let alone = space(before) && space(rest.chars().next());
                    let first = if alone { self.blank } else { self.marks.stars };
                    stars = (self.raw.len() - rest.len(), first);
                    first
                }
                _ => false,
            };
            if needed {
                self.text.push('\\');
            }
            self.text.push(c);
            // None of them is a space or a line break.
            self.blank = false;
            at += 1;
        }
    }
}

/// The characters that may take an escape in Markdown text.
const ESCAPED: [bool; 256] = {
    let mut table = [false; 256];
    let marks = *b"\\`~[]|<>*";
    let mut i = 0;
    while i < marks.len() {
        table[marks[i] as usize] = true;
        i += 1;
    }
    table
};

fn write(pieces: &[Piece]) -> String {
    let raw: String = pieces.iter().map(|p| p.text.as_str()).collect();
    let mut out = Output {
        raw: &raw,
        marks: Marks::of(pieces),
        text: String::with_capacity(raw.len()),
        blank: true,
    };
    let mut at = 0;
    let mut i = 0;
    while i < pieces.len() {
        let style = &pieces[i].style;
        let grouped = !pieces[i].fixed && (style.emphasised() || style.link.is_some());
        let mut j = i + 1;
        if grouped {
            while j < pieces.len() && !pieces[j].fixed && style.outer_eq(&pieces[j].style) {
                j += 1;
            }
        }
        let group = &pieces[i..j];
        let start = at;
        let end = start + group.iter().map(|p| p.text.len()).sum::<usize>();
        let whole = &raw[start..end];
        // Delimiters next to a space are not read as emphasis.
        let core = whole.trim();
        if pieces[i].fixed || core.is_empty() {
            out.push(whole);
            at = end;
            i = j;
            continue;
        }
        let first = start + whole.len() - whole.trim_start().len();
        let last = first + core.len();
        out.push(&raw[start..first]);
        let url = style.link.as_deref();
        let has_script = group.iter().any(|p| p.style.script.is_some());
        let shown = !has_script && url.is_some_and(|url| evident(&raw, first..last, url));
        let link = url.filter(|_| !shown);
        let emphasis = match (style.bold, style.italic) {
            (true, true) => "***",
            (true, false) => "**",
            (false, true) => "*",
            _ => "",
        };
        let strike = if style.strike { "~~" } else { "" };
        let wrapped = style.emphasised() || link.is_some();
        if link.is_some() {
            out.text.push('[');
        }
        out.text.push_str(emphasis);
        out.text.push_str(strike);
        let mut pos = start;
        for piece in group {
            let p_end = pos + piece.text.len();
            let seg_start = pos.max(first);
            let seg_end = p_end.min(last);
            pos = p_end;
            if seg_start >= seg_end {
                continue;
            }
            if let Some([open, close]) = piece.style.script.map(Script::tags) {
                let seg = &raw[seg_start..seg_end];
                let inner = seg.trim();
                if inner.is_empty() {
                    out.push(seg);
                    continue;
                }
                let s_first = seg_start + seg.len() - seg.trim_start().len();
                let s_last = s_first + inner.len();
                out.push(&raw[seg_start..s_first]);
                out.text.push_str(open);
                out.escape(s_first..s_last, wrapped, link.is_some());
                out.text.push_str(close);
                out.push(&raw[s_last..seg_end]);
            } else if shown {
                out.push(&raw[seg_start..seg_end]);
            } else {
                out.escape(seg_start..seg_end, wrapped, link.is_some());
            }
        }
        out.text.push_str(strike);
        out.text.push_str(emphasis);
        if let Some(url) = link {
            let url = url
                .replace('(', "%28")
                .replace(')', "%29")
                .replace(' ', "%20");
            out.text.push_str(&format!("]({url})"));
        }
        out.push(&raw[last..end]);
        at = end;
        i = j;
    }
    out.text
}

/// A link target that a reader can follow outside the document. Bookmarks and
/// slide jumps lead nowhere in extracted text, and a scheme which runs code is
/// never repeated.
fn target(url: &str) -> Option<String> {
    let url: String = url.trim().chars().filter(|c| !c.is_control()).collect();
    if url.is_empty() || url.starts_with('#') {
        return None;
    }
    let scheme = url.find(':').map(|end| &url[..end]);
    match scheme.filter(|s| !s.contains(['/', '?', '#'])) {
        Some(scheme) => [
            "http", "https", "mailto", "tel", "ftp", "ftps", "sms", "callto", "file",
        ]
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed)),
        None => true,
    }
    .then_some(url)
}

/// Whether the text between `at` already is the address and ends where the
/// address ends. A link would only repeat it.
fn evident(raw: &str, at: Range<usize>, url: &str) -> bool {
    let text = &raw[at.clone()];
    let before = raw[..at.start].chars().next_back();
    // At most a few marks close the sentence behind it.
    let mut after = raw[at.end..].chars().take(4);
    let after = after.find(|&c| !".,;:!?)]\"'".contains(c));
    if text.contains(char::is_whitespace)
        || before.is_some_and(|c| c.is_alphanumeric() || "/.-_+@".contains(c))
        || !after.is_none_or(char::is_whitespace)
    {
        return false;
    }
    if let Some(address) = url.strip_prefix("mailto:") {
        return address.eq_ignore_ascii_case(text.strip_prefix("mailto:").unwrap_or(text));
    }
    let bare = |s: &'_ str| s.strip_suffix('/').unwrap_or(s).to_owned();
    let (text, url) = (bare(text), bare(url));
    text == url
        || text.starts_with("www.")
            && ["http://", "https://"]
                .iter()
                .any(|scheme| url.strip_prefix(scheme) == Some(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The escapes as they were written one character at a time.
    fn one_by_one(out: &mut Output<'_>, between: Range<usize>, wrapped: bool, linked: bool) {
        let mut stars = (0, false);
        for (i, c) in out.raw[between.clone()].char_indices() {
            let at = between.start + i;
            let rest = &out.raw[at + c.len_utf8()..];
            let next = rest.chars().next();
            let needed = match c {
                '\\' => {
                    next.is_some_and(|c| c.is_ascii_punctuation())
                        || wrapped && at + 1 == between.end
                }
                '`' => out.marks.ticks,
                '~' => out.marks.tildes,
                '[' | ']' => linked || out.marks.brackets,
                '|' => out.marks.lines,
                '<' => next.is_some_and(|c| c.is_ascii_alphabetic() || "/!?".contains(c)),
                '>' => out.blank,
                '*' if at < stars.0 => stars.1 && out.marks.stars,
                '*' => {
                    let rest = rest.trim_start_matches('*');
                    let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
                    let before = out.raw[..at].chars().next_back();
                    let alone = space(before) && space(rest.chars().next());
                    let first = if alone { out.blank } else { out.marks.stars };
                    stars = (out.raw.len() - rest.len(), first);
                    first
                }
                _ => false,
            };
            if needed {
                out.text.push('\\');
            }
            out.text.push(c);
            out.blank = c == '\n' || out.blank && c.is_whitespace();
        }
    }

    #[test]
    fn runs_of_text_take_the_escapes_of_single_characters() {
        const PIECES: [&str; 22] = [
            "a", "word", " ", "\n", "\t", "\u{a0}", "*", "**", "\\", "`", "~", "[", "]", "|", "<",
            "<b", ">", "\u{e9}", "\u{4e2d}", "!", "_", "-",
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let mut raw = String::new();
            for _ in 0..next() % 12 {
                raw.push_str(PIECES[(next() % PIECES.len() as u64) as usize]);
            }
            let bounds: Vec<usize> = (0..=raw.len())
                .filter(|&i| raw.is_char_boundary(i))
                .collect();
            let (a, b) = (
                next() as usize % bounds.len(),
                next() as usize % bounds.len(),
            );
            let between = bounds[a.min(b)]..bounds[a.max(b)];
            let bits = next();
            let marks = || Marks {
                stars: bits & 1 != 0,
                tildes: bits & 2 != 0,
                ticks: bits & 4 != 0,
                brackets: bits & 8 != 0,
                lines: bits & 16 != 0,
            };
            let (wrapped, linked, blank) = (bits & 32 != 0, bits & 64 != 0, bits & 128 != 0);
            let mut runs = Output {
                raw: &raw,
                marks: marks(),
                text: String::new(),
                blank,
            };
            let mut single = Output {
                raw: &raw,
                marks: marks(),
                text: String::new(),
                blank,
            };
            runs.escape(between.clone(), wrapped, linked);
            one_by_one(&mut single, between.clone(), wrapped, linked);
            assert_eq!(
                (&runs.text, runs.blank),
                (&single.text, single.blank),
                "{raw:?} {between:?} {bits:b}"
            );
        }
    }

    #[test]
    fn comment_notes_normalize_author_and_case() {
        let mut writer = Writer::new(true, notes::Marks::default());
        let make = |marker: &str, author: Option<&str>, text: &str| {
            Element::Endnote(Note {
                id: 1,
                marker: Some(marker.to_owned()),
                author: author.map(str::to_owned),
                content: vec![Element::Paragraph(office_oxide::ir::Paragraph {
                    content: vec![InlineContent::Text(TextSpan::plain(text))],
                    ..Default::default()
                })],
            })
        };
        assert_eq!(
            writer.markdown(&mut make("Comment ()", Some(""), "empty")),
            "**Comment:** empty"
        );
        assert_eq!(
            writer.markdown(&mut make("comment", Some("Alice"), "doc signed")),
            "**Comment (Alice):** doc signed"
        );
        assert_eq!(
            writer.markdown(&mut make("comment", Some(""), "doc empty author")),
            "**Comment:** doc empty author"
        );
        assert_eq!(
            writer.markdown(&mut make("comment", None, "doc merged")),
            "doc merged"
        );
        assert_eq!(
            writer.markdown(&mut make("footnote", None, "doc footnote")),
            "doc footnote"
        );
    }
}
