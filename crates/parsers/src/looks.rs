//! Which lines of a document are headings where no style says so.
//!
//! Many authors set a heading by hand: in bold, in larger type, in capitals, in the middle, or with
//! a number of several levels, and write below it what it names. Letterheads, signatures, forms,
//! the points of a list and stressed sentences look the same, so no sign is enough. A line is a
//! heading here if its words can be a title, if it stands out from the text of this document, and
//! if text follows it or most lines that look as it does.
//!
//! A wrong heading would stand before all text up to the next one, which is worse than a missing
//! one. In doubt a line stays text.
use doctwill_core::{parts, titles::caption};
use foldhash::fast::RandomState;
use std::{borrow::Cow, cmp::Reverse, collections::BTreeMap, hash::Hash, ops::Range};

type Map<K, V> = std::collections::HashMap<K, V, RandomState>;

/// The most words of a heading. Of longer bold lines, more are sentences than titles.
const WORDS: usize = 20;
/// The most words of one that nothing but its size, its underline or its number sets apart.
const SHORT: usize = 12;
/// The most words of one that ends as a sentence does and has no number. Of longer ones, more are
/// stressed sentences.
const HALT: usize = 6;
/// The most signs of a title in several lines, the most lines of which none goes on with a small
/// letter, and the most words of all.
const SIGNS: usize = 160;
const LINES: usize = 2;
const WHOLE: usize = 40;
/// The letters of a text that a line above it can name, of one that ends as a sentence does, and
/// of one that is wholly bold itself.
const TEXT: usize = 80;
const SENTENCE: usize = 30;
const HEAVY: usize = 120;
/// Longer lines are looked at for what stands above them only, and their first words are kept.
const LONG: usize = 300;
/// The sizes and colours of one line that are told apart.
const VALUES: usize = 16;
/// Half points by which larger type stands out, and by which a title stands out from what is below.
const LARGER: u32 = 2;
const TITLE: u32 = 4;
/// Lines above the title of a document: a date, a number, an office.
const ABOVE: usize = 3;
/// So many lines of one look in a row are the head of a letter, or a list.
const ROW: usize = 3;
/// How many lines of a look must stand above running text, before others of the same look, or lines
/// that only their place, their colour or an underline sets apart, count as headings.
const LIKE: usize = 2;
const WEAK: usize = 3;
/// So many plain lines below a line that stands out in several ways are what it names.
const NAMES: usize = 3;
/// One in so many lines of a look must stand above running text, before any of them is a heading.
/// Lines that stand out in so many ways, such as in bold and in capitals, need no others.
const SHARE: usize = 4;
const WAYS: usize = 2;
/// Words of a line that a colon ends, from which on it is the beginning of a sentence.
const COLON: usize = 5;

/// An amount has so many digits, and no more letters than a currency: `Total: 1.179.000,00 EUR`.
const DIGITS: usize = 3;
const UNIT: usize = 3;

/// Words of a place before a date, and letters of the small words in one: `New York`, `den`.
const PLACE: usize = 3;
const MINOR: usize = 3;
/// Letters of a day of the week in Chinese or Japanese: `星期二`.
const WEEKDAY: usize = 3;
/// Letters and digits of the longest name of a part with its number.
const PART: usize = 24;
/// How the first line of a letter speaks to its reader, whoever that is.
const ADDRESSES: &[&str] = &[
    "to whom it may concern",
    "sehr geehrte",
    "madame, monsieur",
    "geachte ",
    "prezad",
    "szanown",
    "уважаем",
    "敬啟者",
    "敬启者",
    "親愛的",
    "亲爱的",
    "尊敬的",
    "各位",
    "拝啓",
    "謹啓",
    "前略",
    "존경하는",
    "친애하는",
];
/// Words that do so alone or before one of the readers below: `Dear Ms Doe`, `Hello`, `Hi all`.
const GREETINGS: &[&str] = &[
    "dear",
    "hi",
    "hello",
    "hey",
    "good morning",
    "good afternoon",
    "good evening",
    "liebe",
    "lieber",
    "hallo",
    "guten tag",
    "guten morgen",
    "cher",
    "chers",
    "chère",
    "chères",
    "bonjour",
    "estimado",
    "estimada",
    "estimados",
    "estimadas",
    "hola",
    "gentile",
    "gentili",
    "cari",
    "buongiorno",
    "olá",
    "caros",
    "beste",
    "大家好",
    "您好",
    "你好",
    "안녕하세요",
];
const READERS: &[&str] = &[
    // English
    "all",
    "colleagues",
    "dr",
    "everybody",
    "everyone",
    "folks",
    "friends",
    "madam",
    "miss",
    "mr",
    "mrs",
    "ms",
    "prof",
    "professor",
    "sir",
    "sirs",
    "team",
    "there",
    // German and Dutch
    "alle",
    "allemaal",
    "collega",
    "collega's",
    "eltern",
    "frau",
    "freunde",
    "heer",
    "herr",
    "kollege",
    "kollegen",
    "kollegin",
    "kolleginnen",
    "leser",
    "leserinnen",
    "mevrouw",
    "mitglieder",
    "zusammen",
    // French, Spanish, Portuguese, Italian
    "ami",
    "amigos",
    "amis",
    "clientes",
    "colega",
    "colegas",
    "colleghi",
    "collègue",
    "collègues",
    "dott",
    "madame",
    "monsieur",
    "señor",
    "señora",
    "señores",
    "signor",
    "signora",
    "sr",
    "sra",
    "todos",
    "tous",
    "à",
    "a",
];

/// The deepest level of a heading.
const DEEPEST: usize = 6;

/// What stands at one place of a document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Paragraph,
    /// An entry of a list: which list, and how deep it stands in it.
    Entry(usize, usize),
    /// A heading that the file states, with its level.
    Heading(u8),
    Table,
    Picture,
}

/// How a run of text looks.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Run {
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub link: bool,
    pub capitals: bool,
    /// It stands above the line, as the number of a note does.
    pub raised: bool,
    /// In half points, or 0 where the file does not say it.
    pub size: u32,
    pub color: Option<[u8; 3]>,
}

/// A line of a document as a page shows it. Nothing that shows no sign is a line.
#[derive(Default)]
pub(crate) struct Line<'a> {
    pub kind: Kind,
    pub centred: bool,
    /// Its automatic number or bullet.
    pub number: Option<Cow<'a, str>>,
    /// The file says that it names a table, or that it is an entry of its contents.
    pub other: bool,
    /// Its style is the one for the title of a document.
    pub title: bool,
    /// The file does not say how its style looks, only how its letters do.
    pub unsure: bool,
    raised: bool,
    colon: bool,
    text: Cow<'a, str>,
    size: Most<u32>,
    color: Most<Option<[u8; 3]>>,
    /// The other sizes and colours, which few lines have.
    others: Option<Box<Others>>,
    /// Its letters and digits, and how many of them look in some way. A document can have a million
    /// lines, so the counts are short. A text of more than 4 GB is refused long before.
    letters: u32,
    bold: u32,
    italic: u32,
    underlined: u32,
    linked: u32,
    large: u32,
    small: u32,
    /// Letters of a script without capitals
    uncased: u32,
    /// Digits of ASCII
    digits: u32,
    /// The words of the longest line and of all, where several lines are read as one.
    joined: Option<(u32, u32)>,
}

#[derive(Default)]
struct Others {
    sizes: Vec<Most<u32>>,
    colors: Vec<Most<Option<[u8; 3]>>>,
}

/// How many capital letters, small letters, digits of ASCII, and other letters and digits a text
/// has, as `is_uppercase`, `is_lowercase` and `is_alphanumeric` say it, and whether it has a colon.
#[derive(Debug, Default, PartialEq, Eq)]
struct Signs {
    large: u32,
    small: u32,
    digits: u32,
    others: u32,
    colon: bool,
}

impl Signs {
    /// What each ASCII sign counts as: a capital letter, a small one, a digit or a colon, in one
    /// byte each.
    const KINDS: [u32; 256] = {
        let mut kinds = [0; 256];
        let mut sign = 0;
        while sign < 128 {
            kinds[sign] = match sign as u8 {
                b'A'..=b'Z' => 1,
                b'a'..=b'z' => 1 << 8,
                b'0'..=b'9' => 1 << 16,
                b':' => 1 << 24,
                _ => 0,
            };
            sign += 1;
        }
        kinds
    };

    /// Every letter of a document is counted here: many at once where the script allows it, and by
    /// the range of its script where the tables of the standard library are slow.
    fn of(text: &str) -> Self {
        let mut signs = Self::default();
        let (blocks, rest) = text.as_bytes().as_chunks::<64>();
        blocks.iter().for_each(|block| signs.block(block));
        let (blocks, rest) = rest.as_chunks::<16>();
        blocks.iter().for_each(|block| signs.block(block));
        let kinds = rest.iter().map(|sign| Self::KINDS[usize::from(*sign)]);
        signs.count(kinds.sum::<u32>().to_le_bytes());
        if !text.is_ascii() {
            signs.others(text);
        }
        signs
    }

    /// Count what is not ASCII.
    fn others(&mut self, text: &str) {
        if (self.large + self.small) as usize * 2 < text.len() {
            for c in text.chars().filter(|c| !c.is_ascii()) {
                self.add(c);
            }
            return;
        }
        // Quotes, dashes and a few letters in a text of ASCII, which is passed over in steps
        for (block, signs) in text.as_bytes().chunks(16).enumerate() {
            if signs.is_ascii() {
                continue;
            }
            // A sign begins with one of these bytes, and goes on with lower ones.
            let begins = signs.iter().enumerate().filter(|(_, sign)| **sign >= 0xc0);
            for (at, _) in begins {
                let sign = text[block * 16 + at..].chars().next();
                sign.into_iter().for_each(|c| self.add(c));
            }
        }
    }

    /// Count many signs of ASCII. The compiler makes one step of each sixteen.
    fn block<const N: usize>(&mut self, block: &[u8; N]) {
        let (mut large, mut small, mut digits, mut colons) = (0u8, 0u8, 0u8, 0u8);
        for sign in block {
            large += u8::from(sign.is_ascii_uppercase());
            small += u8::from(sign.is_ascii_lowercase());
            digits += u8::from(sign.is_ascii_digit());
            colons += u8::from(*sign == b':');
        }
        self.count([large, small, digits, colons]);
    }

    fn count(&mut self, [large, small, digits, colons]: [u8; 4]) {
        self.large += u32::from(large);
        self.small += u32::from(small);
        self.digits += u32::from(digits);
        self.colon |= colons > 0;
    }

    /// Count a character that is not ASCII.
    fn add(&mut self, c: char) {
        match c {
            '：' => self.colon = true,
            _ if is_sign(c) => {}
            'Ѐ'..='Я' => self.large += 1,
            'ά'..='ώ' | 'а'..='џ' => self.small += 1,
            _ if uncased(c) => self.others += 1,
            _ if c.is_uppercase() => self.large += 1,
            _ if c.is_lowercase() => self.small += 1,
            _ => self.others += u32::from(c.is_alphanumeric()),
        }
    }
}

/// Whether a sign is a letter of a script without capitals: Hebrew, Arabic, Devanagari, Thai,
/// Japanese, Chinese or Korean. The tables of the standard library are slow for these.
fn uncased(c: char) -> bool {
    matches!(c, '\u{5d0}'..='\u{5ea}' | '\u{620}'..='\u{657}' | '\u{66e}'..='\u{6d3}'
        | '\u{900}'..='\u{93b}' | '\u{93d}'..='\u{94c}' | '\u{e01}'..='\u{e3a}'
        | '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{4e00}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7a3}')
}

/// Whether a sign that is not ASCII is no letter and no number, by its range: signs of print, those of
/// Chinese and Japanese, the private codes of symbol fonts, and the one for a letter that was lost.
fn is_sign(c: char) -> bool {
    matches!(c, '\u{80}'..='\u{a9}' | '\u{ab}'..='\u{b1}' | '\u{2000}'..='\u{206f}'
        | '\u{20a0}'..='\u{20cf}' | '\u{2190}'..='\u{245f}' | '\u{2500}'..='\u{2775}'
        | '\u{3000}'..='\u{3004}' | '\u{3008}'..='\u{3020}' | '\u{e000}'..='\u{f8ff}'
        | '\u{ff01}'..='\u{ff0f}' | '\u{ff1a}'..='\u{ff20}' | '\u{fffd}')
}

/// Whether a sign is a letter, and none that is also a number, by the range of its script. For others
/// the standard library has to say it.
fn common(c: char) -> bool {
    matches!(c, 'a'..='z' | 'A'..='Z' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}'
        | '\u{f8}'..='\u{24f}' | 'ά'..='ώ' | 'Ѐ'..='џ')
        || uncased(c)
}

/// `char::is_alphabetic` and `char::is_numeric`, for text in any script.
fn is_letter(c: char) -> bool {
    common(c) || !c.is_ascii() && !is_sign(c) && c.is_alphabetic()
}

fn is_number(c: char) -> bool {
    c.is_ascii_digit() || !c.is_ascii() && !common(c) && !is_sign(c) && c.is_numeric()
}

/// How many letters of a line have a value.
#[derive(Clone, Copy, Default)]
struct Most<T> {
    value: T,
    letters: u32,
}

impl<T: Copy + PartialEq> Most<T> {
    /// Count letters of the first value. False if they have another one.
    fn count(&mut self, value: T, letters: u32) -> bool {
        if self.letters == 0 {
            self.value = value;
        }
        let same = self.value == value;
        self.letters += if same { letters } else { 0 };
        same
    }

    /// Count letters of another value than the first one. Of very many, only the first ones count.
    fn beside(others: &mut Vec<Self>, value: T, letters: u32) {
        if let Some(other) = others.iter_mut().find(|other| other.value == value) {
            other.letters += letters;
        } else if others.len() < VALUES {
            others.push(Self { value, letters });
        }
    }

    /// The value that most letters have.
    fn of(mut self, others: &[Self]) -> T {
        for other in others {
            if other.letters > self.letters {
                self = *other;
            }
        }
        self.value
    }
}

