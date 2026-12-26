//! Text that runs along the side of a page.
//!
//! The library lays out the box of every run of text as if it were horizontal.
//! Where a wide table is drawn turned by a quarter, it takes equal cells in
//! neighbouring rows for overprints and drops them. Where a form stamps a line
//! along the edge of the page, it takes the line for text outside the form and
//! drops it too. Let the library read a turned page upright instead, and such
//! a form on a page of its own.
use super::pdf_update::Update;
use doctwill_pdf::{
    PdfDocument,
    content::{Matrix, Operator, Saved, TextElement, parse_and_execute_text_only},
    extractors::{forms::TURNED, text::form_place},
    layout::TextSpan,
    object::{Dict, Object, ObjectRef},
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

/// Bytes of page content to inspect in one file. Forms count each time.
const MAX_WORK: usize = 1 << 28;
/// Forms inside forms that the library follows.
const MAX_DEPTH: usize = 10;
/// Annotations to move on one page, and forms to read apart in one file.
const MAX_ITEMS: usize = 10_000;
/// Runs of text to look at, and bytes in them to compare, for all lines along
/// the sides of one page.
const MAX_RUNS: usize = 1 << 26;
/// The library reads a longer stream in parts, which can begin anywhere.
const MAX_PLAIN: usize = 1 << 18;
/// Forms, by the place where they are drawn, whose text the library keeps.
const KEPT_FORMS: usize = 1 << 10;

/// A form and the place where it is drawn, as the library knows its text again.
type Placed = (ObjectRef, [i64; 6]);

/// The direction in which a line of text runs.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Level,
    Up,
    Down,
    Other,
}

fn way(m: &Matrix) -> Way {
    if m.a > 10. * m.b.abs() && m.d > 10. * m.c.abs() {
        Way::Level
    } else if m.b > 10. * m.a.abs() && -m.c > 10. * m.d.abs() {
        Way::Up
    } else if -m.b > 10. * m.a.abs() && m.c > 10. * m.d.abs() {
        Way::Down
    } else {
        Way::Other
    }
}

/// The box around a box after a quarter turn.
fn moved(m: &Matrix, [x1, y1, x2, y2]: [f32; 4]) -> [f32; 4] {
    let (p, q) = (m.transform_point(x1, y1), m.transform_point(x2, y2));
    [p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y)]
}

/// The same box measured from the top of a page, or back.
fn flipped([x1, y1, x2, y2]: [f32; 4], height: f32) -> [f32; 4] {
    [x1, height - y2, x2, height - y1]
}

fn array(sides: [f32; 4]) -> Object {
    Object::Array(sides.map(|v| Object::Real(v.into())).into())
}

/// How to turn a page so that text running one way becomes upright.
pub(super) struct Turn {
    way: Way,
    /// A viewer shows the page like this as well.
    pub shown: bool,
    media: [f32; 4],
}

impl Turn {
    #[cfg(test)]
    pub fn sample(shown: bool) -> Self {
        let (way, media) = (Way::Up, [0., 0., 600., 800.]);
        Self { way, shown, media }
    }

    fn matrix(&self) -> Matrix {
        let [x1, y1, x2, y2] = self.media;
        let (b, c, e, f) = match self.way {
            Way::Up => (-1., 1., -y1, x2),
            Way::Down => (1., -1., y2, -x1),
            _ => return Matrix::identity(),
        };
        Matrix {
            a: 0.,
            b,
            c,
            d: 0.,
            e,
            f,
        }
    }

    /// From the turned page to the original.
    pub(super) fn back(&self) -> Matrix {
        let [x1, y1, x2, y2] = self.media;
        let (b, c, e, f) = match self.way {
            Way::Up => (1., -1., x2, y1),
            Way::Down => (-1., 1., x1, y2),
            _ => return Matrix::identity(),
        };
        Matrix {
            a: 0.,
            b,
            c,
            d: 0.,
            e,
            f,
        }
    }

    fn width(&self) -> f32 {
        self.media[2] - self.media[0]
    }

    fn height(&self) -> f32 {
        self.media[3] - self.media[1]
    }

    /// Give a box measured on the turned page in terms of the page shown.
    pub fn place(&self, value: &mut Value) {
        if self.shown {
            return;
        }
        let sides = value.as_array().into_iter().flatten();
        let sides: Vec<_> = sides.filter_map(Value::as_f64).map(|v| v as f32).collect();
        if let Ok(sides) = sides.try_into() {
            let sides = moved(&self.back(), flipped(sides, self.width()));
            *value = json!(flipped(sides, self.height()));
        }
    }

    /// The same for the boxes of blocks and figures.
    pub fn restore(
        &self,
        boxes: &mut Map<String, Value>,
        blocks: std::ops::Range<usize>,
        figures: &mut [Value],
    ) {
        for block in blocks {
            if let Some(value) = boxes.get_mut(&block.to_string()) {
                self.place(value);
            }
        }
        for figure in figures {
            for run in figure["runs"].as_array_mut().into_iter().flatten() {
                self.place(&mut run["bbox_pt"]);
            }
        }
    }
}

/// A line of a form that runs another way than the text of its page.
pub(super) struct Side {
    pub text: String,
    /// In terms of the page shown, like the boxes of blocks.
    pub bbox: Value,
    /// The height of the line on the page, and the height of the page, both in
    /// the direction in which the line is read.
    pub place: (f32, f32),
    /// The line that its letters stand on, on the page that the library reads.
    base: [f32; 4],
    size: f32,
}

impl Side {
    /// Whether the library has read this line. It puts every run of text at
    /// the place where the run begins, in whatever direction it goes on. With
    /// too much to compare, take the line for one that it has read.
    fn read(&self, spans: &[TextSpan], left: &mut usize) -> bool {
        fn letters(text: &str) -> impl Iterator<Item = char> {
            let letters = text.chars().filter(|c| c.is_alphanumeric());
            letters.flat_map(char::to_lowercase)
        }
        let mut missing: HashMap<char, usize> = HashMap::new();
        for letter in letters(&self.text) {
            *missing.entry(letter).or_default() += 1;
        }
        // Less than half the height of a letter, so that no other line counts.
        let near = self.size * 0.3;
        let [x1, y1, x2, y2] = self.base;
        let (across, along) = (x1 - near..=x2 + near, y1 - near..=y2 + near);
        let mut pay = |cost| left.checked_sub(cost).map(|rest| *left = rest).is_some();
        if !pay(spans.len()) {
            return true;
        }
        for span in spans {
            if !across.contains(&span.bbox.x) || !along.contains(&span.bbox.y) {
                continue;
            }
            if !pay(span.text.len()) {
                return true;
            }
            for letter in letters(&span.text) {
                if let Some(count) = missing.get_mut(&letter) {
                    *count -= 1;
                    if *count == 0 {
                        missing.remove(&letter);
                    }
                }
            }
            if missing.is_empty() {
                return true;
            }
        }
        false
    }
}

