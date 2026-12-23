//! The signs before the items of a list: which lines of a page begin with one.
//!
//! No sentence begins with a bullet, a square or a tick, so one such line is enough. Dashes, arrows and
//! stars are part of texts too, and a dash opens the lines of a dialogue. They mark an item where the
//! lines of the page show a list.
use super::lists::{behind, early, start};
use super::markdown::is_column_gap;
use super::{baseline_distance, paragraphs::DOTS};
use crate::layout::TextSpan;
use crate::pipeline::{OrderedTextSpan, StructRole};

/// Lines between two items of a list. The text of one item can take many.
const APART: usize = 30;
/// Runs of a line before a sign that stands lower than its words.
const RUNS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It marks an item wherever a line begins with it.
    Sign,
    /// It can open a line of a dialogue, or stand between the parts of a sentence.
    Dash,
    /// It can also be part of a text.
    Other,
    /// The letter o of a typewriter font, which word processors take for a small circle.
    Letter,
    /// A code of a font whose signs nobody knows.
    Private,
}

/// Signs that no sentence begins with.
const SIGNS: &str = "•‣⁃∙◦⦁⦿⦾⚫⚪⬤●○◉◎❍■▪▫◼◾⬛⬝▣❏❐❑❒◆◇◈❖⬥⬦⧫♦▶▷▸▹►▻➢➣➤⮚⮞⯈✓✔🗸\
    ⬧⬩⬪⭘🔾🔿🞂🞄🞅🞆🞇🞈🞉🞊🞌🞍🞕🞖🞗🞘🞙🞚🞛🞜🞝🞞🞟🞠";
/// Boxes that a reader ticks, and their ticks.
const BOXES: &str = "☐☑☒🗹🗷□◻◽⬜▢🞎🞏🞐🞑🞒🞓🞔✗✘";
/// Signs that are bullets on most pages and boxes to tick on some.
const BOTH: &str = "❏❐❑❒✓✔🗸■";
/// Signs that can also stand in a text.
const OTHERS: &str = "-‐‑−˗⎯*∗＊+·⋅›»→⇒⇨➔➙➜➞➡🡒🡺☞★☆✦✧✪✱✶❋";

/// Whether a line that begins with a sign is an item of a list, whatever stands around it.
pub fn list_sign(c: char) -> bool {
    c > '\u{2000}' && (SIGNS.contains(c) || tick_box(c))
}

/// A box that a reader ticks, or its tick: it says something about the words behind it.
pub fn tick_box(c: char) -> bool {
    c > '\u{2000}' && BOXES.contains(c)
}

/// Whether a sign says something without words behind it: a circle, a square or a tick can be the
/// value of a field.
pub fn speaks(c: char) -> bool {
    tick_box(c) || BOTH.contains(c) || "○●◎".contains(c)
}

/// Whether a line can be an item because it begins with this sign.
pub fn may_mark(c: char) -> bool {
    kind(c).is_some()
}

fn kind(c: char) -> Option<Kind> {
    if c.is_ascii_alphanumeric() || ('\u{300}'..'\u{2000}').contains(&c) {
        return None;
    }
    Some(match c {
        '–' | '—' | '―' | '‒' => Kind::Dash,
        // Some mappings of Zapf Dingbats give this character for a bullet.
        '\x7f' => Kind::Sign,
        '\u{e000}'..='\u{f8ff}' => Kind::Private,
        _ if DOTS.contains(&c) || OTHERS.contains(c) => Kind::Other,
        _ if list_sign(c) => Kind::Sign,
        _ => return None,
    })
}

/// Whether a character is a picture: an arrow, a shape or a sign of a symbol font, but no number in a
/// circle.
fn picture(c: char) -> bool {
    matches!(c, '\u{2190}'..='\u{2e7f}' | '\u{1f000}'..) && !c.is_alphanumeric()
}

