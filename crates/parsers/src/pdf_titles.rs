//! Titles in bold type of the size of the text.
//!
//! A title in larger type is found by its size while its page is read. One of the size of the text
//! has only its weight, and so have the words that an author stresses, the labels of a form and the
//! heads of a table. A bold line is a title where it stands by itself right above running text or a
//! list. Above a few words, a table or other bold words it is one if titles of the file look so.
//!
//! The name and the number of a part, "Article 5", are a title in every type where they have a line for
//! themselves, and so is the line right below them that is set apart from the text.
//!
//! The levels of the headings come from the file as well: the same look has the same level, one step
//! below the headings that such titles stand under. The levels that the tags of the author give stay.
use super::looks;
use super::pdf_caption::letters;
use super::pdf_furniture::Desk;
use super::pdf_sheet::{Area, Cell, Frame, Line, Sheet};
use doctwill_core::letters::Letter;
use doctwill_core::{Document, Kind, Source, parts, titles};
use doctwill_pdf::Bookmark;
use doctwill_pdf::extractors::forms::is_labels;
use doctwill_pdf::geometry::Rect;
use doctwill_pdf::pipeline::converters::{
    caption, caption_number, depth, heads_nothing, inner_stars, led, no_title, numbered_title,
    written,
};
use serde_json::{Map, Value};
use std::{
    cell::{Cell as Count, OnceCell},
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
};

/// The authors of a paper stand on its first pages.
const COVER: usize = 2;
/// The most pages that the contents can give for the same words, as "Introduction" of each part.
const SAME: usize = 64;
/// Titles to remember from one file, and headings. Past them no more are found.
pub const MAX_TITLES: usize = 50_000;
/// The most words, signs and lines of a title.
const WORDS: usize = 20;
const SIGNS: usize = 160;
const LINES: usize = 3;
/// Printed lines to look at for one paragraph, and around it.
const AROUND: usize = 24;
/// The most cells of a printed line that holds a title. More of them are a table.
const CELLS: usize = 40;
/// The most words that a colon ends. More of them are the first words of a sentence.
const LABEL: usize = 8;
/// The letters of a line of text. Fewer are running text if they end as a sentence does.
const RUNNING: usize = 80;
/// The width of the narrowest column of running text, in times the size of its type.
const COLUMN: f32 = 12.;
/// Printed lines to look at below a title, and on both sides of it for the edges of its column.
const BELOW: usize = 12;
const NEAR: usize = 8;
/// So many bold lines of a page are looked at. More of them are a list.
const BOLD: usize = 1_000;
/// Rules right above and right below a title that are looked at.
const RULES: usize = 8;
/// As many edges and lines of a page are looked at for them.
const DRAWN: usize = 1_000_000;
/// The same words at the same height of so many pages are a running head.
const PAGES: usize = 3;
/// A level with so many sentences among its headings is one of the text, if at least one in so many is a sentence.
const SENTENCES: usize = 5;
/// The letters of a sentence that is longer than most titles.
const SENTENCE: usize = 50;
/// So many titles that stand above running text show how the titles of a file look.
const LIKE: usize = 2;
/// So many titles and bold lines that look alike, with nothing between them, are a list.
const ROW: usize = 4;
/// Blocks to look at below the number of a part.
const NEXT: usize = 3;
/// The levels of headings, and the steps that are told apart before they are brought down to these.
const LEVELS: u8 = 6;
const STEPS: u8 = 12;
/// The letters of a running head are less than so many times as large as the text. The title of a page of a
/// catalogue is larger.
const HEAD: f32 = 1.6;
/// They have less than this share of the height of their page. The title of a slide has more.
const LOW: f32 = 0.03;
/// How much larger than the text below them the letters of a light title are, in points.
const LARGER: f32 = 0.4;
/// How many times its size a line in light type is at most below the name that it goes with.
const TIGHT: f32 = 1.5;
/// How many times as large as the text below them the letters of a title in the same font are.
const STEP: f32 = 1.1;
/// Words of a heading that stand further apart than so many times their size do not belong together.
const FAR: f32 = 4.;
/// The width of a blank within a run, in times its size.
const SPACE: f32 = 0.25;
/// A line to write on.
const BLANK: &str = "____";
/// The most parts of a title below its first line, and the letters of that line.
const BEHIND: usize = 5;
const FIRST: usize = 6;

const OPENING: [char; 11] = ['"', '\'', '“', '‘', '«', '„', '¿', '¡', '「', '『', '《'];
const CLOSING: [char; 11] = ['"', '\'', '”', '’', '»', '“', ')', ']', '」', '』', '》'];
/// Signs that end a sentence, and those that end a part of one.
const STOPS: [char; 5] = ['.', '。', '．', '।', '۔'];
const PAUSES: [char; 11] = [
    ',', ';', '-', '–', '—', '\u{ad}', '،', '؛', '，', '、', '；',
];
const COLONS: [char; 2] = [':', '：'];
/// Signs that refer to a note below: "Jane Doe*".
const NOTES: [char; 8] = ['*', '†', '‡', '§', '¶', '¹', '²', '³'];
/// A paragraph that can be a title.
struct Title {
    block: usize,
    page: usize,
    look: Look,
    /// How many numbers its number has.
    parts: usize,
    /// Running text stands below it, or it needs no other sign.
    sure: bool,
    /// It shows how the titles of the file look.
    shows: bool,
    /// The font of a title in light type, and 0 for one in bold type.
    face: u32,
    /// It is a title only because the number of a part stands right above it.
    under: bool,
    /// How deep the bookmark stands that has its words.
    mark: Option<usize>,
    /// Only the contents name it.
    entry: bool,
    row: Row,
    side: bool,
    /// The page prints a star in it.
    star: bool,
    /// Its letters, those of a part with their number, and how far below the top of its page it stands,
    /// in points.
    key: String,
    top: i32,
    /// The letters of the words beside the number of a part at the edge of its page.
    beside: String,
}

/// How a heading looks. The first in this order stands above the others.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Look {
    /// Its size in half points.
    size: Reverse<u32>,
    /// Whether it is not in bold type.
    light: bool,
    /// Whether it has small letters.
    small: bool,
}

/// The look of a heading whose print is not found, such as one in turned type: it heads no other look.
const UNSEEN: Look = Look {
    size: Reverse(0),
    light: true,
    small: true,
};

/// How many numbers a title without a number has.
const PLAIN: usize = usize::MAX;
/// The same for the name and the number of a part.
const PART: usize = usize::MAX - 1;

/// Where a block stands on its page, in points from its left and top edges.
#[derive(Clone, Copy)]
struct Place {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Place {
    fn of(boxes: &Map<String, Value>, block: usize) -> Option<Self> {
        let sides = boxes.get(&block.to_string())?.as_array()?;
        let side = |i: usize| sides.get(i).and_then(Value::as_f64).map(|v| v as f32);
        Some(Self {
            x0: side(0)?,
            y0: side(1)?,
            x1: side(2)?,
            y1: side(3)?,
        })
    }

    /// Whether a line at this height from the bottom of a page stands in it.
    fn holds(self, height: f32, y: f32) -> bool {
        (height - self.y1 - 1. ..=height - self.y0).contains(&y)
    }

    /// The same place, measured from the bottom of a page of this height.
    fn rect(self, height: f32) -> Rect {
        Rect::from_points(self.x0, height - self.y1, self.x1, height - self.y0)
    }
}

/// The titles of a file, gathered page by page.
#[derive(Default)]
pub struct Titles {
    found: Vec<Title>,
    /// How the headings look that are known without this pass.
    heads: HashMap<usize, Look>,
    /// Those that are the first copy of a running line.
    running: HashSet<usize>,
    /// Those that are no headings by the place of their words on the page.
    strays: HashSet<usize>,
    /// Lines of the page that is read next that are no titles.
    left: HashSet<usize>,
    /// The lines with the name and the number of a part that have another line right below them.
    parts: Vec<usize>,
    /// The headings in the first or the last line of their page that are known without this pass.
    edges: Vec<Edge>,
    /// How many pages were read.
    pages: usize,
    /// The words of the bookmarks that lead to a page, by its number, and how deep each bookmark stands.
    marks: HashMap<usize, HashMap<String, usize>>,
    /// The words of the contents and the numbers of the pages behind them.
    entries: HashMap<String, BTreeSet<u32>>,
    /// The headings and other lines with the words of an entry, each with the distance between the number of
    /// its page and the place of this page in the file.
    steps: Vec<(i64, usize)>,
    /// The titles that were found with a bookmark, by their page.
    met: HashSet<(usize, String)>,
    /// How deep the bookmarks of the headings stand that are known without this pass.
    depths: BTreeMap<usize, usize>,
}

/// A heading at the edge of its page.
struct Edge {
    block: usize,
    page: usize,
    /// Its letters and digits.
    key: String,
    /// Its upper edge in points.
    top: i32,
    /// Its letters are hardly larger than those of the text.
    small: bool,
    /// They are small beside the page as well.
    low: bool,
}

impl Titles {
    /// Look for the words of the bookmarks of the file as well. A file can have one for each paragraph.
    pub fn look_for(&mut self, marks: &[Bookmark]) {
        let titles = marks.iter().filter(|mark| title(mark.title.trim()));
        if titles.count() * 2 < marks.len() {
            return;
        }
        for mark in marks {
            let page = self.marks.entry(mark.page + 1).or_default();
            for name in names(&mark.title).into_iter().flatten() {
                page.entry(name).or_insert(mark.depth);
            }
        }
    }

    /// How deep the bookmark stands that has these words and leads to a page, or to the one before it: a
    /// place can be set at the end of that one. If the title stands there, these words are a running head.
    fn mark(&self, page: usize, words: &str) -> Option<usize> {
        let marks = [page, page.saturating_sub(1)];
        let marks = marks.map(|at| Some((at, self.marks.get(&at)?)));
        if marks.iter().all(Option::is_none) {
            return None;
        }
        let names = names(words);
        marks.into_iter().flatten().find_map(|(at, marks)| {
            let depth = names.iter().flatten().find_map(|name| marks.get(name))?;
            let met = at < page && self.met.contains(&(at, signs_of(words)));
            (!met).then_some(*depth)
        })
    }

    /// Take the entries of contents and the lines between them for no titles, but look for their words on the
    /// pages behind them.
    pub fn leave(&mut self, lines: HashSet<usize>, entries: Vec<(String, u32)>) {
        self.left = lines;
        for (words, page) in entries {
            for name in names(&words).into_iter().flatten() {
                if self.entries.len() < MAX_TITLES {
                    let pages = self.entries.entry(name).or_default();
                    if pages.len() < SAME {
                        pages.insert(page);
                    }
                }
            }
        }
    }

    /// Look at the headings of a page, and for titles among its other blocks. `boxes` are measured like
    /// those of its sheet.
    pub fn read(
        &mut self,
        doc: &Document,
        boxes: &Map<String, Value>,
        (sheet, height, desk): (&Sheet, f32, &Desk),
        blocks: Range<usize>,
    ) {
        let Some(frame) = sheet.frames.iter().find(|frame| frame.turn == 0) else {
            return;
        };
        self.pages += 1;
        // The heights of the first and the last line with words.
        let words = |line: &&Line| line.cells.iter().any(|cell| letters(&cell.text) > 0);
        let ends = [
            frame.lines.iter().find(words),
            frame.lines.iter().rev().find(words),
        ];
        let ends = ends.map(|line| line.map_or(f32::MAX, |line| line.y));
        let mut text = None;
        let mut last: Option<(usize, Place)> = None;
        let mut row = None;
        for block in blocks.clone() {
            let words = heading(doc, block).filter(|_| self.heads.len() < MAX_TITLES);
            let place = words.and_then(|_| Place::of(boxes, block));
            let Some((words, place)) = words.zip(place) else {
                continue;
            };
            let look = printed(&frame.lines, place, height, words);
            if let Some(look) = look {
                self.heads.insert(block, look);
            }
            if desk.first_copy(&place.rect(height)) {
                self.running.insert(block);
            }
            if let Some(depth) = self.mark(sheet.page, words) {
                self.met.insert((sheet.page, signs_of(words)));
                self.depths.insert(block, depth);
            }
            let above = last.replace((block, place));
            // The converter can give each name of a column a block of its
            // own. Three or more on one baseline above a single text that
            // spans them are labels. Separate columns have their own texts.
            let em = (place.y1 - place.y0).max(1.);
            let beside = |(at, prev): (usize, Place)| {
                at + 1 == block && (prev.y1 - place.y1).abs() < 0.2 * em && place.x0 - prev.x1 > em
            };
            if !above.is_some_and(beside) {
                row = Some((block, place));
            }
            if let Some((start, first)) = row
                && block >= start + 2
                && block + 1 < blocks.end
                && doc.blocks[block + 1].kind == Kind::Text
                && let Some(next) = Place::of(boxes, block + 1)
                && (0.0..2. * em).contains(&(next.y0 - place.y1))
                && next.x0 < first.x1
                && next.x1 > place.x0
            {
                self.strays.extend(start..=block);
            }
            let line = (words, place, height);
            let mut size = || *text.get_or_insert_with(|| text_size(&frame.lines));
            if aslant(sheet, line, &mut size) {
                self.strays.insert(block);
            } else if let Some(pieces) = scattered(&frame.lines, line, ends) {
                self.strays.insert(block);
                // The name of a column can have two lines.
                let size = look.map_or(0., |look| look.size.0 as f32 / 2.);
                let above = above.filter(|(at, above)| {
                    let over = above.x0 < place.x1 && above.x1 > place.x0;
                    pieces > 2 && at + 1 == block && over && near(*above, place, size)
                });
                self.strays.extend(above.map(|(at, _)| at));
            }
            if let Some(look) = look.filter(|_| ends.iter().any(|y| place.holds(height, *y))) {
                let text = *text.get_or_insert_with(|| text_size(&frame.lines));
                let size = look.size.0 as f32 / 2.;
                self.edges.push(Edge {
                    block,
                    page: sheet.page,
                    key: words.chars().filter(|c| c.is_alphanumeric()).collect(),
                    top: place.y0.round() as i32,
                    small: size < HEAD * text,
                    low: size < LOW * height,
                });
            }
        }
        let drawn = Drawn::of(frame);
        let from = self.found.len();
        let (mut all, mut heavy) = (0, 0);
        for cell in frame.lines.iter().flat_map(|line| &line.cells) {
            let n = letters(&cell.text);
            all += n;
            heavy += if cell.bold { n } else { 0 };
        }
        // A cell that begins with a light number does not count as bold.
        let marked = |at: usize| {
            let text = doc.blocks.get(at).and_then(|block| doc.block_text(block));
            text.is_some_and(|text| text.contains("**"))
        };
        // Where much of a page is bold, its weight tells no line from the others.
        let weighs = heavy * 5 <= all * 2 && (heavy > 0 || blocks.clone().any(marked));
        let page = Parts {
            doc,
            boxes,
            drawn: &drawn,
            height,
            desk,
            blocks: &blocks,
            weighs,
            face: OnceCell::new(),
            size: OnceCell::new(),
            said: blocks.clone().map(|_| OnceCell::new()).collect(),
        };
        self.read_parts(&page, sheet.page);
        self.read_marks(&page, sheet.page, from);
        self.read_light(&page, sheet.page, from);
        if weighs {
            self.read_bold(&page, sheet.page, from);
        }
        self.read_entries(&page, sheet.page, from);
    }

