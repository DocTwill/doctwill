//! Automatic numbers in Word binary files. office_oxide groups a run of
//! paragraphs into a list and keeps just the first ilfo, losing changes
//! within the run as well as numbering on headings and in cells. Read the
//! marks in logical order, then put the labels on the existing IR so its
//! text, links, source positions and other formatting are preserved.
mod boxes;
mod dense;
mod eastern;
mod forms;
mod guesses;
mod heads;
mod levels;
mod lighter;
mod notes;
mod old;
mod old_lists;
mod pale;
mod pictures;
mod raised;
mod records;
mod rows;
mod scripts;
mod styled;
mod symbols;
mod turns;

use super::notes::Marks;
use super::numbering::{CLOSE, OPEN};
use super::unstyled::Old;
use doctwill_core::{Builder, Error, Result};
use office_oxide::{
    DocumentIR,
    cfb::CfbReader,
    ir::{Element, HeaderFooter, InlineContent, List, Paragraph, Section, TextSpan},
};
use records::{Part, long, word};
use std::io::{Cursor, Write};

const CONFLICT: &str = "Hidden DOC text could not be fully removed. The text may contain words that Word does not show.";

#[derive(Default)]
pub(super) struct Labels {
    parts: [Story; 7],
    skipped: bool,
    pictures: pictures::Hidden,
    pages: dense::Pages,
    text: Option<Private>,
    conflict: bool,
    even: bool,
    title_pages: Vec<bool>,
    symbols: symbols::Symbols,
    raised: raised::Raised,
    notes: notes::Notes,
    forms: forms::Forms,
    boxes: boxes::Boxes,
    /// What the file says about each paragraph of the body with text, if that is known.
    said: Option<Vec<guesses::Said>>,
    looks: Option<heads::Looks>,
    /// The shared reader does not read the styles of the file.
    unread: bool,
    /// The marks of such a file.
    marks: Vec<old_lists::Marks>,
    /// Walk the text even if the file needs nothing else from it.
    thorough: bool,
    /// Leave out what the styles say about bold and italic letters.
    plain: bool,
    /// The pages on which that has changed something, as they were.
    styled: Vec<lighter::Old>,
    /// How many bytes the labels may take.
    available: usize,
    /// What left the text because the shared reader would take too long with it, or why it must not see
    /// the file at all.
    calmed: turns::Calmed,
    letters: eastern::Turned,
    old_page: Option<&'static encoding_rs::Encoding>,
    limit: Option<Error>,
}

/// The stream with the text as the shared reader gets it.
struct Private {
    text: Vec<u8>,
    /// The stream with the tables that belongs to it, if that is another one.
    tables: Option<styled::Tables>,
    withheld: records::Withheld,
    /// Its changed pages, if only the pages of properties changed, and all where they stand.
    lighter: Option<Vec<lighter::Change>>,
    /// Letters look otherwise on them. If not, the finished document is the same without them.
    styled: bool,
    /// The pages with too many runs that are left in it.
    pages: Option<dense::Pages>,
}

#[derive(Default)]
struct Story {
    // Plain empty paragraphs disappear from the IR. Blank list items
    // survive, so keep a separate index for them.
    items: Vec<(usize, String)>,
    count: usize,
    blanks: Vec<String>,
    first: Option<usize>,
    multiple: bool,
}

impl Labels {
    pub(super) fn read(bytes: &[u8], available: usize) -> Self {
        Self::of(bytes, available, false)
    }

    fn of(bytes: &[u8], mut available: usize, plain: bool) -> Self {
        let mut labels = Self {
            plain,
            available,
            ..Self::default()
        };
        if labels.collect(bytes, &mut available).is_none() {
            return Self {
                pages: labels.pages,
                conflict: labels.conflict,
                boxes: labels.boxes,
                even: labels.even,
                title_pages: labels.title_pages,
                looks: labels.looks,
                limit: labels.limit,
                skipped: true,
                ..Self::default()
            };
        }
        labels
    }

    /// How the styles look, if they could be read.
    pub(super) fn styles(&mut self) -> Option<Old> {
        self.looks
            .as_mut()
            .map(|looks| std::mem::take(&mut looks.styles))
    }

    pub(super) fn even(&self) -> bool {
        self.even
    }