impl<'a> Line<'a> {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            ..Default::default()
        }
    }

    /// Add the next run of its text.
    pub fn push(&mut self, text: &'a str, run: Run) {
        if self.text.is_empty() {
            self.text = Cow::Borrowed(text);
        } else if !self.is_long() {
            if let Cow::Borrowed(first) = self.text {
                // Lines of several runs mostly have more than two.
                let mut all = String::with_capacity(2 * (first.len() + text.len()) + 32);
                all.push_str(first);
                self.text = Cow::Owned(all);
            }
            self.text.to_mut().push_str(text);
        }
        self.count(text, run);
    }

    /// The same with a text that the reader does not keep.
    pub fn add(&mut self, text: &str, run: Run) {
        if !self.is_long() {
            let end = text.char_indices().nth(4 * LONG).map(|(end, _)| end);
            self.text
                .to_mut()
                .push_str(&text[..end.unwrap_or(text.len())]);
        }
        self.count(text, run);
    }

    /// Whether it is too long for a heading.
    pub fn is_long(&self) -> bool {
        self.letters() > LONG
    }

    fn letters(&self) -> usize {
        self.letters as usize
    }

    fn count(&mut self, text: &str, run: Run) {
        let signs = Signs::of(text);
        let (large, small) = (signs.large, signs.small);
        let letters = large + small + signs.digits + signs.others;
        self.colon |= signs.colon;
        self.raised |= run.raised && !text.trim().is_empty();
        if letters == 0 {
            return;
        }
        let of = |said: bool| if said { letters } else { 0 };
        self.letters += letters;
        self.bold += of(run.bold);
        self.italic += of(run.italic);
        self.underlined += of(run.underlined);
        self.linked += of(run.link);
        self.large += if run.capitals { large + small } else { large };
        self.small += if run.capitals { 0 } else { small };
        self.uncased += signs.others;
        self.digits += signs.digits;
        if !self.size.count(run.size, letters) {
            Most::beside(&mut self.others().sizes, run.size, letters);
        }
        if !self.color.count(run.color, letters) {
            Most::beside(&mut self.others().colors, run.color, letters);
        }
    }

    fn others(&mut self) -> &mut Others {
        self.others.get_or_insert_default()
    }

    /// The size and the colour of most of its letters.
    fn size(&self) -> u32 {
        self.size
            .of(self.others.as_ref().map_or(&[], |others| &others.sizes))
    }

    fn color(&self) -> Option<[u8; 3]> {
        self.color
            .of(self.others.as_ref().map_or(&[], |others| &others.colors))
    }

    fn text(&self) -> &str {
        &self.text
    }

    /// Whether it shows anything. This is asked when all of its text is there, and what shows nothing
    /// around that goes.
    pub fn shows(&mut self) -> bool {
        let blank = |c: char| c.is_whitespace() || c.is_control();
        let signs = self.text.as_bytes();
        let ends = [signs.first(), signs.last()];
        if ends.map(|sign| sign.is_some_and(u8::is_ascii_graphic)) != [true; 2] {
            match &mut self.text {
                Cow::Borrowed(text) => *text = text.trim_matches(blank),
                Cow::Owned(text) => {
                    text.truncate(text.trim_end_matches(blank).len());
                    text.drain(..text.len() - text.trim_start_matches(blank).len());
                }
            }
        }
        matches!(self.kind, Kind::Table | Kind::Picture) || !self.text.is_empty()
    }

    fn is_bold(&self) -> bool {
        u64::from(self.bold) * 20 >= u64::from(self.letters) * 19
    }

    /// Whether it is written in capitals. `ICAO` alone does not make that of a line in Arabic.
    fn is_large(&self) -> bool {
        let cased = self.large + self.small;
        let most = u64::from(self.large) * 10 >= u64::from(cased) * 9;
        cased > 1 && most && cased >= self.uncased
    }

    /// Whether it is a short text by its end. In capitals it can be a name: `ROE AND SONS, INC.`
    fn sentence(&self) -> bool {
        self.letters() >= SENTENCE && !self.is_large() && stops(self.text())
    }

    /// Whether it is a text that a line above it can name.
    fn runs(&self) -> bool {
        if let Some((_, all)) = self.joined {
            return all as usize > WHOLE;
        }
        matches!(self.kind, Kind::Paragraph | Kind::Entry(..))
            && (self.letters() >= TEXT || self.sentence())
            && (self.letters() >= HEAVY || !self.is_bold())
    }

    /// Whether it is a title in capitals in the middle of the page, which can be as long as a text.
    fn is_long_title(&self) -> bool {
        self.centred
            && self.letters() < 2 * HEAVY
            && self.is_large()
            && !stops(self.text())
            && count(self.text()) <= WORDS
    }

    /// Whether it is a text that is wholly bold and not long. A line that is louder can name it.
    fn stressed(&self) -> bool {
        matches!(self.kind, Kind::Paragraph | Kind::Entry(..))
            && self.joined.is_none()
            && self.is_bold()
            && (self.letters() >= TEXT || self.sentence())
    }

    fn look(&self) -> Look {
        let most = |part: u32| u64::from(part) * 10 >= u64::from(self.letters) * 9;
        Look {
            size: self.size(),
            bold: self.is_bold(),
            capitals: self.is_large() && self.large + self.small >= 4,
            centred: self.centred,
            underlined: most(self.underlined),
            italic: most(self.italic),
            color: self.color(),
        }
    }

    /// Whether a line right below, with a small letter first, is the next one of the same title.
    fn goes_on(&self, next: &Line, body: &Body) -> bool {
        let free = |line: &Line| line.kind == Kind::Paragraph && !line.other && line.letters > 0;
        // `a1. Pumps` has a number of its own, and `v0.1` has none.
        let counts = |text: &str| {
            let number = text.split_whitespace().next();
            let number = number.filter(|number| number.ends_with(['.', ')']));
            number.is_some_and(|number| number.contains(|c: char| c.is_ascii_digit()))
        };
        next.text().starts_with(char::is_lowercase)
            && free(self)
            && free(next)
            && next.number.is_none()
            && typed(next.text()).is_none()
            && !counts(next.text())
            && !self.runs()
            && !next.runs()
            && (self.look() == next.look() || self.centred && next.centred)
            && [self, next].iter().all(|line| {
                let seen = Seen::of(line, body, false);
                seen.is_some_and(|seen| seen.stands_out())
            })
    }

    fn join(&mut self, next: &Line) {
        let words = |line: &Line| count(line.text()) as u32;
        let more = words(next);
        let (longest, all) = self.joined.unwrap_or_else(|| {
            let own = words(self);
            (own, own)
        });
        self.joined = Some((longest.max(more), all + more));
        self.text.to_mut().push('\n');
        self.text.to_mut().push_str(&next.text);
        self.letters += next.letters;
        self.bold += next.bold;
        self.italic += next.italic;
        self.underlined += next.underlined;
        self.linked += next.linked;
        self.large += next.large;
        self.small += next.small;
        self.uncased += next.uncased;
        self.digits += next.digits;
        self.raised |= next.raised;
        self.colon |= next.colon;
    }
}

/// How most of the text of a document looks. What most of it has sets no line apart.
struct Body {
    size: u32,
    color: Option<[u8; 3]>,
    centred: bool,
    bold: bool,
    capitals: bool,
    underlined: bool,
}

impl Body {
    fn of(lines: &[Line]) -> Self {
        let mut sizes = Tally::<u32>::default();
        let mut colors = Tally::<Option<[u8; 3]>>::default();
        let (mut all, mut bold, mut capitals, mut underlined) = (0_usize, 0, 0, 0);
        let (mut long, mut centred) = (0, 0);
        for line in lines {
            if !matches!(line.kind, Kind::Paragraph | Kind::Entry(..)) || line.letters == 0 {
                continue;
            }
            let letters = line.letters();
            sizes.add(line.size(), letters);
            all += letters;
            bold += line.bold as usize;
            capitals += if line.is_large() { letters } else { 0 };
            underlined += line.underlined as usize;
            if letters >= TEXT {
                colors.add(line.color(), letters);
                long += 1;
                centred += usize::from(line.centred);
            }
        }
        let share = |part: usize, tenths: usize| part * 10 > all * tenths;
        Self {
            // Without a size anywhere, that of a new document.
            size: Some(sizes.most()).filter(|size| *size > 0).unwrap_or(24),
            color: colors.most(),
            centred: centred * 2 > long,
            bold: share(bold, 4),
            capitals: share(capitals, 3),
            underlined: share(underlined, 3),
        }
    }
}

/// How many letters of a document have each value. Lines with the same one mostly stand together.
#[derive(Default)]
struct Tally<T> {
    last: (T, usize),
    counts: Map<T, usize>,
}

impl<T: Copy + Default + Eq + Hash + Ord> Tally<T> {
    fn add(&mut self, value: T, letters: usize) {
        if self.last.0 != value {
            self.close();
            self.last = (value, 0);
        }
        self.last.1 += letters;
    }

    fn close(&mut self) {
        *self.counts.entry(self.last.0).or_default() += self.last.1;
    }

    /// The value of most letters. Of equal counts, the smaller value.
    fn most(mut self) -> T {
        self.close();
        let counts = self.counts.into_iter();
        let most = counts.max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)));
        most.map(|(value, _)| value).unwrap_or_default()
    }
}

/// What the look of most letters of a line says. Lines of one kind of heading share it.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Look {
    size: u32,
    bold: bool,
    capitals: bool,
    centred: bool,
    underlined: bool,
    italic: bool,
    color: Option<[u8; 3]>,
}

impl Look {
    /// What a reader sees of it, black as no colour, with the depth of a number.
    fn with(mut self, depth: usize) -> (Self, usize) {
        self.color = self.color.filter(|color| *color != [0, 0, 0]);
        (self, depth.max(1))
    }

    /// Whether the letters say how they look. Capitals can be typed.
    fn says(self) -> bool {
        let color = self.with(0).0.color;
        self.size != 0 || self.bold || self.underlined || self.italic || color.is_some()
    }

    /// How loud a line is beside others at the beginning of a document.
    fn loud(self) -> (u32, bool, bool) {
        (self.size, self.bold, self.capitals)
    }

    /// How loud a heading with this look and a number of so many levels is.
    fn kind(self, depth: usize, body: &Body) -> Loud {
        (Reverse(self.rank(body)), depth.max(1))
    }

    /// Of two kinds of headings, the one with the greater rank stands above the other.
    fn rank(self, body: &Body) -> [u32; 7] {
        let size = if self.size == 0 { body.size } else { self.size };
        [
            size / 2,
            u32::from(self.bold && self.capitals),
            u32::from(self.bold),
            u32::from(self.capitals),
            u32::from(self.centred),
            u32::from(self.underlined),
            u32::from(!self.italic),
        ]
    }
}

/// What a line with letters says for and against being a heading.
#[derive(Default)]
struct Seen<'a> {
    look: Look,
    /// Its words without their number.
    words: &'a str,
    count: usize,
    stops: bool,
    /// How many levels its number has.
    depth: usize,
    /// It is bold, larger or in capitals, or the like, and most of the text is not.
    strong: bool,
    /// Something else sets it apart: its place, its colour, italics.
    weak: bool,
    /// In how many ways it stands out: bold, larger, in capitals, in the middle.
    ways: usize,
    /// The name in `Name: value`.
    name: Option<&'a str>,
    /// Its words can be a title.
    title: bool,
    /// It ends as a sentence does, and has more words than most titles that do.
    halts: bool,
    /// It only counts, as `CHAPTER 1` does, so that the next line can be the title.
    counts: bool,
    /// It has a number of its own.
    numbered: bool,
    /// It is the name of a part and its number and nothing else: `Article 5`.
    part: bool,
}

impl<'a> Seen<'a> {
    /// Of a line that nothing sets apart, only the look, the number and the name are known, unless
    /// it is the `first` one.
    fn of(line: &'a Line<'a>, body: &Body, first: bool) -> Option<Self> {
        if !matches!(line.kind, Kind::Paragraph | Kind::Entry(..)) || line.letters == 0 {
            return None;
        }
        let text = line.text();
        let (typed, words) =
            typed(text).map_or((None, text), |(number, rest)| (Some(number), rest));
        let number = line
            .number
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty());
        let bullet = number.is_some_and(|number| !number.contains(char::is_alphanumeric));
        let depth = number.or(typed).map_or(0, |number| depth(number, words));
        let numbered = number.or(typed).is_some();
        let part = line.letters() <= PART && part(line);
        let known = Self {
            words,
            depth,
            name: (line.colon && !numbered).then(|| name(words)).flatten(),
            numbered,
            part,
            ..Self::default()
        };
        if line.is_long() {
            return Some(known);
        }
        let look = line.look();
        let capitals = look.capitals && !body.capitals;
        let underlined = look.underlined && !body.underlined;
        let linked = u64::from(line.linked) * 2 >= u64::from(line.letters);
        let black = matches!(look.color, None | Some([0, 0, 0]));
        let larger = look.size >= body.size + LARGER;
        let (bold, centred) = (look.bold && !body.bold, look.centred && !body.centred);
        let other =
            underlined || look.italic || centred || !black && look.color != body.color && !linked;
        let introduces = words.ends_with([':', '：']);
        let apart = bold || capitals || larger || other || depth > 0 || words.starts_with('§');
        if !(apart || introduces || first || part) {
            return Some(Self { look, ..known });
        }
        let own = count(words);
        let joined = line
            .joined
            .map(|(count, all)| (count as usize, all as usize));
        let (count, all) = joined.unwrap_or((own, own));
        let stops = stops(text);
        let ends = stops && !(underlined && introduces);
        let strong = bold
            || section(words)
            || !ends && (capitals || count <= SHORT && (larger || underlined && !linked));
        // A long line that also ends as a sentence does is one.
        let weak = capitals || other && (count <= SHORT || !stops);
        // A line with nothing but a number is a title only if it is short.
        let title = (strong || weak || first || part || !stops && count <= SHORT)
            && !line.other
            && !bullet
            && count <= WORDS
            && all <= WHOLE
            && (part || begins(words))
            && (part || section(words) || can_be_title(words, all, numbered, line.raised))
            && (line.joined.is_some() || !words.contains('\n') || words.chars().count() <= SIGNS)
            && !caption(text)
            && !paged(text)
            && !signature(text);
        Some(Self {
            strong,
            weak,
            ways: [bold, larger, capitals, centred]
                .iter()
                .filter(|way| **way)
                .count(),
            title,
            // A title in the middle that goes on over several lines can have a stop at its end.
            halts: stops && !numbered && count > HALT && !(line.joined.is_some() && centred),
            counts: count <= 3 && text.contains(char::is_numeric) || numbered && count <= 1,
            look,
            count,
            stops,
            ..known
        })
    }

    fn stands_out(&self) -> bool {
        self.strong || self.weak
    }
}

/// A line that is a heading.
#[derive(Clone, Copy)]
pub(crate) struct Found {
    pub line: usize,
    pub level: u8,
    /// It is the next line of the heading above it.
    pub goes_on: bool,
}

/// Which lines of a document are headings.
#[derive(Default)]
struct Choice {
    chosen: Vec<bool>,
    /// The lines that name the document.
    names: Vec<bool>,
    /// These lines are headings as others, below lines that stand out and are none.
    beside: bool,
    /// The next lines of the headings above them.
    joined: Vec<bool>,
}