/// What a page shows, while more of its text is written.
pub(super) struct Shown<'a> {
    spans: &'a [TextSpan],
    words: HashSet<String>,
    /// Its lines and the cells of its tables, without signs.
    lines: HashSet<Vec<String>>,
    /// Where the text that was not read yet begins.
    next: usize,
    /// Runs and bytes that may still be compared.
    left: usize,
}

impl<'a> Shown<'a> {
    /// A page whose text begins here and ends with the document, and the runs
    /// of text that the library found on it.
    pub fn from(next: usize, spans: &'a [TextSpan]) -> Self {
        Self {
            spans,
            words: HashSet::new(),
            lines: HashSet::new(),
            next,
            left: MAX_RUNS,
        }
    }

    /// Whether the page lacks this line. A stamp often says in words of the
    /// page what the page does not say: "DRAFT, not approved". So it counts as
    /// shown only if the library has read it where it stands, or if the page
    /// has the same line somewhere else. One form can hold thousands of lines,
    /// so read every part of the text only once.
    pub fn lacks(&mut self, side: &Side, document: &str) -> bool {
        let words = |text: &str| -> Vec<String> {
            let words = text.split(|c: char| !c.is_alphanumeric());
            let words = words.filter(|word| !word.is_empty());
            words.map(str::to_lowercase).collect()
        };
        for line in document[self.next..].lines() {
            let cells = line.split('|').skip(usize::from(!line.contains('|')));
            self.lines.extend(cells.map(words));
            let line = words(line);
            self.words.extend(line.iter().cloned());
            self.lines.insert(line);
        }
        self.next = document.len();
        let line = words(&side.text);
        if line.iter().any(|word| !self.words.contains(word)) {
            return true;
        }
        !line.is_empty() && !self.lines.contains(&line) && !side.read(self.spans, &mut self.left)
    }
}

/// A form on a page with text that runs this way.
struct Stamp {
    page: usize,
    way: Way,
    form: ObjectRef,
    /// The form has no resources of its own.
    bare: bool,
    matrix: Matrix,
}

/// Finds what can turn a line of text, without reading the operators.
struct Search<'a> {
    data: &'a [u8],
    /// A comment that may go on.
    comment: Option<usize>,
}

impl<'a> Search<'a> {
    /// Where the text before this place ends.
    fn trim(&self, end: usize) -> usize {
        let blank = |c: &u8| b" \t\r\n".contains(c);
        let last = self.data[..end].iter().rposition(|c| !blank(c));
        last.map_or(0, |at| at + 1)
    }

    /// Whether an operator ends here. What follows are the first operands of
    /// the next one.
    fn fresh(&mut self, end: usize) -> bool {
        let end = self.trim(end);
        let letters = self.data[..end].iter().rev();
        let letters = letters.take_while(|c| c.is_ascii_alphabetic() || b"'\"*".contains(c));
        let start = end - letters.count();
        let word = &self.data[start..end];
        if word.is_empty() || [&b"true"[..], b"false", b"null"].contains(&word) {
            return end == 0;
        }
        // Then this is no operator, and other operands can stand before it.
        if let Some(at) = self.comment {
            // The forward search may have passed a comment while this
            // backwards check is still looking at an earlier operand.
            let Some(between) = self.data.get(at..start) else {
                return false;
            };
            if !between.iter().any(|c| b"\r\n".contains(c)) {
                return false;
            }
            self.comment = None;
        }
        let before = self.data[..start].last();
        before.is_none_or(|c| b" \t\r\n)]>".contains(c))
    }

    /// Whether the numbers before a matrix operator leave lines of text level.
    /// The second one alone can turn them. Six plain numbers behind another
    /// operator are certain to be its own.
    fn level(&mut self, mut end: usize) -> bool {
        for place in (0..6).rev() {
            let last = self.trim(end);
            let figures = self.data[..last].iter().rev();
            let figures = figures.take_while(|c| c.is_ascii_digit() || b"+-.".contains(c));
            let start = last - figures.take(19).count();
            let number = match &self.data[start..last] {
                [b'+' | b'-', number @ ..] => number,
                number => number,
            };
            let digits = number.iter().filter(|c| c.is_ascii_digit()).count();
            let points = number.iter().filter(|c| **c == b'.').count();
            if digits == 0
                || points > 1
                || digits + points < number.len()
                || last - start > 18
                || last == end && place < 5
                || place == 1 && number.iter().any(|c| *c > b'0')
            {
                return false;
            }
            end = start;
        }
        end == 0 || self.trim(end) < end && self.fresh(end)
    }

    /// The name that ends here, if it is all that the operator behind it has.
    fn name(&mut self, end: usize) -> Option<&'a [u8]> {
        let blank = |c: &u8| c.is_ascii_whitespace() || *c == 0;
        let end = self.data[..end].iter().rposition(|c| !blank(c))? + 1;
        let mut text = self.data[..end].iter();
        let start = text.rposition(|c| blank(c) || *c == b'/')?;
        let name = &self.data[start + 1..end];
        // A percent sign ends a name and starts a comment (ISO 32000-1
        // §7.2.4). Leave the operator and any line break to the lexer.
        (self.data[start] == b'/' && !name.contains(&b'%') && self.fresh(start)).then_some(name)
    }

    /// The names of all that the stream draws, if it leaves text level.
    fn run(mut self) -> Option<Vec<&'a [u8]>> {
        if self.data.len() > MAX_PLAIN {
            return None;
        }
        let letter =
            |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_alphabetic() || b"'\"*".contains(c));
        let mut names = Vec::new();
        for end in memchr::memchr3_iter(b'm', b'o', b'%', self.data) {
            if self.data[end] == b'%' {
                self.comment = Some(end);
                continue;
            }
            let Some(start) = end.checked_sub(1) else {
                continue;
            };
            let before = self.data[..start].last();
            let next = self.data.get(end + 1);
            if letter(before) || letter(next) || next.is_some_and(u8::is_ascii_digit) {
                continue;
            }
            match &self.data[start..=end] {
                b"cm" | b"Tm" if !self.level(start) => return None,
                b"Do" => match self.name(start) {
                    Some(name) => names.push(name),
                    // Text, or an operator without a name.
                    None if before == Some(&b'(') || self.fresh(start) => (),
                    None => return None,
                },
                _ => (),
            }
        }
        Some(names)
    }
}

/// What a stream draws by name, if no matrix in it can turn a line of text.
fn flat(data: &[u8]) -> Option<Vec<&[u8]>> {
    let comment = None;
    Search { data, comment }.run()
}