    /// Look for titles in bold type.
    fn read_bold(&mut self, page: &Parts, number: usize, from: usize) {
        let (doc, boxes, blocks) = (page.doc, page.boxes, page.blocks);
        let (frame, height, drawn) = (page.drawn.frame, page.height, page.drawn);
        let known: HashSet<_> = self.found[from..].iter().map(|title| title.block).collect();
        let mut count = 0;
        for block in blocks.start..blocks.end.saturating_sub(1) {
            if self.found.len() >= MAX_TITLES || count >= BOLD {
                break;
            }
            if self.left.contains(&block) || known.contains(&block) {
                continue;
            }
            // The first view of a page gives numbered titles in bold type a level by their number.
            let known = numbered(doc, block);
            let words = known.map(|words| (words.to_owned(), true));
            let words = words.or_else(|| {
                let said = page.plain(block)?;
                let words = unstopped(&said.words);
                // The first line of the title of an act can end in a comma.
                let bare = words.strip_suffix(',').unwrap_or(words);
                let whole = match bare.len() == said.words.len() {
                    true => said.title,
                    false => title(bare),
                };
                whole.then(|| (words.to_owned(), said.marked))
            });
            let Some((words, marked)) = words else {
                continue;
            };
            count += 1;
            let (Some(place), Some(next)) = (Place::of(boxes, block), Place::of(boxes, block + 1))
            else {
                continue;
            };
            if page.desk.first_copy(&place.rect(height)) {
                continue;
            }
            let weight = if marked { Weight::Known } else { Weight::Bold };
            let Some(print) = alone(&frame.lines, place, height, (weight, look(&words).1)) else {
                continue;
            };
            let above = Some(block).filter(|b| *b > blocks.start).map(|b| b - 1);
            if above.is_some_and(|above| unfinished(doc, boxes, above, (place, print.size))) {
                continue;
            }
            let line = (words.as_str(), place, &print);
            // Bold words behind the number of a section are a title whatever stands below them. In a
            // list of contents another one stands right above or below.
            let part = section(&words).filter(|_| marked && !words.ends_with(COLONS));
            let bold = |at: usize| plain(doc, at).filter(|(_, bold)| *bold);
            let mut near = [above, Some(block + 1)]
                .into_iter()
                .flatten()
                .filter_map(bold);
            let listed = near.any(|(words, _)| section(&words) == part);
            let part = part.is_some() && !listed && !cut(doc, (&words, block + 1));
            // The next block can stand in another column than the lines below the title.
            let act = || marked && act(doc, boxes, (&words, place), block + 1..blocks.end);
            if words.ends_with(',') && !act() {
                continue;
            }
            let sure = known.is_some() || part || running_below(&frame.lines, line) || act();
            let below =
                || heads(doc, &frame.lines, line, (block + 1, next)).filter(|_| next.y0 > place.y0);
            let Some(sure) = sure.then_some(true).or_else(below) else {
                continue;
            };
            if known.is_none() && drawn.in_table(height, (place, &print)) {
                continue;
            }
            let (small, parts) = look(&words);
            // "Date:" has its value beside it, and the next label below it.
            let label = || {
                let next = plain(doc, block + 1).map(|(_, marked)| marked);
                print.side && words.ends_with(COLONS) && next != Some(false)
            };
            if !sure && parts == PLAIN && label() {
                continue;
            }
            self.found.push(Title {
                block,
                page: number,
                look: Look {
                    size: half_points(print.size),
                    light: false,
                    small,
                },
                parts,
                sure,
                shows: sure,
                face: 0,
                under: false,
                mark: None,
                entry: false,
                row: Row::default(),
                side: print.side,
                star: print.star,
                key: words.chars().filter(|c| c.is_letter()).collect(),
                top: place.y0.round() as i32,
                beside: String::new(),
            });
        }
        self.found[from..].sort_by_key(|title| title.block);
        let page = (&frame.lines[..], height);
        for title in &mut self.found[from..] {
            let line = |block| Bold::of(doc, boxes, page, block);
            title.row = Row::of(title.block, blocks, page, line);
        }
    }

    /// Look for the words of bookmarks.
    fn read_marks(&mut self, page: &Parts, number: usize, from: usize) {
        if self.marks.is_empty() {
            return;
        }
        let known: HashSet<_> = self.found[from..].iter().map(|title| title.block).collect();
        for block in page.blocks.clone() {
            if self.found.len() >= MAX_TITLES {
                break;
            }
            if self.left.contains(&block) || known.contains(&block) {
                continue;
            }
            let Some(words) = page.plain(block).filter(|said| said.title) else {
                continue;
            };
            let words = words.words.as_str();
            let told = self.mark(number, words);
            let told = told.and_then(|depth| Some((depth, page.told(block, words, number)?)));
            if let Some((depth, mut title)) = told {
                self.met.insert((number, signs_of(words)));
                title.mark = Some(depth);
                self.found.push(title);
            }
        }
    }

    /// Look for the words of the contents. Whether they are a title there depends on the numbers of the pages
    /// of all of them.
    fn read_entries(&mut self, page: &Parts, number: usize, from: usize) {
        if self.entries.is_empty() {
            return;
        }
        let known: HashSet<_> = self.found[from..].iter().map(|title| title.block).collect();
        let (mut titles, mut lines) = (HashSet::new(), HashMap::new());
        for block in page.blocks.clone() {
            if self.steps.len() >= MAX_TITLES {
                break;
            }
            if self.left.contains(&block) {
                continue;
            }
            let given = heading(page.doc, block);
            let title = given.is_some() || known.contains(&block);
            let said = || page.plain(block).filter(|said| title || said.title);
            let Some(words) = given.or_else(|| Some(said()?.words.as_str())) else {
                continue;
            };
            let mut names = names(words).into_iter().flatten();
            let Some(pages) = names.find_map(|name| self.entries.get(&name)) else {
                continue;
            };
            let steps = pages.iter().map(|page| number as i64 - i64::from(*page));
            if title {
                self.steps.extend(steps.map(|step| (step, block)));
                titles.insert(signs_of(words));
            } else if let Some(told) = page.told(block, words, number) {
                // A list in front of the titles of a page can have the same words: the last ones count.
                lines.insert(signs_of(words), (told, steps.collect::<Vec<_>>()));
            }
        }
        lines.retain(|words, _| !titles.contains(words));
        let mut lines: Vec<_> = lines.into_values().collect();
        lines.sort_unstable_by_key(|(title, _)| title.block);
        for (mut title, steps) in lines {
            let steps = steps.into_iter().map(|step| (step, title.block));
            self.steps.extend(steps);
            (title.sure, title.shows, title.entry) = (false, false, true);
            self.found.push(title);
        }
    }

    /// Look for titles in light type: they have a number and a font of their own, or larger letters than
    /// the text below them.
    fn read_light(&mut self, page: &Parts, number: usize, from: usize) {
        let known: HashSet<_> = self.found[from..].iter().map(|title| title.block).collect();
        let mut count = 0;
        for block in page.blocks.start..page.blocks.end.saturating_sub(1) {
            if self.found.len() >= MAX_TITLES || count >= BOLD {
                break;
            }
            // Lines that stand below each other in a paragraph are a list or an address.
            let text = page.doc.blocks.get(block);
            let text = text.and_then(|block| page.doc.block_text(block));
            let known = self.left.contains(&block) || known.contains(&block);
            if known || text.is_some_and(|text| text.trim().contains('\n')) {
                continue;
            }
            let said = page.plain(block).filter(|said| !said.marked && said.title);
            let Some((said, place)) = said.zip(Place::of(page.boxes, block)) else {
                continue;
            };
            let words = said.words.as_str();
            count += 1;
            let (small, parts) = look(words);
            let Some(print) = page.print(place, parts).filter(|print| !print.bold) else {
                continue;
            };
            let above = Some(block)
                .filter(|b| *b > page.blocks.start)
                .map(|b| b - 1);
            let size = (place, print.size);
            if above.is_some_and(|above| unfinished(page.doc, page.boxes, above, size)) {
                continue;
            }
            let Some((sure, shows)) = page.light((words, place, &print), parts) else {
                continue;
            };
            self.found.push(Title {
                block,
                page: number,
                look: Look {
                    size: half_points(print.size),
                    light: true,
                    small,
                },
                parts,
                sure,
                shows,
                face: print.face.max(1),
                under: false,
                mark: None,
                entry: false,
                row: Row::default(),
                side: print.side,
                star: print.star,
                key: words.chars().filter(|c| c.is_alphabetic()).collect(),
                top: place.y0.round() as i32,
                beside: String::new(),
            });
        }
    }

    /// Look for the lines of a page that name and number a part, "Article 5", and for the titles right
    /// below them.
    fn read_parts(&mut self, page: &Parts, number: usize) {
        let blocks = page.blocks.clone();
        let named = blocks.clone().map(|block| part_line(page.doc, block));
        let named: Vec<_> = named.collect();
        if named.iter().all(Option::is_none) {
            return;
        }
        let lists = page.lists(&named);
        let mut above: Option<Place> = None;
        for (block, name) in blocks.zip(&named) {
            if self.found.len() >= MAX_TITLES || self.parts.len() >= MAX_TITLES {
                break;
            }
            if self.left.contains(&block) {
                above = None;
                continue;
            }
            let given = heading(page.doc, block).is_some();
            let place = Place::of(page.boxes, block);
            let over = above.take();
            let found = match (place, name, over) {
                (Some(place), Some(_), _) if !given && !lists.contains(&block) => {
                    page.number(block, place)
                }
                (Some(place), None, Some(over)) if !given => page.title(block, place, over),
                _ => None,
            };
            if name.is_some() {
                above = place.filter(|_| given || found.is_some());
            } else if let Some((over, place)) = over.zip(place) {
                let known = self.heads.get(&block).map(|look| look.size.0 as f32 / 2.);
                let size = known.or_else(|| Some(found.as_ref()?.1.size));
                if size.is_some_and(|size| near(over, place, size)) {
                    self.parts.push(block - 1);
                }
            }
            let Some(((key, print), place)) = found.zip(place) else {
                continue;
            };
            let Some(beside) = page.beside(place, &print) else {
                continue;
            };
            // The last line of a page has no text below it, unless the page holds nothing else.
            let last = name.is_some() && block + 1 == page.blocks.end && page.blocks.len() > 1;
            self.found.push(Title {
                block,
                page: number,
                look: Look {
                    size: half_points(print.size),
                    light: !print.bold,
                    small: look(&key).0,
                },
                parts: if name.is_some() { PART } else { PLAIN },
                sure: !last,
                shows: !last,
                face: if print.bold { 0 } else { print.face.max(1) },
                under: name.is_none(),
                mark: None,
                entry: false,
                row: Row::default(),
                side: print.side,
                star: print.star,
                key,
                top: place.y0.round() as i32,
                beside,
            });
        }
    }