/// What the lines of one look have in common.
#[derive(Default)]
struct Group {
    all: usize,
    /// How many of them stand right above running text, and how many of those below the first text.
    proven: usize,
    later: usize,
    /// How many stand above a short line that nothing sets apart.
    plain: usize,
}

impl Group {
    /// Whether nearly all of them name a text, as a look that says little has to.
    fn is_sure(&self) -> bool {
        self.proven >= WEAK && self.proven * 4 >= self.all * 3
    }
}

struct Page<'a> {
    lines: &'a [Line<'a>],
    seen: Vec<Option<Seen<'a>>>,
    body: Body,
    /// Where the first text, table or list stands. A letterhead or a title stands above it.
    first: usize,
    /// Where the last text, table or picture stands. Below it is nothing to name.
    last: usize,
}

/// Paragraphs of a longer row in the style that Word keeps for the title of a document are text in
/// large type, such as a form.
pub(crate) const TITLES: usize = 4;

/// Which lines in that style are text, by how many of them stand in a row.
pub(crate) fn forms(lines: usize, title: impl Fn(usize) -> bool) -> Vec<usize> {
    let titles: Vec<usize> = (0..lines).filter(|at| title(*at)).collect();
    let rows = titles.chunk_by(|above, below| above + 1 == *below);
    let long = rows.filter(|row| row.len() > TITLES);
    long.flatten().copied().collect()
}

/// A stated heading with more words than this is text. Titles of laws, of data and of questions in
/// a survey reach 40 words, and beyond that nothing but text was found.
const STATED: usize = 40;
/// A stated heading with more words than this is text if it ends as a sentence does. Below it, one
/// in three with a stop at its end still is a title.
const CLAUSE: usize = 16;

/// Which headings that a file states are text by their length, their end or their place. Files give
/// a style for headings to whole clauses, to the entries of lists, and some to all of their text.
pub(crate) fn texts(lines: &[Line]) -> Vec<usize> {
    struct Head {
        at: usize,
        level: u8,
        /// It has more words than half a clause and ends as a sentence does, and nothing speaks for a
        /// title: capitals, or a number and text right below.
        clause: bool,
        stops: bool,
        bullet: bool,
        merely_text: bool,
        long: bool,
    }
    let mut heads = Vec::new();
    // How many headings each level has, and how many of them are text by themselves.
    let mut levels = Map::<u8, (usize, usize)>::default();
    for (at, line) in lines.iter().enumerate() {
        let Kind::Heading(level) = line.kind else {
            continue;
        };
        let text = line.text();
        let words = count(text);
        if words == 0 {
            continue;
        }
        let stops = stops(text);
        let bullet = (line.number.as_deref()).is_some_and(|n| !n.contains(char::is_alphanumeric));
        let named = matches!(
            lines.get(at + 1).map(|below| below.kind),
            Some(Kind::Paragraph | Kind::Entry(..) | Kind::Table)
        );
        let numbered = !bullet && number_of(line).is_some();
        let title = line.large > line.small || numbered && words <= CLAUSE * 3 / 2 && named;
        let sentence = words > CLAUSE && (stops || sentence_inside(text));
        let merely_text = paged(text)
            || signature(text)
            || person(text)
                && lines.get(at + 1).is_some_and(|below| {
                    matches!(below.kind, Kind::Paragraph) && role(below.text())
                });
        let long = line.is_long() || words > STATED || sentence && !title;
        let level_of = levels.entry(level).or_default();
        level_of.0 += 1;
        level_of.1 += usize::from(long);
        heads.push(Head {
            at,
            level,
            clause: words > CLAUSE / 2 && stops && !title,
            stops,
            bullet,
            merely_text,
            long,
        });
    }
    // A bullet makes an entry of a list, unless it adorns a title that stands alone.
    let twins = |at: usize| match heads.get(at..at + 2) {
        Some([a, b]) => a.bullet && b.bullet && a.at + 1 == b.at,
        _ => false,
    };
    let text = |at: &usize| {
        let head = &heads[*at];
        // A style that serves for text in one of three cases says little about the others.
        let (all, long) = levels[&head.level];
        let entry = head.bullet && (head.stops || twins(*at) || *at > 0 && twins(at - 1));
        head.merely_text || head.long || long * 3 >= all && head.clause || entry
    };
    let texts = (0..heads.len()).filter(text);
    texts.map(|at| heads[at].at).collect()
}

/// The lines that are headings, with their levels. All lines have to show something.
pub(crate) fn headings(mut lines: Vec<Line>) -> Vec<Found> {
    // A heading stands above something.
    if lines.len() < 2 {
        return Vec::new();
    }
    let body = Body::of(&lines);
    let first = join(&mut lines, &body);
    let page = Page::of(&lines, body);
    let choice = page.choose();
    let mut found = Vec::new();
    if !choice.chosen.contains(&true) {
        return found;
    }
    for head in page.levels(&choice) {
        let own = first[head.line];
        found.extend((own..first[head.line + 1]).map(|line| Found {
            line,
            goes_on: head.goes_on || line > own,
            ..head
        }));
    }
    found
}

/// A title can go on below with small letters: `Rules for the use` above `of the library`. Such
/// lines are read as one. The numbers are those of the first line of each, and one for the end.
fn join(lines: &mut Vec<Line>, body: &Body) -> Vec<usize> {
    let (end, mut at) = (lines.len(), 0);
    let mut first = Vec::with_capacity(end + 1);
    first.push(0);
    lines.dedup_by(|next, above| {
        at += 1;
        let goes_on = above.goes_on(next, body);
        match goes_on {
            true => above.join(next),
            false => first.push(at),
        }
        goes_on
    });
    first.push(end);
    first
}