/// The bytes to read for a stream with all its forms, how deep they lie, and
/// how many the library keeps.
#[derive(Clone, Copy, Default)]
struct Flat {
    work: usize,
    depth: usize,
    kept: usize,
}

/// The instructions of a page or form and the names it uses.
struct Content {
    data: Vec<u8>,
    names: Dict,
}

struct Form {
    content: Content,
    bare: bool,
    /// It has fonts or forms of its own, so that the library keeps its text.
    kept: bool,
    matrix: Matrix,
}

/// Finds the direction of all text on a page and in its forms.
struct Scan<'a> {
    update: &'a Update<'a>,
    forms: HashMap<ObjectRef, Option<Arc<Form>>>,
    /// Forms without text that runs along the side.
    flat: HashMap<ObjectRef, Option<Flat>>,
    /// Bytes searched for turned text.
    searched: usize,
    /// The forms around the current text.
    around: Vec<ObjectRef>,
    /// Bytes of text on the page by direction.
    sizes: [usize; 4],
    /// Places of the lines that run along the side.
    lines: HashSet<i32>,
    stamps: Vec<Stamp>,
    work: usize,
    /// How often a form is drawn whose text the library keeps.
    kept: usize,
    /// These forms by their places, while they are told apart.
    places: HashSet<Placed>,
    apart: bool,
    /// What it finds on a page can depend on the pages that it has seen before: a form without
    /// resources was read with those of another page, or forms lie too deep.
    depends: bool,
}

/// What a scan has found on one page.
pub(super) struct Look {
    turn: Option<Turn>,
    stamps: Vec<Stamp>,
    searched: usize,
    work: usize,
    kept: usize,
    depends: bool,
}

/// Scans for threads that look at the pages in any order, each with what it knows of the forms.
pub(super) struct Looks<'a> {
    update: &'a Update<'a>,
    idle: Mutex<Vec<Scan<'a>>>,
}

impl<'a> Looks<'a> {
    pub fn of(update: &'a Update<'a>) -> Self {
        let idle = Mutex::default();
        Self { update, idle }
    }

    fn idle(&self) -> std::sync::MutexGuard<'_, Vec<Scan<'a>>> {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What a scan finds on a page that comes first.
    pub fn page(&self, page: usize) -> Look {
        let scan = self.idle().pop();
        let mut scan = scan.unwrap_or_else(|| Scan::of(self.update));
        let turn = scan.page(page);
        let look = Look {
            turn,
            stamps: std::mem::take(&mut scan.stamps),
            searched: std::mem::take(&mut scan.searched),
            work: std::mem::take(&mut scan.work),
            kept: std::mem::take(&mut scan.kept),
            depends: scan.depends,
        };
        self.idle().push(scan);
        look
    }
}

fn number(value: &Object) -> Option<f32> {
    let number = value.as_real().or(value.as_integer().map(|v| v as f64));
    number.map(|v| v as f32)
}

impl<'a> Scan<'a> {
    fn of(update: &'a Update<'a>) -> Self {
        Self {
            update,
            forms: HashMap::new(),
            flat: HashMap::new(),
            searched: 0,
            around: Vec::new(),
            sizes: [0; 4],
            lines: HashSet::new(),
            stamps: Vec::new(),
            work: 0,
            kept: 0,
            places: HashSet::new(),
            apart: false,
            depends: false,
        }
    }

    /// The forms that a page or form can draw, and whether it has any or fonts.
    fn names(&self, owner: &Object) -> Option<(Dict, bool)> {
        let pdf = self.update.pdf;
        let own = owner.as_dict()?.get("Resources")?;
        let resources = pdf.held(own).ok()?;
        let entries = resources.as_dict();
        let list = entries.and_then(|entries| entries.get("XObject"));
        let kept = list.is_some() || entries.is_some_and(|all| all.contains_key("Font"));
        let list = list.and_then(|list| pdf.held(list).ok());
        let names = match list.as_deref() {
            Some(Object::Dictionary(names)) => names.clone(),
            _ => Dict::default(),
        };
        Some((names, kept))
    }

    fn load(&mut self, id: ObjectRef, outer: &Content) -> Option<Arc<Form>> {
        if let Some(form) = self.forms.get(&id) {
            return form.clone();
        }
        let form = self.form(id, outer).map(Arc::new);
        self.forms.insert(id, form.clone());
        form
    }

    fn form(&mut self, id: ObjectRef, outer: &Content) -> Option<Form> {
        let pdf = self.update.pdf;
        if !pdf.is_form_xobject(id) {
            return None;
        }
        let object = pdf.load_object(id).ok()?;
        let entries = object.as_dict()?;
        if entries.get("Subtype")?.as_name()? != "Form" {
            return None;
        }
        let matrix = entries.get("Matrix").and_then(Object::as_array);
        let matrix = matrix.and_then(|items| items.iter().map(number).collect::<Option<Vec<_>>>());
        let names = self.names(&object);
        self.depends |= names.is_none();
        Some(Form {
            bare: names.is_none(),
            kept: names.as_ref().is_some_and(|(_, kept)| *kept),
            content: Content {
                data: self.update.stream(id)?,
                names: names.map_or_else(|| outer.names.clone(), |(names, _)| names),
            },
            matrix: match matrix.as_deref() {
                Some(&[a, b, c, d, e, f]) => Matrix { a, b, c, d, e, f },
                _ => Matrix::identity(),
            },
        })
    }

    /// The cost of reading a stream, if no text in it or in its forms can run
    /// along the side. Such a stream need not be read.
    fn flat(&mut self, content: &Content, depth: usize) -> Option<Flat> {
        self.searched += content.data.len();
        if self.searched > MAX_WORK {
            return None;
        }
        let mut all = Flat {
            work: content.data.len() + 100,
            ..Flat::default()
        };
        for name in flat(&content.data)? {
            let name = std::str::from_utf8(name).ok()?;
            self.depends |= depth >= MAX_DEPTH;
            if depth >= MAX_DEPTH || name.contains(|c| "()<>[]{}%#".contains(c)) {
                return None;
            }
            let id = content.names.get(name).and_then(Object::as_reference);
            let Some(id) = id else {
                continue;
            };
            let form = match self.flat.get(&id) {
                Some(known) => *known,
                None => {
                    // A form that draws itself has to be read.
                    self.flat.insert(id, None);
                    let form = self.flat_form(id, content, depth + 1);
                    self.flat.insert(id, form);
                    form
                }
            }?;
            all.work = all.work.saturating_add(form.work);
            all.depth = all.depth.max(form.depth);
            all.kept = all.kept.saturating_add(form.kept);
        }
        (all.depth <= MAX_DEPTH).then_some(all)
    }