    /// Make headings of the titles, and give all headings their levels. Where the tags of the author name
    /// headings, only the titles get one. `named` are the pages (0-based) on which they do.
    pub fn settle(mut self, doc: &mut Document, named: &HashSet<u32>) {
        let tagged = !named.is_empty();
        self.found.sort_by_key(|title| title.block);
        let mut looks: HashMap<(Look, usize, u32), usize> = HashMap::new();
        let mut places: HashMap<(&str, i32), HashSet<usize>> = HashMap::new();
        for title in &self.found {
            let look = (title.look, title.parts, title.face);
            *looks.entry(look).or_default() += usize::from(title.shows);
            for top in heights(title.top) {
                let words = [&title.key, &title.beside].into_iter();
                for words in words.filter(|words| !words.is_empty()) {
                    let pages = places.entry((words.as_str(), top)).or_default();
                    pages.insert(title.page);
                }
            }
        }
        // Most pages with the words of the contents have the same distance to the number behind these.
        let mut steps: HashMap<i64, HashSet<usize>> = HashMap::new();
        for (step, block) in &self.steps {
            steps.entry(*step).or_default().insert(*block);
        }
        let all: HashSet<_> = self.steps.iter().map(|(_, block)| *block).collect();
        let most = steps
            .into_iter()
            .max_by_key(|(step, blocks)| (blocks.len(), Reverse(*step)));
        let listed = most.map(|(_, blocks)| blocks);
        let listed = listed.filter(|blocks| blocks.len() > LIKE && blocks.len() * 2 >= all.len());
        let listed = listed.unwrap_or_default();
        let mut lists = Lists::of(doc, &self.found);
        for title in self.found.iter().filter(|title| title.shows) {
            let looks = (title.page, title.look, title.parts);
            lists.titles.entry(looks).or_default().push(title.block);
        }
        let mut titles = HashMap::new();
        for title in &self.found {
            let like = looks.get(&(title.look, title.parts, title.face));
            let like = || !title.entry && like.is_some_and(|n| *n >= LIKE) && !lists.hold(title);
            let named = title.mark.is_some() || listed.contains(&title.block);
            let known = (title.sure || named || like())
                && !lists.contents(title)
                && (named || !lists.field(title));
            let once = |words: &str, most: usize| {
                let pages = places.get(&(words, title.top));
                pages.is_none_or(|pages| pages.len() < most)
            };
            // Light type without a number says less of a title: on two pages it is a running head.
            let light = title.face != 0 && title.parts == PLAIN && !title.under;
            // So is a number that changes from page to page, beside words that do not.
            let once = named
                || once(&title.key, PAGES - usize::from(light))
                    && (title.beside.is_empty() || once(&title.beside, 2));
            let above = title.block.wrapping_sub(1);
            let part = || titles.contains_key(&above) || heading(doc, above).is_some();
            if known && once && (!title.under || part()) {
                titles.insert(title.block, title.look);
            }
        }
        let marks = self
            .found
            .iter()
            .filter_map(|title| Some((title.block, title.mark?)));
        self.depths.extend(marks);
        // Without bookmarks the numbers of the titles that the contents name say how deep these stand.
        if self.depths.is_empty() {
            let deep = |block: &usize| Some((*block, depth(&line(doc, *block)?)?));
            self.depths = listed.iter().filter_map(deep).collect();
        }
        let mut heads = Heads {
            running: self.running,
            depths: self.depths,
            ..Heads::default()
        };
        // The title right below the number of a part belongs to it, unless it has a number of its own.
        let look = |block: usize| {
            let given = || self.heads.get(&block).copied().unwrap_or(UNSEEN);
            let title = titles.get(&block).copied();
            title.or_else(|| heading(doc, block).map(|_| given()))
        };
        for number in self.parts {
            let title = number + 1;
            let Some((above, below)) = look(number).zip(look(title)) else {
                continue;
            };
            let words = line(doc, title);
            if words.is_some_and(|words| rank(&words).is_none()) {
                match above.size <= below.size {
                    true => heads.titles.insert(number, title),
                    false => heads.numbers.insert(title, number),
                };
            }
        }
        let tied: HashSet<_> = (heads.titles.values().chain(heads.numbers.values()))
            .copied()
            .collect();
        let mut running = HashSet::new();
        if !tagged {
            running = running_heads(&self.edges, self.pages);
        }
        // A heading of the author can have words that stand apart.
        let author = |block: &usize| match doc.blocks[*block].source {
            Source::Page { page } => named.contains(&(page.saturating_sub(1) as u32)),
            _ => false,
        };
        running.extend(self.strays.into_iter().filter(|block| !author(block)));
        running.extend(clauses(doc));
        // On how many pages the same words are a heading, and the last of them.
        let mut again: HashMap<String, (usize, usize)> = HashMap::new();
        for (i, block) in doc.blocks.iter().enumerate() {
            let title = titles.get(&i);
            let given = block.level.filter(|_| block.kind == Kind::Heading);
            let known = || self.heads.get(&i).copied().unwrap_or(UNSEEN);
            let runs = running.contains(&i);
            match (title, given) {
                (None, Some(level)) if tagged && !runs => drop(heads.given.insert(i, level)),
                (Some(_), _) | (_, Some(_)) if runs || tied.contains(&i) => {}
                (Some(look), _) => heads.looks.entry(*look).or_default().push(i),
                (None, Some(_)) => heads.looks.entry(known()).or_default().push(i),
                (None, None) => continue,
            }
            let text = doc.block_text(block).unwrap_or_default().replace('*', "");
            let parts = rank(text.trim_start_matches(['#', ' ']));
            if let Some(parts) = parts.filter(|_| !runs) {
                heads.parts.insert(i, parts);
            }
            if let Source::Page { page } = block.source {
                heads.pages.insert(i, page);
                let (pages, last) = again.entry(signs(&text)).or_default();
                *pages += usize::from(*last != page);
                *last = page;
            }
        }
        // What stands above every page says nothing of the headings below it.
        for i in heads.looks.values().flatten() {
            let text = doc.block_text(&doc.blocks[*i]).unwrap_or_default();
            let known = again.get(&signs(text));
            if known.is_some_and(|(pages, _)| *pages >= PAGES) {
                heads.running.insert(*i);
            }
        }
        let mut levels = heads.levels();
        levels.retain(|i, level| doc.blocks[*i].level != Some(*level));
        levels.extend(running.into_iter().map(|block| (block, 0)));
        if !levels.is_empty() {
            let stars = self.found.iter().filter(|title| title.star);
            write(doc, &levels, &stars.map(|title| title.block).collect());
        }
    }
}

/// A short paragraph: its words without the signs of bold type, whether all of them are in bold type, and
/// whether they can be a title.
struct Said {
    words: String,
    marked: bool,
    title: bool,
}

/// A page with lines that name and number the parts of the text.
struct Parts<'a> {
    doc: &'a Document,
    boxes: &'a Map<String, Value>,
    drawn: &'a Drawn<'a>,
    height: f32,
    desk: &'a Desk,
    blocks: &'a Range<usize>,
    /// Its weight tells a line from the others.
    weighs: bool,
    /// The font and the size in which most of it is set.
    face: OnceCell<u32>,
    size: OnceCell<f32>,
    /// What each block says as a line of plain words, once somebody asks.
    said: Vec<OnceCell<Option<Said>>>,
}

impl Parts<'_> {
    /// The words of a block of the page, if it is a short paragraph.
    fn plain(&self, block: usize) -> Option<&Said> {
        let said = || {
            let (words, marked) = plain(self.doc, block)?;
            let title = title(&words);
            Some(Said {
                words,
                marked,
                title,
            })
        };
        let known = self.said.get(block.checked_sub(self.blocks.start)?)?;
        known.get_or_init(said).as_ref()
    }

    /// The font in which most of the page is set.
    fn face(&self) -> u32 {
        *self.face.get_or_init(|| {
            let mut faces: HashMap<u32, usize> = HashMap::new();
            for cell in self.drawn.frame.lines.iter().flat_map(|line| &line.cells) {
                *faces.entry(cell.face).or_default() += letters(&cell.text);
            }
            let most = faces.into_iter().max_by_key(|(face, n)| (*n, *face));
            most.map_or(0, |(face, _)| face)
        })
    }

    /// The size in which most of the page is set.
    fn size(&self) -> f32 {
        let size = || text_size(&self.drawn.frame.lines);
        *self.size.get_or_init(size)
    }

    /// A line with the words of a bookmark or of the contents, if it can be a title there. The date and the
    /// authors of a paper and the entries of a list can have bookmarks as well.
    fn told(&self, block: usize, words: &str, number: usize) -> Option<Title> {
        let place = Place::of(self.boxes, block)?;
        let (small, parts) = look(words);
        let print = self.print(place, parts)?;
        let lines = &self.drawn.frame.lines;
        let own = print.bold || print.face != self.face() || print.size > STEP * self.size();
        let light = !own || number <= COVER && !print.bold;
        let name = light && small && parts == PLAIN && names_or_values(words);
        // Words beside others at the edge of a page are its running head, if no text is near below them.
        let barred = person(words)
            || parts == PLAIN && day(words)
            || !own && !apart(lines, place, &print)
            || print.edge && step_below(lines, place, &print) > 2.5 * print.size
            || (print.edge || name) && !running_below(lines, (words, place, &print))
            || small
                && parts == PLAIN
                && names_or_values(words)
                && (signed(lines, place, &print)
                    || number <= COVER && on_title_page(lines, place, &print));
        (!barred).then(|| Title {
            block,
            page: number,
            look: Look {
                size: half_points(print.size),
                light: !print.bold,
                small,
            },
            parts,
            sure: true,
            shows: own,
            face: if print.bold { 0 } else { print.face.max(1) },
            under: false,
            mark: None,
            entry: false,
            row: Row::default(),
            side: print.side,
            star: print.star,
            key: words.chars().filter(|c| c.is_alphabetic()).collect(),
            top: place.y0.round() as i32,
            beside: String::new(),
        })
    }

    /// The lines that stand in a list of such lines, as in a table of contents: right below each other, or
    /// three of them with a few words between each two.
    fn lists(&self, named: &[Option<String>]) -> HashSet<usize> {
        let lines = named.iter().zip(self.blocks.clone());
        let lines: Vec<_> = lines
            .filter_map(|(name, block)| Some((name.as_ref()?, block)))
            .collect();
        let words = |block| {
            let text = self
                .doc
                .blocks
                .get(block)
                .and_then(|b| self.doc.block_text(b));
            text.is_some_and(|text| !running(text) && !text.trim_end().ends_with(STOPS))
        };
        let next = |a: &(&String, usize), b: &(&String, usize)| {
            a.0 == b.0 && (b.1 == a.1 + 1 || b.1 == a.1 + 2 && words(a.1 + 1))
        };
        let rows = lines.chunk_by(next);
        let lists = rows.filter(|row| match row {
            [a, b] => b.1 == a.1 + 1,
            row => row.len() > 2,
        });
        lists.flatten().map(|(_, block)| *block).collect()
    }

    /// The letters and the print of a line that names and numbers a part, if it stands by itself.
    fn number(&self, block: usize, place: Place) -> Option<(String, Print)> {
        let below = (block + 1..self.blocks.end).take(NEXT);
        let mut below = below.filter_map(|next| self.doc.block_text(self.doc.blocks.get(next)?));
        let first = below.next().unwrap_or_default();
        // In a table of contents the title below it ends with the number of a page.
        let entry = |text: &str| text.lines().take(LINES).any(entry);
        if entry(first) || !running(first) && below.any(entry) {
            return None;
        }
        let print = self.print(place, PART)?;
        // "Article 5" can go on as "of the Treaty", or have its text beside it.
        let next = || Place::of(self.boxes, block + 1);
        let small = first.starts_with(char::is_lowercase);
        if small && next().is_none_or(|next| near(place, next, print.size))
            || running(first) && next().is_some_and(|next| beside(place, next, print.size))
        {
            return None;
        }
        let apart = apart(&self.drawn.frame.lines, place, &print);
        apart.then(|| Some((line_signs(self.doc, block)?, print)))?
    }

    /// The words and the print of a line right below such a line, if it is set apart from the text.
    fn title(&self, block: usize, place: Place, above: Place) -> Option<(String, Print)> {
        let (words, _) = plain(self.doc, block)?;
        let inside = words
            .strip_prefix('(')
            .and_then(|words| words.strip_suffix(')'));
        if !title(inside.unwrap_or(&words)) {
            return None;
        }
        let print = self.print(place, PLAIN)?;
        // The list of the annexes: "A. Scope", "B. Terms".
        let below = line_below(&self.drawn.frame.lines, place, &print);
        if below.is_some_and(|below| follows(&words, &below)) {
            return None;
        }
        let capitals = !words.contains(char::is_lowercase) && words.contains(char::is_uppercase);
        // A font of its own over running text: a line of a sentence can have another one below it as well.
        let own = || {
            let lines = &self.drawn.frame.lines;
            let below = cell_below(lines, place, &print);
            below.is_none_or(|below| {
                below.face != print.face && running_below(lines, (&words, place, &print))
            }) || part_line(self.doc, block + 1).is_some()
        };
        let apart = capitals || print.bold && self.weighs || own();
        (near(above, place, print.size) && apart).then_some((words, print))
    }

    /// What the type of a title in light letters says: whether it is one by itself, and whether it shows
    /// how the titles of the file look. None if it looks like the text.
    fn light(
        &self,
        (words, place, print): (&str, Place, &Print),
        parts: usize,
    ) -> Option<(bool, bool)> {
        let lines = &self.drawn.frame.lines;
        let below = cell_below(lines, place, print)?;
        let larger = print.size - below.size >= LARGER;
        if !larger && parts == PLAIN {
            return None;
        }
        let count = numbers(words);
        let next = |line: &str| count.is_some() && numbers(line) == count || follows(words, line);
        if let Some((step, above, words)) = line_above(lines, place, print) {
            // A line of a list or a table of contents has the next one above it.
            let alike = above.face == print.face && (above.size - print.size).abs() < 0.5;
            if alike && (parts == PLAIN || depth(&words) == Some(parts) || next(&words)) {
                return None;
            }
            // The post of a person and the street of a firm stand right below the name.
            let name = above.bold || above.size - print.size > 0.3;
            if name && parts == PLAIN && step < TIGHT * print.size {
                return None;
            }
        }
        let own = || below.face != print.face && self.face() != print.face;
        let step = print.size >= STEP * below.size;
        let below = line_below(lines, place, print).unwrap_or_default();
        // The next paragraph with a number is no text of this one.
        let text = || {
            !next(&below)
                && !row_below(lines, place, print)
                && running_below(lines, (words, place, print))
        };
        match parts {
            PLAIN if !(own() || step && !mailbox(lines, place, print)) => None,
            PLAIN if formula(words) || !text() => None,
            // The label of a drawing can stand above its caption.
            PLAIN => Some((false, titles::title(&below).is_none())),
            // "１．概要" in a font without serifs. An item of a list can have one as well.
            1 => (own() && text()).then_some((larger, true)),
            _ if own() => Some(text()).map(|text| (text, text)),
            _ => (larger && text()).then_some((true, true)),
        }
    }

    /// The words beside a line at the edge of its page, if they stand on one side of it. A line between
    /// words of others is a part of a running head or foot: "Rules of the harbour, Annex 2, 14 May".
    fn beside(&self, place: Place, print: &Print) -> Option<String> {
        if !print.edge {
            return Some(String::new());
        }
        let cells = self.drawn.frame.lines[print.lines.start].cells.iter();
        let (left, others): (Vec<_>, Vec<_>) = cells
            .filter(|cell| cell.x1 <= place.x0 || cell.x0 >= place.x1)
            .partition(|cell| cell.x1 <= place.x0);
        let words = left
            .iter()
            .chain(&others)
            .flat_map(|cell| cell.text.chars());
        let words = || words.filter(|c| c.is_alphanumeric()).collect();
        (left.is_empty() || others.is_empty()).then(words)
    }

    /// The print of a paragraph, if it is no running head and stands in no table.
    fn print(&self, place: Place, parts: usize) -> Option<Print> {
        let lines = &self.drawn.frame.lines;
        let print = alone(lines, place, self.height, (Weight::Any, parts))?;
        let running = self.desk.first_copy(&place.rect(self.height));
        (!running && !self.drawn.in_table(self.height, (place, &print))).then_some(print)
    }
}

/// The name of the part that a short line names and numbers, if it holds nothing else: "Article 5". A law
/// that changes another one can quote the next one right below it: "Annex I", "“Annex IVa".
fn part_line(doc: &Document, block: usize) -> Option<String> {
    let text = doc.block_text(doc.blocks.get(block)?)?;
    if text.len() > SIGNS {
        return None;
    }
    let words = line(doc, block)?;
    let part = parts::part(&words).filter(|part| part.title.is_empty())?;
    let quote = if words.starts_with(OPENING) {
        "“"
    } else {
        ""
    };
    (!parts::vague(part.name)).then(|| format!("{quote}{}", part.name.to_lowercase()))
}

/// The headings of a file, by their blocks.
#[derive(Default)]
struct Heads {
    looks: BTreeMap<Look, Vec<usize>>,
    /// Those that keep their level.
    given: BTreeMap<usize, u8>,
    /// How many numbers their numbers have.
    parts: BTreeMap<usize, usize>,
    pages: HashMap<usize, usize>,
    /// Those whose words are a heading on several pages, or stand above them.
    running: HashSet<usize>,
    /// The titles right below the numbers of parts, by those: one step below them.
    titles: HashMap<usize, usize>,
    /// The numbers of parts above titles in larger type, by those: on the same step.
    numbers: HashMap<usize, usize>,
    /// How deep the bookmarks stand that have the words of a heading.
    depths: BTreeMap<usize, usize>,
}