impl<'a> Page<'a> {
    fn of(lines: &'a [Line<'a>], body: Body) -> Self {
        let shown = |line: &Line| matches!(line.kind, Kind::Table | Kind::Picture);
        let begins = |line: &Line| matches!(line.kind, Kind::Table | Kind::Entry(..));
        let text = |(at, line): (usize, &Line)| {
            line.runs() && (at > 0 || !line.is_long_title()) || begins(line)
        };
        Self {
            seen: (lines.iter().enumerate())
                .map(|(at, line)| Seen::of(line, &body, at == 0))
                .collect(),
            body,
            first: (lines.iter().enumerate().position(text)).unwrap_or(lines.len()),
            last: (lines.iter().rposition(|line| line.runs() || shown(line))).unwrap_or(0),
            lines,
        }
    }

    fn seen(&self, at: usize) -> Option<&Seen<'a>> {
        self.seen.get(at)?.as_ref()
    }

    /// Whether running text stands right below a line, other than the next entry of its list. A
    /// number alone on a line belongs to the text below it.
    fn proven(&self, at: usize) -> bool {
        let number = |line: &Line| line.kind == Kind::Paragraph && bare(line.text());
        let skip = usize::from(self.lines.get(at + 1).is_some_and(number));
        let Some(below) = self.lines.get(at + 1 + skip) else {
            return false;
        };
        let next = next_entry(&self.lines[at], below);
        let louder = || {
            let size = |line: &Line| match line.size() {
                0 => self.body.size,
                size => size,
            };
            let own = &self.lines[at];
            own.look().capitals || size(own) >= size(below) + LARGER
        };
        (below.runs() || below.stressed() && louder())
            && !next
            && (self.body.capitals || !below.is_large())
    }

    /// Whether what stands below `Article 5` is its text, and no title or the next line of a table of
    /// contents: running text, a short sentence, a table or a picture.
    fn counts(&self, at: usize) -> bool {
        self.proven(at)
            || self
                .lines
                .get(at + 1)
                .is_some_and(|below| match below.kind {
                    Kind::Table | Kind::Picture => true,
                    Kind::Heading(_) => false,
                    Kind::Paragraph | Kind::Entry(..) => {
                        stops(below.text()) && !below.is_large() && !part(below)
                    }
                })
    }

    /// Whether a line is short and nothing sets it apart.
    fn plain(&self, at: usize) -> bool {
        self.seen(at).is_some_and(|seen| {
            let line = &self.lines[at];
            let others = |c: &char| !c.is_ascii() && is_number(*c);
            let digits = || match line.text().is_ascii() {
                true => line.digits as usize,
                false => line.digits as usize + line.text().chars().filter(others).count(),
            };
            !line.runs() && !seen.stands_out() && digits() * 2 <= line.letters()
        })
    }

    /// Whether the text below a line begins with a short line, such as `They are:`. The names and
    /// the values of a form are no text, and the names of those who sign.
    fn opens(&self, at: usize) -> bool {
        self.plain(at + 1)
            && self.lines.get(at + 2).is_some_and(Line::runs)
            && self.lines[at].look() != self.lines[at + 1].look()
            && (self.seen(at + 1)).is_some_and(|seen| seen.name.is_none() && !signs(seen.words))
    }

    /// Whether a line stands alone above plain ones or above numbers of pages, as `Contents` does.
    fn lists(&self, at: usize) -> bool {
        let quiet = |at: usize| !self.seen(at).is_some_and(Seen::stands_out);
        let entry = |at: usize| matches!(self.lines[at].kind, Kind::Entry(..)) && quiet(at);
        let page = |at: usize| paged(self.lines[at].text());
        // An entry of the contents can have its page on the next line.
        let inside = |at: usize| page(at - 1) && self.seen(at).is_some_and(|seen| seen.numbered);
        // The first line above the numbers of pages names the contents, also at the head of a document.
        let contents =
            || (at + 1..=at + NAMES).all(page) && !page(at) && (at == 0 || !page(at - 1));
        if at + NAMES < self.lines.len() && contents() {
            return true;
        }
        at > self.first
            && at + NAMES < self.lines.len()
            && quiet(at - 1)
            && !inside(at)
            && (at + 1..=at + NAMES).all(|at| self.plain(at) || entry(at) || page(at))
    }

    /// Whether a line stands right below another entry of its list that looks the same. Such lines
    /// are the points of the list, whatever follows the last one.
    fn point(&self, at: usize) -> bool {
        at > 0 && {
            let (above, own) = (&self.lines[at - 1], &self.lines[at]);
            next_entry(above, own) && !above.runs() && above.look() == own.look()
        }
    }

    /// Which lines can be headings by their words and their look, whatever stands around them.
    fn candidates(&self) -> Vec<bool> {
        // Who speaks: `ANNA:`, again and again.
        let mut calls = Map::<&str, usize>::default();
        // The names in `Name: value`, with one of their lines, whether there are others, and
        // whether one of them stands beside a table or a picture.
        let mut names = Map::<&str, (&str, bool, bool)>::default();
        let shown = |at: usize| {
            let line = self.lines.get(at);
            line.is_some_and(|line| matches!(line.kind, Kind::Table | Kind::Picture))
        };
        let speaks = |seen: &Seen| seen.count <= 4 && seen.words.ends_with([':', '：']);
        for (at, seen) in self.seen.iter().enumerate() {
            let Some(seen) = seen else { continue };
            if speaks(seen) {
                *calls.entry(seen.words).or_default() += 1;
            }
            if let Some(name) = seen.name {
                let known = names.entry(name).or_insert((seen.words, false, false));
                known.1 |= known.0 != seen.words;
                known.2 |= shown(at + 1) || at > 0 && shown(at - 1);
            }
        }
        // What stands in brackets is a remark or a gap to fill in, unless text follows several.
        let boxed = |seen: &Seen| {
            !seen.numbered && seen.words.starts_with('[') && seen.words.ends_with(']')
        };
        let all = self.seen.iter().enumerate();
        let boxes = all.filter(|(at, seen)| seen.as_ref().is_some_and(boxed) && self.proven(*at));
        let named = boxes.take(LIKE).count() == LIKE;
        // The first line that stands out above the text is no stressed sentence.
        let loud = |at: &usize| self.seen(*at).is_some_and(Seen::stands_out);
        let head = (0..self.first).find(loud);
        let can = |(at, seen): (usize, &Option<Seen>)| {
            let Some(seen) = seen else { return false };
            seen.title
                && (!seen.halts || head == Some(at))
                && (seen.stands_out() || seen.depth > 0 || seen.part)
                && !(seen.count <= 4 && person(seen.words) && !self.proven(at))
                && !(boxed(seen) && !(named && self.proven(at)))
                && !self.point(at)
                && !(speaks(seen) && calls[seen.words] >= ROW)
                && seen.name.is_none_or(|name| {
                    let (_, others, beside) = names[name];
                    name.contains(' ') && others && !beside && seen.strong && self.proven(at)
                })
        };
        self.seen.iter().enumerate().map(can).collect()
    }

    fn choose(&self) -> Choice {
        let can = self.candidates();
        // A single line above the first text can name it without looking like a heading.
        if self.first != 1 && !can.contains(&true) {
            return Choice::default();
        }
        let mut chosen = vec![false; can.len()];
        let rows = self.rows();
        let mut groups = Map::<Look, Group>::default();
        // Of a look that says little, those with a number are a kind of their own.
        let mut numbered = Map::<Look, Group>::default();
        let named = (0..self.last).filter(|at| can[*at]);
        let known = named.filter_map(|at| Some((at, self.seen(at)?)));
        let known: Vec<_> = known.filter(|(_, seen)| seen.stands_out()).collect();
        for &(at, seen) in &known {
            let group = groups.entry(seen.look).or_default();
            let proven = self.proven(at);
            group.all += 1;
            group.proven += usize::from(proven);
            group.later += usize::from(proven && at > self.first);
            group.plain += usize::from(self.plain(at + 1));
            if !seen.strong && seen.depth > 0 {
                let group = numbered.entry(seen.look).or_default();
                group.all += 1;
                group.proven += usize::from(proven);
            }
        }
        for &(at, seen) in &known {
            let group = &groups[&seen.look];
            // At the head of a document, only a look that text follows further down is known.
            if at < self.first && group.later == 0 {
                let above = at.checked_sub(1).and_then(|above| self.seen(above));
                let author = above.is_some_and(|above| {
                    above.stands_out()
                        && above.look != seen.look
                        && above.look.loud() >= seen.look.loud()
                });
                if rows[at] >= ROW || author {
                    continue;
                }
            }
            let proven = self.proven(at);
            let shown = matches!(self.lines[at + 1].kind, Kind::Table | Kind::Entry(..));
            let above = || {
                group.plain >= WEAK && (group.plain + group.proven) * 4 >= group.all * 3
                    || group.proven > 0 && self.opens(at)
                    || seen.ways >= WAYS && self.lists(at)
            };
            chosen[at] = if seen.strong {
                proven && (seen.ways >= WAYS || group.proven * SHARE >= group.all)
                    || group.proven >= LIKE && group.proven * 2 >= group.all
                    || !seen.stops && seen.count <= SHORT && above()
            } else {
                let own = numbered.get(&seen.look).filter(|_| seen.depth > 0);
                (group.is_sure() || own.is_some_and(Group::is_sure)) && (proven || shown)
            };
        }
        self.number(&can, &mut chosen);
        self.fill_rows(&can, &mut chosen);
        self.plain_rows(&can, &mut chosen);
        for at in (0..can.len()).filter(|at| can[*at]) {
            chosen[at] |= self.seen(at).is_some_and(|seen| seen.part) && self.counts(at);
        }
        let title = self.title(&can, &chosen);
        // A title in the look of the headings below it is one of them, whatever stands below it.
        if let Some((first, seen)) = title.first().and_then(|at| Some((*at, self.seen(*at)?)))
            && let Some(group) = groups.get(&seen.look).filter(|_| seen.strong)
        {
            let good = group.proven + usize::from(!self.proven(first));
            if group.proven > 0 && good >= LIKE && good * 2 >= group.all {
                let alike = known.iter().filter(|(_, other)| other.look == seen.look);
                for (at, _) in alike.filter(|(at, _)| *at > first) {
                    chosen[*at] = true;
                }
            }
        }
        let mut titled = vec![false; can.len()];
        for &at in &title {
            titled[at] = true;
        }
        // The first heading names the document if no other one looks as it does or is louder.
        let look = |at: usize| self.seen(at).map(|seen| seen.look);
        let own = title.first().and_then(|first| look(*first));
        let more = |look: Look| own.is_some_and(|own| look == own || look.loud() > own.loud());
        let mut rest = (0..can.len()).filter(|at| chosen[*at] && !titled[*at]);
        let single = !rest.any(|at| look(at).is_some_and(more));
        let names = (titled.iter().zip(&chosen))
            .map(|(titled, chosen)| *titled && (single || !chosen))
            .collect();
        // `ABSTRACT`, below the names of a journal and of the authors
        let above = |first: &usize| (0..*first).filter_map(|at| self.seen(at));
        let beside = title
            .first()
            .is_some_and(|first| chosen[*first] && above(first).any(Seen::stands_out));
        for at in title {
            chosen[at] = true;
        }
        self.stack(&can, &rows, &mut chosen);
        self.release(&mut chosen);
        // The words of the heading so far.
        let mut all = 0;
        let joined = (0..can.len()).map(|at| {
            let own = self.seen(at).map_or(0, |seen| seen.count);
            let joins = self.joins(at, &chosen, &titled, single) && all + own <= WHOLE;
            all = own + if joins { all } else { 0 };
            joins
        });
        Choice {
            joined: joined.collect(),
            names,
            beside,
            chosen,
        }
    }

    /// Some lines that look like headings say nothing about the text below: an amount, and the title
    /// of a page that stands on the next pages again.
    fn release(&self, chosen: &mut [bool]) {
        let mut above = None;
        for (at, chosen) in chosen.iter_mut().enumerate() {
            let line = &self.lines[at];
            if *chosen && self.seen(at).is_some_and(|seen| amount(seen.words)) {
                *chosen = false;
            }
            if *chosen || matches!(line.kind, Kind::Heading(_)) {
                let own = Some((line.text(), line.number.as_deref()));
                *chosen &= above != own;
                above = own;
            }
        }
    }

    /// Whether a heading is the next line of the one right above it. Two headings on the left that
    /// look the same are two. So is the last line of a title that names a text, as `Abstract` does,
    /// unless the look of the title is a `single` one.
    fn joins(&self, at: usize, chosen: &[bool], titled: &[bool], single: bool) -> bool {
        let pair = at
            .checked_sub(1)
            .filter(|above| chosen[*above] && chosen[at]);
        let Some((above, own)) = pair.and_then(|above| self.seen(above).zip(self.seen(at))) else {
            return false;
        };
        let free = [at - 1, at].map(|at| self.lines[at].kind) == [Kind::Paragraph; 2];
        let same = free && above.look == own.look && !own.numbered;
        let named = titled[at] && titled[at - 1] && (single || !self.proven(at));
        same && !own.counts && (own.look.centred || above.counts || named)
    }

    /// How many lines of one look stand in a row with each line above the first text.
    fn rows(&self) -> Vec<usize> {
        let mut rows = vec![1; self.lines.len()];
        let mut from = 0;
        while from < self.first {
            let mut to = from + 1;
            if let Some(seen) = self.seen(from).filter(|seen| seen.stands_out()) {
                while to < self.first && self.seen(to).is_some_and(|next| next.look == seen.look) {
                    to += 1;
                }
            }
            rows[from..to].fill(to - from);
            from = to;
        }
        rows
    }

    /// Numbers of several levels are given to headings: `3.5.2 Pumps`. So is the number above them,
    /// and with it those of the same look.
    fn number(&self, can: &[bool], chosen: &mut [bool]) {
        let known = (0..self.last).filter(|at| can[*at]);
        let known = known.filter_map(|at| Some((at, self.seen(at)?)));
        let known = known.filter(|(_, seen)| seen.depth > 0 && !seen.stops && seen.count <= SHORT);
        let (single, deep): (Vec<_>, Vec<_>) = known.partition(|(_, seen)| seen.depth == 1);
        // What follows a heading is no other number of its own or of a higher level.
        let holds = |at: usize, depth: usize| {
            let next = match (self.lines[at].kind, self.lines[at + 1].kind) {
                (Kind::Entry(list, _), Kind::Entry(other, _)) => list == other,
                _ => false,
            };
            let free = !next && self.lines[at + 1].runs();
            self.seen(at + 1).is_none_or(|below| {
                // The next line of the same sentence
                let same = !below.numbered && !below.stands_out();
                let next = same && below.words.starts_with(char::is_lowercase);
                // A line without a number stands below every number.
                !next && (free || below.depth == 0 || below.depth > depth)
            })
        };
        for (at, seen) in deep {
            chosen[at] |= holds(at, seen.depth);
        }
        // Of each look: all lines with one number, those that are sure, and those above text.
        let mut kin = Map::<Look, (usize, usize, usize)>::default();
        let sure = |at: usize, chosen: &[bool]| {
            let deep = self.seen(at + 1).is_some_and(|below| below.depth > 1);
            chosen[at] || deep && chosen[at + 1]
        };
        for (at, seen) in &single {
            let kin = kin.entry(seen.look).or_default();
            let sure = sure(*at, chosen);
            kin.0 += 1;
            kin.1 += usize::from(sure);
            kin.2 += usize::from(sure || self.proven(*at));
        }
        for (at, seen) in single {
            if let (all, 1.., good) = kin[&seen.look] {
                chosen[at] |= good * 2 >= all && (sure(at, chosen) || self.proven(at));
            }
        }
    }

    /// Numbers that follow each other belong to lines of one kind. Where `III.` and `IV.` are headings, so are
    /// the `I.` and the `II.` above them, and the `2.` between `1.` and `3.`, if just one line can be meant.
    fn fill_rows(&self, can: &[bool], chosen: &mut [bool]) {
        // Of each kind, the last number that a heading has, and the lines since then that have another one.
        let mut last = Map::<Counts, (usize, usize)>::default();
        let mut others = Map::<Counts, Vec<(usize, usize)>>::default();
        for (at, line) in self.lines.iter().enumerate() {
            let head = chosen[at] || matches!(line.kind, Kind::Heading(_));
            let counted = || {
                self.seen(at)
                    .is_some_and(|seen| seen.depth == 1 || seen.part)
            };
            if !head && !(can[at] && counted()) {
                continue;
            }
            let Some((counts, number)) = single(line, &last) else {
                continue;
            };
            if !head {
                others.entry(counts).or_default().push((at, number));
                continue;
            }
            let above = last.get(&counts).map(|(number, _)| *number);
            let first = above
                .filter(|above| *above < number)
                .map_or(1, |above| above + 1);
            let look = line.look();
            // For each number that is missing, how many lines have it, and the last one of them.
            let mut missing = BTreeMap::<usize, (usize, usize)>::new();
            for (place, own) in others.remove(&counts).unwrap_or_default() {
                let good = self.seen(place).is_some_and(|seen| {
                    let same = seen.look == look;
                    !seen.stops
                        && seen.count <= SHORT
                        && signs_of(&self.lines[place]) == signs_of(line)
                        && (same || !seen.words.contains(": "))
                        && (self.proven(place) || same && seen.stands_out())
                });
                if good && (first..number).contains(&own) {
                    let known = missing.entry(own).or_default();
                    *known = (known.0 + 1, place);
                }
            }
            let mut end = 0;
            for (count, place) in missing.into_values() {
                if count == 1 && place >= end {
                    chosen[place] = true;
                    end = place;
                }
            }
            last.insert(counts, (number, 0));
        }
    }

    /// Short lines in plain letters that count from 1 on and stand each above a text of their own are titles:
    /// `1. Scope`, `2. Terms`, `3. Fees`. The steps of a list have no text between them.
    fn plain_rows(&self, can: &[bool], chosen: &mut [bool]) {
        let good = |at: usize| {
            let below = self.lines.get(at + 1).map_or("", |line| line.text());
            can[at]
                && self.proven(at)
                && !below.starts_with(char::is_lowercase)
                && self
                    .seen(at)
                    .is_some_and(|seen| !seen.stops && seen.count <= SHORT)
        };
        let (mut last, mut rows) = (Map::default(), Map::<Counts, Vec<usize>>::default());
        let mut found = Vec::new();
        let mut close = |row: Vec<usize>| {
            let all = row.len();
            let row: Vec<_> = row.into_iter().filter(|at| good(*at)).collect();
            if row.len() >= WEAK && row.len() * 4 >= all * 3 {
                found.extend(row);
            }
        };
        for (at, line) in self.lines.iter().enumerate() {
            // A heading begins other rows.
            if chosen[at] || matches!(line.kind, Kind::Heading(_)) {
                rows.drain().for_each(|(_, row)| close(row));
                last.clear();
            } else if self.seen(at).is_some_and(|seen| seen.depth == 1)
                && let Some((counts, number)) = single(line, &last)
            {
                let next = last.insert(counts.clone(), (number, 0));
                let row = rows.entry(counts).or_default();
                if number == 1 || next.is_none_or(|(above, _)| above + 1 != number) {
                    close(std::mem::take(row));
                }
                // One that does not begin with 1 goes on from elsewhere.
                if number == 1 || !row.is_empty() {
                    row.push(at);
                }
            }
        }
        rows.drain().for_each(|(_, row)| close(row));
        found.into_iter().for_each(|at| chosen[at] = true);
    }

    /// The lines that name the document. They stand above the first text.
    fn title(&self, can: &[bool], chosen: &[bool]) -> Vec<usize> {
        let stated = |line: &Line| matches!(line.kind, Kind::Heading(_));
        if self.lines[..self.first].iter().any(stated) {
            return Vec::new();
        }
        let first = self.loudest(can, chosen);
        if first.is_empty() {
            self.largest(can)
        } else {
            first
        }
    }

    fn size(&self, seen: &Seen) -> u32 {
        match seen.look.size {
            0 => self.body.size,
            size => size,
        }
    }

    /// The largest lines, wherever they stand among smaller ones: below the name of an office, or
    /// above those of the authors.
    fn largest(&self, can: &[bool]) -> Vec<usize> {
        let known = || (0..self.first).filter_map(|at| Some((at, self.seen(at)?)));
        let most = known().map(|(_, seen)| self.size(seen)).max().unwrap_or(0);
        let (lines, others): (Vec<_>, Vec<_>) =
            known().partition(|(_, seen)| self.size(seen) == most);
        let Some((last, end)) = lines.last() else {
            return Vec::new();
        };
        let smaller = |(_, seen): &(usize, &Seen)| self.size(seen) + TITLE <= most;
        // The short name of an office, above its long one
        let below = || self.seen(last + 1).is_some_and(Seen::stands_out);
        let office = lines.len() == 1 && end.count == 1 && below();
        let title = !others.is_empty()
            && others.iter().all(smaller)
            && lines.len() <= LINES
            && last + 1 - lines[0].0 == lines.len()
            && last + 1 < self.lines.len()
            && lines.iter().all(|(at, _)| can[*at])
            && lines.iter().any(|(_, seen)| seen.strong)
            && !end.words.ends_with([':', '：'])
            && !office;
        match title {
            true => lines.iter().map(|(at, _)| *at).collect(),
            false => Vec::new(),
        }
    }

    /// The first lines that stand out, if nothing else above the first text is as loud. Where the
    /// head of a letter or of a journal comes first, the last line in capitals.
    fn loudest(&self, can: &[bool], chosen: &[bool]) -> Vec<usize> {
        let known = || (0..self.first).filter_map(|at| Some((at, self.seen(at)?)));
        let Some((first, _)) = known().find(|(_, seen)| seen.stands_out()) else {
            // A single line above the first text names it, even if it looks like that text. A date or
            // a form of address begins a letter.
            let names = self.first == 1
                && self.proven(0)
                && known().all(|(at, seen)| {
                    let line = !seen.stops && seen.count <= SHORT && !seen.words.contains('\n');
                    let title = seen.title && line && seen.name.is_none();
                    let text = self.lines[at].text();
                    title && !person(seen.words) && !day(text) && !greets(text)
                });
            return if names { vec![0] } else { Vec::new() };
        };
        if !can[first] || known().filter(|(at, _)| *at < first).count() > ABOVE {
            return Vec::new();
        }
        let mut groups = Vec::<Vec<(usize, &Seen)>>::new();
        for (at, seen) in known().filter(|(at, _)| *at >= first) {
            match groups.last_mut() {
                Some(group) if group[0].1.look == seen.look => group.push((at, seen)),
                _ => groups.push(vec![(at, seen)]),
            }
        }
        groups.retain(|group| group[0].1.stands_out());
        // The last line of a document has nothing below it that it could name.
        let whole = |group: &[(usize, &Seen)]| -> Vec<usize> {
            let part = group.iter().take_while(|(at, _)| can[*at]);
            let part: Vec<_> = part.map(|(at, _)| *at).collect();
            let below = part.last().is_some_and(|at| at + 1 < self.lines.len());
            if below { part } else { Vec::new() }
        };
        if chosen[first] {
            return whole(&groups[0]);
        }
        let alone = |group: &[(usize, &Seen)]| group.len() == 1 && group[0].1.count == 1;
        let own = self.size(groups[0][0].1);
        let ends = groups[0][groups[0].len() - 1].0;
        let later = || known().filter(|(at, seen)| *at > ends && seen.stands_out());
        // Names in the middle below a title in bold or in capitals are not as loud as it is.
        let strong = groups[0][0].1.strong;
        let louder = |(at, seen): (usize, &Seen)| {
            can[at] && !chosen[at] && self.size(seen) + TITLE > own && (seen.strong || !strong)
        };
        let stamp = alone(&groups[0]) && later().next().is_some();
        let mut group = 0;
        if stamp || later().any(louder) {
            let great = |group: &Vec<(usize, &Seen)>| group[0].1.look.capitals && can[group[0].0];
            let last = groups.iter().rposition(great);
            // A single word at the beginning is a stamp: `APPROVED`
            let Some(last) = last.filter(|last| groups.len() >= ROW && !(stamp && *last == 0))
            else {
                return Vec::new();
            };
            let bold = groups.iter().any(|group| group[0].1.look.bold);
            let own = self.size(groups[last][0].1);
            let larger = |group: &Vec<(usize, &Seen)>| self.size(group[0].1) > own;
            if bold && !groups[last][0].1.look.bold || groups[last + 1..].iter().any(larger) {
                return Vec::new();
            }
            group = last;
        }
        let group = &groups[group];
        let follows = |seen: &Seen| seen.words.starts_with(['(', '"', '“', '«', '„', '‘']);
        let lines = group.iter().skip(1).filter(|(_, seen)| !follows(seen));
        // `Approved` above a signature, `Approved by:`
        let last = group.iter().take_while(|(at, _)| can[*at]).last();
        let introduces = last.is_some_and(|(_, seen)| seen.words.ends_with([':', '：']));
        if lines.count() >= LINES || introduces || alone(group) && !group[0].1.strong {
            return Vec::new();
        }
        whole(group)
    }

    /// The lines of one title stand one above the other, and the larger ones first unless it is the
    /// number of a part that stands above: `Article 5`.
    fn stack(&self, can: &[bool], rows: &[usize], chosen: &mut [bool]) {
        for at in (0..can.len())
            .rev()
            .filter(|at| chosen[*at])
            .collect::<Vec<_>>()
        {
            let (mut top, mut own) = (at, at);
            while top > 0
                && can[top - 1]
                && !chosen[top - 1]
                && let (Some(above), Some(below)) = (self.seen(top - 1), self.seen(top))
                && above.stands_out()
                && !next_entry(&self.lines[top - 1], &self.lines[top])
                && (above.look == below.look
                    || above.strong && (above.part || above.look.size >= below.look.size))
            {
                if at - top < ROW && above.look.size > below.look.size {
                    own = top;
                }
                top -= 1;
            }
            // What is larger above too many lines is another title, such as that of the document. Who
            // wrote the text can stand below it, but not above a number.
            let counted = self.seen(at).is_some_and(|seen| seen.numbered || seen.part);
            if at - top >= ROW && counted {
                top = own;
            }
            if top < at && at - top < ROW && rows[top] < ROW {
                chosen[top..at].fill(true);
            }
        }
    }

    /// The level comes from the look: that of the stated headings that look the same, or a place among
    /// those above, the louder looks before the others. Numbers then stand where the others of their
    /// row do.
    fn levels(&self, choice: &Choice) -> Vec<Found> {
        let Choice {
            chosen,
            names,
            beside,
            joined,
        } = choice;
        let stated = Stated::of(self);
        let own = |at: usize| chosen[at] && !joined[at] && !names[at];
        // A numbered part can be a heading solely by its name. If it
        // looks like the body, a style in those letters gives no evidence
        // about its level. Let the sequence and its title decide.
        let alike = |seen: &Seen| {
            if seen.part && !seen.stands_out() {
                return None;
            }
            stated.looks.get(&seen.look.with(seen.depth)).copied()
        };
        let kind = |seen: &Seen| seen.look.kind(seen.depth, &self.body);
        let others = (0..chosen.len()).filter(|at| own(*at));
        let others = others.filter_map(|at| self.seen(at));
        let others = others.filter(|seen| alike(seen).is_none());
        let mut kinds: Vec<_> = others.map(kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        let first = 1 + usize::from(names.contains(&true));
        // The stated headings that a line stands below, with the look of their level.
        let mut open = Vec::<(usize, Option<Loud>)>::new();
        let mut levels = Vec::<(usize, usize)>::new();
        for (at, line) in self.lines.iter().enumerate() {
            if let Kind::Heading(level) = line.kind {
                let level = usize::from(level.max(1));
                while open.pop_if(|(other, _)| *other >= level).is_some() {}
                // The title of a document stands above all others, and its lines above those that look so.
                let look = stated.levels.get(&level).filter(|_| !line.title);
                let title = stated.title.contains(&at);
                let look = look.map(|(rank, depth)| (*rank, if title { 0 } else { *depth }));
                open.push((level, look));
            }
            let Some(seen) = self.seen(at).filter(|_| chosen[at]) else {
                continue;
            };
            let level = if names[at] {
                stated.least.filter(|_| *beside).unwrap_or(1)
            } else if let Some(level) = alike(seen) {
                level
            } else {
                stated.place(kind(seen), &open, &kinds, first)
            };
            levels.push((at, level));
        }
        let rows = self.rows_of_numbers(&mut levels, own);
        let given = |at: usize| self.seen(at).is_some_and(|seen| alike(seen).is_some());
        named_rows(self.lines, &mut levels, &rows, joined, given);
        self.deep(&mut levels, own, &stated);
        self.settle(&mut levels, own, given, &stated);
        for at in 1..levels.len() {
            if joined[levels[at].0] {
                levels[at].1 = levels[at - 1].1;
            }
        }
        if levels.iter().any(|(_, level)| *level > DEEPEST) {
            self.nest(&mut levels, stated.least.unwrap_or(1));
        }
        let found = |(line, level): (usize, usize)| Found {
            line,
            level: level.clamp(1, DEEPEST) as u8,
            goes_on: joined[line],
        };
        levels.into_iter().map(found).collect()
    }

    /// Numbers of one level that follow each other stand beside each other, whatever they look like:
    /// `I.`, `II.` and `III.`, or the articles of a law. Their level is what the file states for one
    /// of them, or that of most of them.
    fn rows_of_numbers(
        &self,
        levels: &mut [(usize, usize)],
        own: impl Fn(usize) -> bool,
    ) -> Vec<Row> {
        // The last number of each kind, with its row.
        let mut last = Map::<Counts, (usize, usize)>::default();
        let mut rows = Vec::<Row>::new();
        let mut next = levels.iter().enumerate().peekable();
        for (at, line) in self.lines.iter().enumerate() {
            let given = next.next_if(|(_, (line, _))| *line == at);
            let (place, level) = match (line.kind, given) {
                (Kind::Heading(level), _) => (None, usize::from(level)),
                (_, Some((place, (_, level)))) if own(at) => (Some(place), *level),
                _ => continue,
            };
            let Some((counts, number)) = single(line, &last) else {
                continue;
            };
            // `Section 5 (h)` and `Section 5 (i)` are parts of one row, and one can be missing here.
            let part = matches!(counts, Counts::Parts(_));
            let goes_on = |old: usize| number == old + 1 || part && number >= old;
            let row = last.get(&counts).filter(|(old, _)| goes_on(*old));
            let row = row.map_or(rows.len(), |(_, row)| *row);
            if row == rows.len() {
                let whole = number == 1;
                rows.push(Row {
                    whole,
                    ..Row::default()
                });
            }
            rows[row].levels.push((place, level));
            last.insert(counts, (number, row));
        }
        for Row { levels: row, .. } in &rows {
            let mut most = Tally::default();
            for (_, level) in row {
                most.add(*level, 1);
            }
            let stated = row.iter().find(|(place, _)| place.is_none());
            let mut level = stated.map_or_else(|| most.most(), |(_, level)| *level);
            for (place, own) in row {
                match place {
                    Some(place) => levels[*place].1 = level,
                    None => level = *own,
                }
            }
        }
        rows
    }

    /// Numbers of several levels stand where the file has others of their depth, or below the number
    /// above them: `3.2` below `3.` and beside `3.1`.
    fn deep(&self, levels: &mut [(usize, usize)], own: impl Fn(usize) -> bool, stated: &Stated) {
        // The numbers since the stated heading above, with their depths.
        let mut open = Vec::<(usize, usize)>::new();
        let mut next = levels.iter_mut().peekable();
        for (at, line) in self.lines.iter().enumerate() {
            if matches!(line.kind, Kind::Heading(_)) {
                open.clear();
            }
            let given = next.next_if(|(line, _)| *line == at);
            let Some((_, level)) = given.filter(|_| own(at)) else {
                continue;
            };
            let depth = self.seen(at).map_or(0, |seen| seen.depth);
            let mut beside = None;
            while depth > 0
                && let Some((other, level)) = open.pop_if(|(other, _)| *other >= depth)
            {
                beside = (other == depth).then_some(level);
            }
            if depth > 1 {
                let below = open.last().map_or(*level, |(_, up)| (up + 1).max(*level));
                let known = stated.level(depth).or(beside);
                *level = known.unwrap_or(below);
            }
            if depth > 0 {
                open.push((depth, *level));
            }
        }
    }

    /// Which lines have a number that the next heading of their row goes on with: `6.` above `7.`, `3.1`
    /// above `3.2`
    fn followed(&self, levels: &[(usize, usize)], own: impl Fn(usize) -> bool) -> Vec<bool> {
        let mut followed = vec![false; self.lines.len()];
        // The last number of each kind, with its line
        let mut last = Map::<Counts, (usize, usize)>::default();
        let mut next = levels.iter().peekable();
        for (at, line) in self.lines.iter().enumerate() {
            let found = next.next_if(|(line, _)| *line == at).is_some() && own(at);
            if !found && !matches!(line.kind, Kind::Heading(_)) {
                continue;
            }
            let deep = number_of(line).filter(|(number, words)| depth(number, words) > 1);
            let deep = deep.and_then(|(number, _)| {
                let number = number.trim_matches(|c: char| !c.is_alphanumeric());
                let (row, own) = number.rsplit_once('.')?;
                Some((Counts::Parts(row.into()), own.parse().ok()?))
            });
            if let Some((counts, number)) = deep.or_else(|| single(line, &last))
                && let Some((above, place)) = last.insert(counts, (number, at))
                && above + 1 == number
            {
                followed[place] = true;
            }
        }
        followed
    }

    /// Among each other, a quieter found heading stands below the louder one above it. What stands between two
    /// numbers of a row, has none and is not louder belongs to the first of them: `Questions` between `6.` and
    /// `7.`
    fn settle(
        &self,
        levels: &mut [(usize, usize)],
        own: impl Fn(usize) -> bool,
        given: impl Fn(usize) -> bool,
        stated: &Stated,
    ) {
        /// A heading that others can stand below
        struct Open {
            line: usize,
            level: usize,
            kind: Option<Loud>,
            found: bool,
            followed: bool,
        }
        let followed = self.followed(levels, &own);
        // Size, bold and capitals. An underline or a place says less than the numbers do.
        let louder = |own: Loud, other: Loud| own.0.0[..4] > other.0.0[..4];
        let mut open = Vec::<Open>::new();
        let mut next = levels.iter_mut().peekable();
        for (at, line) in self.lines.iter().enumerate() {
            let it = next.next_if(|(line, _)| *line == at);
            let (level, kind, found) = match (line.kind, it, self.seen(at)) {
                (Kind::Heading(level), ..) => {
                    let level = usize::from(level.max(1));
                    let kind = stated.levels.get(&level).filter(|_| !line.title);
                    (level, kind.copied(), false)
                }
                (_, Some((_, level)), Some(seen)) if own(at) => {
                    let kind = seen.look.kind(seen.depth, &self.body);
                    // `Article 5` stands in a row, and `Step 3: Rinse` most likely does.
                    let counts =
                        number_of(line).is_some() || single(line, &Map::default()).is_some();
                    let word = line.text().split_whitespace().nth(1).unwrap_or_default();
                    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
                    let step =
                        word.starts_with(|c: char| c.is_ascii_digit()) || roman(word).is_some();
                    while !counts
                        && let Some(last) = open.last().filter(|last| last.level >= *level)
                    {
                        // A numbered section with a stated level is the
                        // parent of an unnumbered heading immediately below
                        // it, or between it and its next numbered peer. A
                        // matching heading style is stronger evidence.
                        let numbered_parent = !last.found
                            && !step
                            && !given(at)
                            && (last.followed
                                || last.line + 1 == at
                                    && number_of(&self.lines[last.line]).is_some());
                        let below = numbered_parent
                            || last.kind.is_some_and(|other| {
                                last.found && other < kind && !given(at)
                                    || last.followed && !step && !louder(kind, other)
                            });
                        if below {
                            *level = last.level + 1;
                            break;
                        }
                        open.pop();
                    }
                    (*level, Some(kind), true)
                }
                _ => continue,
            };
            while open.pop_if(|other| other.level >= level).is_some() {}
            open.push(Open {
                line: at,
                level,
                kind,
                found,
                followed: followed[at],
            });
        }
    }

    /// A document can have more looks than there are levels. Then each heading stands right below
    /// the one that it belongs to, so that none of them loses it.
    fn nest(&self, levels: &mut [(usize, usize)], least: usize) {
        // The headings above, with the level that each should have and the one that it gets.
        let mut above = Vec::<(usize, usize)>::new();
        let mut next = levels.iter_mut().peekable();
        for (at, line) in self.lines.iter().enumerate() {
            let own = next.next_if(|(line, _)| *line == at).map(|(_, own)| own);
            let wanted = match (&own, line.kind) {
                (Some(own), _) => **own,
                (None, Kind::Heading(level)) => usize::from(level),
                _ => continue,
            };
            while above.pop_if(|(level, _)| *level >= wanted).is_some() {}
            let mut given = wanted;
            if let Some(own) = own {
                given = above.last().map_or(least, |(_, level)| level + 1);
                *own = given;
            }
            above.push((wanted, given));
        }
    }
}