    fn flat_form(&mut self, id: ObjectRef, outer: &Content, depth: usize) -> Option<Flat> {
        let form = self.form(id, outer).map(Arc::new);
        // The names in a form without resources depend on where it is drawn.
        if form.as_ref().is_some_and(|form| form.bare) {
            return None;
        }
        self.forms.insert(id, form.clone());
        let Some(form) = form else {
            return Some(Flat::default());
        };
        if form.matrix.b != 0. {
            return None;
        }
        let flat = self.flat(&form.content, depth)?;
        Some(Flat {
            work: flat.work,
            depth: flat.depth + 1,
            kept: flat.kept.saturating_add(form.kept.into()),
        })
    }

    fn draw(&mut self, page: usize, name: &str, outer: &Content, matrix: Matrix) {
        let id = outer.names.get(name).and_then(Object::as_reference);
        let Some(id) = id.filter(|id| !self.around.contains(id)) else {
            return;
        };
        if self.around.len() >= MAX_DEPTH {
            return;
        }
        let Some(form) = self.load(id, outer) else {
            return;
        };
        self.kept += usize::from(form.kept);
        if self.apart && form.kept {
            self.places.insert((id, form_place(&matrix)));
        }
        let before = self.sizes;
        self.around.push(id);
        self.read(page, &form.content, form.matrix.multiply(&matrix));
        self.around.pop();
        if self.around.is_empty() && self.stamps.len() < MAX_ITEMS * 2 {
            for way in [Way::Level, Way::Up, Way::Down] {
                if self.sizes[way as usize] > before[way as usize] {
                    self.stamps.push(Stamp {
                        page,
                        way,
                        form: id,
                        bare: form.bare,
                        matrix,
                    });
                }
            }
        }
    }

    fn read(&mut self, page: usize, content: &Content, matrix: Matrix) {
        self.work += content.data.len() + 100;
        if self.work > MAX_WORK {
            return;
        }
        let (mut matrix, mut leading) = (matrix, 0.);
        let mut saved = Saved::default();
        let mut line = Matrix::identity();
        // Reading stops at errors like the library does.
        let _ = parse_and_execute_text_only(&content.data, |operator| {
            let mut step = |x, y| line = Matrix::translation(x, y).multiply(&line);
            match operator {
                Operator::SaveState => saved.compare_and_save(&(matrix, leading)),
                Operator::RestoreState => {
                    (matrix, leading) = saved.restore().unwrap_or((matrix, leading));
                }
                Operator::Cm { a, b, c, d, e, f } => {
                    matrix = Matrix { a, b, c, d, e, f }.multiply(&matrix);
                }
                Operator::BeginText => line = Matrix::identity(),
                Operator::Tm { a, b, c, d, e, f } => line = Matrix { a, b, c, d, e, f },
                Operator::TL { leading: height } => leading = height,
                Operator::Td { tx, ty } => step(tx, ty),
                Operator::TD { tx, ty } => {
                    leading = -ty;
                    step(tx, ty);
                }
                Operator::TStar => step(0., -leading),
                Operator::Tj { text } => self.text(text.len(), &line.multiply(&matrix)),
                Operator::Quote { text } | Operator::DoubleQuote { text, .. } => {
                    step(0., -leading);
                    self.text(text.len(), &line.multiply(&matrix));
                }
                Operator::TJ { array } => {
                    let size = |item: &TextElement| match item {
                        TextElement::String(text) => text.len(),
                        TextElement::Offset(_) => 0,
                    };
                    let size = array.iter().map(size).sum();
                    self.text(size, &line.multiply(&matrix));
                }
                Operator::Do { name } => self.draw(page, &name, content, matrix),
                _ => (),
            }
            Ok(())
        });
    }

    fn text(&mut self, size: usize, place: &Matrix) {
        let way = way(place);
        // A diagonal overlay says nothing about which way to turn the page.
        if way == Way::Other
            && doctwill_pdf::layout::is_slanted(place.b.atan2(place.a).to_degrees())
        {
            return;
        }
        self.sizes[way as usize] += size;
        if size > 0 && matches!(way, Way::Up | Way::Down) {
            self.lines.insert((place.e / 3.) as i32);
        }
    }

    fn content(&mut self, page: usize) -> Option<Content> {
        let pdf = self.update.pdf;
        let entries = pdf.get_page_for_debug(page).ok()?;
        Some(Content {
            data: pdf.get_page_content_data(page).ok()?,
            names: self.names(&entries).unwrap_or_default().0,
        })
    }

    /// Whether the library keeps the text of all forms though they are drawn
    /// more often than that. A stamp or a letterhead at the same place of each
    /// page is one of them, however many pages there are.
    fn keeps_all(&mut self, pages: usize) -> bool {
        (self.apart, self.work) = (true, 0);
        for page in 0..pages {
            let Some(content) = self.content(page) else {
                continue;
            };
            self.read(page, &content, Matrix::identity());
            if self.places.len() > KEPT_FORMS || self.work > MAX_WORK {
                return false;
            }
        }
        true
    }

    /// Takes over what other scans have found on all pages, one look for each. Nothing where one
    /// scan that goes from page to page could find something else.
    fn take(&mut self, looks: Vec<Look>, pages: usize) -> Option<Vec<(usize, Turn)>> {
        let sum =
            |count: fn(&Look) -> usize| looks.iter().map(count).fold(0, usize::saturating_add);
        let (work, searched) = (sum(|look| look.work), sum(|look| look.searched));
        if looks.len() != pages
            || looks.iter().any(|look| look.depends)
            || work.max(searched) > MAX_WORK
            || sum(|look| look.stamps.len()) > MAX_ITEMS
        {
            return None;
        }
        (self.work, self.searched, self.kept) = (work, searched, sum(|look| look.kept));
        let mut turns = Vec::new();
        for (page, look) in looks.into_iter().enumerate() {
            self.stamps.extend(look.stamps);
            turns.extend(look.turn.map(|turn| (page, turn)));
        }
        Some(turns)
    }