    pub(super) fn cut(
        &self,
        doc: Option<&office_oxide::doc::DocDocument>,
    ) -> Option<std::collections::HashSet<String>> {
        self.pictures.cut(doc)
    }

    /// The pictures of shapes beside the text. The shared reader gives only those in its lines.
    pub(super) fn floating(&self, bytes: &[u8]) -> Vec<Element> {
        self.pictures.floating(bytes)
    }

    fn collect(&mut self, bytes: &[u8], available: &mut usize) -> Option<()> {
        if old::flat(bytes) {
            self.before_97(bytes.to_vec(), available);
            return Some(());
        }
        let Ok(mut file) = CfbReader::new(Cursor::new(bytes)) else {
            return Some(());
        };
        let mut doc = file.open_stream("WordDocument").ok()?;
        let magic = word(&doc, 0)?;
        if old::wrote(magic) && word(&doc, 10)? & 0x100 == 0 {
            self.before_97(doc, available);
            return Some(());
        }
        if magic != 0xa5ec || word(&doc, 10)? & 0x100 != 0 {
            return Some(());
        }
        let numbered = long(&doc, 0x2e6).unwrap_or(0) != 0 || long(&doc, 0x2ee).unwrap_or(0) != 0;
        let name = records::table_name(&doc)?;
        let boxed = [0x64, 0x68].map(|at| long(&doc, at).unwrap_or(0)) != [0, 0];
        // Until the walk below has seen all of the text.
        self.boxes.unchecked = boxed;
        let Ok(mut table) = file.open_stream(name) else {
            self.conflict = records::may_hide(&doc, &[]);
            return None;
        };
        let looks = heads::Looks::read(&mut doc, &table);
        let settled = looks.as_ref().is_some_and(|looks| looks.settled);
        self.thorough |= looks.as_ref().is_some_and(heads::Looks::differ);
        let settled = scripts::settle(&mut doc, &table).unwrap_or(false) | settled;
        // Of the file as it is. The private copy can have others.
        self.pages = dense::Pages::read(&doc, &table, name).unwrap_or_default();
        // In a damaged file, a page can hold records that belong to no run any more. They tell that
        // something was hidden, and are gone when the page is written anew.
        let may_hide = records::may_hide(&doc, &table);
        // A stream that breaks off takes no more pages at its end, and hidden words would stay.
        let (whole, length) = (file.truncated_streams().is_empty(), table.len());
        self.looks = looks;
        if let Some(looks) = self.looks.as_mut()
            && whole
            && !self.plain
        {
            let weights = std::mem::take(&mut looks.weights);
            self.styled = styled::settle(&mut doc, &mut table, weights).unwrap_or_default();
        }
        (self.even, self.title_pages) = records::margins(&doc, &table);
        let expanded = records::expand_visible_fields(&mut doc, &table) | settled;
        let mut notes = notes::Notes::read(&doc, &table).unwrap_or_default();
        let drawn = long(&doc, 0x22e).unwrap_or(0) != 0;
        if !numbered
            && !file.has_stream("Data")
            && !drawn
            && !boxed
            && !may_hide
            && !pale::may_hold(&doc, &table)
            && notes.references.is_empty()
            && !self.thorough
        {
            self.keep(doc, (&table, length), Default::default(), expanded);
            return Some(());
        }
        let mut lists = levels::Lists::from_table(&doc, &table);
        self.skipped = numbered && lists.is_none();
        let mut anchors = pictures::Anchors::default();
        let data = file.open_stream("Data").unwrap_or_default();
        self.forms = forms::Forms::mark(&mut doc, &table, &data).unwrap_or_default();
        let expanded = expanded || self.forms.any();
        let mut said = Vec::new();
        let complete = records::paragraphs(
            &mut doc,
            &table,
            &data,
            (self.even, &self.title_pages),
            &mut anchors,
            &mut notes,
            |kind, story, props, visible, hidden| {
                if visible && kind == Part::Body {
                    said.push(guesses::Said::of(&props, true));
                }
                if !numbered || *available == 0 {
                    return Some(());
                }
                let part = &mut self.parts[kind as usize];
                let at = part.count;
                part.count += usize::from(visible);
                if visible {
                    part.multiple |= *part.first.get_or_insert(story) != story;
                }
                // §2.6.2: negative ilfo preserves indentation. Zero and F801
                // remove list membership. Level C skips numbering altogether.
                let id = match props.ilfo {
                    None | Some(0 | -0x7ff) => return Some(()),
                    Some(n) => n.unsigned_abs(),
                };
                let depth = props.depth.unwrap_or(0) as usize;
                let label = if props.removed || depth == 12 {
                    Some(String::new())
                } else if depth < 9 && id <= 0x7fe {
                    lists.as_mut().and_then(|l| l.next(story, id, depth))
                } else {
                    None
                };
                self.skipped |= label.is_none();
                let label = label.filter(|_| !hidden).unwrap_or_default();
                // Bound both expanded text and per-item bookkeeping, even for
                // a repeated empty entry or a very long literal LVL template.
                let Some(left) = available.checked_sub(label.len() + size_of::<(usize, String)>())
                else {
                    *available = 0;
                    self.skipped = true;
                    return Some(());
                };
                *available = left;
                if visible {
                    part.items.push((at, label));
                } else if kind == Part::Body && !props.table && props.outline.is_none_or(|d| d >= 9)
                {
                    part.blanks.push(label);
                }
                Some(())
            },
        );
        if let Some(withheld) = complete {
            self.said = Some(said);
            self.boxes = std::mem::take(&mut anchors.boxes);
            self.pictures = anchors.resolve(&doc, &table, &data);
            if withheld.conflict {
                self.pictures.fail_closed();
            }
            self.conflict = withheld.conflict;
            notes.stand_in(&mut doc, &table);
            self.notes = notes;
            self.keep(doc, (&table, length), withheld, expanded);
        } else {
            // One unreadable record stops the whole walk. Nothing was
            // withheld then, so do not stay silent about hidden words.
            self.conflict = may_hide;
            if numbered || may_hide {
                // The shared reader gets the file as it is.
                if self.settle(turns::calm(&mut doc, &table, |_, _, _| ())) {
                    self.limit = Some(turns::limit());
                }
            } else {
                self.keep(doc, (&table, length), Default::default(), expanded);
            }
            if numbered {
                return None;
            }
        }
        Some(())
    }