/// The characters of the sign at the start of a text, with the blanks around it.
pub(super) fn sign(text: &str) -> Option<usize> {
    let lead = text.chars().take_while(|c| c.is_whitespace()).count();
    let rest = text.trim_start();
    let c = rest.chars().next()?;
    let kind = kind(c)?;
    // A sign can be painted twice to make it bold.
    let signs = match kind {
        Kind::Sign => rest.chars().take_while(|&d| d == c).count(),
        _ => 1,
    };
    let blanks = rest
        .chars()
        .skip(signs)
        .take_while(|c| c.is_whitespace())
        .count();
    let closed = blanks > 0 || rest.chars().nth(signs).is_none();
    let own = matches!(kind, Kind::Sign | Kind::Private) || DOTS.contains(&c) || closed;
    own.then_some(lead + signs + blanks)
}

/// Whether a text begins with a bullet, or with a dash or a star and a blank. No title does, also
/// where the page shows no list. A sign that nobody knows can be a picture before a title, as that of
/// a telephone.
pub(super) fn signed(text: &str) -> bool {
    let first = text.trim_start().chars().next();
    let dash = |c| kind(c) == Some(Kind::Dash) || "-−*∗".contains(c);
    let known = |c| super::starts_with_bullet(text) || DOTS.contains(&c) || dash(c);
    first.is_some_and(known) && sign(text).is_some()
}

/// A sign that begins an item.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    /// Its characters and the blanks around it.
    pub skip: usize,
    /// Whether the text keeps it.
    pub shown: bool,
}

/// The lines of a page in the order of reading, and the marks they begin with.
pub(super) struct Marks {
    lines: Vec<Line>,
    /// The line of each span.
    of: Vec<usize>,
}

struct Line {
    /// Its spans.
    from: usize,
    to: usize,
    /// Where it starts, and how high it stands.
    left: f32,
    y: f32,
    em: f32,
    /// Its last character.
    end: char,
    mark: Option<Mark>,
}

impl Line {
    /// Its text, with a blank where its runs stand apart.
    fn text(&self, spans: &[&OrderedTextSpan]) -> String {
        let mut text = String::new();
        let mut end = f32::MAX;
        for span in spans[self.from..self.to].iter().map(|s| &s.span) {
            if span.bbox.x - end > 0.2 * span.font_size.max(1.) {
                text.push(' ');
            }
            text.push_str(&span.text);
            end = span.bbox.right();
        }
        text
    }
}

/// A line that begins with a sign.
struct Found {
    line: usize,
    sign: char,
    kind: Kind,
    skip: usize,
    /// Where the text behind the sign starts, and how far that is from the end of the sign.
    text: f32,
    gap: f32,
    lower: bool,
    /// Whether the sign stands at the end of the line as well.
    closed: bool,
}

/// Whether a line ends with the sign that it begins with, as the lines around a title do. The hyphen of
/// a word that goes on in the next line touches the word.
fn closed(line: &str) -> bool {
    let mut chars = line.trim().chars();
    let Some(sign) = chars.next() else {
        return false;
    };
    let words = chars.as_str().trim_start_matches(sign).trim_start();
    words.strip_suffix(sign).is_some_and(|words| {
        list_sign(sign) || words.trim().is_empty() || words.ends_with(char::is_whitespace)
    })
}

/// Whether a line that begins with the sign of a list is no item. A row of boxes stands before the
/// answers to one question. The same sign at both ends of a line, or three before its words, adorn it.
/// A circle or a square that touches a letter can stand in the place of a word or a number: then it is
/// there twice, or another one touches the letter before it, as in "○○市" and "○年○月".
pub fn adorned(line: &str) -> bool {
    let line = line.trim();
    let Some(sign) = line.chars().next() else {
        return false;
    };
    let rest = line.trim_start_matches(sign);
    let mut before = ' ';
    let mut inside = |c| std::mem::replace(&mut before, c).is_alphanumeric() && c == sign;
    if "○◯◎●□■".contains(sign)
        && rest.starts_with(char::is_alphanumeric)
        && (line.len() - rest.len() > sign.len_utf8() || rest.chars().any(&mut inside))
    {
        return true;
    }
    let more = rest.chars().filter(|c| !c.is_whitespace());
    match tick_box(sign) {
        true => more.filter(|&c| tick_box(c)).take(2).count() == 2,
        false => closed(line) || more.take(2).filter(|&c| c == sign).count() == 2,
    }
}