    /// How to turn a page so that its text is upright.
    fn page(&mut self, page: usize) -> Option<Turn> {
        let pdf = self.update.pdf;
        self.sizes = [0; 4];
        self.lines.clear();
        let content = self.content(page)?;
        if let Some(flat) = self.flat(&content, 0) {
            self.work = self.work.saturating_add(flat.work);
            self.kept = self.kept.saturating_add(flat.kept);
            return None;
        }
        let first = self.stamps.len();
        self.read(page, &content, Matrix::identity());
        self.depends |= self.stamps.len() - first >= MAX_ITEMS;
        if self.work > MAX_WORK {
            self.stamps.truncate(first);
            return None;
        }
        let all: usize = self.sizes.iter().sum();
        let [_, up, down, _] = self.sizes;
        let text = up.max(down);
        let shown = pdf.get_page_rotation(page).ok()?;
        let side = match shown {
            90 => up > down && text * 2 > all,
            270 => down > up && text * 2 > all,
            180 => false,
            // A line or two along the edge of a scan are not its text.
            _ => self.lines.len() > 2 && text * 20 >= all * 17,
        };
        let way = match side {
            true if up > down => Way::Up,
            true => Way::Down,
            false => Way::Level,
        };
        let stamps = self.stamps.split_off(first);
        let stamps = stamps.into_iter().filter(|stamp| stamp.way != way);
        self.stamps.extend(stamps.take(MAX_ITEMS - first));
        let media = pdf.get_page_media_box(page).ok()?.into();
        side.then_some(Turn {
            way,
            shown: shown != 0,
            media,
        })
    }
}

pub(super) fn page_tree(pdf: &PdfDocument) -> Option<ObjectRef> {
    let root = pdf.resolve_object(pdf.trailer().as_dict()?.get("Root")?);
    root.ok()?.as_dict()?.get("Pages")?.as_reference()
}

/// A hole in a damaged tree must not prevent edits on either side of
/// it or direct an edit to the next surviving page.
pub(super) enum PageIds<'a> {
    Complete(Vec<ObjectRef>),
    Indexed(&'a [Option<ObjectRef>]),
}

impl PageIds<'_> {
    pub fn get(&self, page: usize) -> Option<ObjectRef> {
        match self {
            Self::Complete(ids) => ids.get(page).copied(),
            Self::Indexed(ids) => ids.get(page).copied().flatten(),
        }
    }
}

/// The objects of all pages in order.
pub(super) fn page_ids(pdf: &PdfDocument, pages: usize) -> Option<PageIds<'_>> {
    if let Some(slots) = pdf.partial_page_index() {
        return Some(PageIds::Indexed(slots));
    }
    let mut stack = vec![page_tree(pdf)?];
    let (mut seen, mut found) = (HashSet::new(), Vec::new());
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            return None;
        }
        let node = pdf.load_object(id).ok()?;
        let Some(kids) = node.as_dict()?.get("Kids") else {
            found.push(id);
            continue;
        };
        let kids = pdf.resolve_object(kids).ok()?;
        for kid in kids.as_array()?.iter().rev() {
            stack.push(kid.as_reference()?);
        }
    }
    (found.len() == pages).then_some(PageIds::Complete(found))
}

/// An array or a single object, with or without a reference to it.
fn list(pdf: &PdfDocument, entry: Option<&Object>) -> Option<Vec<Object>> {
    let entry = entry?;
    match pdf.resolve_object(entry).ok()? {
        Object::Array(items) => Some(items),
        Object::Null => None,
        _ => Some(vec![entry.clone()]),
    }
}

/// Links and notes have positions of their own.
fn note(pdf: &PdfDocument, turn: &Turn, note: &Object) -> Option<Object> {
    let mut note = pdf.resolve_object(note).ok()?.as_dict()?.clone();
    let rect = pdf.resolve_references(note.get("Rect")?, 2).ok()?;
    let sides = rect.as_array()?.iter().map(number);
    let sides: Vec<_> = sides.collect::<Option<_>>()?;
    let sides = moved(&turn.matrix(), sides.try_into().ok()?);
    note.insert("Rect".into(), array(sides));
    let degrees = match turn.way {
        Way::Up => -90,
        Way::Down => 90,
        _ => 0,
    };
    note.insert(TURNED.into(), Object::Integer(degrees));
    Some(Object::Dictionary(note.into()))
}

fn instructions(text: String) -> Object {
    Object::Stream {
        dict: Dict::default(),
        data: text.into_bytes().into(),
    }
}

fn concat(Matrix { a, b, c, d, e, f }: Matrix) -> String {
    format!("{a} {b} {c} {d} {e} {f} cm\n")
}

fn turn_page(update: &mut Update, id: ObjectRef, page: usize, turn: &Turn) -> Option<()> {
    let pdf = update.pdf;
    let mut entries = pdf.get_page_for_debug(page).ok()?.entries()?.clone();
    let mut content = list(pdf, entries.get("Contents"))?;
    let notes = list(pdf, entries.get("Annots")).unwrap_or_default();
    if notes.len() > MAX_ITEMS || update.is_full() {
        return None;
    }
    update.set_apart(&mut entries, "Resources");
    let visible = pdf.get_page_visible_box(page).ok()?.into();
    let matrix = turn.matrix();
    content.insert(
        0,
        Object::Reference(update.add(&instructions(concat(matrix)))),
    );
    let notes = notes.iter().filter_map(|entry| note(pdf, turn, entry));
    let notes = notes.map(|note| Object::Reference(update.add(&note)));
    let notes = notes.collect();
    entries.insert("Contents".into(), Object::Array(content));
    entries.insert("Annots".into(), Object::Array(notes));
    entries.insert("MediaBox".into(), array(moved(&matrix, turn.media)));
    entries.insert("CropBox".into(), array(moved(&matrix, visible)));
    entries.insert("Rotate".into(), Object::Integer(0));
    update.replace(id, &Object::Dictionary(entries));
    Some(())
}

/// A page that shows nothing but this stamp, and shows it upright.
fn view(update: &mut Update, tree: ObjectRef, stamp: &Stamp, turn: &Turn) -> Option<Object> {
    let pdf = update.pdf;
    let visible = pdf.get_page_visible_box(stamp.page).ok()?.into();
    let name = format!("Stamp{}", stamp.form.id);
    let matrix = turn.matrix();
    let content = concat(matrix) + &concat(stamp.matrix) + &format!("/{name} Do");
    let entries = [
        ("Type", Object::Name("Page".into())),
        ("Parent", Object::Reference(tree)),
        ("MediaBox", array(moved(&matrix, turn.media))),
        ("CropBox", array(moved(&matrix, visible))),
        (
            "Contents",
            Object::Reference(update.add(&instructions(content))),
        ),
    ];
    let mut entries = Dict::from(entries.map(|(key, value)| (key.to_owned(), value)));
    // A form without fonts of its own uses those of the page. This document has
    // no other pages, so the name takes the place of any other.
    let page = pdf.get_page_for_debug(stamp.page).ok()?;
    let around = page.as_dict()?.get("Resources").filter(|_| stamp.bare);
    if let Some(around) = around {
        entries.insert("Resources".into(), around.clone());
        update.set_apart(&mut entries, "Resources");
    }
    let form = vec![(name, stamp.form)];
    if around.is_none() || update.let_draw(&mut entries, form.clone()).is_none() {
        let form = form
            .into_iter()
            .map(|(name, id)| (name, Object::Reference(id)));
        let form = Object::Dictionary(form.collect());
        let own = Object::Dictionary([("XObject".to_owned(), form)].into());
        entries.insert("Resources".into(), own);
    }
    Some(Object::Dictionary(entries))
}