    /// The text of a file before Word 97, in the right language and without what Word hides, and the
    /// marks of its lists.
    fn before_97(&mut self, mut doc: Vec<u8>, available: &mut usize) {
        self.old_page = eastern::old_page(&doc);
        let turned = eastern::turn(&mut doc);
        let language = records::word6_lid(&doc);
        if let Some(lid) = language {
            doc[6..8].copy_from_slice(&lid.to_le_bytes());
        }
        let expanded = old::expand(&mut doc);
        let withheld = old::conceal(&mut doc);
        let hides = || turned.hides.unwrap_or_else(|| old::may_hide(&doc));
        self.conflict = withheld.is_none() && hides();
        let withheld = withheld.unwrap_or_default();
        self.unread = true;
        if let Some(notes) = old::references(&mut doc) {
            self.notes = notes;
        }
        let said =
            old::said(&mut doc, &mut self.marks, &mut self.raised, available).unwrap_or_default();
        let said = said.iter();
        self.said = Some(
            said.map(|(props, first)| guesses::Said::of(props, *first))
                .collect(),
        );
        let calmer = self.settle(old::calm(&mut doc));
        if language.is_some()
            || turned.any
            || expanded
            || withheld.any
            || calmer
            || self.notes.stands()
        {
            self.text = Some(Private {
                text: doc,
                tables: None,
                withheld,
                lighter: None,
                styled: false,
                pages: None,
            });
        }
        self.letters = turned;
    }

    /// Keeps what `turns` says. Gives whether the text has changed.
    fn settle(&mut self, calmed: Result<turns::Calmed>) -> bool {
        match calmed {
            Ok(calmed) => self.calmed = calmed,
            Err(limit) => self.limit = Some(limit),
        }
        self.calmed.any()
    }