/// Puts a sign before the words beside it. A sign of another font can stand lower than its words, and
/// a page that is read from its top has the words first then.
pub(super) fn lead(spans: &mut [&OrderedTextSpan]) {
    let says = |s: &TextSpan| !s.text.trim().is_empty();
    for at in 1..spans.len() {
        let sign = &spans[at].span;
        let mut signs = sign.text.trim().chars();
        if !signs.next().is_some_and(list_sign) || signs.next().is_some() {
            continue;
        }
        let em = sign.font_size.max(1.);
        let beside = |s: &TextSpan| {
            (0. ..4. * em).contains(&(s.bbox.x - sign.bbox.right()))
                && (s.bbox.y - sign.bbox.y).abs() < 0.5 * em
        };
        let next = spans[at + 1..].iter().map(|s| &s.span).find(|s| says(s));
        if next.is_some_and(beside) {
            continue;
        }
        let Some(last) = spans[..at].iter().rposition(|s| says(&s.span)) else {
            continue;
        };
        let line = &spans[last].span;
        let first = (at.saturating_sub(RUNS)..=last).rev().take_while(|&n| {
            let s = &spans[n].span;
            !says(s) || baseline_distance(s, line) < 0.1 * em && s.bbox.x <= line.bbox.x
        });
        let first = first.filter(|&n| says(&spans[n].span)).last();
        if let Some(first) = first.filter(|&n| beside(&spans[n].span)) {
            spans[first..=at].rotate_right(1);
        }
    }
}

/// Whether a text is the number of a note, as "7", "[31]" and "3,5" are.
pub(super) fn is_note(text: &str) -> bool {
    let text = text.trim();
    text.len() <= 6
        && text.contains(|c: char| c.is_ascii_digit())
        && !text.contains(char::is_alphabetic)
}

/// Puts the number of a note behind the words before it. In letters as large as theirs it is raised so
/// far that a page that is read from its top has it before its line.
pub(super) fn follow(spans: &mut [&OrderedTextSpan]) {
    for at in 0..spans.len().saturating_sub(1) {
        let note = &spans[at].span;
        if !is_note(&note.text) {
            continue;
        }
        let em = note.font_size.max(1.);
        // The words that stand lower and end at the note at the latest.
        let before = |s: &TextSpan| {
            (0.35 * em..0.65 * em).contains(&(note.bbox.y - s.bbox.y))
                && s.bbox.right() < note.bbox.x + 0.3 * em
        };
        let words = spans[at + 1..].iter().take(RUNS);
        let words = words.take_while(|s| before(&s.span)).count();
        let near = |s: &TextSpan| note.bbox.x - s.bbox.right() < 0.3 * em;
        if words > 0 && near(&spans[at + words].span) {
            spans[at..=at + words].rotate_left(1);
        }
    }
}

impl Marks {
    pub fn of(spans: &[&OrderedTextSpan]) -> Self {
        let mut lines: Vec<Line> = Vec::new();
        let mut of = Vec::with_capacity(spans.len());
        let mut last: Option<usize> = None;
        for (at, span) in spans.iter().enumerate() {
            let s = &span.span;
            if let Some(end) = s.text.trim_end().chars().next_back() {
                let same = last.is_some_and(|last| {
                    baseline_distance(&spans[last].span, s) < 0.5 * s.font_size.max(1.)
                        && !is_column_gap(spans[last], span)
                });
                match lines.last_mut().filter(|_| same) {
                    Some(line) => {
                        line.to = at + 1;
                        line.end = end;
                    }
                    None => lines.push(Line {
                        from: at,
                        to: at + 1,
                        left: start(spans, at, 0),
                        y: s.bbox.y,
                        em: s.font_size.max(1.),
                        end,
                        mark: None,
                    }),
                }
                last = Some(at);
            }
            of.push(lines.len().saturating_sub(1));
        }
        let mut marks = Self { lines, of };
        marks.find(spans);
        marks
    }