/// The lines of all stamps by page, read from a document of such pages.
fn sides(
    pdf: &PdfDocument,
    stamps: Vec<Stamp>,
    turns: &BTreeMap<usize, Turn>,
) -> Option<BTreeMap<usize, Vec<Side>>> {
    let mut found: BTreeMap<_, Vec<_>> = BTreeMap::new();
    if stamps.is_empty() {
        return Some(found);
    }
    let mut update = Update::new(pdf)?;
    let tree = page_tree(pdf)?;
    let mut views = Vec::new();
    for stamp in stamps {
        if update.is_full() {
            break;
        }
        let turn = Turn {
            way: stamp.way,
            shown: false,
            media: pdf.get_page_media_box(stamp.page).ok()?.into(),
        };
        if let Some(view) = view(&mut update, tree, &stamp, &turn) {
            views.push((stamp.page, turn, Object::Reference(update.add(&view))));
        }
    }
    let kids = views.iter().map(|(.., view)| view.clone()).collect();
    let entries = [
        ("Type", Object::Name("Pages".into())),
        ("Kids", Object::Array(kids)),
        ("Count", Object::Integer(views.len() as i64)),
    ];
    let entries = entries.map(|(key, value)| (key.to_owned(), value));
    update.replace(tree, &Object::Dictionary(entries.into()));
    let copy = update.open(views.len())?;
    for (index, (page, view, _)) in views.iter().enumerate() {
        let mut spans = copy.extract_spans(index).unwrap_or_default();
        super::pdf_points::mend(&copy, index, &mut spans);
        spans.retain(|span| span.rotation_degrees.abs() < 6. && !span.text.trim().is_empty());
        let turn = turns.get(page);
        let [_, bottom, _, top] = moved(&view.matrix(), view.media);
        for (text, sides) in lines(spans) {
            let [x1, y1, x2, y2] = sides;
            let base = moved(&view.back(), [x1, y1, x2, y1]);
            let sides = moved(&view.back(), sides);
            let sides = match turn.filter(|turn| turn.shown) {
                Some(turn) => flipped(moved(&turn.matrix(), sides), turn.width()),
                None => flipped(sides, view.height()),
            };
            found.entry(*page).or_default().push(Side {
                text,
                bbox: json!(sides),
                place: (y1 - bottom, top - bottom),
                base: turn.map_or(base, |turn| moved(&turn.matrix(), base)),
                size: y2 - y1,
            });
        }
    }
    Some(found)
}