impl Heads {
    /// One level for each heading. A file whose headings stand on more steps than there are levels keeps the
    /// steps that have most of them.
    fn levels(&self) -> BTreeMap<usize, u8> {
        let most = match self.given.is_empty() {
            true => STEPS,
            false => LEVELS,
        };
        let mut levels = self.steps(most);
        self.squeeze(&mut levels);
        self.follow(&mut levels);
        levels
    }

    /// Brings the steps down to six: the one with the fewest headings and the one above it become one level,
    /// time and again. On a title page each line can be a step of its own, and all chapters would share the
    /// last level with their sections. The title of the file stays alone.
    fn squeeze(&self, levels: &mut BTreeMap<usize, u8>) {
        // The last step of each level, and how many headings it has. One that stands on every page is worth
        // no level of its own.
        let mut steps: BTreeMap<usize, usize> = BTreeMap::new();
        for (block, step) in levels.iter() {
            let own = usize::from(!self.running.contains(block));
            *steps.entry(usize::from(*step)).or_default() += own;
        }
        let mut groups: Vec<(usize, usize)> = steps.into_iter().collect();
        let first = groups.first().map_or(1, |(step, _)| *step);
        if groups
            .last()
            .is_none_or(|(step, _)| *step <= usize::from(LEVELS))
        {
            return;
        }
        while groups.len() > 2 && first + groups.len() > usize::from(LEVELS) + 1 {
            let least = (1..groups.len()).min_by_key(|n| groups[*n].1).unwrap_or(1);
            let above = (least - 1).max(1);
            let (step, count) = groups.remove(above + 1);
            groups[above] = (step, groups[above].1 + count);
        }
        for level in levels.values_mut() {
            let group = groups.partition_point(|(last, _)| *last < usize::from(*level));
            *level = (first + group) as u8;
        }
    }

    /// The step of each look: one below the step that half of its headings stand under. A heading with a
    /// number is one step below the one whose section its number names.
    fn steps(&self, most: u8) -> BTreeMap<usize, u8> {
        let mut above = self.given.clone();
        let mut out = BTreeMap::new();
        // What belongs to a heading of this level.
        let tied = |block: &usize, level: u8| {
            let title = self
                .titles
                .get(block)
                .map(|title| (*title, (level + 1).min(most)));
            title.or_else(|| self.numbers.get(block).map(|number| (*number, level)))
        };
        for (block, level) in &self.given {
            out.extend(tied(block, *level).filter(|(block, _)| !self.given.contains_key(block)));
        }
        above.extend(&out);
        for blocks in self.looks.values() {
            let mut under = [0usize; STEPS as usize + 1];
            for block in blocks {
                let last = above.range(..block).next_back().map(|(_, level)| *level);
                // The kind of an article that stands above its title is no title of the file.
                let page = |block| self.pages.get(block);
                let below = || (above.keys().next()).filter(|first| page(first) == page(block));
                let level = last.or_else(|| below().map(|_| 1)).unwrap_or(0);
                under[usize::from(level.min(most))] += 1;
            }
            let mut sum = 0;
            let deepest = (0..under.len()).rev().find(|level| {
                sum += under[*level];
                sum * 2 >= blocks.len()
            });
            let level = (deepest.unwrap_or(0) as u8 + 1).min(most);
            // A look of one heading heads no other look, unless it is the title of the file.
            let known = blocks
                .iter()
                .flat_map(|block| [Some((*block, level)), tied(block, level)]);
            let known: Vec<_> = known.flatten().collect();
            if blocks.len() > 1 || above.is_empty() {
                let known = known
                    .iter()
                    .filter(|(block, _)| !self.running.contains(block));
                above.extend(known.copied());
            }
            out.extend(known);
        }
        // The levels of the last headings by how many numbers they have.
        let mut chain = [0u8; 8];
        for (block, &parts) in self.parts.iter().filter(|(_, parts)| **parts < 8) {
            let section = chain[..parts].iter().rev().find(|level| **level > 0);
            if let Some(level) = out.get_mut(block) {
                *level = section.map_or(*level, |section| (section + 1).min(most));
            }
            let block = self.titles.get(block).unwrap_or(block);
            let level = out.get(block).or_else(|| self.given.get(block));
            chain[parts] = level.copied().unwrap_or(0);
            chain[parts + 1..].fill(0);
        }
        out
    }

    /// Follow the bookmarks: most headings of one depth have one level, and that is the level of the others
    /// that stand below it. The titles behind the last chapter often have smaller letters, so that those
    /// with others under them say more. None goes down by itself, as an outline can hang the first title
    /// under the one before it.
    fn follow(&self, levels: &mut BTreeMap<usize, u8>) {
        let mut depths: BTreeMap<usize, [[usize; 7]; 2]> = BTreeMap::new();
        let mut next = 0;
        for (block, depth) in self.depths.iter().rev() {
            let level = levels.get(block).or_else(|| self.given.get(block));
            if let Some(level) = level {
                let level = usize::from(*level).min(6);
                let [all, above] = depths.entry(*depth).or_default();
                all[level] += 1;
                above[level] += usize::from(next > *depth);
                next = *depth;
            }
        }
        let most = |levels: &[usize; 7]| {
            let most = (0..7u8)
                .rev()
                .max_by_key(|level| levels[usize::from(*level)])?;
            let count = levels[usize::from(most)];
            (count * 2 >= levels.iter().sum::<usize>()).then_some((most, count))
        };
        // The level of each depth, and whether its headings look like those of the depth above it.
        let mut steps: BTreeMap<usize, (u8, bool)> = BTreeMap::new();
        let (mut last, mut high) = (0, 0);
        for (depth, [all, above]) in &depths {
            let chapters = most(above).filter(|(_, count)| *count >= LIKE);
            let Some((level, count)) = chapters.or_else(|| most(all)) else {
                return;
            };
            let alike = level <= last;
            // An outline can have an order of its own, where titles stand under those of a lower level.
            if level < high || alike && count < LIKE {
                return;
            }
            high = level;
            last = if alike { (last + 1).min(6) } else { level };
            steps.insert(*depth, (last, alike));
        }
        if steps.len() < 2 {
            return;
        }
        // Where the headings of a look and a level go, and how many of them there are.
        let mut moves: HashMap<(Look, u8), ([usize; 7], usize)> = HashMap::new();
        let looks = self.looks.iter();
        let looks =
            looks.flat_map(|(look, blocks)| blocks.iter().map(move |block| (*block, *look)));
        let looks: HashMap<usize, Look> = looks.collect();
        let before = levels.clone();
        for (block, level) in levels.iter_mut() {
            let moved = looks
                .get(block)
                .map(|look| moves.entry((*look, *level)).or_default());
            let step = self.depths.get(block).and_then(|depth| steps.get(depth));
            if let Some((step, alike)) = step {
                *level = if *alike { *step } else { (*step).min(*level) };
            }
            if let Some((goals, all)) = moved {
                *all += 1;
                goals[usize::from(*level).min(6)] += usize::from(step.is_some());
            }
        }
        // One without a bookmark goes with most of its look, or stays below the title that it stood under.
        let mut path: Vec<(u8, u8)> = Vec::new();
        let mut all = self.given.clone();
        all.extend(&before);
        for (block, old) in all {
            while path.last().is_some_and(|(above, _)| *above >= old) {
                path.pop();
            }
            let mut now = old;
            if let Some(level) = levels.get_mut(&block) {
                if !self.depths.contains_key(&block) {
                    let moved = looks.get(&block).and_then(|look| moves.get(&(*look, old)));
                    let goal =
                        moved.and_then(|(goals, all)| most(goals).filter(|m| m.1 * 2 > *all));
                    let least = path.last().map_or(0, |(_, above)| (above + 1).min(6));
                    *level = goal.map_or(least.max(*level), |(level, _)| level);
                }
                now = *level;
            }
            path.push((old, now));
        }
    }
}

/// The letters and digits of a heading.
fn signs(words: &str) -> String {
    words.chars().filter(|c| c.is_letter_or_digit()).collect()
}

fn half_points(size: f32) -> Reverse<u32> {
    Reverse((size * 2.).round() as u32)
}

/// How many numbers the number of a heading has: "2.1 Method" has two, "Section 2: Method" has one.
fn rank(words: &str) -> Option<usize> {
    let digits = |number: &str| number.bytes().all(|b| b.is_ascii_digit());
    let words = unstopped(words);
    let part = || parts::part(words).filter(|part| !part.number.is_empty() && digits(part.number));
    depth(words).or_else(|| part().map(|_| 1))
}

/// The words of a heading.
fn heading(doc: &Document, block: usize) -> Option<&str> {
    let found = (doc.blocks.get(block)).filter(|b| b.kind == Kind::Heading)?;
    Some(doc.block_text(found)?.trim_start_matches(['#', ' ']))
}

/// How the printed words of a heading look.
fn printed(lines: &[Line], place: Place, height: f32, words: &str) -> Option<Look> {
    let (top, bottom) = (height - place.y0, height - place.y1);
    let from = lines.partition_point(|line| line.y > top);
    let lines = lines[from..].iter().take(AROUND);
    let lines = lines.take_while(|line| line.y >= bottom - 1.);
    let (mut size, mut light) = (0f32, false);
    for cell in lines.flat_map(|line| line.cells.iter().take(CELLS)) {
        let inside = (place.x0 - 1.5..=place.x1 + 1.5).contains(&((cell.x0 + cell.x1) / 2.));
        let count = letters(&cell.text);
        if inside && count > 0 {
            size = size.max(cell.size);
            light |= count > 1 && !cell.bold;
        }
    }
    (size > 0.).then(|| Look {
        size: half_points(size),
        light,
        small: look(words).0,
    })
}

/// Whether some words of a heading are not level on a page of level text. A running head at the side of a wide
/// table is set so, and so are the tab at the edge of a page and the labels of a drawing. The title of a page
/// can be, in letters much larger than its text.
fn aslant(
    sheet: &Sheet,
    (words, place, height): (&str, Place, f32),
    text: &mut dyn FnMut() -> f32,
) -> bool {
    let place = Area {
        x0: place.x0,
        y0: height - place.y1,
        x1: place.x1,
        y1: height - place.y0,
    };
    let mut runs = sheet.aslant(place).peekable();
    runs.peek().is_some() && {
        let (words, most) = (signs(words), HEAD * text());
        let runs = runs.filter(|run| run.size < most);
        let mut runs = runs.map(|run| signs(&run.words));
        runs.any(|run| run.len() > 1 && words.contains(&run))
    }
}

/// How many pieces the words of a heading are that stand too far apart to belong together, as the names of
/// columns, the fields of a form, the words of a running foot and the labels of a drawing do.
fn scattered(
    lines: &[Line],
    (words, place, height): (&str, Place, f32),
    ends: [f32; 2],
) -> Option<usize> {
    let (top, bottom) = (height - place.y0, height - place.y1);
    let from = lines.partition_point(|line| line.y > top);
    let inside =
        |cell: &&Cell| (place.x0 - 1.5..=place.x1 + 1.5).contains(&((cell.x0 + cell.x1) / 2.));
    let rows = lines[from..].iter().take(AROUND);
    let rows = rows.take_while(|line| line.y >= bottom - 1.);
    let rows = rows.map(|line| (line.y, line.cells.iter().filter(inside).take(CELLS)));
    let rows = rows.map(|(y, row)| (y, row.collect::<Vec<_>>()));
    let rows = rows.filter(|(_, row)| !row.is_empty()).take(LINES);
    let rows: Vec<_> = rows.collect();
    // The box of a heading can hold other lines.
    let own = || {
        let printed = rows.iter().flat_map(|(_, row)| row);
        printed.map(|cell| signs(&cell.text)).collect::<String>() == signs(words)
    };
    // A number and the name of a part can stand apart from the words behind them.
    let number = |text: &str| {
        let part = || parts::part(text).is_some_and(|part| part.title.is_empty());
        letters(text) < 2 || roman(text) || part()
    };
    match &rows[..] {
        [(y, row)] => {
            let all = pieces(row);
            let from = all.iter().take_while(|(_, text)| number(text)).count();
            let (_, more) = all[from..].split_first()?;
            let gaps = || more.iter().map(|(gap, _)| *gap);
            let widest = gaps().fold(0., f32::max);
            // A title can have something in smaller letters beside it.
            let others = row[1..].iter().map(|cell| cell.size).reduce(f32::max);
            let title = others.is_some_and(|size| row[0].size > STEP * size);
            if widest <= FAR || title || !own() {
                return None;
            }
            let apart = match more {
                [(_, value)] => {
                    let edge = ends.iter().any(|end| (end - y).abs() < 1.);
                    edge || letters(value) < 2 && !year(value)
                }
                // The words of a title drawn out to the width of its column have the same gaps.
                _ => widest - gaps().fold(f32::MAX, f32::min) > 0.1,
            };
            apart.then_some(more.len() + 1)
        }
        // Two lines of a title stand below each other.
        [(_, above), (_, below)] => {
            let edges = |row: &[&Cell]| (row[0].x0, row[row.len() - 1].x1);
            let ((a0, a1), (b0, b1)) = (edges(above), edges(below));
            let (first, second) = (above[0].size, below[0].size);
            let apart = (b0 - a1).max(a0 - b1) > FAR * first.max(second);
            let title = first > STEP * second || above.iter().all(|cell| number(&cell.text));
            (apart && !title && own()).then_some(2)
        }
        _ => None,
    }
}

/// Whether words hold a year of the last century or this one: "2019", "2019/20".
fn year(words: &str) -> bool {
    let mut numbers = words.split(|c: char| !c.is_ascii_digit());
    numbers.any(|n| n.len() == 4 && (n.starts_with("19") || n.starts_with("20")))
}

/// The pieces of a printed line, with the gap in front of each in times the size of its type.
fn pieces<'a>(row: &[&'a Cell]) -> Vec<(f32, &'a str)> {
    let mut out = Vec::new();
    let mut end = None;
    for cell in row {
        let mut gap = end.map_or(0., |end| (cell.x0 - end) / cell.size.max(1.));
        let mut text = cell.text.trim();
        while let Some(at) = text.find("  ") {
            let rest = text[at..].trim_start();
            out.push((gap, &text[..at]));
            gap = SPACE * (text.len() - at - rest.len()) as f32;
            text = rest;
        }
        out.push((gap, text));
        end = Some(cell.x1);
    }
    out
}