/// How loud a heading is, the loudest first: the rank of its look, and the levels of its number.
type Loud = (Reverse<[u32; 7]>, usize);

/// The levels of the headings that a file states.
struct Stated {
    /// The first ones, if they name the document.
    title: Range<usize>,
    /// The highest of them.
    least: Option<usize>,
    /// The most common level of the numbers of each depth, from the lowest depth on.
    depths: BTreeMap<usize, usize>,
    /// The most common level of each look with numbers of each depth.
    looks: Map<(Look, usize), usize>,
    /// How loud most headings of each level are.
    levels: BTreeMap<usize, Loud>,
}

impl Stated {
    fn of(page: &Page) -> Self {
        let head = |line: &Line| matches!(line.kind, Kind::Heading(_));
        // The first headings name the document if no text stands below them. Others that look so are
        // no titles.
        let top = page.lines.iter().position(head).unwrap_or(page.lines.len());
        let end = page.lines[top..]
            .iter()
            .take_while(|line| head(line))
            .count()
            + top;
        let title = match end.checked_sub(1) {
            Some(last) if !page.proven(last) => top..end,
            _ => 0..0,
        };
        let mut least = None;
        let mut depths = BTreeMap::<usize, Tally<usize>>::new();
        let mut looks = Map::<(Look, usize), Tally<usize>>::default();
        let mut levels = BTreeMap::<usize, Tally<Loud>>::new();
        for (at, line) in page.lines.iter().enumerate() {
            if let Kind::Heading(level) = line.kind {
                let level = usize::from(level.max(1));
                least = Some(least.map_or(level, |least: usize| least.min(level)));
                let depth = number_of(line).map_or(0, |(number, words)| depth(number, words));
                let look = line.look();
                let known = (!line.unsure || look.says()) && !line.title;
                if known {
                    let loud = look.kind(depth, &page.body);
                    levels.entry(level).or_default().add(loud, 1);
                }
                if known && !title.contains(&at) {
                    looks.entry(look.with(depth)).or_default().add(level, 1);
                }
                if depth > 1 {
                    depths.entry(depth).or_default().add(level, 1);
                }
            }
        }
        let depths = depths.into_iter();
        let looks = looks.into_iter();
        let levels = levels.into_iter();
        Self {
            title,
            least,
            depths: depths.map(|(depth, all)| (depth, all.most())).collect(),
            looks: looks.map(|(look, all)| (look, all.most())).collect(),
            levels: levels.map(|(level, all)| (level, all.most())).collect(),
        }
    }