    /// Keep the changed stream for `conceal`. The other one had `length` bytes before.
    fn keep(
        &mut self,
        mut doc: Vec<u8>,
        (table, length): (&[u8], usize),
        withheld: records::Withheld,
        expanded: bool,
    ) {
        let name = records::table_name(&doc).unwrap_or_default();
        let left = |doc: &[u8]| dense::Pages::read(doc, table, name);
        let tables = styled::Tables::of(name, length, table);
        let mut kept = None;
        let stand = self.notes.stand();
        let calmer = self.settle(turns::calm(&mut doc, table, |doc, places, fields| {
            kept = Some(raised::Kept::read(doc, table, places, fields, stand));
        }));
        let styled = std::mem::take(&mut self.styled);
        if (calmer || tables.is_some() || !styled.is_empty()) && !self.pages.empty() {
            self.pages = left(&doc).unwrap_or_default();
        }
        let symbols = symbols::Symbols::mark(&mut doc, table);
        self.raised = raised::Raised::read(&doc, table, stand, kept);
        let stands = self.notes.stands();
        let needed = withheld.any || expanded || symbols.is_some() || stands || calmer;
        let needed = needed || tables.is_some();
        self.symbols = symbols.unwrap_or_default();
        let dense = !self.pages.empty();
        let lighter = lighter::lighten(&mut doc, table, dense).unwrap_or_default();
        let looks = tables.is_some() || !styled.is_empty();
        if needed || looks || !lighter.is_empty() {
            let pages = dense && !lighter.is_empty();
            let pages = pages.then(|| left(&doc).unwrap_or_default());
            let changed = || lighter::changes(&doc, styled.into_iter().chain(lighter));
            let lighter = if needed { None } else { changed() };
            self.text = Some(Private {
                text: doc,
                tables,
                withheld,
                lighter,
                styled: looks,
                pages,
            });
        }
    }

    /// Gives the shared reader its own copy of the file. An error if that would take it too long.
    pub(super) fn conceal(&mut self, bytes: &mut Vec<u8>, out: &mut Builder) -> Result<()> {
        if let Some(limit) = self.limit.take() {
            return Err(limit);
        }
        if let Some(private) = self.text.take() {
            let Private {
                text,
                tables,
                withheld,
                styled,
                ..
            } = private;
            let put = private.lighter.map(|pages| {
                // Where hardly any of a large file is text, the look for the pages costs more than they
                // save.
                (styled || bytes.len() / 16 <= text.len()) && lighter::put(bytes, pages)
            });
            let mut replace = || {
                let mut copy = bytes.clone();
                if old::flat(&text) {
                    copy.as_mut_slice().write_all(&text)?;
                } else {
                    let mut file = cfb::CompoundFile::open(Cursor::new(&mut copy))?;
                    if let Some(tables) = &tables {
                        tables.put(&mut file)?;
                    }
                    let mut stream = file.open_stream("/WordDocument")?;
                    stream.write_all(&text)?;
                    stream.flush()?;
                    drop(stream);
                    drop(file);
                    if let Some(tables) = &tables
                        && !tables.stand(&copy, &text)
                    {
                        return Err(std::io::Error::other("a damaged table of sectors"));
                    }
                }
                *bytes = copy;
                std::io::Result::Ok(())
            };
            let replaced = match put {
                Some(true) => true,
                Some(false) if !styled => false,
                _ if replace().is_ok() => {
                    crate::visibility::left_out(out, "text", withheld.count);
                    true
                }
                // The container is damaged. Without the looks of the styles, less of it has to change.
                _ if styled => {
                    *self = Self::of(bytes, self.available, true);
                    return self.conceal(bytes, out);
                }
                _ if self.calmed.any() => return Err(turns::limit()),
                _ => {
                    self.conflict |= withheld.any;
                    self.boxes.fail_closed();
                    false
                }
            };
            let said = self.letters.said(replaced);
            said.into_iter().for_each(|said| out.warn(said.into()));
            if let Some(left) = private.pages.filter(|_| replaced) {
                self.pages = left;
            }
        }
        if self.conflict {
            out.warn(CONFLICT.into());
        }
        if !self.pages.empty() {
            let mut copy = bytes.clone();
            if std::mem::take(&mut self.pages).apply(&mut copy).is_ok() {
                *bytes = copy;
            } else {
                out.warn("Some DOC character formatting could not be recovered.".into());
            }
        }
        self.pictures.mask(bytes);
        Ok(())
    }