/// The letters and digits of a title, and those behind its number, which its bookmark can leave out.
fn names(words: &str) -> [Option<String>; 2] {
    let words = words.trim();
    let bare = numbered_title(words).or_else(|| lettered(words));
    [Some(signs_of(words)), bare.map(signs_of)]
}

/// The letters and digits of a title in small letters.
fn signs_of(words: &str) -> String {
    let signs = words.chars().filter(|c| c.is_alphanumeric());
    signs.flat_map(char::to_lowercase).collect()
}

/// Whether words are a day, perhaps with a place, or a month of a year: "Kiel, 14.05.2019", "July 2015".
fn day(words: &str) -> bool {
    looks::dated(words) || year(words) && looks::count(words) < 3
}

/// Whether a title has small letters, and how many numbers its number has.
fn look(words: &str) -> (bool, usize) {
    let small = words.contains(char::is_lowercase) || !words.contains(char::is_uppercase);
    (small, depth(words).unwrap_or(PLAIN))
}

/// The words of a heading that has the level of its number, "2.1 Method".
fn numbered(doc: &Document, block: usize) -> Option<&str> {
    let found = (doc.blocks.get(block)).filter(|b| b.kind == Kind::Heading)?;
    let words = doc.block_text(found)?.trim_start_matches(['#', ' ']);
    let parts = depth(words).filter(|parts| *parts > 1)?;
    (found.level == Some((3 + parts).min(6) as u8)).then_some(words)
}

/// Whether the words of a title go on in the next block: they end in a small word, or that block begins
/// with a small letter, is another line in bold type without a number, or is one of a list of contents.
/// Behind a colon stands the value of a label.
fn cut(doc: &Document, (words, next): (&str, usize)) -> bool {
    let text = doc.blocks.get(next).and_then(|b| doc.block_text(b));
    let text = text.unwrap_or_default();
    let counted = |words: &str| {
        let mut first = words.split_whitespace().take(2);
        first.any(|word| word.contains(char::is_numeric))
    };
    let line = plain(doc, next).filter(|(words, bold)| *bold && title(words) && !counted(words));
    let first = text.trim_start_matches(['*', '_', '[']);
    small_end(words)
        || line.is_some()
        || first.starts_with(|c: char| c.is_lowercase() || c == ':')
        || text.contains(".....")
}

/// Whether a line in capitals begins a title that goes on below it in parts of its own, as that of a law
/// does: "REGULATION (EU) 2026/787", "of 8 April 2026", "on the sale of boats". All of them are bold and
/// have the same middle.
fn act(
    doc: &Document,
    boxes: &Map<String, Value>,
    (words, title): (&str, Place),
    below: Range<usize>,
) -> bool {
    if words.contains(char::is_lowercase) || letters(words) < FIRST {
        return false;
    }
    let bold = |block: usize| {
        let found = doc.blocks.get(block).filter(|b| b.kind == Kind::Text)?;
        let text = doc.block_text(found)?.trim();
        let whole = text.strip_prefix("**")?.strip_suffix("**")?;
        (!whole.contains("**")).then_some(whole)
    };
    let mut parts = below.map_while(|block| Some((bold(block)?, Place::of(boxes, block)?)));
    let parts: Vec<_> = parts.by_ref().take(BEHIND + 1).collect();
    let Some((first, _)) = parts.first().filter(|_| parts.len() <= BEHIND) else {
        return false;
    };
    // The next part is no sentence of its own, or a date.
    let year = |word: &str| {
        let word = word.trim_matches(|c: char| !c.is_ascii_digit());
        word.len() == 4 && (word.starts_with("19") || word.starts_with("20"))
    };
    let goes_on = first.starts_with(char::is_lowercase)
        || first.starts_with(|c: char| c == '(' || c.is_ascii_digit())
            && first.split_whitespace().any(year);
    let middle = |place: &Place| (place.x0 + place.x1 - title.x0 - title.x1).abs() < 6.;
    let address = |text: &str| ["@", "www.", "://"].iter().any(|mark| text.contains(mark));
    goes_on
        && parts
            .iter()
            .all(|(text, place)| middle(place) && !address(text))
        && parts
            .iter()
            .any(|(_, place)| (place.x0 - title.x0).abs() > 6.)
}

/// What shows a line to be the title of a section, alike for those of one kind: how many numbers it has,
/// two in "2.1 Method", or the word before its number in "Chapter 2. Method". One number alone can be
/// that of an item.
fn section(text: &str) -> Option<(usize, String)> {
    let word = || text.split_whitespace().next().map(str::to_lowercase);
    let chapter = || {
        chapter(text)
            .filter(|title| !title.is_empty())
            .and_then(|_| word())
    };
    let parts = depth(text).filter(|parts| *parts > 1);
    (parts.map(|parts| (parts, String::new()))).or_else(|| chapter().map(|word| (0, word)))
}

/// What stands behind the word for a part of a text and its number or letter: "Method" in "Chapter 2.
/// Method".
fn chapter(text: &str) -> Option<&str> {
    let (word, rest) = text.trim_start().split_once(' ')?;
    let rest = rest.trim();
    let (number, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let number = number.trim_end_matches(['.', ':', ')']).as_bytes();
    let digits = number.len() <= 3 && number.iter().all(u8::is_ascii_digit);
    let roman = number.iter().all(|b| b"IVX".contains(b));
    let letter = matches!(number, [b'A'..=b'Z']);
    let numbered = !number.is_empty() && (digits || roman || letter);
    (numbered && parts::names(word)).then_some(rest.trim_start())
}

/// A title or another short line in bold type on a page.
struct Bold {
    place: Place,
    look: Look,
}

impl Bold {
    /// A number or a field to fill in is no line of a list.
    fn of(
        doc: &Document,
        boxes: &Map<String, Value>,
        (lines, height): (&[Line], f32),
        block: usize,
    ) -> Option<Self> {
        let line = || {
            let (words, marked) = plain(doc, block)?;
            let stops = unstopped(&words).ends_with(STOPS);
            let short = !stops && words.split_whitespace().count() <= WORDS;
            let named = letters(&words) >= 2 && !words.contains("__");
            (marked && short && named).then_some(words)
        };
        let words = heading(doc, block).map(str::to_owned).or_else(line)?;
        let place = Place::of(boxes, block)?;
        let look = printed(lines, place, height, &words)?;
        Some(Self { place, look })
    }

    /// Whether this line and one `below` it are lines of one list: they look alike, begin at the same edge
    /// or have the same middle, and nothing is printed between them.
    fn above(&self, below: &Self, (lines, height): (&[Line], f32)) -> bool {
        let (a, b) = (self.place, below.place);
        let edge = (a.x0 - b.x0).abs() < 3. || (a.x0 + a.x1 - b.x0 - b.x1).abs() < 6.;
        if !edge || self.look != below.look || b.y0 < a.y1 - 2. {
            return false;
        }
        let (x0, x1) = (a.x0.min(b.x0), a.x1.max(b.x1));
        let from = lines.partition_point(|line| line.y >= height - a.y1 - 1.);
        let to = from + lines[from..].partition_point(|line| line.y > height - b.y0);
        let over = |cell: &Cell| cell.x0 < x1 && cell.x1 > x0 && letters(&cell.text) > 0;
        let between = &lines[from..to];
        between.len() <= AROUND && !between.iter().any(|line| line.cells.iter().any(over))
    }
}

/// How many titles and short bold lines stand right above and right below a title. They look like it,
/// and nothing is printed between them.
#[derive(Default)]
struct Row {
    above: usize,
    below: usize,
    /// A blank line stands between each two of them.
    wide: bool,
}

impl Row {
    fn of(
        block: usize,
        blocks: &Range<usize>,
        page: (&[Line], f32),
        line: impl Fn(usize) -> Option<Bold>,
    ) -> Self {
        let Some(title) = line(block) else {
            return Self::default();
        };
        let mut wide = true;
        let mut count = |others: &mut dyn Iterator<Item = usize>, above: bool| {
            let (mut last, mut n) = (None, 0);
            for next in others.take(ROW).map_while(&line) {
                let this = last.as_ref().unwrap_or(&title);
                let (upper, lower) = if above { (&next, this) } else { (this, &next) };
                if !upper.above(lower, page) {
                    break;
                }
                let size = title.look.size.0 as f32 / 2.;
                wide &= lower.place.y0 - upper.place.y1 > 0.6 * size;
                (last, n) = (Some(next), n + 1);
            }
            n
        };
        let above = count(&mut (blocks.start..block).rev(), true);
        let below = count(&mut (block + 1..blocks.end), false);
        Self { above, below, wide }
    }
}

/// Finds the titles of a file that stand in its lists.
struct Lists<'a> {
    doc: &'a Document,
    /// The first and the last title with the same letters and digits.
    places: HashMap<String, (usize, usize)>,
    /// The titles that a text follows, by their page and look, in their order.
    titles: HashMap<(usize, Look, usize), Vec<usize>>,
}

impl<'a> Lists<'a> {
    fn of(doc: &'a Document, titles: &[Title]) -> Self {
        let mut places = HashMap::new();
        for title in titles {
            if let Some(words) = line_signs(doc, title.block) {
                let place = places.entry(words).or_insert((title.block, title.block));
                place.1 = title.block;
            }
        }
        Self {
            doc,
            places,
            titles: HashMap::new(),
        }
    }

    /// Where the words of a line are a title for the first and for the last time.
    fn places(&self, block: usize) -> Option<(usize, usize)> {
        self.places.get(&line_signs(self.doc, block)?).copied()
    }

    /// Whether the words of a line are a title again behind it.
    fn again(&self, block: usize) -> bool {
        self.places(block).is_some_and(|(_, last)| last > block)
    }

    /// Whether a title is an entry of a list of contents without page numbers: its words are a title
    /// again behind it, and so are those of a line beside it. The title right behind such a list has its
    /// words in the list.
    fn contents(&self, title: &Title) -> bool {
        let Row { above, below, .. } = title.row;
        let beside =
            || above > 0 && self.again(title.block - 1) || below > 0 && self.again(title.block + 1);
        let first = || {
            self.places(title.block)
                .is_some_and(|(first, _)| first == title.block)
        };
        above + below + 2 >= ROW && self.again(title.block) && (!title.sure || first()) && beside()
    }

    /// Whether a title that no text follows is one of the fields of a form, with the next one right above it
    /// or below it.
    fn field(&self, title: &Title) -> bool {
        let field = |block| line(self.doc, block).is_some_and(|words| field(&words));
        // A line to write on, "Date: ____", counts though it is no line of a list.
        let blank = |block| {
            let words = plain(self.doc, block);
            words.is_some_and(|(words, marked)| marked && words.contains(BLANK))
        };
        let Row { above, below, .. } = title.row;
        let (before, behind) = (title.block.wrapping_sub(1), title.block + 1);
        !title.sure
            && field(title.block)
            && (above > 0 && field(before)
                || below > 0 && field(behind)
                || blank(before)
                || blank(behind))
    }

    /// Whether a title that no text follows is a line of another list: a name below a letter, a term with
    /// its text beside it. The first line can be the title of the list.
    fn hold(&self, title: &Title) -> bool {
        let Row { above, below, wide } = title.row;
        let part = || {
            let words = plain(self.doc, title.block);
            words.is_some_and(|(words, _)| parts::part(&words).is_some())
        };
        // A title with a number can have its text beside it, and "Chapter 4" its name below it.
        let numbered = || title.side && title.parts != PLAIN || part();
        // Titles of this look over their text on the same page show that it is one as well, if blank lines
        // part it and its neighbours.
        let look = (title.page, title.look, title.parts);
        let row = title.block - above..=title.block + below;
        let others = || {
            self.titles
                .get(&look)
                .into_iter()
                .flatten()
                .filter(|block| !row.contains(block))
        };
        let like = || wide && !title.side && others().take(LIKE).count() == LIKE;
        (above > 0 || title.side) && above + below + 1 >= ROW && !numbered() && !like()
    }
}

/// Whether a line is an entry of a table of contents: the number of a page stands behind leaders, or
/// behind the tab that is written for them.
fn entry(line: &str) -> bool {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric());
    led(line)
        || line
            .rsplit_once('\t')
            .is_some_and(|(_, behind)| number(behind.trim_end()))
}

/// Whether a line is a label with its value: "Contract: unlimited".
fn field(words: &str) -> bool {
    let value = words.split_once(COLONS);
    let value = value.filter(|(label, value)| !label.contains('(') && !value.trim().is_empty());
    value.is_some() && look(words).1 == PLAIN && parts::part(words).is_none()
}

/// The words of a heading or a short paragraph.
fn line(doc: &Document, block: usize) -> Option<String> {
    let words = heading(doc, block).map(str::to_owned);
    words.or_else(|| Some(plain(doc, block)?.0))
}

/// Its letters and digits.
fn line_signs(doc: &Document, block: usize) -> Option<String> {
    line(doc, block).map(|words| signs(&words))
}