    /// The level of a found heading that looks like no stated one, by the stated ones that are `open` above it.
    /// It stands below the nearest one that is louder, deeper by the louder `kinds` of found headings that
    /// come between the two, and beside one that is as loud. Quieter ones are passed over: a chapter that
    /// its author set by hand stands above the sections of the last one. `first` is the level where the
    /// file states none.
    fn place(
        &self,
        own: Loud,
        open: &[(usize, Option<Loud>)],
        kinds: &[Loud],
        first: usize,
    ) -> usize {
        let quieter = |(_, other): &&(usize, Option<Loud>)| other.is_some_and(|other| other > own);
        let passed = open.iter().rev().take_while(quieter).count();
        let (above, passed) = open.split_at(open.len() - passed);
        let louder = above.last().and_then(|(_, other)| *other);
        if let Some((level, _)) = above.last().filter(|_| louder == Some(own)) {
            return *level;
        }
        let known = louder.map_or(0, |louder| kinds.partition_point(|kind| *kind <= louder));
        let between = kinds.binary_search(&own).unwrap_or(0).saturating_sub(known);
        match (above.last(), passed.first()) {
            (Some((level, _)), None) => level + 1 + between,
            (above, Some((passed, _))) => {
                let least = above.map_or(1, |(level, _)| level + 1);
                (least + between).min(passed - 1).max(least).min(*passed)
            }
            (None, None) => {
                let least = self.least.unwrap_or(first);
                // Louder than the highest ones that follow
                let top = self.least.and_then(|least| self.levels.get(&least));
                match top.is_some_and(|top| *top > own) {
                    true => (least - 1).max(1),
                    false => least + between,
                }
            }
        }
    }

    /// The level of a number of several levels.
    fn level(&self, depth: usize) -> Option<usize> {
        let (known, level) = self.depths.range(..=depth).next_back()?;
        Some(level + depth - known)
    }
}

/// Whether a line is the next entry of the same list, or of one around it.
fn next_entry(above: &Line, below: &Line) -> bool {
    match (above.kind, below.kind) {
        (Kind::Entry(list, depth), Kind::Entry(other, below)) => list == other && below <= depth,
        _ => false,
    }
}

/// The number of a line, automatic or typed, and its words.
fn number_of<'a>(line: &'a Line<'_>) -> Option<(&'a str, &'a str)> {
    let text = line.text();
    let automatic = line.number.as_deref().map(str::trim);
    match automatic.filter(|number| number.contains(char::is_alphanumeric)) {
        Some(number) => Some((number, text)),
        None => typed(text),
    }
}

/// The signs around the number of a line: `()` of `(4)`, `.` of `4.`
fn signs_of(line: &Line) -> String {
    let number = number_of(line).map_or("", |(number, _)| number);
    let sign = |c: &char| !c.is_alphanumeric() && !c.is_whitespace();
    number.chars().filter(sign).collect()
}

/// A heading right above the first number of a row names the row, which then stands below it, even if
/// they look the same: `Rules`, `Article 1`, `Article 2`. In doubt they stay beside each other.
fn named_rows(
    lines: &[Line],
    levels: &mut [(usize, usize)],
    rows: &[Row],
    joined: &[bool],
    given: impl Fn(usize) -> bool,
) {
    // The first and the last place of the row of each number. What the file states stays.
    let mut begins = vec![None; levels.len()];
    let mut ends = vec![0; levels.len()];
    for Row { levels: row, whole } in rows {
        let places = || row.iter().filter_map(|(place, _)| *place);
        let (Some(first), Some(last)) = (places().next(), places().next_back()) else {
            continue;
        };
        let free = places().count() == row.len() && !places().any(|at| given(levels[at].0));
        for place in places() {
            begins[place] = Some(if free { first } else { 0 });
        }
        ends[first] = if free && *whole { last } else { 0 };
    }
    // Whether a heading without a number stands between those of a row, on their level.
    let mut loose = Map::<usize, usize>::default();
    for (place, (line, level)) in levels.iter().enumerate().rev() {
        if begins[place].is_none() && !joined[*line] {
            loose.insert(*level, place);
        } else if loose.get(level).is_some_and(|other| *other < ends[place]) {
            ends[place] = 0;
        }
    }
    // The rows that stand lower: their level, their first and their last place.
    let mut open = Vec::<(usize, usize, usize)>::new();
    // The line above, if it is a heading, and its level.
    let mut above = None;
    for place in 0..levels.len() {
        let (line, level) = levels[place];
        if joined[line] {
            above = above.map(|(_, level)| (line, level));
            continue;
        }
        let from = above.map_or(0, |(line, _)| line + 1);
        let head = |line: &Line| matches!(line.kind, Kind::Heading(_));
        let stated = lines[from..line].iter().any(head);
        open.retain(|(row, _, last)| place <= *last || level > *row && !stated);
        let named = above.is_some_and(|(up, other)| up + 1 == line && other == level);
        if named && ends[place] > 0 && open.len() < DEEPEST {
            open.push((level, place, ends[place]));
        }
        above = Some((line, level));
        let lower = |(row, first, _): &&(usize, usize, usize)| {
            *row <= level && begins[place].is_none_or(|own| own >= *first)
        };
        levels[place].1 += open.iter().filter(lower).count();
    }
}

/// Numbers that follow each other.
#[derive(Default)]
struct Row {
    /// Their levels, with their places if the file does not state them.
    levels: Vec<(Option<usize>, usize)>,
    /// The first of them is 1.
    whole: bool,
}

/// What a number of one level counts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Counts {
    /// `4.`
    Digits,
    /// `IV.`
    Roman,
    /// `D.`
    Letters,
    /// `Article 4`, with the name of the part
    Parts(String),
}

/// The value of a number of one level, and what it counts. `C.` follows `B.` and is no hundred.
fn single(line: &Line, counted: &Map<Counts, (usize, usize)>) -> Option<(Counts, usize)> {
    let own = number_of(line).map(|(number, _)| number);
    let automatic = line.number.as_deref();
    let part = match automatic.filter(|number| number.contains(char::is_alphanumeric)) {
        Some(number) => parts::part(number),
        // The number can also stand before the name: `5. cikk`.
        None => parts::part(line.text()).filter(|part| own.is_none() || part.title.is_empty()),
    };
    if let Some(part) = part {
        let kind = Counts::Parts(part.name.to_lowercase());
        let value = digits(part.number).or_else(|| roman_in(part.number, counted.get(&kind)));
        let value = value.or_else(|| letter(part.number))?;
        return Some((kind, value));
    }
    let own = own?;
    if let Some(value) = digits(own) {
        return Some((Counts::Digits, value));
    }
    let own = own.trim_matches(|c: char| !c.is_alphanumeric());
    let letter = letter(own);
    let next = |value: usize| {
        let last = counted.get(&Counts::Letters);
        last.is_some_and(|(last, ..)| value == last + 1)
    };
    match roman_in(own, counted.get(&Counts::Roman)).filter(|_| !letter.is_some_and(next)) {
        Some(value) => Some((Counts::Roman, value)),
        None => Some((Counts::Letters, letter?)),
    }
}

fn digits(number: &str) -> Option<usize> {
    let digits = number.trim_matches(|c: char| !c.is_ascii_digit());
    let digits = digits.strip_suffix(".0").unwrap_or(digits);
    digits.parse().ok().filter(|value| *value < 1000)
}

/// A single C or D usually names a letter, except where the preceding
/// number tells us that it continues a sequence of Roman numerals.
fn roman_in(number: &str, last: Option<&(usize, usize)>) -> Option<usize> {
    let value = roman(number)?;
    (number.len() > 1 || value < 50 || last.is_some_and(|(n, _)| *n + 1 == value)).then_some(value)
}

/// The value of a canonical Roman numeral, from I to MMMCMXCIX.
fn roman(number: &str) -> Option<usize> {
    if number.is_empty() || number.len() > 15 || !number.bytes().all(|b| b"IVXLCDM".contains(&b)) {
        return None;
    }
    let mut rest = number;
    let mut value = 0;
    for _ in 0..3 {
        if let Some(next) = rest.strip_prefix('M') {
            rest = next;
            value += 1000;
        }
    }
    for (one, five, ten, unit) in [
        ('C', 'D', 'M', 100),
        ('X', 'L', 'C', 10),
        ('I', 'V', 'X', 1),
    ] {
        if let Some(after) = rest.strip_prefix(one) {
            if let Some(next) = after.strip_prefix(ten) {
                value += 9 * unit;
                rest = next;
                continue;
            }
            if let Some(next) = after.strip_prefix(five) {
                value += 4 * unit;
                rest = next;
                continue;
            }
        }
        if let Some(next) = rest.strip_prefix(five) {
            value += 5 * unit;
            rest = next;
        }
        for _ in 0..3 {
            if let Some(next) = rest.strip_prefix(one) {
                value += unit;
                rest = next;
            }
        }
    }
    rest.is_empty().then_some(value)
}

/// The place of a capital letter in the alphabet.
fn letter(number: &str) -> Option<usize> {
    match number.as_bytes() {
        [letter @ b'A'..=b'Z'] => Some(usize::from(letter - b'A') + 1),
        _ => None,
    }
}

/// The number at the beginning of a title, and the words behind it: `3.5.2 Pumps`, `IV. Results`,
/// `(a) Scope`. A letter needs a sign behind it, or it is a word: `A review`.
fn typed(text: &str) -> Option<(&str, &str)> {
    // Most lines begin with a word.
    if let [first, second, ..] = text.as_bytes()
        && first.is_ascii_alphabetic()
        && second.is_ascii_alphabetic()
        && !b"IVXLCDMivx".contains(first)
    {
        return None;
    }
    let start = text.trim_start_matches(|c: char| c == '§' || c.is_whitespace());
    let open = start.strip_prefix('(').unwrap_or(start);
    let mut signs = open.chars();
    let (first, second) = (signs.next()?, signs.next());
    let begins_roman = "IVXLCDMivx".contains(first);
    let word = !begins_roman && second.is_some_and(is_letter);
    if !first.is_ascii_digit() && (word || !is_letter(first)) {
        return None;
    }
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(open);
    let counts = end > 0;
    let mut long = false;
    if !counts {
        end = open
            .find(|c: char| !c.is_alphabetic())
            .unwrap_or(open.len());
        let word = &open[..end];
        // Capital words such as MIX and CIVIL are ambiguous without punctuation.
        let punctuated = open[end..].starts_with(['.', ')']);
        let upper = punctuated || word.bytes().all(|b| b"IVX".contains(&b));
        long = end > 1
            && (upper && roman(word).is_some()
                || end <= 6 && word.bytes().all(|b| b"ivx".contains(&b)));
        if !long && open[..end].chars().count() != 1 {
            return None;
        }
    } else if end > 3 {
        return None;
    }
    let mut levels = 1;
    while let Some(rest) = open[end..].strip_prefix('.')
        && (1..=3).contains(&digits(rest))
    {
        end += 1 + digits(rest);
        levels += 1;
    }
    let behind = open[end..].trim_start_matches(['.', ')']);
    let signed = behind.len() < open.len() - end || levels > 1;
    // `1.Scope`, `2.1SCOPE`
    let mut signs = behind.chars();
    let glued = signs.next().is_some_and(char::is_uppercase)
        && (counts || signs.next().is_some_and(char::is_lowercase));
    let apart = behind.starts_with(char::is_whitespace);
    let whole = (signed || counts || long) && apart || signed && glued;
    if !whole {
        return None;
    }
    let words = behind.trim_start_matches([' ', '.', ')', '\t', '\u{a0}', '-', '–', '—']);
    let number = &start[..start.len() - behind.len()];
    (!words.is_empty()).then_some((number, words))
}