    /// The mark that a span begins with.
    pub fn at(&self, spans: &[&OrderedTextSpan], at: usize) -> Option<Mark> {
        let line = self.lines.get(self.of[at])?;
        let mark = line.mark?;
        if line.from == at {
            return Some(mark);
        }
        // The same bullet can stand there twice, such as one of the program and one that was typed.
        // A blank before the first words of a page belongs to no line.
        let before = spans.get(line.from..at)?;
        let c = before.first()?.span.text.trim_start().chars().next()?;
        let lone = |s: &&OrderedTextSpan| s.span.text.trim().chars().eq([c]);
        let text = spans[at].span.text.as_str();
        let again = list_sign(c) && !mark.shown && text.trim_start().starts_with(c);
        (again && before.len() < 4 && before.iter().all(lone)).then_some(Mark {
            skip: sign(text)?,
            shown: false,
        })
    }

    /// The line that holds a span.
    pub fn line(&self, at: usize) -> usize {
        self.of[at]
    }

    /// Whether a span begins its line and words stand behind it: a sign there tells how they are
    /// meant, also where it marks no item. The same sign at both ends of a line adorns it. The hyphen or
    /// dash that ends a line of the column before stands far away and higher or lower.
    pub fn leads(&self, spans: &[&OrderedTextSpan], at: usize) -> bool {
        let known = |c: char| kind(c).is_some_and(|kind| kind != Kind::Private);
        let sign = &spans[at].span;
        self.begins(at) && sign.text.trim_start().starts_with(known) && {
            let line = &self.lines[self.of[at]];
            let mut words = spans[at + 1..line.to].iter().map(|s| &s.span);
            let words = words.find(|s| !s.text.trim().is_empty());
            let dash = matches!(sign.text.trim(), "-" | "\u{2010}" | "\u{ad}" | "–" | "—");
            let apart = words.filter(|_| dash).is_some_and(|words| {
                words.font_name == sign.font_name
                    && words.bbox.x - sign.bbox.right() > 2. * line.em
                    && baseline_distance(words, sign) > 0.1 * line.em
            });
            let text = line.text(spans);
            !apart && word(text.trim_start().chars().skip(1)) && !closed(&text)
        }
    }

    /// Whether a span is a bullet and all that its line holds.
    pub fn idle(&self, spans: &[&OrderedTextSpan], at: usize) -> bool {
        self.lines
            .get(self.of[at])
            .is_some_and(|line| (line.from, line.to) == (at, at + 1))
            && !spans[at].span.text.chars().any(speaks)
    }

    /// Whether a span begins its line.
    pub fn begins(&self, at: usize) -> bool {
        self.lines
            .get(self.of[at])
            .is_some_and(|line| line.from == at)
    }