/// The words of a short paragraph without the signs of bold type, and whether all of them are in bold
/// type in the text of the page. A number before them can have another weight.
fn plain(doc: &Document, block: usize) -> Option<(String, bool)> {
    let found = doc.blocks.get(block).filter(|b| b.kind == Kind::Text)?;
    let text = doc.block_text(found)?.trim();
    if text.len() > 4 * SIGNS || text.starts_with(['|', '<', '!', '`']) {
        return None;
    }
    let clean = |text: &str| {
        let text = text.replace('*', "");
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let words = clean(text);
    // The number before a title can have the weight of the text, and the word for a chapter as well. One
    // without a point can be that of a page or a line.
    let (number, bold) = text.split_at(text.find('*').unwrap_or(0));
    let title = numbered_title(&words).or_else(|| lettered(&words));
    let whole = title.is_some_and(|title| letters(number) == 0 && title == clean(bold));
    let part = section(&words).is_some();
    // "2. **Name:**" is an item with its label.
    if whole && !part && words.ends_with(COLONS) {
        return None;
    }
    let point = number.trim_end().ends_with(['.', ')']);
    let light = whole && (part || point)
        || chapter(number).is_some_and(str::is_empty)
        || leads(number.trim_end()) && bold.starts_with("**");
    let text = if light { bold } else { text };
    let marked = text.contains("**") && text.split("**").step_by(2).all(|t| letters(t) == 0);
    // "**Molecular weight:** 313.4" is a value with its label.
    let behind = text.rsplit("**").next().unwrap_or_default();
    if marked && behind.contains(char::is_numeric) {
        return None;
    }
    // An entry of contents.
    if written(text) {
        return None;
    }
    // A star behind the words that no star before them opens refers to a note. Those that do not come in
    // pairs are the sign of a note, or part bold words from slanted ones.
    let opening = text.len() - text.trim_start_matches('*').len();
    let closing = text.len() - text.trim_end_matches('*').len();
    let open = text.matches("**").count() % 2 == 1;
    if closing > opening || open || text.contains("\\*") {
        return None;
    }
    Some((words, marked))
}

/// Whether signs in light type can stand before a bold title: "§", a letter or a Roman number, and one of the
/// pictures that some fonts have for letters. A small letter can be the sign of an item.
fn leads(signs: &str) -> bool {
    let number = signs.trim_end_matches(['.', ')']);
    let mut letters = number.chars();
    let letter = letters.next().is_some_and(char::is_uppercase) && letters.next().is_none();
    let picture = |c: char| {
        matches!(c, '\u{2190}'..='\u{21ff}' | '\u{2300}'..='\u{27bf}' | '\u{2b00}'..='\u{2bff}')
            || ('\u{1f000}'..='\u{1faff}').contains(&c)
    };
    letter || roman(number) || matches!(signs, "§" | "§§" | "※") || {
        (1..=2).contains(&signs.chars().count()) && signs.chars().all(picture)
    }
}

/// The words of a short title with a number without the full stop behind them: "5.3 Duties of the captain.",
/// "SEC. 12. FEES." One without a number, or a long one that has small letters, is a sentence.
fn unstopped(words: &str) -> &str {
    let bare = words.strip_suffix('.').filter(|bare| {
        let part = || parts::part(bare).is_some_and(|part| !part.title.is_empty());
        let few = bare.split_whitespace().count() <= LABEL || !bare.contains(char::is_lowercase);
        few && (depth(bare).is_some() || part())
    });
    bare.unwrap_or(words)
}

/// Whether words can be a title: no sentence, no value, no caption, no address on the net and no
/// notes of a song.
fn title(text: &str) -> bool {
    let words = numbered_title(text).or_else(|| lettered(text));
    let words = words.unwrap_or(text);
    let signs = words.chars().filter(|c| !c.is_whitespace()).count();
    let count = words.split_whitespace().count();
    let first = words.trim_start_matches(OPENING);
    let opens = first.starts_with(|c: char| c.is_alphabetic() && !parts::small_letter(c));
    let last = words.trim_end_matches(CLOSING);
    let stops = last.ends_with(STOPS) && !last.ends_with("...") || last.ends_with(PAUSES);
    let lead = words.ends_with(COLONS) && count > LABEL;
    let balanced = words.matches(['(', '[']).count() == words.matches([')', ']']).count();
    let named = letters(words);
    // "Contents | 4" is a line of a table or a list of contents.
    let barred = (words.rsplit_once(" | ")).is_some_and(|(_, last)| letters(last) < 2);
    signs <= SIGNS
        && count <= WORDS
        && named >= 2
        && named * 2 >= signs
        && opens
        && balanced
        && !(stops || lead || barred || is_labels(words))
        && !(notes(words) || sentences(words) || person(words))
        && !words.ends_with(NOTES)
        && !heads_nothing(words)
        && !words.contains('@')
        && !["://", "www.", "....", "](", BLANK]
            .iter()
            .any(|mark| words.contains(mark))
        && !caption(text)
}

/// Whether the words are the names of notes, or one letter again and again: "C F G", and "œ œ œ" in a
/// font of notes.
fn notes(words: &str) -> bool {
    let words = words.split_whitespace();
    let mut names = words.map(|word| word.trim_matches(|c: char| !c.is_alphabetic()));
    let Some(first) = names.next().filter(|name| name.chars().count() == 1) else {
        return false;
    };
    let note = |name: &str| name.len() == 1 && name.bytes().all(|b| (b'A'..=b'H').contains(&b));
    let (mut same, mut notes, mut count) = (true, note(first), 1);
    for name in names {
        (same, notes, count) = (same && name == first, notes && note(name), count + 1);
    }
    count > 1 && (same || notes)
}

/// Whether words can name a person, a firm or a day, as each of them begins with a capital or a digit, or are
/// a value with its label: "Jane Doe", "Doe Labs, Ltd. - Kiel", "December 2004", "Present: Jane Doe".
fn names_or_values(words: &str) -> bool {
    let small = |word: &str| {
        let first = word.chars().find(|c| c.is_alphanumeric());
        first.is_some_and(|c| c.is_alphabetic() && !c.is_uppercase())
    };
    let mut others = words.split_whitespace().skip(1).peekable();
    let labelled = words.trim_end().trim_end_matches(COLONS).contains(COLONS);
    labelled || others.peek().is_some() && !others.any(small)
}

/// Whether a text begins with the name of a person that has an initial in it: "Dr. Jane A. Doe".
fn person(text: &str) -> bool {
    let capital = |word: &str| word.starts_with(char::is_uppercase);
    let initial = |word: &str| {
        let mut signs = word.chars();
        signs.next().is_some_and(char::is_uppercase) && signs.as_str() == "."
    };
    let whole = |word: &str| capital(word) && word.ends_with(char::is_alphabetic);
    let words: Vec<_> = text.split_whitespace().take(4).collect();
    words.windows(3).any(|w| {
        (whole(w[0]) && !parts::names(w[0]) || initial(w[0])) && initial(w[1]) && capital(w[2])
    })
}

/// The words behind the number of an article or a part, which is none of a section: "§ 3 Scope",
/// "(b) Scope", "ii. Scope", "3-1 Scope", "3) Scope" and "3.Scope".
fn lettered(text: &str) -> Option<&str> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    // "3a"
    let behind = |text: &'_ str, at: usize| -> usize {
        at + usize::from(text[at..].starts_with(|c: char| c.is_ascii_lowercase()))
    };
    let rest = match text.chars().next()? {
        '§' => {
            let text = text.trim_start_matches('§').trim_start();
            let at = Some(digits(text)).filter(|n| *n > 0)?;
            let rest = &text[behind(text, at)..];
            rest.strip_prefix('.').unwrap_or(rest)
        }
        '0'..='9' => {
            let mut at = Some(digits(text)).filter(|n| *n < 4)?;
            let first = at;
            while let Some(part) = text[at..].strip_prefix(['.', '-', '–', '−']) {
                let n = digits(part);
                if !(1..=3).contains(&n) {
                    break;
                }
                at = text.len() - part.len() + n;
            }
            let letter = |c: char| c.is_alphabetic() && !parts::small_letter(c);
            let one = text[at..].strip_prefix(['.', ')']).filter(|rest| {
                rest.starts_with(letter) || text[at..].starts_with(')') && rest.starts_with(' ')
            });
            let rest = if at > first {
                &text[behind(text, at)..]
            } else {
                one?
            };
            let rest = rest.strip_prefix(['.', ')']).unwrap_or(rest);
            // "3-1 – Scope"
            rest.trim_start_matches([' ', '–', '—', '-'])
        }
        _ => {
            let inside = text.strip_prefix(['(', '（']);
            let text = inside.unwrap_or(text);
            let roman = text.bytes().take_while(|b| b"ivxIVX".contains(b)).count();
            let one = usize::from(text.starts_with(|c: char| c.is_ascii_alphabetic()));
            // "(2) Scope", and in the wide digits of Japanese "（２）概要"
            let digit = |c: char| c.is_ascii_digit() || ('０'..='９').contains(&c);
            let number = text.find(|c| !digit(c)).unwrap_or(0);
            let few = inside.is_some() && text[..number].chars().count() < 3;
            let at = match roman {
                _ if few && number > 0 => number,
                2..=5 => roman,
                _ => one,
            };
            text[at..]
                .strip_prefix(['.', ')', '）'])
                .filter(|_| at > 0)?
        }
    };
    // A range of days goes on with its month and year.
    let words = rest.trim_start();
    let year = |word: &str| word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit());
    let dated = words.split_whitespace().nth(1).is_some_and(year);
    (!words.is_empty() && !dated).then_some(words)
}

/// Whether a sentence ends within a text. The stop of a short word is that of an abbreviation.
fn sentences(text: &str) -> bool {
    let mut long = false;
    for word in text.split_whitespace() {
        if long && word.starts_with(char::is_uppercase) {
            return true;
        }
        long = word.ends_with(['.', '!', '?']) && letters(word) > 3;
    }
    false
}

/// The size and the printed lines of a title.
struct Print {
    /// A text in no bold type begins on its first line to the right of it.
    side: bool,
    /// Other words stand on its first line, which is one of the first or last of the page and stands
    /// apart from the others.
    edge: bool,
    /// A star stands between two of its letters or digits.
    star: bool,
    size: f32,
    /// All of it is in bold type.
    bold: bool,
    /// The font of its longest piece.
    face: u32,
    lines: Range<usize>,
}

/// The weight of the type that a title has to have.
#[derive(Clone, Copy, PartialEq)]
enum Weight {
    /// The text of the page says that it is bold.
    Known,
    Bold,
    Any,
}

/// The lines of a paragraph that has them for itself. Text in another column can stand beside it, and
/// its number.
fn alone(
    lines: &[Line],
    place: Place,
    height: f32,
    (weight, parts): (Weight, usize),
) -> Option<Print> {
    let (top, bottom) = (height - place.y0, height - place.y1);
    let from = lines.partition_point(|line| line.y > top);
    let inside =
        |cell: &&Cell| (place.x0 - 1.5..=place.x1 + 1.5).contains(&((cell.x0 + cell.x1) / 2.));
    let mut found: Option<Print> = None;
    let (mut count, mut longest) = (0, 0);
    for (at, line) in lines.iter().enumerate().skip(from).take(AROUND) {
        if line.y < bottom - 1. {
            break;
        }
        if line.cells.len() > CELLS {
            return None;
        }
        let (mine, others): (Vec<_>, Vec<_>) = line.cells.iter().partition(inside);
        // "IV." can stand apart from the words behind it, as "4." can.
        let named = |c: &&&Cell| letters(&c.text) > 1 && !roman(&c.text) || parts == PART;
        let words: Vec<_> = mine.iter().filter(named).collect();
        let [words, ref more @ ..] = words[..] else {
            if mine.is_empty() {
                continue;
            }
            return None;
        };
        // "Contents   4" and "Total   2020   2021" are rows. A star of the page would be lost with
        // the signs of bold type, but not one within a word.
        let value = |c: &Cell| c.x0 >= words.x1 && c.text.contains(char::is_numeric);
        let outer = |c: &Cell| c.text.contains('*') && inner_stars(&c.text, "").contains('*');
        let row = || !more.is_empty() || mine.iter().any(|c| value(c) || outer(c));
        // "Annex ........ 12"
        let led = || {
            mine.iter()
                .any(|c| ["..", "…"].iter().any(|dots| c.text.contains(dots)))
        };
        if parts != PART && row() || weight == Weight::Any && led() {
            return None;
        }
        count += 1;
        // Lines that run over the title as well are no column beside it.
        let beside = Some((place.x0, place.x1));
        let strange = |cell: &&Cell| !counts(cell, place.x0) && !column(lines, at, cell, beside);
        let heavy = words.bold || weight == Weight::Known;
        if count > LINES || !(heavy || weight == Weight::Any) || others.iter().any(strange) {
            return None;
        }
        let print = found.get_or_insert_with(|| {
            let value = |cell: &&&Cell| !cell.bold && cell.x0 >= place.x1;
            let mut values = others.iter().filter(value).take(NEAR);
            let step = |other: &Line| (other.y - line.y).abs();
            let close = |other: &Line| step(other) > 0. && step(other) < 1.6 * words.size;
            Print {
                side: values.any(|cell| begins(lines, at, cell)),
                edge: !others.is_empty()
                    && (at < 2 || at + 2 >= lines.len())
                    && !lines[at.saturating_sub(1)..].iter().take(3).any(close),
                star: false,
                size: 1.,
                bold: true,
                face: 0,
                lines: at..at,
            }
        });
        print.lines.end = at + 1;
        print.size = print.size.max(words.size);
        print.bold &= heavy;
        print.star |= words.text.contains('*');
        if words.text.len() > longest {
            (print.face, longest) = (words.face, words.text.len());
        }
    }
    let print = found?;
    // The same type right above it: this is the second line of something.
    if parts == PLAIN && weight != Weight::Any {
        let size = print.size;
        let step = |line: &Line| line.y - lines[print.lines.start].y;
        let same =
            |c: &Cell| c.bold && c.x0 < place.x1 && c.x1 > place.x0 && (c.size - size).abs() < 0.5;
        let above = lines[..print.lines.start].iter().rev().take(AROUND);
        let mut above = above.take_while(|line| step(line) < 1.6 * size);
        if above.any(|line| step(line) > 0.5 * size && line.cells.iter().any(same)) {
            return None;
        }
    }
    Some(print)
}

/// Whether words are nothing but a number in Roman figures.
fn roman(words: &str) -> bool {
    let number = words.trim().trim_end_matches(['.', ')']);
    !number.is_empty() && number.bytes().all(|b| b"IVX".contains(&b))
}

/// Whether a line stands right below another one or beside it, as the title of "Art. 5" can.
fn near(above: Place, place: Place, size: f32) -> bool {
    beside(above, place, size) || (-1.0..2. * size).contains(&(place.y0 - above.y1))
}

/// Whether a paragraph begins on the line of another one, to the right of it.
fn beside(left: Place, place: Place, size: f32) -> bool {
    (place.y0 - left.y0).abs() < 0.5 * size && place.x0 >= left.x1
}

/// Whether a line stands apart from the text above it: there is a space between them, or a sentence
/// ends there.
fn apart(lines: &[Line], title: Place, print: &Print) -> bool {
    let y = lines[print.lines.start].y;
    let over = |c: &&Cell| c.x0 < title.x1 && c.x1 > title.x0 && letters(&c.text) > 0;
    let above = lines[..print.lines.start].iter().rev().take(AROUND);
    let mut above = above.filter_map(|line| Some((line.y - y, line.cells.iter().find(over)?)));
    above.next().is_none_or(|(step, cell)| {
        let end = cell.text.trim_end().trim_end_matches(CLOSING);
        step >= 1.6 * print.size || end.ends_with(STOPS) || end.ends_with(COLONS)
    })
}