/// How many levels a number has: 1 for `3.`, `4.0` and `IV`, 3 for `3.5.2`. It is 0 for a number that
/// counts no part of a text, such as a date.
fn depth(number: &str, words: &str) -> usize {
    let number = number.trim_matches(|c: char| c.is_whitespace() || "§().".contains(c));
    let digits =
        |part: &str| (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    let mut parts = number.split('.');
    let first = parts.next().unwrap_or_default();
    let rest: Vec<_> = parts.collect();
    if rest.is_empty() {
        let roman = roman(first).is_some();
        let mut signs = first.chars();
        let letter = signs.next().is_some_and(char::is_uppercase) && signs.next().is_none();
        return usize::from(digits(first) || roman || letter);
    }
    let name = first.chars().all(char::is_alphanumeric) && (1..=3).contains(&first.chars().count());
    if !name || !rest.iter().all(|part| digits(part)) {
        return 0;
    }
    let year = |words: &str| {
        let year = words
            .get(..4)
            .is_some_and(|year| year.bytes().all(|b| b.is_ascii_digit()));
        year && words.starts_with(['1', '2'])
    };
    match rest[..] {
        ["0"] => 1,
        [month] if month.len() <= 2 && first.len() <= 2 && year(words) => 0,
        _ => rest.len() + 1,
    }
}

/// The name in `Name: value`, a line of a form or of the head of a letter. Titles have that shape
/// where a part has a number: `Step IV: Rinse`, `Program: 1003 Roads`. A short number behind the
/// colon is a day or an amount.
fn name(words: &str) -> Option<&str> {
    let colon = |sign: char| Some((words.find(sign)?, sign.len_utf8()));
    let wide = (!words.is_ascii()).then(|| colon('：')).flatten();
    let (at, sign) = colon(':').into_iter().chain(wide).min()?;
    let (name, value) = (words[..at].trim_end(), words[at + sign..].trim_start());
    let last = name.split_whitespace().skip(1).last();
    let roman = |last: &str| last.bytes().all(|b| b"IVX".contains(&b));
    let letter = |last: &str| last.len() == 1 && last.starts_with(char::is_uppercase);
    let counted = last.is_some_and(|last| roman(last) || letter(last));
    let first = value.chars().next()?;
    let digits = || value.chars().filter(|c| c.is_numeric()).count();
    let letters = || value.chars().filter(|c| c.is_alphabetic()).count();
    let number = value.chars().take_while(|c| c.is_numeric()).count();
    let titled = "«“\"(".contains(first) || number > 2 && letters() > digits();
    let named = !name.is_empty() && count(name) <= 3 && !name.contains(char::is_numeric);
    (named && !counted && !titled).then_some(name)
}

/// Whether words are the name of a person who signs: `Ann B. Doe`.
pub(crate) fn person(words: &str) -> bool {
    let initial = |word: &str| {
        let mut signs = word.chars();
        signs.next().is_some_and(char::is_uppercase) && signs.as_str() == "."
    };
    let name = |word: &str| {
        word.starts_with(char::is_uppercase)
            && word
                .chars()
                .all(|c| c.is_alphabetic() || ".-'’".contains(c))
    };
    (3..=4).contains(&words.split_whitespace().count())
        && words.split_whitespace().all(name)
        && words.split_whitespace().skip(1).any(initial)
        && parts::part(words).is_none()
}

/// A signature can have an office before the name and no spaces in
/// the initials. Two initials directly joined to the surname distinguish
/// it from a numbered title such as an appendix or a legal reference.
pub(crate) fn signature(text: &str) -> bool {
    if !text.contains('.') {
        return false;
    }
    let Some(last) = text.split_whitespace().next_back() else {
        return false;
    };
    let mut parts = last.split('.');
    let Some(surname) = parts.next_back() else {
        return false;
    };
    let initial = |word: &str| word.starts_with(char::is_uppercase) && word.chars().count() == 1;
    surname.starts_with(char::is_uppercase)
        && surname.contains(char::is_lowercase)
        && surname
            .chars()
            .all(|c| c.is_alphabetic() || "-'’".contains(c))
        && (2..=4).contains(&parts.clone().count())
        && parts.all(initial)
        && !text.contains(char::is_numeric)
}

/// A short line below a name can give the person's position.
pub(crate) fn role(text: &str) -> bool {
    let mut words = text.split_whitespace();
    words
        .next()
        .is_some_and(|word| word.starts_with(char::is_uppercase))
        && (1..=4).contains(&words.clone().count())
        && words.any(|word| word.starts_with(char::is_lowercase))
        && text
            .chars()
            .all(|c| c.is_alphabetic() || c.is_whitespace() || c == '-')
}

/// Whether words can be the name below a signature, with titles: `Ann Doe, B.Sc.`
fn signs(words: &str) -> bool {
    let name = |word: &str| {
        word.starts_with(char::is_uppercase) || word.trim_end_matches(['.', ',']).contains('.')
    };
    (2..=5).contains(&words.split_whitespace().count())
        && words.split_whitespace().all(name)
        && !words.ends_with([':', '：'])
}

/// Whether a text is a number and nothing else: `II.`, `3)`.
fn bare(text: &str) -> bool {
    let number = text.trim_matches(['.', '(', ')']);
    let of = |signs: &[u8]| number.bytes().all(|b| signs.contains(&b));
    (1..=5).contains(&number.len()) && of(b"IVX")
        || (1..=3).contains(&number.len()) && of(b"0123456789")
}

/// Whether a line is the name of a part of a text and its number, and nothing else: `Article 5`,
/// `Annex II`, `5. cikk`, `第三章`.
fn part(line: &Line) -> bool {
    let text = line.text();
    // The last word can be a Roman number or a letter.
    let capitals = || {
        let words = text.trim_end_matches(|c: char| !c.is_alphanumeric());
        let above = words.trim_end_matches(|c: char| c.is_ascii_uppercase());
        above.chars().next_back().is_none_or(char::is_whitespace)
    };
    // Most lines have no number.
    let counts = line.digits > 0 || text.starts_with(unspaced) || line.large > 0 && capitals();
    counts
        && text.starts_with(char::is_alphanumeric)
        && parts::part(text).is_some_and(|part| {
            part.title.is_empty() && !part.number.is_empty() && !parts::vague(part.name)
        })
}

/// Whether words are the number of a section and nothing else: `§ 2`, `§ 12a`.
fn section(words: &str) -> bool {
    words.strip_prefix('§').is_some_and(|number| {
        let number = number.trim();
        number.starts_with(char::is_numeric)
            && number.chars().all(|c| c.is_alphanumeric() || c == '.')
            && number.chars().filter(|c| c.is_alphabetic()).count() < 2
    })
}

/// Whether words begin as a title does.
fn begins(words: &str) -> bool {
    words.starts_with(|c: char| {
        c.is_alphanumeric() && !c.is_lowercase() || "\"'“”„«‘’¿¡§[「『【《〈".contains(c)
    })
}

/// Whether words can be a title, whatever they look like and however they begin.
fn can_be_title(words: &str, count: usize, numbered: bool, raised: bool) -> bool {
    let (mut letters, mut digits, mut commas) = (0, 0, 0);
    let (mut round, mut square, mut open) = (0, 0, false);
    // Signs that ask for a closer look
    let (mut stops, mut points, mut lines, mut place, mut year) = (0, 0, 0, false, false);
    for c in words.chars() {
        match c {
            'a'..='z' | 'A'..='Z' => letters += 1,
            '0'..='9' => digits += 1,
            ' ' => {}
            // The words of two columns, a formula
            '\t' | '=' => return false,
            ',' => commas += 1,
            '(' => (round, open) = (round + 1, true),
            ')' => round -= 1,
            '[' => square += 1,
            ']' => square -= 1,
            '.' | '。' => stops += 1,
            '…' => points += 1,
            '_' => lines += 1,
            '/' | '@' => place = true,
            _ => {
                year |= c == '年';
                letters += usize::from(is_letter(c));
                digits += usize::from(is_number(c));
            }
        }
    }
    let gap = |count: usize, gap: &str| count >= gap.chars().count() && words.contains(gap);
    let quoted = || {
        let inside = words.strip_prefix(['"', '“', '„', '«', '”']);
        let inside = inside.and_then(|rest| rest.strip_suffix(['"', '”', '“', '»']));
        inside.is_some_and(|inside| self::count(inside) > 8)
    };
    letters >= 2.max(digits)
        && round == 0
        && square == 0
        // A gap to fill in
        && !(gap(lines, "___") || gap(stops, ".....") || gap(points, "……"))
        && !words.ends_with([',', ';', '，', '；', '،', '/', '&', '-', '–', '—', '('])
        // Who shouts names nothing: `Please turn over!!`
        && !(words.ends_with("!!") || words.ends_with("！！"))
        && !(words.ends_with([':', '：']) && (count > COLON && !numbered || greets(words)))
        && !(stops > 0 && sentence_inside(words))
        // The names of authors, with the numbers of their notes
        && commas < 3
        && !(commas > 0 && raised)
        && !((place || stops > 0) && address(words))
        && !(open && cites(words))
        && !quoted()
        && !((digits > 4 || year) && dated(words))
}

/// A short page number alone, without a title or automatic numbering.
/// Keep four-digit lines, since a year often names a section.
pub(crate) fn page_number(text: &str) -> bool {
    let number = text.trim();
    (1..=3).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit())
}

/// Whether a line ends with the number of a page behind a gap, as the entries of a table of contents.
pub(crate) fn paged(text: &str) -> bool {
    let words = text.trim_end_matches(|c: char| c.is_ascii_digit() || "ivxlc".contains(c));
    let page = &text[words.len()..];
    let words = words.trim_end_matches(' ');
    let middle = || {
        words
            .chars()
            .rev()
            .filter(|c| *c != ' ')
            .take_while(|c| matches!(c, '∙' | '·' | '•' | '․'))
            .take(3)
            .count()
            == 3
    };
    let digits = page.bytes().filter(u8::is_ascii_digit).count();
    (1..=5).contains(&page.len())
        && (digits == 0 || digits == page.len())
        && (words.ends_with(['\t', '…'])
            || words.ends_with("...")
            || words.ends_with(". .")
            || middle())
}

/// Whether nothing but an amount stands behind a colon.
fn amount(text: &str) -> bool {
    text.rsplit_once([':', '：']).is_some_and(|(name, value)| {
        let value = value.trim_start();
        let begins = |c: char| c.is_numeric() || "$€£¥+-".contains(c);
        value.starts_with(begins)
            && !name.ends_with(char::is_numeric)
            && value.chars().filter(|c| c.is_numeric()).count() >= DIGITS
            && value.chars().filter(|c| c.is_alphabetic()).count() <= UNIT
    })
}

/// Whether a text has an address of the web or of a mailbox: `x.org/y`.
fn address(text: &str) -> bool {
    let host = |(at, _): (usize, &str)| {
        let name = text[..at].trim_end_matches(char::is_alphanumeric);
        at - name.len() >= 2
            && name
                .strip_suffix('.')
                .is_some_and(|name| name.ends_with(char::is_alphanumeric))
            && text[at + 1..].starts_with(char::is_alphanumeric)
    };
    text.contains(['@'])
        || text.contains("://")
        || text.contains("www.")
        || text.match_indices('/').any(host)
}

/// Whether a text has the year of an entry in a list of works: `Doe, J. (2019).`
fn cites(text: &str) -> bool {
    text.split('(').skip(1).any(|rest| {
        let year = (rest.starts_with("19") || rest.starts_with("20"))
            && rest.bytes().take_while(u8::is_ascii_digit).count() == 4;
        let behind = rest.get(4..).unwrap_or_default();
        let behind = behind
            .strip_prefix(|c: char| c.is_ascii_lowercase())
            .unwrap_or(behind);
        let behind = behind.strip_prefix(')').unwrap_or_default();
        year && behind.starts_with(['.', ',', ':'])
    })
}

/// Whether a text is a date: a year, another number, and two other words at the most.
pub(crate) fn dated(text: &str) -> bool {
    if eastern(text) {
        return true;
    }
    let numbers = text.split(|c: char| !c.is_numeric());
    let numbers: Vec<_> = numbers.filter(|part| !part.is_empty()).take(6).collect();
    let year = |part: &&str| part.len() == 4 && (part.starts_with("19") || part.starts_with("20"));
    let words = text
        .split_whitespace()
        .filter(|word| word.contains(char::is_alphabetic) && !word.contains(char::is_numeric));
    let few = || match text.contains(unspaced) {
        // `2019年度第3回議事録` has more words than a date.
        true => {
            let sign = |c: &char| !c.is_numeric() && !matches!(c, '年' | '月' | '日');
            count(&text.chars().filter(sign).collect::<String>()) < 3
        }
        false => words.take(3).count() < 3,
    };
    numbers.len() >= 2 && numbers.iter().any(year) && few()
}

/// Whether a text is a date in Chinese or Japanese, perhaps with a place or a reign before it and
/// the day of the week behind it: `令和6年3月12日（火）`
fn eastern(text: &str) -> bool {
    let number = |c: char| c.is_numeric() || "元一二三四五六七八九十".contains(c);
    let (Some((before, rest)), true) = (text.split_once('年'), text.contains('日')) else {
        return false;
    };
    let Some((month, rest)) = rest.split_once('月') else {
        return false;
    };
    let Some((day, behind)) = rest.split_once('日') else {
        return false;
    };
    let place = before.trim_end().trim_end_matches(number);
    let numbers = |text: &str| !text.trim().is_empty() && text.trim().chars().all(number);
    let behind = behind.trim_matches(|c: char| !c.is_alphanumeric());
    let week = behind.contains(['曜', '期', '週', '周']);
    place.len() < before.trim_end().len()
        && count(place) <= PLACE
        && numbers(month)
        && numbers(day)
        && behind.chars().count() <= if week { WEEKDAY } else { 1 }
}

/// Whether a line is only a date, perhaps behind a place or a day of the week: a day, one long word
/// for the month, a year. `Berlin, den 12. März 2024`
fn day(line: &str) -> bool {
    let place = |text: &str| !text.contains(char::is_numeric) && count(text) <= PLACE;
    let date = match line.split_once(',') {
        Some((before, date)) if place(before) => date,
        _ => line,
    };
    let (mut days, mut years, mut short, mut long) = (0, 0, 0, 0);
    for word in date.split_whitespace() {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let digits = word.bytes().take_while(u8::is_ascii_digit).count();
        let small = word[digits..].chars().count() <= MINOR && !word.contains(char::is_uppercase);
        match digits {
            4 if word.len() == 4 => years += 1,
            1 | 2 if small => days += 1,
            _ if word.is_empty() => {}
            0 if small => short += 1,
            _ => long += 1,
        }
    }
    days == 1 && years == 1 && long <= 1 && long + short > 0
}

/// Whether a line speaks to its reader, as the first one of a letter or a post does.
fn greets(line: &str) -> bool {
    let line = line.to_lowercase();
    let signs = |c: char| !c.is_alphanumeric() && c != '\'';
    let greeting = |start: &&str| {
        let Some(rest) = line.strip_prefix(*start) else {
            return false;
        };
        let mut readers = rest.split(signs).filter(|word| !word.is_empty());
        let first = readers.next();
        rest.is_empty()
            || rest.starts_with(signs)
                && (first.is_none_or(|word| READERS.contains(&word))
                    || *start == "dear" && (line.ends_with(':') || readers.next().is_none()))
    };
    ADDRESSES.iter().any(|start| line.starts_with(start))
        || GREETINGS.iter().any(greeting)
        // To all customers, to all shareholders: `お客様各位`
        || line.ends_with("各位")
}

/// Whether a letter belongs to a script without spaces between the words.
fn unspaced(c: char) -> bool {
    c >= '\u{e00}'
        && matches!(c, '\u{e00}'..='\u{eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}'
            | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
            | '\u{20000}'..='\u{3ffff}')
}

/// The words of a text in ASCII. The compiler makes one step of sixteen signs.
fn words(signs: &[u8]) -> usize {
    let blank = |sign: u8| (sign == b' ') | (sign.wrapping_sub(b'\t') < 5);
    let Some((first, rest)) = signs.split_first() else {
        return 0;
    };
    // How many words begin, and how many signs go on with one.
    let (mut words, mut inside) = (usize::from(!blank(*first)), 0);
    for (before, own) in signs.chunks(128).zip(rest.chunks(128)) {
        let (mut begin, mut go_on) = (0_u8, 0_u8);
        for (before, own) in before.iter().zip(own) {
            begin += u8::from(blank(*before) & !blank(*own));
            go_on += u8::from(!blank(*before) & !blank(*own) & (*own != b':') & (*own != b'.'));
        }
        words += usize::from(begin);
        inside += usize::from(go_on);
    }
    // One word, with its letters set apart: `S U M M A R Y`
    if inside == 0 { words.min(1) } else { words }
}