    /// Gives the marks that the authors of the notes chose.
    pub(super) fn apply(
        mut self,
        ir: &mut DocumentIR,
        out: &mut Builder,
        bytes: &[u8],
        floating: &mut Vec<bool>,
    ) -> Marks {
        if let Some(page) = self.old_page {
            let mut damaged = false;
            texts(ir, &mut |text| damaged |= eastern::old_text(text, page));
            if damaged {
                out.warn("Some Word 2 letters are not valid in the declared code page.".into());
            }
        }
        rows::level(ir, bytes, self.unread, floating);
        self.boxes.apply(ir, out);
        self.raised.mark(ir, self.available);
        if let Some(warning) = self
            .calmed
            .links
            .take()
            .filter(|_| !self.raised.all_links())
        {
            out.warn(warning);
        }
        if let Some(said) = self.calmed.looks.take().filter(|_| !self.raised.whole()) {
            out.warn(said);
        }
        self.symbols.show(ir);
        if let Some(said) = crate::symbol_fonts::left_out(&self.symbols.unknown) {
            out.warn(said);
        }
        self.forms.show(ir);
        self.pictures.strip(ir, out);
        let marks = self.notes.place(ir);
        self.raised.show(ir);
        let looks = self.looks.take().unwrap_or_default();
        guesses::correct(ir, self.unread, &looks, || {
            self.said.take().or_else(|| {
                let mut again = Self {
                    thorough: true,
                    ..Self::default()
                };
                again.collect(bytes, &mut 0)?;
                again.said
            })
        });
        let mut slots: [Slots<'_>; 7] = Default::default();
        for (index, section) in ir.sections.iter_mut().enumerate() {
            if !self.title_pages.get(index).copied().unwrap_or(false) {
                section.first_page_header = None;
                section.first_page_footer = None;
            }
            for element in &mut section.elements {
                match element {
                    Element::Footnote(n) => slots[Part::Footnote as usize].visit(&mut n.content),
                    Element::Endnote(n) => {
                        let name = n.marker.as_deref().unwrap_or_default();
                        let kind = if name.eq_ignore_ascii_case("comment") {
                            Part::Comment
                        } else {
                            Part::Endnote
                        };
                        slots[kind as usize].visit(&mut n.content);
                    }
                    Element::TextBox(frame) => slots[Part::Box as usize].visit(&mut frame.content),
                    _ => slots[Part::Body as usize].visit(std::slice::from_mut(element)),
                }
            }
        }
        let mut skipped = self.skipped;
        if self.unread {
            // The shared reader presents an old header story in a text
            // box. Only use it when no other box story shares that slot.
            let parts = [Part::Body, Part::Footnote, Part::Box];
            for (marks, part) in self.marks.into_iter().zip(parts) {
                let index = part as usize;
                skipped |= marks.skipped;
                self.parts[index] = marks.story(slots[index].visible.len());
            }
        }
        for (i, (story, slots)) in self.parts.into_iter().zip(slots).enumerate() {
            // Boxes may be reordered by anchor. Header stories are
            // redistributed across sections. Neither has a stable ordinal.
            if i == Part::Box as usize && story.multiple {
                skipped |= !story.items.is_empty();
            } else {
                skipped |= story.apply(slots);
            }
        }
        if skipped {
            out.warn(
                "Some automatic DOC list labels could not be determined and were omitted.".into(),
            );
        }
        if self.unread {
            old_lists::gather(ir);
        }
        let ([notes, comments], conflict) = self.notes.withhold(ir);
        crate::visibility::left_out(out, "notes", notes);
        crate::visibility::left_out(out, "comments", comments);
        if conflict {
            out.warn(CONFLICT.into());
        }
        marks
    }
}

/// Call `f` with each text of the document.
fn texts(ir: &mut DocumentIR, f: &mut impl FnMut(&mut String)) {
    ir.metadata.title.iter_mut().for_each(&mut *f);
    let mut paragraph = |content: &mut Vec<InlineContent>| {
        for item in content {
            if let InlineContent::Text(span) = item {
                f(&mut span.text);
            }
        }
    };
    for section in &mut ir.sections {
        contents(&mut section.elements, &mut paragraph);
        for margin in margins(section) {
            contents(&mut margin.content, &mut paragraph);
        }
    }
    let titles = ir.sections.iter_mut().map(|section| &mut section.title);
    titles.flatten().for_each(f);
}

/// The headers and footers of a section.
fn margins(section: &mut Section) -> impl Iterator<Item = &mut HeaderFooter> {
    let margins = [
        &mut section.header,
        &mut section.footer,
        &mut section.first_page_header,
        &mut section.first_page_footer,
        &mut section.even_page_header,
        &mut section.even_page_footer,
    ];
    margins.into_iter().flatten()
}

/// Call `f` with the content of each paragraph and heading in `elements`, in their order.
fn contents(elements: &mut [Element], f: &mut impl FnMut(&mut Vec<InlineContent>)) {
    for element in elements {
        match element {
            Element::Heading(heading) => f(&mut heading.content),
            Element::Paragraph(paragraph) => f(&mut paragraph.content),
            Element::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    contents(&mut cell.content, f);
                }
            }
            Element::List(list) => item_contents(list, f),
            Element::TextBox(frame) => contents(&mut frame.content, f),
            Element::Footnote(note) | Element::Endnote(note) => contents(&mut note.content, f),
            _ => {}
        }
    }
}