/// The words right below a title.
fn cell_below<'a>(lines: &'a [Line], title: Place, print: &Print) -> Option<&'a Cell> {
    let y = lines[print.lines.end - 1].y;
    let below = lines[print.lines.end..].iter().take(AROUND);
    let below = below.take_while(|line| y - line.y < 4.5 * print.size);
    let over = |c: &&Cell| c.x0 < title.x1 && c.x1 > title.x0 && letters(&c.text) > 1;
    below.filter_map(|line| line.cells.iter().find(over)).next()
}

/// How far the line right below a title is.
fn step_below(lines: &[Line], title: Place, print: &Print) -> f32 {
    let over = |c: &Cell| c.x0 < title.x1 && c.x1 > title.x0 && letters(&c.text) > 0;
    let mut below = lines[print.lines.end..].iter().take(AROUND);
    let below = below.find(|line| line.cells.iter().any(over));
    below.map_or(f32::MAX, |line| lines[print.lines.end - 1].y - line.y)
}

/// The line above a title: how far it is, the first of its words that stand over the title, and all words
/// from there on.
fn line_above<'a>(
    lines: &'a [Line],
    title: Place,
    print: &Print,
) -> Option<(f32, &'a Cell, String)> {
    let y = lines[print.lines.start].y;
    let above = lines[..print.lines.start].iter().rev().take(AROUND);
    let mut above = above.filter(|line| line.y - y > 0.5 * print.size);
    let over = |c: &Cell| c.x0 < title.x1 && c.x1 > title.x0 && letters(&c.text) > 0;
    above.find_map(|line| {
        let at = line.cells.iter().position(over)?;
        // A number can stand apart from the words behind it.
        let number = |c: &Cell| c.x1 > title.x0 && c.text.contains(char::is_numeric);
        let from = at - usize::from(at > 0 && number(&line.cells[at - 1]));
        Some((line.y - y, &line.cells[at], joined(&line.cells[from..])))
    })
}

/// The words of a line, or of the end of one.
fn joined(cells: &[Cell]) -> String {
    let words = cells.iter().take(CELLS).map(|c| c.text.trim());
    words.collect::<Vec<_>>().join(" ")
}

/// Whether three words or more with gaps between them stand on the line right below a title: the names
/// of columns.
fn row_below(lines: &[Line], title: Place, print: &Print) -> bool {
    let over = |c: &&Cell| c.x0 < title.x1 && c.x1 > title.x0 && letters(&c.text) > 0;
    let mut below = lines[print.lines.end..].iter().take(AROUND);
    let count =
        below.find_map(|line| Some(line.cells.iter().filter(over).count()).filter(|n| *n > 0));
    count.is_some_and(|n| n > 2)
}

/// The words of the line right below a title.
fn line_below(lines: &[Line], title: Place, print: &Print) -> Option<String> {
    let over = |c: &Cell| c.x0 < title.x1 && c.x1 > title.x0 && letters(&c.text) > 0;
    let mut below = lines[print.lines.end..].iter().take(AROUND);
    let (line, mut at) = below.find_map(|line| Some((line, line.cells.iter().position(over)?)))?;
    while at > 0 && line.cells[at].x0 - line.cells[at - 1].x1 < print.size {
        at -= 1;
    }
    Some(joined(&line.cells[at..]))
}

/// Whether a line in the paragraphs right below another one holds an address for mail and hardly more, as
/// below the name of an author.
fn mailbox(lines: &[Line], title: Place, print: &Print) -> bool {
    let over = |c: &&Cell| c.x0 < title.x1 && c.x1 > title.x0;
    let below = lines[print.lines.end..].iter().take(BELOW);
    let mut words = below.filter_map(|line| line.cells.iter().take(CELLS).find(over));
    words.any(|cell| cell.text.contains('@') && cell.text.split_whitespace().count() <= 3)
}

/// Whether the lines around a name say that it is that of an author or a speaker: an address for mail right
/// below it, or a small word alone above it, as "by" or "and".
fn signed(lines: &[Line], title: Place, print: &Print) -> bool {
    let mail = || cell_below(lines, title, print).is_some_and(|cell| cell.text.contains('@'));
    let joint = |words: &str| {
        let word = words.trim();
        let short = (1..=4).contains(&word.chars().count());
        short && word.chars().all(char::is_lowercase)
            || ["By", "BY", "Von", "Par", "Por"].contains(&word)
    };
    mail() || line_above(lines, title, print).is_some_and(|(_, _, words)| joint(&words))
}

/// Whether two lines below a name stand in the middle of the page as it does, and something above it: on a
/// title page the author stands below the title.
fn on_title_page(lines: &[Line], title: Place, print: &Print) -> bool {
    let middle = |x: (f32, f32)| (x.0 + x.1 - title.x0 - title.x1).abs() < 2. * print.size;
    let below = lines[print.lines.end..].iter().take(AROUND);
    let mut below = below.filter_map(|line| {
        let cells = || line.cells.iter().filter(|c| letters(&c.text) > 0);
        Some((cells().next()?.x0, cells().next_back()?.x1))
    });
    let two = below.next().zip(below.next());
    two.is_some_and(|(a, b)| middle(a) && middle(b) && (a.0 - b.0).abs() > print.size)
        && line_above(lines, title, print).is_some()
}

/// How many numbers the first word of a line has: two in "11.3. Noise".
fn numbers(line: &str) -> Option<usize> {
    let word = line.split_whitespace().next()?.trim_end_matches(['.', ')']);
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    word.split('.').all(digits).then(|| word.split('.').count())
}

/// Whether two lines begin with two letters that follow each other, as those of a list do: "A. Scope" and
/// "B. Terms".
fn follows(words: &str, next: &str) -> bool {
    let letter = |text: &str| {
        let text = text.strip_prefix('(').unwrap_or(text).as_bytes();
        let ends = matches!(text.get(1), Some(b'.' | b')'));
        text.first()
            .copied()
            .filter(|b| ends && b.is_ascii_alphabetic())
    };
    letter(words).is_some_and(|b| letter(next) == Some(b + 1))
}

/// Whether words hold a sign of a formula.
fn formula(words: &str) -> bool {
    let sign = |c| {
        matches!(
            c,
            '=' | '<' | '>' | '{' | '}' | '^' | '×' | '±' | '÷' | '√' | '\u{2200}'..='\u{22ff}'
        )
    };
    words.contains(sign)
}

/// Whether nothing stands right above a cell.
fn begins(lines: &[Line], at: usize, cell: &Cell) -> bool {
    let near = |line: &&Line| line.y - lines[at].y < 1.7 * cell.size.max(1.);
    let over = |c: &Cell| c.x0 < cell.x1 && c.x1 > cell.x0 && letters(&c.text) > 0;
    let mut above = lines[..at].iter().rev().take(AROUND).take_while(near);
    letters(&cell.text) > 0 && !above.any(|line| line.cells.iter().any(over))
}

/// What a page draws, for the question whether a title stands in a row of a table.
struct Drawn<'a> {
    frame: &'a Frame,
    /// The wide boxes at the heights of their upper and lower edges.
    wide: OnceCell<Vec<(f32, &'a Area)>>,
    /// Where a line goes down, at the heights of the upper ends.
    down: OnceCell<Vec<(f32, f32)>>,
    /// How many of them are still looked at on the page.
    left: Count<usize>,
}

impl<'a> Drawn<'a> {
    fn of(frame: &'a Frame) -> Self {
        Self {
            frame,
            wide: OnceCell::new(),
            down: OnceCell::new(),
            left: Count::new(DRAWN),
        }
    }

    /// Those that stand less than `distance` from a height.
    fn near<'b, T>(&self, all: &'b [(f32, T)], y: f32, distance: f32) -> &'b [(f32, T)] {
        let from = all.partition_point(|(at, _)| *at <= y - distance);
        let to = from + all[from..].partition_point(|(at, _)| *at < y + distance);
        self.count(to - from);
        &all[from..to]
    }

    fn count(&self, n: usize) {
        self.left.set(self.left.get().saturating_sub(n));
    }

    /// Whether a title stands in a row of a table: between two rules of the same length, and from the
    /// lower one a line goes down between the cells of the next row, or both are parted between the
    /// columns. Where a page draws too much to tell, it does.
    fn in_table(&self, height: f32, (place, print): (Place, &Print)) -> bool {
        if self.left.get() == 0 {
            return true;
        }
        let (top, bottom, size) = (height - place.y0, height - place.y1, print.size);
        let over = |edge: &&Area| edge.x0 <= place.x0 + 2. && edge.x1 >= place.x1 - 2.;
        let between = |low: f32, high: f32| {
            let edges = [self.frame.edges(true), self.frame.edges(false)].into_iter();
            edges.flat_map(move |edges| {
                // From the top down.
                let from = edges.partition_point(|edge| edge.y0 > high);
                let to = from + edges[from..].partition_point(|edge| edge.y0 >= low);
                self.count(to - from);
                &edges[from..to]
            })
        };
        let above: Vec<_> = between(top - 0.5 * size, top + 1.2 * size)
            .filter(over)
            .take(RULES)
            .collect();
        if above.is_empty() {
            return false;
        }
        let row = |edge: &&Area| {
            above.iter().any(|a| {
                let ends = (a.x0 - edge.x0).abs().max((a.x1 - edge.x1).abs());
                ends < 8. && a.y0 - edge.y0 > 0.8 * size
            })
        };
        let below = between(bottom - 1.2 * size, bottom + 0.4 * size);
        let mut below = below.filter(over).filter(row).take(RULES);
        // Beside a title the row of a table is empty, or holds values.
        let cells = self.frame.lines[print.lines.clone()].iter();
        let mut others = cells
            .flat_map(|line| &line.cells)
            .filter(|c| c.x1 <= place.x0 || c.x0 >= place.x1);
        let single = others.all(|c| letters(&c.text) < 2);
        let upper: OnceCell<Vec<_>> = OnceCell::new();
        let parted = |edge: &Area| {
            let same = |a: f32, b: f32| (a - b).abs() < 3.;
            let gaps = |edge: &Area| self.gaps(edge.y0, place);
            let upper = upper.get_or_init(|| above.iter().flat_map(|edge| gaps(edge)).collect());
            let lower = gaps(edge);
            (upper.iter()).any(|a| lower.iter().any(|b| same(a.0, b.0) && same(a.1, b.1)))
        };
        below.any(|edge| {
            let mut down = self.near(self.down(), edge.y0, 3.).iter();
            single && parted(edge) || down.any(|(_, x)| edge.x0 + 8. < *x && *x < edge.x1 - 8.)
        })
    }

    fn down(&self) -> &[(f32, f32)] {
        self.down.get_or_init(|| {
            let boxes = self.frame.boxes.iter().filter(|area| {
                area.width() <= 2.5 && area.height() >= 6.
                    || area.width() >= 12. && area.height() >= 14.
            });
            let sides = boxes.flat_map(|area| [(area.y1, area.x0), (area.y1, area.x1)]);
            sorted(sides.collect())
        })
    }

    /// The gaps in a rule at the height `y`, if it runs over a title in one piece.
    fn gaps(&self, y: f32, title: Place) -> Vec<(f32, f32)> {
        let wide = self.wide.get_or_init(|| {
            let boxes = self.frame.boxes.iter().filter(|area| area.width() >= 8.);
            sorted(
                boxes
                    .flat_map(|area| [(area.y0, area), (area.y1, area)])
                    .collect(),
            )
        });
        let mut rules: Vec<_> = self
            .near(wide, y, 1.5)
            .iter()
            .map(|(_, area)| area)
            .collect();
        rules.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut out = Vec::new();
        let mut end = f32::INFINITY;
        for rule in rules {
            if rule.x0 - end > 1. {
                out.push((end, rule.x0));
            }
            end = if end.is_finite() {
                end.max(rule.x1)
            } else {
                rule.x1
            };
        }
        let over = |gap: &(f32, f32)| gap.0 < title.x1 - 2. && gap.1 > title.x0 + 2.;
        if out.iter().any(over) {
            out.clear();
        }
        out
    }
}