    fn find(&mut self, spans: &[&OrderedTextSpan]) {
        let mut found: Vec<Found> = (0..self.lines.len())
            .filter_map(|n| self.sign(spans, n))
            .collect();
        if found.is_empty() {
            return;
        }
        // Where a page has boxes between the words of a line, or crosses, its boxes are there to tick.
        let ticks = found.iter().any(|f| tick_box(f.sign))
            || found.iter().any(|f| BOTH.contains(f.sign))
                && spans.iter().enumerate().any(|(at, s)| {
                    let mut chars = s.span.text.trim_start().chars();
                    let skip = usize::from(self.begins(at));
                    chars.by_ref().take(skip).for_each(drop);
                    chars.any(|c| tick_box(c) || BOTH.contains(c) && c != '■')
                });
        for f in found.iter().filter(|f| f.kind == Kind::Sign) {
            let shown = tick_box(f.sign) || ticks && BOTH.contains(f.sign);
            self.lines[f.line].mark = Some(Mark {
                skip: f.skip,
                shown,
            });
        }
        found.retain(|f| f.kind != Kind::Sign);
        // Signs of the same kind at the same place, from the top of the page to its end.
        let left = |f: &Found, lines: &[Line]| lines[f.line].left;
        found.sort_by(|a, b| {
            let places = left(a, &self.lines).total_cmp(&left(b, &self.lines));
            a.sign.cmp(&b.sign).then(places).then(a.line.cmp(&b.line))
        });
        let mut from = 0;
        while from < found.len() {
            let mut to = from + 1;
            while to < found.len()
                && found[to].sign == found[from].sign
                && left(&found[to], &self.lines) - left(&found[to - 1], &self.lines)
                    < 0.3 * self.lines[found[to].line].em
            {
                to += 1;
            }
            found[from..to].sort_by_key(|f| f.line);
            let mut one = from;
            for at in from + 1..=to {
                if at == to || found[at].line - found[at - 1].line > APART {
                    if self.list(spans, &found[one..at]) {
                        for f in &found[one..at] {
                            self.lines[f.line].mark = Some(Mark {
                                skip: f.skip,
                                shown: false,
                            });
                        }
                    }
                    one = at;
                }
            }
            from = to;
        }
    }

    /// The sign that a line begins with, if words stand behind it.
    fn sign(&self, spans: &[&OrderedTextSpan], n: usize) -> Option<Found> {
        let line = &self.lines[n];
        let span = &spans[line.from].span;
        let text = span.text.as_str();
        let c = text.trim_start().chars().next()?;
        let mut rest = spans[line.from + 1..line.to].iter().map(|s| &s.span);
        let next = rest.find(|s| !s.text.trim().is_empty());
        let letter =
            text.trim() == "o" && next.is_some_and(|next| next.font_name != span.font_name);
        // What the tags call the label of an item is one, however it looks, and so is the sign that
        // the item begins with where it has no label.
        let label = match spans[line.from].struct_role {
            Some(StructRole::ListItemLabel) => true,
            Some(StructRole::ListItem | StructRole::ListItemBody) => {
                let block = spans[line.from].block_id;
                let last = spans[..line.from]
                    .iter()
                    .rfind(|s| !s.span.text.trim().is_empty());
                block.is_some() && last.is_none_or(|last| last.block_id != block)
            }
            _ => false,
        };
        let all = text.chars().count();
        let (kind, skip) = match kind(c) {
            _ if letter => (Kind::Letter, all),
            // Any picture can stand before an item. Letters, quotation marks and brackets are words.
            None if label && text.trim().chars().eq([c]) && picture(c) => (Kind::Sign, all),
            kind => (kind?, sign(text)?),
        };
        let alone = skip >= all;
        // The words can stand a little higher or lower than a sign in another font. A dash with none
        // is the value of a field, and its words can stand in a field of their own.
        let beside = next.or_else(|| {
            let below = &spans[self.lines.get(n + 1)?.from].span;
            let near = (below.bbox.y - span.bbox.y).abs() < line.em
                && (0. ..4. * line.em).contains(&(below.bbox.x - span.bbox.right()));
            let field = matches!(c, '-' | '*')
                && baseline_distance(below, span) < 0.5 * line.em
                && below.bbox.x > span.bbox.x
                && word(below.text.chars());
            (kind == Kind::Sign && near || field).then_some(below)
        });
        if alone && beside.is_none() {
            return None;
        }
        if alone && beside.is_some_and(|words| raised(span, words)) {
            return None;
        }
        let kind = if label { Kind::Sign } else { kind };
        let words = || {
            let own = text.chars().skip(skip);
            let more = spans[line.from + 1..line.to]
                .iter()
                .flat_map(|s| s.span.text.chars());
            own.chain(more)
        };
        let private = |c: char| matches!(c, '\u{e000}'..='\u{f8ff}');
        let whole = line.text(spans);
        // An item can go on behind a dash at the end of its line. No other sign does that.
        let closed = closed(&whole);
        let dash = kind == Kind::Dash || "-−".contains(c);
        let says = match kind {
            _ if label => true,
            Kind::Sign => !adorned(&whole),
            Kind::Private => word(words()) && !words().any(private),
            _ if closed && !dash => false,
            _ => word(words()) || beside.is_some_and(|s| word(s.text.chars())),
        };
        if !says {
            return None;
        }
        let words_of = beside.filter(|_| alone).unwrap_or(span);
        let rtl = crate::text::bidi::looks_rtl(&words_of.text);
        let edges = |s: &TextSpan| match rtl {
            true => (-s.bbox.right(), -s.bbox.x),
            false => (s.bbox.x, s.bbox.right()),
        };
        let (from, to) = edges(span);
        let widths = &span.char_widths;
        let known = widths.len() == text.chars().count();
        let lead = text.chars().take_while(|c| c.is_whitespace()).count();
        let sum = |n: usize| match known {
            true => widths[..n.min(widths.len())].iter().sum(),
            false => 0.5 * span.font_size * n as f32,
        };
        let (end, place) = match alone {
            true if rtl => (to, edges(words_of).0),
            true => (to, behind(words_of, 0)),
            false => (from + sum(lead + 1), from + sum(skip)),
        };
        // »Quotation marks« touch the word behind them, and so does a hyphen that a line begins with.
        let touches = alone && !text.ends_with(char::is_whitespace) && !DOTS.contains(&c);
        if touches && place - end < 0.1 * line.em && !matches!(kind, Kind::Sign | Kind::Private) {
            return None;
        }
        Some(Found {
            line: n,
            sign: c,
            kind,
            skip,
            text: place,
            gap: place - end,
            lower: words()
                .find(|c| c.is_alphabetic())
                .is_some_and(char::is_lowercase),
            closed,
        })
    }