/// The words of a text. Scripts without spaces have about one in two letters.
pub(crate) fn count(text: &str) -> usize {
    if text.is_ascii() {
        return words(text.as_bytes());
    }
    // `at` is the place of a sign in its word.
    let (mut at, mut words, mut letters, mut single) = (0, 0, 0, true);
    for c in text.chars() {
        if c.is_whitespace() {
            at = 0;
            continue;
        }
        words += usize::from(at == 0);
        letters += usize::from(unspaced(c));
        single &= at == 0 || matches!(c, ':' | '.');
        at += 1;
    }
    // One word, with its letters set apart: `S U M M A R Y`
    let words = if single { words.min(1) } else { words };
    words + letters / 2
}

/// Whether a text ends as a sentence or a part of one does.
pub(crate) fn stops(text: &str) -> bool {
    text.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ')' | ']' | '"' | '\'' | '”' | '’' | '»')
    })
    .ends_with(['.', ';', ':', ',', '。', '；', '：', '，', '،', '؛', '।'])
}

/// Whether a sentence ends inside a text: a word of four letters or more, a stop, and a beginning.
pub(crate) fn sentence_inside(text: &str) -> bool {
    text.match_indices(['.', '。']).any(|(at, stop)| {
        let rest = &text[at + stop.len()..];
        let begins = |c: char| !c.is_lowercase() && !c.is_numeric();
        let begins = rest.trim_start().starts_with(begins);
        let word = text[..at].trim_end_matches([')', ']', '”', '"', '»']);
        let word = word.chars().rev().take(4).filter(|c| c.is_alphabetic());
        begins && (stop == "。" || rest.starts_with(char::is_whitespace) && word.count() == 4)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_at_the_beginning_has_levels() {
        for (text, number, levels, words) in [
            ("4. Scope", "4.", 1, "Scope"),
            ("4.0 Scope", "4.0", 1, "Scope"),
            ("12 Scope", "12", 1, "Scope"),
            ("1.Scope", "1.", 1, "Scope"),
            ("IV. Results", "IV.", 1, "Results"),
            ("(a) Scope", "(a)", 0, "Scope"),
            ("A.1 Scope", "A.1", 2, "Scope"),
            ("3.5.2\tPumps", "3.5.2", 3, "Pumps"),
            ("§ 2.103  Use of the quay", "2.103", 2, "Use of the quay"),
            // The twelfth of May
            ("12.5 2025 to 14.5", "12.5", 0, "2025 to 14.5"),
        ] {
            let found = typed(text).map(|(own, words)| (own, depth(own, words), words));
            assert_eq!(found, Some((number, levels, words)), "{text}");
        }
        for text in [
            "A review",
            "2019 Report",
            "Scope 3",
            "1.5",
            "III",
            "IVAN came",
            "10% more",
        ] {
            assert_eq!(typed(text), None, "{text}");
        }
    }

    #[test]
    fn a_number_of_one_level_has_a_value() {
        let value = |text: &'static str, letters: usize| {
            let mut line = Line::new(Kind::Paragraph);
            line.push(text, Run::default());
            let last = Map::from_iter([(Counts::Letters, (letters, 0))]);
            single(&line, &last)
        };
        let parts = |name: &str| Counts::Parts(name.to_owned());
        for (text, letters, counts, number) in [
            ("4. Scope", 0, Counts::Digits, 4),
            ("4.0 Scope", 0, Counts::Digits, 4),
            ("IV. Scope", 0, Counts::Roman, 4),
            ("XXIX. Scope", 0, Counts::Roman, 29),
            ("XLIX. Scope", 0, Counts::Roman, 49),
            ("LIV. Scope", 0, Counts::Roman, 54),
            ("XCIX. Scope", 0, Counts::Roman, 99),
            ("MCMLXXXVIII. Scope", 0, Counts::Roman, 1988),
            ("B. Scope", 0, Counts::Letters, 2),
            // The ninth letter, or the first of the Romans
            ("I. Scope", 8, Counts::Letters, 9),
            ("I. Scope", 3, Counts::Roman, 1),
            ("Article 12", 0, parts("article"), 12),
            ("ANNEX IV: Scope", 0, parts("annex"), 4),
            ("Annex C", 0, parts("annex"), 3),
            ("5. cikk", 0, parts("cikk"), 5),
            ("5. Annex to the rules", 0, Counts::Digits, 5),
        ] {
            assert_eq!(value(text, letters), Some((counts, number)), "{text}");
        }
        for text in [
            "3.5 Pumps",
            "VVVX. Scope",
            "IIIIIV. Scope",
            "Scope",
            "a) Scope",
        ] {
            assert_eq!(value(text, 0), None, "{text}");
        }
    }

    #[test]
    fn the_levels_of_many_headings_take_no_quadratic_time() {
        fn line(kind: Kind, size: usize, words: &str) -> Line<'_> {
            let mut line = Line::new(kind);
            let (bold, size) = (size > 0, u32::try_from(size).unwrap_or_default());
            let run = Run {
                bold,
                size,
                ..Run::default()
            };
            line.push(words, run);
            line
        }
        const TEXT: &str =
            "The quay was measured in spring, and two of its piles were found broken.";
        const NAMES: [&str; 6] = [
            "Harbour",
            "1. Piles",
            "A. Piles",
            "I. Piles",
            "Article 1",
            "Annex 1",
        ];
        let articles: Vec<_> = (1..1000)
            .map(|number| format!("Article {number}"))
            .collect();
        let by_hand = |size, words| line(Kind::Paragraph, size, words);
        type Rows<'a> = Box<dyn Fn(usize) -> Vec<Line<'a>> + 'a>;
        // The first is the largest, so that each stands inside those before it.
        let names = |at| {
            [NAMES[0], NAMES[1]]
                .map(|name| by_hand(100_000 - 2 * at, name))
                .into()
        };
        let inside = |_| NAMES.map(|name| by_hand(28, name)).into();
        let law = |at: usize| vec![by_hand(0, articles[at % 999].as_str())];
        let copies = |at: usize| {
            let stated = Kind::Heading(u8::try_from(at % 6).unwrap_or_default() + 1);
            vec![
                line(stated, 30 + 2 * at, NAMES[0]),
                by_hand(30 + 2 * at, "Piles"),
            ]
        };
        let kinds: [(&str, Rows); 4] = [
            ("a name above each row", Box::new(names)),
            ("rows in rows", Box::new(inside)),
            ("the articles of a law", Box::new(law)),
            ("stated headings and copies of them", Box::new(copies)),
        ];
        for (name, rows) in kinds {
            let growth = crate::effort::growth(1_000, |count| {
                let mut lines = Vec::new();
                for at in 0..count {
                    lines.extend(rows(at));
                    lines.push(by_hand(0, TEXT));
                }
                headings(lines);
            });
            assert!(growth < 10.0, "{name}: {growth}");
        }
    }

    #[test]
    fn rows_that_stand_inside_each_other_take_no_quadratic_time() {
        let growth = crate::effort::growth(20_000, |count| {
            // `Harbour` and `1. Piles`, each of them lower than the ones before
            let mut levels: Vec<_> = (0..2 * count).map(|at| (at, at / 2)).collect();
            let lines: Vec<_> = levels.iter().map(|_| Line::new(Kind::Paragraph)).collect();
            let row = |at: usize| Row {
                levels: vec![(Some(2 * at + 1), at)],
                whole: true,
            };
            let rows: Vec<_> = (0..count).map(row).collect();
            named_rows(
                &lines,
                &mut levels,
                &rows,
                &vec![false; lines.len()],
                |_| false,
            );
            assert_eq!(levels[1], (1, 1));
            assert!(levels.iter().all(|(at, level)| level - at / 2 <= DEEPEST));
        });
        assert!(growth < 10.0, "{growth}");
    }

    #[test]
    fn letters_are_what_the_standard_library_says() {
        for c in '\0'..=char::MAX {
            let (large, small) = (c.is_uppercase(), c.is_lowercase());
            let signs = Signs {
                large: large.into(),
                small: small.into(),
                digits: c.is_ascii_digit().into(),
                others: (!large && !small && c.is_alphanumeric() && !c.is_ascii_digit()).into(),
                colon: matches!(c, ':' | '：'),
            };
            assert_eq!(Signs::of(c.encode_utf8(&mut [0; 4])), signs, "{c:?}");
            assert_eq!(is_letter(c), c.is_alphabetic(), "{c:?}");
            assert_eq!(is_number(c), c.is_numeric(), "{c:?}");
        }
        for count in 0..60 {
            let signs = Signs {
                large: 2 * count,
                small: 2 * count,
                digits: count,
                others: count,
                colon: count > 0,
            };
            assert_eq!(Signs::of(&"Ab1: Äß二 —".repeat(count as usize)), signs);
        }
        // Few signs that are not ASCII, at every place of a step
        let text =
            "The quay “opens” at 8 – or Ärger: ½ of the piles, and 二 more of them".repeat(3);
        for start in (0..text.len()).filter(|at| text.is_char_boundary(*at)) {
            let rest = &text[start..];
            let all = |is: fn(char) -> bool| rest.chars().filter(|c| is(*c)).count() as u32;
            let signs = Signs::of(rest);
            assert_eq!(
                (signs.large, signs.small),
                (all(char::is_uppercase), all(char::is_lowercase))
            );
            assert_eq!(signs.digits, all(|c| c.is_ascii_digit()));
            assert_eq!(signs.others, all(|c| matches!(c, '½' | '二')));
        }
    }

    #[test]
    fn the_words_of_a_text_are_those_between_its_blanks() {
        for (text, words) in [
            ("", 0),
            ("  \t", 0),
            ("Quay", 1),
            ("S U M M A R Y", 1),
            ("S. U. M.:", 1),
            ("S U MM A R Y", 6),
            ("Survey\u{b}of\u{c}the\r\nquay", 4),
            ("Überblick über alles", 3),
            ("2019年度報告", 1 + 5 / 2),
        ] {
            assert_eq!(count(text), words, "{text:?}");
        }
        let text = "Two of  the\tpiles were found: 7.5 m a. b c".repeat(9);
        for (start, end) in (0..text.len())
            .map(|at| (at % 50, at))
            .filter(|(a, b)| a < b)
        {
            let part = &text[start..end];
            let words: Vec<_> = part.split_whitespace().collect();
            let single = |word: &&str| word[1..].bytes().all(|sign| b".:".contains(&sign));
            let all = if words.iter().all(single) {
                words.len().min(1)
            } else {
                words.len()
            };
            assert_eq!(count(part), all, "{part:?}");
        }
    }

    #[test]
    fn a_letter_begins_with_a_date_or_a_form_of_address() {
        for text in [
            "12 March 2024",
            "March 12, 2024",
            "3rd May 2023",
            "le 12 mars 2024",
            "Monday, 4 March 2024",
            "New York, May 3, 2023",
            "Berlin, den 12. März 2024",
            "Madrid, 3 de mayo de 2023",
            "3 мая 2023 г.",
        ] {
            assert!(day(text), "{text}");
        }
        for text in [
            "Minutes of 3 May 2023",
            "Minutes 3 May 2023",
            "Procurement Act 2023",
            "5. Procurement Act 2023",
            "Dropped, 3 lines",
            "Apollo 11",
            "1984",
            "May 2024",
            "2001: A Space Odyssey",
            "Version 3.2, May 2023",
        ] {
            assert!(!day(text), "{text}");
        }
        for text in [
            "Dear Ms Doe",
            "Dear Jane",
            "Dear Harbour Office:",
            "Hi all",
            "HELLO",
            "Hello everyone!",
            "Good morning everyone",
            "To whom it may concern",
            "Sehr geehrter Herr Müller",
            "Liebe Kolleginnen und Kollegen",
            "Chers collègues",
            "Bonjour à tous",
            "Estimados colegas",
            "Beste collega’s",
            "Уважаемые коллеги",
            "敬啟者",
            "親愛的王先生",
            "各位同仁",
            "大家好！",
            "拝啓",
            "お客様各位",
            "안녕하세요",
        ] {
            assert!(greets(text), "{text}");
        }
        for text in [
            "Dear Colleague Letter",
            "Dearborn Quay Survey",
            "Hello World",
            "Welcome to the quay!",
            "Hi-Fi Systems",
            "Highways",
            "Good Practice Guide",
            "Good Morning Vietnam",
            "Liebe und Tod in Venedig",
            "Estimados de costos",
            "Bestellung 12/2024",
            "致各位股东的信",
            "會議記錄",
        ] {
            assert!(!greets(text), "{text}");
        }
        for text in [
            "中華民國113年3月12日",
            "令和6年3月12日（火）",
            "令和元年5月1日",
            "2024年3月12日 星期二",
            "臺北市，民國113年3月12日",
            "二〇二四年三月十二日",
            "12 March 2024",
        ] {
            assert!(dated(text), "{text}");
        }
        for text in [
            "令和6年3月12日理事会",
            "令和6年3月分報告書",
            "2024年3月12日会議記録",
            "2019年度第3回議事録",
            "一年の月と日",
        ] {
            assert!(!dated(text), "{text}");
        }
    }

    #[test]
    fn words_that_can_be_a_title() {
        let title = |text: &str| can_be_title(text, count(text), false, false);
        for text in [
            "Survey",
            "Boats (two of them)",
            "S U M M A R Y",
            "Order No. 7 of May 2025",
            "TECHNICAL DIRECTION (NFS 1852.242-70)(SEP 1993)",
            "«О портах»",
        ] {
            assert!(title(text), "{text}");
        }
        for text in [
            "7",
            "7 March 2025",
            "FRIDAY, SEPTEMBER 9, 2005",
            "Boats\t12",
            "Place ____",
            "a = b",
            "It was sold. Then it sank",
            "Doe, J. (2019). Boats",
            "quay@example.org",
            "example.org/boats",
            "Doe, Roe, Poe, and Low",
        ] {
            assert!(!title(text), "{text}");
        }
    }

    #[test]
    fn a_name_and_its_value() {
        for text in ["Date: 3 March", "Subject: the quay", "Tel.: none"] {
            assert!(name(text).is_some(), "{text}");
        }
        for text in [
            "Step IV: Rinse",
            "Part B: Boats",
            "Program: 1003 Roads",
            "Results:",
            "Boats",
        ] {
            assert_eq!(name(text), None, "{text}");
        }
        assert!(person("Ann B. Doe") && person("JOHN A. ROE") && !person("Pumps And Boats"));
        assert!(section("§ 2") && section("§12a.") && !section("§ 2 Scope") && !section("2"));
    }
}