fn item_contents(list: &mut List, f: &mut impl FnMut(&mut Vec<InlineContent>)) {
    for item in &mut list.items {
        contents(&mut item.content, f);
        if let Some(nested) = &mut item.nested {
            item_contents(nested, f);
        }
    }
}

impl Story {
    fn apply(self, mut slots: Slots<'_>) -> bool {
        // A damaged piece or a dropped paragraph must never shift all
        // subsequent numbers. Remove the renderer's synthetic counts even
        // when the source cannot supply trustworthy replacements.
        let mut skipped = false;
        if self.count == slots.visible.len() {
            for (i, label) in self.items {
                slots.visible[i].label = Some(label);
            }
        } else if !self.items.is_empty() {
            skipped = true;
        }
        if self.blanks.len() == slots.blank.len() {
            for (slot, label) in slots.blank.iter_mut().zip(self.blanks) {
                slot.label = Some(label);
            }
        } else if !self.blanks.is_empty() {
            skipped = true;
        }
        for slot in slots.visible.into_iter().chain(slots.blank) {
            let label = slot.label.or_else(|| {
                slot.list.then(|| {
                    skipped = true;
                    String::new()
                })
            });
            if let Some(label) = label {
                if slot.list && label == "- " {
                    continue;
                }
                let mark = TextSpan::plain(format!("{OPEN}{label}{CLOSE}"));
                slot.content.insert(0, InlineContent::Text(mark));
            }
        }
        skipped
    }
}

struct Slot<'a> {
    content: &'a mut Vec<InlineContent>,
    /// The style of a paragraph. A heading has none.
    style: Option<&'a mut Option<String>>,
    list: bool,
    label: Option<String>,
}

#[derive(Default)]
struct Slots<'a> {
    visible: Vec<Slot<'a>>,
    blank: Vec<Slot<'a>>,
}

impl<'a> Slots<'a> {
    fn paragraph(&mut self, p: &'a mut Paragraph, list: bool) {
        self.line(&mut p.content, Some(&mut p.style), list);
    }

    fn line(
        &mut self,
        content: &'a mut Vec<InlineContent>,
        style: Option<&'a mut Option<String>>,
        list: bool,
    ) {
        let shown = content
            .iter()
            .any(|item| matches!(item, InlineContent::Text(span) if !span.text.trim().is_empty()));
        let slot = Slot {
            content,
            style,
            list,
            label: None,
        };
        if shown {
            self.visible.push(slot);
        } else if list {
            self.blank.push(slot);
        }
    }

    fn visit(&mut self, elements: &'a mut [Element]) {
        for element in elements {
            match element {
                Element::List(list) => self.list(list),
                Element::Paragraph(p) => self.paragraph(p, false),
                Element::Heading(h) => self.line(&mut h.content, None, false),
                Element::Table(table) => {
                    for row in &mut table.rows {
                        for cell in &mut row.cells {
                            self.visit(&mut cell.content);
                        }
                    }
                }
                // Text boxes, footnotes and endnotes belong to other stories.
                _ => {}
            }
        }
    }

    fn list(&mut self, list: &'a mut List) {
        list.ordered = false;
        for item in &mut list.items {
            if item.content.is_empty() {
                item.content.push(Element::Paragraph(Paragraph::default()));
            }
            if let Some(Element::Paragraph(p)) = item.content.first_mut() {
                self.paragraph(p, true);
            }
            if let Some(nested) = &mut item.nested {
                self.list(nested);
            }
        }
    }
}

#[cfg(test)]
mod tests;