/// From the bottom up.
fn sorted<T>(mut all: Vec<(f32, T)>) -> Vec<(f32, T)> {
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

/// Whether a cell left of a text is its number, or a sign.
fn counts(cell: &Cell, x: f32) -> bool {
    let number = cell.text.contains(char::is_numeric) && cell.text.len() < 16;
    cell.x1 < x && (number || letters(&cell.text) < 2)
}

/// Whether a cell is part of a column of running text, or the number before such a part, as in a list of
/// references.
fn column(lines: &[Line], at: usize, cell: &Cell, beside: Option<(f32, f32)>) -> bool {
    let behind = |c: &&Cell| (0. ..3. * cell.size.max(1.)).contains(&(c.x0 - cell.x1));
    let text = || lines[at].cells.iter().take(CELLS).find(behind);
    let numbers = || counts(cell, f32::MAX) && text().is_some_and(|c| wide(lines, at, c, beside));
    wide(lines, at, cell, beside) || numbers()
}

/// Whether a cell or a line near it is as wide as a column of running text and does not run over `beside`.
fn wide(lines: &[Line], at: usize, cell: &Cell, beside: Option<(f32, f32)>) -> bool {
    let em = cell.size.max(1.);
    let over = |c: &Cell, (x0, x1): (f32, f32)| c.x0 < x1 && c.x1 > x0;
    let wide = |c: &Cell| {
        c.x1 - c.x0 >= COLUMN * em
            && over(c, (cell.x0, cell.x1))
            && !beside.is_some_and(|beside| over(c, beside))
    };
    let near = |line: &&Line| (line.y - lines[at].y).abs() < 3. * em;
    let holds = |line: &Line| line.cells.iter().any(wide);
    wide(cell)
        || (lines[..at].iter().rev().take(AROUND).take_while(near)).any(holds)
        || (lines[at + 1..].iter().take(AROUND).take_while(near)).any(holds)
}

/// Whether the paragraph above goes on in a line: it ends in bold type and in no end of a sentence, or
/// it is the number of a caption.
fn unfinished(
    doc: &Document,
    boxes: &Map<String, Value>,
    above: usize,
    (place, size): (Place, f32),
) -> bool {
    let Some(text) = doc.blocks.get(above).and_then(|b| doc.block_text(b)) else {
        return false;
    };
    let text = text.trim_end();
    // Below "Table 1." stand the words of its caption.
    if caption_number(text.trim_matches(['*', '#', ' '])) {
        return true;
    }
    let near = Place::of(boxes, above).is_some_and(|a| {
        (-0.5 * size..0.6 * size).contains(&(place.y0 - a.y1)) && a.x0 < place.x1 && a.x1 > place.x0
    });
    let ends = text
        .trim_end_matches('*')
        .ends_with(['.', ':', '!', '?', ';', '。', '：']);
    near && !ends && text.ends_with("**") && plain(doc, above).is_none_or(|(_, whole)| !whole)
}

/// Whether running text stands right below a title in the print of the page.
fn running_below(lines: &[Line], (words, title, print): (&str, Place, &Print)) -> bool {
    let mut text = String::new();
    // The baseline of the last line, the edges of the text and the size of its type.
    let (mut y, mut edges, mut em) = (lines[print.lines.end - 1].y, (title.x0, title.x1), 0f32);
    let (mut count, mut heavy) = (0, true);
    for (at, line) in lines.iter().enumerate().skip(print.lines.end).take(BELOW) {
        if line.cells.len() > CELLS {
            break;
        }
        let over = |cell: &&Cell| cell.x0 < edges.1 && cell.x1 > edges.0;
        let (mine, others): (Vec<_>, Vec<_>) = line.cells.iter().partition(over);
        if mine.is_empty() {
            continue;
        }
        let size = mine.iter().fold(1f32, |size, cell| size.max(cell.size));
        let x0 = mine.iter().fold(f32::MAX, |x, cell| x.min(cell.x0));
        let x1 = mine.iter().fold(f32::MIN, |x, cell| x.max(cell.x1));
        // The values of a row stand beside each other in narrow cells.
        let strange = |cell: &&Cell| !counts(cell, x0) && !column(lines, at, cell, None);
        if count < 2 && others.iter().any(strange) {
            return false;
        }
        if count == 0 {
            let step = y - line.y;
            let next = mine[0].text.trim_start();
            let room = || column_edges(lines, print, title).unwrap_or((x0, x1));
            let full = || !ended((words, title, print.size), next, room());
            if step > 4.5 * print.size || step < 1.5 * print.size && open_end(words, next) && full()
            {
                return false;
            }
            (edges, em) = ((x0, x1), size);
        } else if y - line.y > 2.2 * em || (size - em).abs() > 0.6 {
            break;
        }
        for cell in mine {
            heavy &= cell.bold || letters(&cell.text) == 0;
            text.push(' ');
            text.push_str(&cell.text);
        }
        edges = (edges.0.min(x0), edges.1.max(x1));
        (y, count) = (line.y, count + 1);
    }
    let text = text.trim();
    !words.ends_with(COLONS)
        && !heavy
        && !text
            .trim_start_matches(['"', '“', '['])
            .starts_with(char::is_lowercase)
        && !text.contains(".....")
        && !text.contains(". . . . .")
        && edges.1 - edges.0 >= COLUMN * em
        && running(text)
}

/// Whether a text is as long as a line of running text, or half as long and ends as a sentence does.
pub(super) fn running(text: &str) -> bool {
    let count = letters(text);
    let sentence = text.trim_end().trim_end_matches(CLOSING).ends_with(STOPS);
    count >= RUNNING || count * 2 >= RUNNING && sentence
}

/// Whether the next block goes on below a title. If it does, whether it is running text or a list, so
/// that the title needs no other sign.
fn heads(
    doc: &Document,
    lines: &[Line],
    (words, title, print): (&str, Place, &Print),
    (next, place): (usize, Place),
) -> Option<bool> {
    let block = doc.blocks.get(next)?;
    let text = doc.block_text(block)?;
    let bare = text.trim_start_matches(['*', '_', '[', '"', '“']);
    let (gap, size) = (place.y0 - title.y1, print.size);
    let beside = place.x1 < title.x0 || place.x0 > title.x1;
    if beside
        || !(-0.6 * size..3. * size).contains(&gap)
        || bare.starts_with(char::is_lowercase)
        || text.contains(".....")
    {
        return None;
    }
    // Without a space between them the title has to end before the end of its line.
    let room = || column_edges(lines, print, title).unwrap_or((place.x0, place.x1));
    if gap < 0.5 * size && !ended((words, title, size), bare, room()) {
        return None;
    }
    // Bold words behind a number in the weight of the text are an item or the next title.
    let bold = plain(doc, next).filter(|(_, bold)| *bold && text.starts_with('*'));
    let list = item(text);
    let names = words.matches([',', '，', '、']).count() > 1;
    // Words in bold type can go on in the first ones below them.
    let goes_on = text
        .strip_prefix("**")
        .is_some_and(|t| letters(t.split("**").next().unwrap_or(t)) > 0);
    let sure = block.kind == Kind::Text
        && bold.is_none()
        && !(names || goes_on)
        && (running(text)
            || !authors(words) && addresses(doc, next)
            || list && !words.ends_with(COLONS));
    Some(sure)
}

/// Whether the words have the numbers of notes at their ends, as the names of authors above their
/// addresses do: "Ann Lee1 and Tom Roe2".
fn authors(words: &str) -> bool {
    let mut words = words.split_whitespace();
    words.any(|word| {
        let name = word.trim_end_matches(|c: char| !c.is_alphabetic());
        name.chars().count() > 1 && word[name.len()..].starts_with(|c: char| c.is_numeric())
    })
}

/// Whether the paragraphs from here on are the addresses of authors or notes that count up, together as long
/// as a line of running text.
fn addresses(doc: &Document, first: usize) -> bool {
    let number = |block: usize| -> Option<(u32, &str)> {
        let text = doc.block_text(
            doc.blocks
                .get(block)
                .filter(|block| block.kind == Kind::Text)?,
        )?;
        let digits = text.bytes().take(3).take_while(u8::is_ascii_digit).count();
        let rest = text[digits..].trim_start();
        let number = text[..digits].parse().ok()?;
        rest.starts_with(char::is_uppercase)
            .then_some((number, rest))
    };
    let Some((from, _)) = number(first) else {
        return false;
    };
    let mut parts = (0..).map_while(|n| {
        let (own, rest) = number(first + n)?;
        (own as usize == from as usize + n).then_some(letters(rest))
    });
    let own = parts.next().unwrap_or(0);
    let others: usize = parts.take(NEXT).sum();
    others > 0 && own + others >= RUNNING
}

/// Whether the words of a line that fills its column can go on in the next one: the last of them is a
/// small one, or the script has no capitals, which would show that something else begins there.
fn open_end(words: &str, next: &str) -> bool {
    let first = next.chars().find(|c| c.is_alphabetic());
    small_end(words) || first.is_some_and(|c| !c.is_lowercase() && !c.is_uppercase())
}

/// Whether the last word is a small one, as "of" and "the" are.
fn small_end(words: &str) -> bool {
    let last = words.split_whitespace().last().unwrap_or_default();
    last.chars().count() < 4 && last.chars().all(parts::small_letter)
}

/// The edges of the column of running text around a title, by the lines near it.
fn column_edges(lines: &[Line], print: &Print, title: Place) -> Option<(f32, f32)> {
    let from = print.lines.start.saturating_sub(NEAR);
    let to = lines.len().min(print.lines.end + NEAR);
    let near = lines[from..print.lines.start].iter();
    let near = near.chain(&lines[print.lines.end..to]);
    near.flat_map(|line| &line.cells)
        .filter(|c| c.x0 < title.x1 && c.x1 > title.x0 && c.x1 - c.x0 >= COLUMN * c.size.max(1.))
        .map(|c| (c.x0, c.x1))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// Whether a text begins with the sign or the number of an item.
fn item(text: &str) -> bool {
    let (first, rest) = text.split_once(' ').unwrap_or((text, ""));
    let mark = first.trim_start_matches('(').strip_suffix(['.', ')']);
    let short = |mark: &str| {
        (1..=3).contains(&mark.len()) && mark.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    !rest.is_empty() && (["-", "•", "*"].contains(&first) || mark.is_some_and(short))
}

/// Whether the first word of the text below has room behind a title.
fn ended((words, title, size): (&str, Place, f32), text: &str, column: (f32, f32)) -> bool {
    let rtl = |c: char| matches!(c, '\u{0590}'..='\u{08ff}');
    let word = text.split_whitespace().next().unwrap_or_default();
    // A Chinese line can end behind every sign.
    let word = match word.starts_with(|c: char| c >= '\u{2e80}') {
        true => 1.,
        false => 0.5 * word.chars().count() as f32,
    };
    let room = match words.chars().filter(|c| c.is_alphabetic()).any(rtl) {
        true => title.x0 - column.0,
        false => column.1 - title.x1,
    };
    room > (word + 0.5) * size
}

/// The heights that count as the same one: it can differ by a point from page to page. A damaged file can
/// place a line anywhere, also at the ends of the numbers.
fn heights(top: i32) -> std::ops::RangeInclusive<i32> {
    top.saturating_sub(1)..=top.saturating_add(1)
}

/// The headings that are running heads: their words stand at the same height on three pages or more, each one
/// or two behind the one before it, as left and right pages can have their own. The first of such a row stays
/// a heading. Words in larger letters, as the title of a slide has them, stand on most pages of the file.
fn running_heads(edges: &[Edge], pages: usize) -> HashSet<usize> {
    let mut places: HashMap<(&str, i32), BTreeSet<usize>> = HashMap::new();
    for edge in edges {
        for top in heights(edge.top) {
            let place = places.entry((edge.key.as_str(), top)).or_default();
            place.insert(edge.page);
        }
    }
    // The first page of each row, and how many it has.
    let rows = places.into_iter().map(|(place, pages)| {
        let mut rows: Vec<(usize, usize)> = Vec::new();
        let mut last = 0;
        for &page in &pages {
            match rows.last_mut() {
                Some((_, n)) if page - last <= 2 => *n += 1,
                _ => rows.push((page, 1)),
            }
            last = page;
        }
        (place, (rows, pages.len()))
    });
    let rows: HashMap<_, _> = rows.collect();
    let again = |edge: &&Edge| {
        let (rows, all) = &rows[&(edge.key.as_str(), edge.top)];
        let row = rows.partition_point(|(first, _)| *first <= edge.page) - 1;
        let (first, n) = rows[row];
        (edge.small && edge.low || 2 * all > pages) && first < edge.page && n >= PAGES
    };
    edges.iter().filter(again).map(|edge| edge.block).collect()
}

/// The headings of a level that a file gives to its text, as the clauses of a contract often have the style of
/// a heading for their numbers: many of them are whole sentences. What can be a title stays one.
fn clauses(doc: &Document) -> Vec<usize> {
    let words = |block: usize| {
        let words = doc.block_text(&doc.blocks[block]).unwrap_or_default();
        words
            .trim_start_matches('#')
            .replace('*', "")
            .trim()
            .to_owned()
    };
    let mut levels: BTreeMap<u8, (usize, Vec<usize>)> = BTreeMap::new();
    for (i, block) in doc.blocks.iter().enumerate() {
        if let Some(level) = block.level.filter(|_| block.kind == Kind::Heading) {
            let (sentences, all) = levels.entry(level).or_default();
            *sentences += usize::from(sentence(&words(i)));
            all.push(i);
        }
    }
    let text = |(sentences, all): &(usize, Vec<usize>)| {
        *sentences >= SENTENCES && sentences * SENTENCES >= all.len()
    };
    let levels = levels.into_values().filter(text);
    levels
        .flat_map(|(_, all)| all)
        .filter(|block| !can_head(&words(*block)))
        .collect()
}

/// Whether words among clauses can be a title, also behind a label in brackets, "(ⅰ)範囲", or with other
/// signs for brackets: "THE HARBOUR -1998-" and "＜方針＞".
fn can_head(words: &str) -> bool {
    let label = || {
        let (label, rest) = words.strip_prefix(['(', '（'])?.split_once([')', '）'])?;
        let short = label.chars().count() <= 4 && label.chars().all(char::is_alphanumeric);
        short.then_some(rest.trim_start())
    };
    let aside = || Some(words.strip_suffix('-')?.rsplit_once(" -")?.0);
    let inside = || {
        words
            .strip_prefix(['＜', '【', '［', '〈'])?
            .strip_suffix(['＞', '】', '］', '〉'])
    };
    let ways = [label(), aside(), inside()];
    title(words) || ways.into_iter().flatten().any(title)
}

/// Whether words are a whole sentence, longer than most titles.
fn sentence(words: &str) -> bool {
    let end = words.trim_end_matches(CLOSING);
    let capitals = words.chars().filter(|c| c.is_uppercase()).count();
    end.ends_with(STOPS) && !end.ends_with("..") && letters(words) >= SENTENCE.max(2 * capitals)
}

/// The size in which most letters of a page are set.
fn text_size(lines: &[Line]) -> f32 {
    let mut sizes: HashMap<u32, usize> = HashMap::new();
    for cell in lines.iter().flat_map(|line| &line.cells) {
        *sizes.entry(half_points(cell.size).0).or_default() += letters(&cell.text);
    }
    let most = sizes.into_iter().max_by_key(|(size, n)| (*n, *size));
    most.map_or(0., |(size, _)| size as f32 / 2.)
}

/// Write some blocks as headings and move all blocks to match. The page prints a star in some of them.
fn write(doc: &mut Document, titles: &BTreeMap<usize, u8>, stars: &HashSet<usize>) {
    // No text has this character: it is none of Unicode.
    const STAR: &str = "\u{fdd6}";
    let old = std::mem::take(&mut doc.content);
    // The edges of the titles, with how far the text behind them has moved.
    let mut moved: Vec<(usize, isize)> = vec![(0, 0)];
    let mut at = 0;
    for (&i, &level) in titles {
        let block = &mut doc.blocks[i];
        let edges = (old.get(at..block.start), old.get(block.start..block.end));
        let (Some(before), Some(words)) = edges else {
            continue;
        };
        doc.content.push_str(before);
        doc.content.push_str(&"#".repeat(level.into()));
        if level == 0 {
            let words = words.trim_start_matches('#').trim_start();
            doc.content.push_str(&no_title(words));
        } else if block.kind == Kind::Heading {
            doc.content.push_str(words.trim_start_matches('#'));
        } else {
            let words = match stars.contains(&i) {
                true => inner_stars(words, STAR).replace('*', "").replace(STAR, "*"),
                false => words.replace('*', ""),
            };
            for word in words.split_whitespace() {
                doc.content.push(' ');
                doc.content.push_str(word);
            }
        }
        at = block.end;
        (block.kind, block.level) = match level {
            0 => (Kind::Text, None),
            _ => (Kind::Heading, Some(level)),
        };
        moved.push((at, doc.content.len() as isize - at as isize));
    }
    doc.content.push_str(&old[at..]);
    for block in &mut doc.blocks {
        for edge in [&mut block.start, &mut block.end] {
            let last = moved.partition_point(|(end, _)| end <= edge) - 1;
            *edge = edge.saturating_add_signed(moved[last].1);
        }
    }
}