    /// Whether lines that begin with the same sign at the same place are the items of a list.
    fn list(&self, spans: &[&OrderedTextSpan], items: &[Found]) -> bool {
        // A line between two dashes is a title or the number of a page. In a list it is an item that
        // goes on behind its last dash.
        let open = items.iter().filter(|f| !f.closed).count();
        let first = &items[0];
        let typewriter = |f: &Found| {
            let name = spans[self.lines[f.line].from]
                .span
                .font_name
                .to_ascii_lowercase();
            name.contains("courier")
        };
        if first.kind == Kind::Letter && typewriter(first) {
            return open > 0;
        }
        if open < 2 {
            return false;
        }
        if matches!(first.sign, '-' | '*') || first.kind == Kind::Letter {
            return true;
        }
        let item = |n: usize| items.binary_search_by_key(&n, |f| f.line).is_ok();
        let below = |n: usize| {
            let (a, b) = (&self.lines[n], self.lines.get(n + 1)?);
            let near = (0.5 * b.em..1.8 * a.em.max(b.em)).contains(&(a.y - b.y));
            (near && (a.em - b.em).abs() < 0.1 * a.em).then_some(b)
        };
        // A line that wraps before a dash is full, and its sentence goes on.
        let opens = |f: &&Found| {
            let Some(above) = f.line.checked_sub(1) else {
                return true;
            };
            item(above)
                || below(above).is_none()
                || ends(self.lines[above].end) != End::Open
                || early(spans, self.lines[f.line].from)
        };
        let open = items.iter().filter(opens).count();
        if open < 2 || open * 3 < items.len() * 2 {
            return false;
        }
        if first.kind != Kind::Dash {
            return true;
        }
        let (mut hang, mut back, mut parts, mut plain) = (0, 0, 0, 0);
        for f in items {
            let mut last = f.line;
            while let Some(next) = below(last).filter(|_| !item(last + 1)) {
                let em = next.em;
                if (next.left - f.text).abs() < 0.3 * em
                    && f.text > self.lines[f.line].left + 0.5 * em
                {
                    hang += 1;
                } else if !early(spans, next.from) && last == f.line {
                    back += 1;
                    break;
                } else {
                    break;
                }
                last += 1;
            }
            let end = self.lines[last].end;
            match ends(end) {
                End::Open if matches!(end, ',' | '，' | '、') => parts += 1,
                End::Part => parts += 1,
                End::Open => plain += 1,
                End::Sentence => (),
            }
        }
        let count = |test: &dyn Fn(&Found) -> bool| items.iter().filter(|f| test(f)).count();
        // Behind a tab the words start at one place, and further away than behind a blank.
        let em = self.lines[first.line].em;
        let tab = |f: &Found| f.gap > 0.45 * em && (f.text - first.text).abs() < 0.15 * em;
        hang > back
            || back == 0
                && (count(&tab) == items.len()
                    || count(&|f| f.lower) * 3 >= items.len() * 2
                    || parts > 0
                    || items.len() > 2 && plain * 3 >= items.len() * 2)
    }
}