/// Text and box of each line, from top to bottom.
fn lines(mut spans: Vec<TextSpan>) -> Vec<(String, [f32; 4])> {
    spans.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    let mut rest = spans.as_mut_slice();
    let mut lines = Vec::new();
    while let Some(first) = rest.first() {
        let bottom = first.bbox.y - first.bbox.height * 0.3;
        let count = rest.partition_point(|span| span.bbox.y > bottom);
        let (line, below) = rest.split_at_mut(count.max(1));
        line.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        let mut text = String::new();
        let mut bounds = line[0].bbox;
        for span in &*line {
            let gap = span.bbox.x - bounds.x - bounds.width;
            if !text.is_empty() && gap > span.font_size * 0.12 {
                text.push(' ');
            }
            text.push_str(&span.text);
            bounds = bounds.union(&span.bbox);
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        lines.push((
            text,
            [
                bounds.x,
                bounds.y,
                bounds.x + bounds.width,
                bounds.y + bounds.height,
            ],
        ));
        rest = below;
    }
    lines
}

/// A document that the library can read without special cases for turned text.
pub(super) struct Upright {
    pub pdf: PdfDocument,
    /// Pages that had to be turned.
    pub turns: BTreeMap<usize, Turn>,
    /// Lines that the library would lose from a page.
    pub sides: BTreeMap<usize, Vec<Side>>,
    /// The library keeps the text of all forms, once it has read the pages.
    /// The first reading of a form numbers its lines otherwise than all later
    /// ones, so it makes a difference if some are forgotten.
    pub steady: bool,
}

/// With the `looks` of other threads at this document, if there are any.
pub(super) fn open(pdf: PdfDocument, pages: usize, looks: Vec<Look>) -> Upright {
    let (mut turns, mut found) = (BTreeMap::new(), BTreeMap::new());
    let (mut copy, mut steady) = (None, false);
    if let Some(mut update) = Update::new(&pdf) {
        let mut scan = Scan::of(&update);
        let seen = scan.take(looks, pages);
        turns.extend(seen.unwrap_or_else(|| {
            let pages = (0..pages).filter_map(|page| Some((page, scan.page(page)?)));
            pages.collect()
        }));
        let stamps = std::mem::take(&mut scan.stamps);
        let whole = scan.work.max(scan.searched) <= MAX_WORK;
        // A page that is turned draws its forms at other places.
        steady = whole && (scan.kept <= KEPT_FORMS || turns.is_empty() && scan.keeps_all(pages));
        if !turns.is_empty() {
            let ids = page_ids(&pdf, pages);
            turns.retain(|&page, turn| {
                ids.as_ref()
                    .and_then(|ids| ids.get(page))
                    .is_some_and(|id| turn_page(&mut update, id, page, turn).is_some())
            });
            copy = update.open_pages(pages).filter(|copy| {
                // Validate the turns in the same order that will be read.
                copy.prepare_page_index(pages);
                let upright = |page| copy.get_page_rotation(page).is_ok_and(|shown| shown == 0);
                turns.keys().all(|&page| upright(page))
            });
            if copy.is_none() {
                turns.clear();
            }
        }
        found = sides(&pdf, stamps, &turns).unwrap_or_default();
    }
    Upright {
        pdf: copy.unwrap_or(pdf),
        turns,
        sides: found,
        steady,
    }
}

#[cfg(test)]
mod tests {
    use super::super::pdf_update::sample::{encrypted, pages, stream};
    use super::*;
    use doctwill_pdf::{encryption::Algorithm, geometry::Rect};

    /// The document as one scan sees it, which is as others see it in another order of the pages. And
    /// whether what they find serves.
    fn both(pdf: PdfDocument, count: usize) -> (Upright, bool) {
        let told = |doc: &Upright| {
            let turns = doc.turns.iter();
            let turns =
                turns.map(|(page, turn)| (*page, turn.way as usize, turn.shown, turn.media));
            let sides = doc.sides.iter().flat_map(|(page, sides)| {
                let tell =
                    |s: &Side| format!("{page} {} {} {:?} {:?}", s.text, s.bbox, s.place, s.base);
                sides.iter().map(tell).collect::<Vec<_>>()
            });
            (
                turns.collect::<Vec<_>>(),
                sides.collect::<Vec<_>>(),
                doc.steady,
            )
        };
        let copy = PdfDocument::from_bytes(pdf.source_bytes.clone()).unwrap();
        let update = Update::new(&copy).unwrap();
        let looks = Looks::of(&update);
        let mut seen: Vec<_> = (0..count)
            .rev()
            .map(|page| {
                // Every third page gets a scan that has seen nothing.
                if page % 3 == 0 {
                    looks.idle().clear();
                }
                looks.page(page)
            })
            .collect();
        seen.reverse();
        drop(looks);
        drop(update);
        let serves = seen.iter().all(|look| !look.depends);
        let others = open(copy, count, seen);
        let alone = open(pdf, count, Vec::new());
        assert_eq!(told(&others), told(&alone));
        (alone, serves)
    }

    #[test]
    fn looks_in_any_order_find_what_one_scan_finds() {
        let mut state = 13_u64;
        let mut below = |n: usize| {
            state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            (state >> 33) as usize % n
        };
        let form = |resources: &str, data: &str| {
            let entries = format!("/Subtype/Form/BBox[0 0 600 800]/Resources<<{resources}>>");
            stream(entries.trim_end_matches("/Resources<<>>"), data)
        };
        let line = |way: &str, x: usize, y: usize| {
            format!("BT /F 10 Tf {way} {x} {y} Tm (A line from {x} {y}) Tj ET ")
        };
        let (level, up, down) = ("1 0 0 1", "0 1 -1 0", "0 -1 1 0");
        let fonts = "/Font<</F 3 0 R>>";
        let inner = format!("{fonts}/XObject<</X 5 0 R/Y 7 0 R>>");
        let objects = [
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
            form(fonts, &line(level, 40, 100)),
            form(fonts, &line(up, 20, 200)),
            // It takes the font of the page, and draws nothing more.
            form("", &line(down, 580, 300)),
            // It draws another form, and would draw itself.
            form(&inner, "/X Do q 0 1 -1 0 500 0 cm /X Do Q /Y Do"),
        ];
        let names = format!("{fonts}/XObject<</A 4 0 R/B 5 0 R/C 6 0 R/D 7 0 R>>");
        let mut found = [0; 4];
        for round in 0..300 {
            let mut page = |_| {
                let mut show = String::new();
                for _ in 0..below(6) {
                    let (x, y) = (30 + below(500), 30 + below(700));
                    show += &match below(6) {
                        0 => line(level, x, y),
                        1 => (0..4).map(|i| line(up, x + 12 * i, y)).collect(),
                        2 => (0..4).map(|i| line(down, x + 12 * i, y)).collect(),
                        3 => "/A Do ".to_owned(),
                        4 if round % 3 == 0 => "/C Do ".to_owned(),
                        _ => format!("q 1 0 0 1 {} 0 cm /{} Do Q ", x % 9, ["B", "D"][y % 2]),
                    };
                }
                (format!("/Resources<<{names}>>"), show)
            };
            let count = 1 + round % 7;
            let all: Vec<_> = (0..count).map(&mut page).collect();
            let (doc, serves) = both(pages(&all, &objects), count);
            found[0] += doc.turns.len();
            found[1] += doc.sides.len();
            found[2 + usize::from(serves)] += 1;
        }
        assert!(found.iter().all(|n| *n > 40), "{found:?}");
    }

    #[test]
    fn boxes_return_to_their_place() {
        for way in [Way::Level, Way::Up, Way::Down] {
            let turn = Turn {
                way,
                shown: false,
                media: [10., -20., 110., 180.],
            };
            let place = [20., 30., 45., 90.];
            let page = moved(&turn.matrix(), turn.media);
            let there = moved(&turn.matrix(), place);
            assert_eq!(moved(&turn.back(), there), place);
            if way != Way::Level {
                assert_eq!(page, [0., 0., 200., 100.]);
            }
        }
    }

    #[test]
    fn a_line_was_read_if_its_runs_begin_on_it() {
        let span = |text: &str, x, y| TextSpan {
            text: text.into(),
            bbox: Rect::new(x, y, 50., 10.),
            ..Default::default()
        };
        let side = Side {
            text: "Draft of May 12".into(),
            bbox: Value::Null,
            place: (0., 0.),
            base: [40., 100., 40., 180.],
            size: 10.,
        };
        let read = |spans: &[TextSpan], mut left| side.read(spans, &mut left);
        let mut spans = [
            span("12 pages", 41., 160.),
            span("May", 38., 140.),
            span("DRAFT of", 40., 100.),
        ];
        assert!(read(&spans, 100));
        spans[1].bbox.x = 60.;
        assert!(!read(&spans, 100));
        // With less to spend, nothing is said about the line.
        assert!(read(&spans, 2));
        assert!(read(&spans, 12));
    }

    #[test]
    fn a_comment_can_separate_a_name_from_its_operator() {
        for eol in ["\n", "\r", "\r\n"] {
            let content = format!("1 0 0 1 0 0 cm /A%B{eol} Do");
            assert!(flat(content.as_bytes()).is_none());
            let mut drawn = Vec::new();
            parse_and_execute_text_only(content.as_bytes(), |op| {
                if let Operator::Do { name } = op {
                    drawn.push(name);
                }
                Ok(())
            })
            .unwrap();
            assert_eq!(drawn, ["A"]);
        }
        let content = b"1 0 0 1 0 0 cm /A%B Do";
        assert!(flat(content).is_none());
        parse_and_execute_text_only(content, |op| {
            assert!(!matches!(op, Operator::Do { .. }));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn comments_can_start_while_search_looks_backwards() {
        fn visit(data: &mut String, left: usize) {
            let _ = flat(data.as_bytes());
            if left == 0 {
                return;
            }
            let end = data.len();
            for part in ["q ", "/A", "%B", "\n", " 0 ", "1 0 0 1 0 0 ", "cm ", " Do "] {
                data.push_str(part);
                visit(data, left - 1);
                data.truncate(end);
            }
        }
        visit(&mut String::new(), 5);
    }

    #[test]
    fn level_streams_are_told_from_turned_ones() {
        for level in [
            "q 0.1 0 0 0.1 0 0 cm BT /F 12 Tf 1 0 .2 1 72 720 Tm (a) Tj ET Q",
            "BT 12 -0.0 0 12. 72 720 Tm (6 x 9 in) ' ET\nq 1 0 0 1 5 5 cm /Fm0 Do Q",
            "q 1 0 0 1 5 5cm",
            "q\n1 0 0 1 0 0 cm\n% half of it\nQ 1 0 0 1 0 0 cm",
        ] {
            assert!(flat(level.as_bytes()).is_some(), "{level}");
        }
        for other in [
            "BT 0 1 -1 0 72 720 Tm (a) Tj ET",
            "5 1 0 0 1 72 720 cm",
            "/Fm0 1 0 0 1 72 720 cm",
            "0 0 1 -1 0 72 720 cm",
            "5 true 1 0 0 1 72 720 Tm",
            "/Fm0 % q\n1 0 0 1 72 720 cm",
            "1 0 0 1 72 cm",
            "/Fm0 true Do",
            "1 2 3 4 5 6 7 /Fm0 /Fm1 Do",
        ] {
            assert!(flat(other.as_bytes()).is_none(), "{other}");
        }
        let names = flat(b"/A Do q/B\0Do (Do) Tj Q Do /Fm1Do").unwrap();
        assert_eq!(names, [&b"A"[..], b"B", b"Fm1"]);
    }

    /// Whatever the library makes of a stream, however broken it is.
    #[test]
    fn level_streams_have_no_matrix_that_turns() {
        let words = "0|1|-1|0.0|5.|-.5|-|72 720|1 0 0 1|0 1 -1 0|cm|Tm|1 0 0 1 9 9 cm|/Fm0|\
            0 1 -1 0 9 9 Tm|q|Q|BT|ET|T*|Tj|'|w|Do|q /Fm0 Do|/Fm1 Do|/A#20|(a)|(cm)|(|)|[|]|<|>|\
            <41>|<<|>>|%|%x\n|\n|\0|true|null|BI|ID|EI|x1|1x|#|\\|1 2 3 4 5 6 7";
        let words: Vec<_> = words.split('|').collect();
        let mut seed = 7u64;
        let mut draw = |count: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 8) as usize % count
        };
        let mut level = 0;
        for _ in 0..20_000 {
            let mut data = String::new();
            for _ in 0..draw(12) + 2 {
                data.push_str(words[draw(words.len())]);
                data.push_str([" ", " ", " ", " ", "\n", ""][draw(6)]);
            }
            let Some(names) = flat(data.as_bytes()) else {
                continue;
            };
            level += 1;
            let _ = parse_and_execute_text_only(data.as_bytes(), |operator| {
                match operator {
                    Operator::Cm { b, .. } | Operator::Tm { b, .. } => {
                        assert_eq!(b, 0., "{data:?}")
                    }
                    Operator::Do { name } if !name.is_empty() => {
                        let drawn =
                            |found: &&[u8]| found.contains(&b'#') || *found == name.as_bytes();
                        assert!(names.iter().any(drawn), "{name} in {data:?}");
                    }
                    _ => (),
                }
                Ok(())
            });
        }
        assert!(level > 5_000, "{level}");
    }

    /// The library keeps 1,024 forms, each at one place.
    #[test]
    fn forms_that_the_library_forgets_need_the_order_of_pages() {
        let form = stream("/Subtype/Form/Resources<</Font<<>>>>", "");
        let plain = stream("/Subtype/Form/Resources<<>>", "");
        let around = "/Subtype/Form/Resources<</XObject<</X 3 0 R>>>>";
        let objects = [form, plain, stream(around, "/X Do")];
        // The second content is not read by its matrices alone.
        for before in ["", "BT 0 1 -1 0 9 9 Tm ET "] {
            let steady = |name: &str, draws: usize, count: usize, step: &str| {
                let names = "/Resources<</XObject<</X 3 0 R/Y 4 0 R/Z 5 0 R>>>>".to_owned();
                // A page begins where the one before it ends.
                let page = |page: usize| {
                    let first = format!("{step} ").repeat(page * draws);
                    let draw = format!("{step} /{name} Do ").repeat(draws);
                    (names.clone(), format!("{before}{first}{draw}"))
                };
                let all: Vec<_> = (0..count).map(page).collect();
                both(pages(&all, &objects), count).0.steady
            };
            let aside = "1 0 0 1 .01 0 cm";
            assert!(steady("X", 512, 2, aside));
            assert!(steady("X", 1024, 1, aside));
            assert!(!steady("X", 1025, 1, aside));
            assert!(!steady("X", 400, 3, aside));
            assert!(steady("Y", 800, 3, aside));
            assert!(!steady("Z", 600, 1, aside));
            // The same form at the same place is kept once.
            for name in ["X", "Y", "Z"] {
                assert!(steady(name, 2, 1200, ""));
            }
        }
        // Turned pages draw it at other places.
        let lines = "BT 0 1 -1 0 9 9 Tm (a) Tj 9 9 Td (b) Tj 9 9 Td (c) Tj ET";
        for (count, steady) in [(1000, true), (1200, false)] {
            let names = "/Resources<</XObject<</X 3 0 R>>>>".to_owned();
            let all = vec![(names, format!("/X Do {lines}")); count];
            let (result, _) = both(pages(&all, &objects), count);
            assert_eq!((result.turns.len(), result.steady), (count, steady));
        }
    }

    /// The text of objects in an encrypted file is encrypted once more.
    #[test]
    fn turned_pages_keep_their_notes_under_every_cipher() {
        let row = "(Boston and Cambridge, Massachusetts) Tj";
        let rows = (0..8).map(|i| format!("0 1 -1 0 {} 30 Tm {row} ", 30 + i * 14));
        let text = format!("BT /F 10 Tf {}ET", rows.collect::<String>());
        let fonts = "/Resources<</Font<</F 5 0 R>>>>";
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>";
        for algorithm in [
            Algorithm::RC4_40,
            Algorithm::Rc4_128,
            Algorithm::Aes128,
            Algorithm::Aes256,
        ] {
            let file = encrypted(algorithm, fonts, &text, &[(5, font)], &[]);
            let pdf = PdfDocument::from_bytes(file).unwrap();
            let id = ObjectRef::new(3, 0);
            let mut page = pdf.load_object(id).unwrap().as_dict().unwrap().clone();
            let note = [
                ("Type", Object::Name("Annot".into())),
                ("Subtype", Object::Name("FreeText".into())),
                ("Contents", Object::String(b"Signed by the board".to_vec())),
                ("Rect", array([150., 20., 190., 200.])),
            ];
            let note = note.map(|(key, value)| (key.to_owned(), value));
            let mut update = Update::new(&pdf).unwrap();
            let note = Object::Reference(update.add(&Object::Dictionary(note.into())));
            page.insert("Annots".into(), Object::Array(vec![note]));
            update.replace(id, &Object::Dictionary(page.into()));
            let pdf = update.open(1).unwrap();
            let (result, _) = both(pdf, 1);
            assert!(result.turns.contains_key(&0), "{algorithm:?}");
            let text = result.pdf.extract_text(0).unwrap();
            assert_eq!(text.matches("Boston").count(), 8, "{algorithm:?}: {text}");
            assert!(
                text.contains("Signed by the board"),
                "{algorithm:?}: {text}"
            );
        }
    }
}