/// Whether a sign is smaller than the words behind it and stands higher, as the degree sign of a
/// number and the star of a note do. One that stands on the line of the words has its rise beside it.
pub(super) fn raised(sign: &TextSpan, words: &TextSpan) -> bool {
    let em = words.font_size.max(1.);
    let y = sign.bbox.y + sign.text_rise * sign.font_size;
    sign.font_size < 0.85 * em && y - words.bbox.y > 0.2 * em
}

/// Whether a text begins with a word or has one near its beginning: two letters, or one of Chinese.
fn word(text: impl Iterator<Item = char>) -> bool {
    let mut run = 0;
    text.take(200).any(|c| {
        run = if c.is_alphabetic() { run + 1 } else { 0 };
        run == 2 || run == 1 && c >= '\u{2e80}' && !matches!(c, '\u{e000}'..='\u{f8ff}')
    })
}

#[derive(PartialEq, Eq)]
enum End {
    Sentence,
    /// A part of a sentence, as the items of a list can be.
    Part,
    Open,
}

fn ends(c: char) -> End {
    match c {
        '.' | '!' | '?' | '…' | '"' | '”' | '»' | '«' | '“' | '。' | '！' | '？' | '」' => {
            End::Sentence
        }
        ';' | ':' | '；' | '：' => End::Part,
        _ => End::Open,
    }
}

#[cfg(test)]
mod tests {
    use crate::geometry::Rect;
    use crate::layout::TextSpan;
    use crate::pipeline::converters::{MarkdownOutputConverter, OutputConverter};
    use crate::pipeline::{OrderedTextSpan, TextPipelineConfig};

    /// The Markdown of runs of 10 pt type.
    fn page(runs: &[(f32, f32, &str)]) -> String {
        let runs: Vec<_> = (runs.iter().enumerate())
            .map(|(n, &(x, y, text))| {
                let span = TextSpan {
                    text: text.into(),
                    bbox: Rect::new(x, y, 5. * text.chars().count() as f32, 10.),
                    font_size: 10.,
                    font_name: "Times".into(),
                    sequence: n,
                    ..TextSpan::default()
                };
                OrderedTextSpan::new(span, n)
            })
            .collect();
        let converter = MarkdownOutputConverter::new();
        converter
            .convert(&runs, &TextPipelineConfig::default())
            .unwrap()
    }

    #[test]
    fn the_hyphen_of_another_column_is_no_sign_of_the_line_beside_it() {
        let words = "porate them into the plan of the year";
        for dash in ["-", "–"] {
            let text = page(&[
                (330., 485., "The goods are new. Incor-"),
                (295., 475., dash),
                (330., 472., words),
            ]);
            assert!(!text.contains("- ") && !text.contains('–'), "{text}");
        }
        // The star of a note stands as far from its words.
        let text = page(&[(198., 149., "*"), (230., 146., "Goods of the year")]);
        assert_eq!(text.trim(), "* Goods of the year");
    }
}
