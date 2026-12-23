//! Whether the shapes at the place of a text are its letters.
//!
//! A row of boxes has a shape at the place of each letter too, and so have the
//! bars of a chart and the letters of another sentence. But only where a text
//! is drawn itself, its e has the same shape each time, and its a another one.
//! So the texts of a page are read like a cipher. Most places of a shape tell
//! which letter it stands for. Then each text is laid along the shapes at its
//! place, and twice as much must speak for it as against it.
use super::traced::{middle, nearest, ASIDE};
use smallvec::SmallVec;
use std::collections::HashMap;
use std::ops::Range;

/// How far the points of two shapes that are the same lie apart on average, in
/// parts of the longer side of a shape.
const NEAR: f32 = 0.08;
/// The longer side of a shape in the units of its points.
const SIDE: f32 = 200.0;
/// The strokes of a shape whose points are compared.
pub(super) const STROKES: usize = 6;
/// How many letters, or words, a text may begin before or after the shape at
/// the place of its first one. Few texts are as wide as what is drawn.
const STARTS: isize = 8;
const WORDS: isize = 2;
/// The gap between two words, in heights of the font.
pub(super) const GAP: f32 = 0.4;
/// Letters of a page that may be read though nothing speaks for them or against
/// them. A sentence has more.
const FEW: usize = 16;
/// A word, or a part of one, that tells something has as many letters.
const SHORT: usize = 3;
/// So many letters with their own shapes prove a line that has no other ones.
const PROVEN: usize = 8;
/// The largest table for a text and its shapes. A line of text is smaller.
const TABLE: usize = 300_000;

/// A letter of a text.
pub(super) struct Letter {
    /// The number of its glyph and of its word in the text.
    pub glyph: usize,
    pub word: usize,
    /// Its number in the alphabet, and that of the letter it may be drawn like.
    pub id: usize,
    pub like: usize,
    /// The number of the very character. A capital has another one than its small letter.
    pub own: usize,
    /// Whether it is a sign such as a full stop. Signs look alike.
    pub sign: bool,
    /// Whether it may have parts beside each other.
    pub parts: bool,
    /// Where it lies along its text, in heights of the font.
    pub place: [f32; 2],
    /// Whether something like a letter is drawn at the place of its word.
    pub drawn: bool,
    /// Whether it is read, which is not known before the end.
    pub read: bool,
}

/// A shape that is drawn along a text: where, and its number in the alphabet.
pub(super) type Drawn = ([f32; 2], usize);

/// The letters of a text without its spaces, and the shapes along it, both in
/// their order along the line.
pub(super) struct Row {
    pub letters: Vec<Letter>,
    shapes: Vec<Drawn>,
    /// The shape of each letter.
    pairs: Vec<Option<usize>>,
}

/// The letters and shapes of a page.
#[derive(Default)]
pub(super) struct Alphabet {
    ids: HashMap<String, usize>,
    /// Of each letter, whether it is a sign.
    signs: Vec<bool>,
    /// The shapes by how many strokes they have: the number and the points.
    like: HashMap<usize, Vec<(usize, Points)>>,
    shapes: usize,
}

type Points = SmallVec<[u8; 36]>;

/// What each shape of a page stands for.
struct Key {
    letters: Vec<Option<usize>>,
    /// Whether that is a sign.
    signs: Vec<bool>,
    /// Shapes that lie at many letters, none of them at a third of its places.
    mixed: Vec<bool>,
}

impl Alphabet {
    /// The number of a letter, that of the one it may be drawn like, and that of
    /// the very character. Capital and small letters often have one shape, and a
    /// text of capitals is often kept in small letters. An I is often drawn like
    /// an l or a 1, and an O like a zero.
    pub fn letter(&mut self, text: &str, sign: bool) -> [usize; 3] {
        let mut number = |text: String| {
            let new = self.ids.len();
            let id = *self.ids.entry(text).or_insert(new);
            if id == new {
                self.signs.push(sign);
            }
            id
        };
        let own = number(text.to_owned());
        let id = number(text.to_lowercase());
        let like = match text {
            "l" | "1" | "|" => number("i".to_owned()),
            "0" => number("o".to_owned()),
            _ => id,
        };
        [id, like, own]
    }

    /// The number of a shape, which is that of the first one like it. It is
    /// given by the number of its strokes and by the points of the first ones,
    /// in parts of its longer side.
    pub fn shape(
        &mut self,
        strokes: usize,
        points: impl Iterator<Item = f32>,
        may: impl Fn(usize) -> bool,
    ) -> usize {
        let points: Points = points.map(|part| (part * SIDE) as u8).collect();
        let far = |other: &Points| {
            let pairs = points.iter().zip(other);
            pairs.map(|(a, b)| u32::from(a.abs_diff(*b))).sum::<u32>()
        };
        let known = self.like.entry(strokes).or_default();
        let near = known.iter().take_while(|_| may(points.len()));
        let near = near.map(|(shape, other)| (far(other), *shape)).min();
        // A point has two of the numbers.
        let same = NEAR * SIDE * points.len() as f32 / 2.0;
        if let Some((_, shape)) = near.filter(|(far, _)| *far as f32 <= same) {
            return shape;
        }
        known.push((self.shapes, points));
        self.shapes += 1;
        self.shapes - 1
    }

    /// Note which letters of each text are read, because they are drawn with
    /// their own shapes. The texts are those of a page.
    pub fn read(&self, rows: &mut [Row], may: impl Fn(usize) -> bool) {
        let mut seen = Seen::new(self.ids.len(), self.shapes);
        for row in &mut *rows {
            row.guess(&mut seen, &may);
        }
        let mut key = self.key(rows);
        for turn in 0..2 {
            if turn > 0 {
                key = self.key(rows);
            }
            for row in &mut *rows {
                row.lay(&key, &may);
            }
        }
        if !may(1) {
            return;
        }
        let mut count = vec![[0; 2]; self.ids.len()];
        let told: Vec<_> = rows.iter().map(|row| row.told(&key, &mut count)).collect();
        let found = |row: &Row, told: &[i32]| {
            let drawn = row.letters.iter().zip(told).filter(|(l, _)| l.drawn);
            let sum = |sign: i32| -> i32 {
                let told = drawn.clone().map(|(_, told)| told * sign);
                told.filter(|told| *told > 0).sum()
            };
            match (sum(1), sum(-1)) {
                (0, 0) => Found::Nothing,
                (pro, contra) if pro > 0 && pro >= 2 * contra => Found::Own,
                _ => Found::Other,
            }
        };
        let rows = rows.iter_mut().zip(&told);
        let mut rows: Vec<_> = rows
            .map(|(row, told)| (found(row, told), row, told))
            .collect();
        let sum = |wanted: Found| -> usize {
            let rows = rows.iter().filter(|(found, ..)| *found == wanted);
            let letters = rows.flat_map(|(_, row, _)| &row.letters);
            letters
                .filter(|letter| letter.drawn && !letter.sign)
                .count()
        };
        // Texts that nothing speaks for or against are judged together. Those of
        // signs alone tell nothing.
        let unknown = sum(Found::Nothing);
        let few = unknown <= FEW || unknown * 4 <= sum(Found::Own);
        // Most letters of a Chinese page come only once. They are read, unless those
        // that come again have other shapes than their own.
        let own = sum(Found::Own) >= 2 * sum(Found::Other);
        for (found, row, told) in &mut rows {
            let known = row.known_by(&key);
            let signs = || row.letters.iter().all(|letter| letter.sign);
            let read = match found {
                Found::Nothing if !known => few || signs() || own && row.is_apart(),
                found => known || *found == Found::Own,
            };
            if read {
                row.read(told, known);
            }
        }
    }

    /// The letter that each shape stands for: the one at most of its places, if
    /// that is more than one place.
    fn key(&self, rows: &[Row]) -> Key {
        let mut said: HashMap<(usize, usize), usize> = HashMap::new();
        let mut places = vec![0; self.shapes];
        for row in rows {
            for (letter, pair) in row.letters.iter().zip(&row.pairs) {
                if let Some(pair) = pair.filter(|_| letter.drawn) {
                    let shape = row.shapes[pair].1;
                    *said.entry((shape, letter.like)).or_default() += 1;
                    places[shape] += 1;
                }
            }
        }
        let mut letters = vec![None; self.shapes];
        let mut signs = vec![false; self.shapes];
        let mut mixed = vec![true; self.shapes];
        for ((shape, letter), count) in said {
            if count > 1 && count * 2 > places[shape] {
                letters[shape] = Some(letter);
                signs[shape] = self.signs[letter];
            }
            mixed[shape] &= count * 3 < places[shape];
        }
        Key {
            letters,
            signs,
            mixed,
        }
    }
}

/// What the shapes say of a text: nothing, that they are its own letters, or
/// that they are others.
#[derive(Clone, Copy, PartialEq)]
enum Found {
    Nothing,
    Own,
    Other,
}

/// What was seen last at each letter and at each shape, and in which turn.
struct Seen {
    letters: Vec<(usize, usize)>,
    shapes: Vec<(usize, usize)>,
    turn: usize,
}

impl Seen {
    fn new(letters: usize, shapes: usize) -> Self {
        Self {
            letters: vec![(0, 0); letters],
            shapes: vec![(0, 0); shapes],
            turn: 0,
        }
    }
}

/// What a letter at a shape is worth for a way to lay a text along its shapes: a
/// shape that stands for it, one that stands for another letter, and one that
/// nobody knows.
fn worth(letter: &Letter, known: Option<usize>) -> i32 {
    match known {
        Some(id) if id == letter.like => 2,
        Some(_) => -2,
        None => -1,
    }
}

/// The same for a letter without a shape, and for a shape without a letter.
const PASSED: i32 = -2;

impl Row {
    pub fn new(letters: Vec<Letter>, shapes: Vec<Drawn>) -> Self {
        let pairs = vec![None; letters.len()];
        Self {
            letters,
            shapes,
            pairs,
        }
    }

    /// The shape whose middle is nearest to a place.
    fn nearest(&self, at: f32, among: Range<usize>) -> usize {
        among.start + nearest(&self.shapes[among], at, |shape| middle(shape.0))
    }

    /// Pair each letter with a shape without knowing any: by place, in their
    /// order, or word by word. The way that gives the same letters the same
    /// shapes is the best one.
    fn guess(&mut self, seen: &mut Seen, may: &impl Fn(usize) -> bool) {
        let (count, shapes) = (self.letters.len(), self.shapes.len());
        if count == 0 || shapes == 0 {
            return;
        }
        let by_place = self.letters.iter().map(|letter| {
            let at = middle(letter.place);
            let shape = self.nearest(at, 0..shapes);
            let reach = (letter.place[1] - letter.place[0]) / 2.0 + ASIDE;
            ((middle(self.shapes[shape].0) - at).abs() <= reach).then_some(shape)
        });
        let by_place = by_place.collect();
        let mut best = (isize::MIN, 0);
        if self.better(by_place, &mut best, seen, may) {
            return;
        }
        let first = self.nearest(middle(self.letters[0].place), 0..shapes) as isize;
        let last = self.nearest(middle(self.letters[count - 1].place), 0..shapes) as isize;
        for start in [first, last + 1 - count as isize] {
            for by in -STARTS..=STARTS {
                let shape = |i: usize| usize::try_from(i as isize + start + by).ok();
                let pairs = (0..count).map(|i| shape(i).filter(|shape| *shape < shapes));
                let pairs = pairs.collect();
                if self.better(pairs, &mut best, seen, may) {
                    return;
                }
            }
        }
        let (words, groups) = (self.words(), self.groups());
        for by in -WORDS..=WORDS {
            let mut pairs = vec![None; count];
            for (i, word) in words.iter().enumerate() {
                let group = usize::try_from(i as isize + by).ok();
                if let Some(group) = group.and_then(|group| groups.get(group)) {
                    self.word(word, group, &mut pairs);
                }
            }
            if self.better(pairs, &mut best, seen, may) {
                return;
            }
        }
    }

    /// Pair the letters of a word with a group of shapes: in their order, or
    /// by their places within the word where a letter fell into parts.
    fn word(&self, word: &Range<usize>, group: &Range<usize>, pairs: &mut [Option<usize>]) {
        if word.len() == group.len() {
            for (letter, shape) in word.clone().zip(group.clone()) {
                pairs[letter] = Some(shape);
            }
            return;
        }
        let from = self.letters[word.start].place[0];
        let long = self.letters[word.end - 1].place[1] - from;
        let to = self.shapes[group.start].0[0];
        let wide = self.shapes[group.end - 1].0[1] - to;
        for letter in word.clone() {
            let part = (middle(self.letters[letter].place) - from) / long.max(1e-3);
            pairs[letter] = Some(self.nearest(to + part * wide, group.clone()));
        }
    }

    /// Keep pairs that are better than the best ones so far: more letters that
    /// come again with the same shape, fewer shapes that come again at another
    /// letter, then more pairs. Gives whether no others can be better.
    fn better(
        &mut self,
        pairs: Vec<Option<usize>>,
        best: &mut (isize, usize),
        seen: &mut Seen,
        may: &impl Fn(usize) -> bool,
    ) -> bool {
        if !may(4 * pairs.len()) {
            return true;
        }
        seen.turn += 1;
        let turn = seen.turn;
        let (mut worth, mut paired, mut wrong) = (0, 0, 0);
        for (letter, pair) in self.letters.iter().zip(&pairs) {
            let Some(pair) = pair else {
                continue;
            };
            paired += 1;
            let shape = self.shapes[*pair].1;
            let last = std::mem::replace(&mut seen.letters[letter.id], (turn, shape));
            let same = last == (turn, shape);
            worth += isize::from(same);
            wrong += usize::from(last.0 == turn && !same);
            let last = std::mem::replace(&mut seen.shapes[shape], (turn, letter.id));
            let other = last.0 == turn && last.1 != letter.id;
            worth -= isize::from(other);
            wrong += usize::from(other);
        }
        if (worth, paired) > *best {
            *best = (worth, paired);
            self.pairs = pairs;
        }
        wrong == 0 && paired == self.letters.len()
    }

    /// The letters of each word.
    fn words(&self) -> Vec<Range<usize>> {
        let mut at = 0;
        let words = self.letters.chunk_by(|a, b| a.word == b.word).map(|word| {
            at += word.len();
            at - word.len()..at
        });
        words.collect()
    }

    /// The shapes between two gaps.
    fn groups(&self) -> Vec<Range<usize>> {
        let mut groups: Vec<Range<usize>> = Vec::new();
        let mut end = f32::MIN;
        for (i, (place, _)) in self.shapes.iter().enumerate() {
            match groups.last_mut().filter(|_| place[0] - end <= GAP) {
                Some(group) => group.end = i + 1,
                None => groups.push(i..i + 1),
            }
            end = end.max(place[1]);
        }
        groups
    }

    /// How well the text lies along its shapes with the pairs that it has.
    fn sum(&self, known: &[Option<usize>]) -> i32 {
        let (mut sum, mut next) = (0, None);
        for (letter, pair) in self.letters.iter().zip(&self.pairs) {
            let pair = pair.filter(|pair| next.is_none_or(|next| next <= *pair));
            sum += pair.map_or(PASSED, |pair| {
                let passed = pair - next.unwrap_or(pair);
                worth(letter, known[pair]) + PASSED * passed as i32
            });
            next = pair.map(|pair| pair + 1).or(next);
        }
        sum
    }

    /// Lay the text along its shapes, which may begin before it and go on after
    /// it, if that is better than the pairs that it has.
    fn lay(&mut self, key: &Key, may: &impl Fn(usize) -> bool) {
        const PAIR: u8 = 0;
        const LETTER: u8 = 1;
        const SHAPE: u8 = 2;
        let wide = self.shapes.len() + 1;
        let table = (self.letters.len() + 1) * wide;
        let fine = |i: usize| self.known(i, key) == Some(self.letters[i].like);
        let done = (0..self.letters.len()).all(fine);
        if done || table > TABLE || !may(table) {
            return;
        }
        let known = self.shapes.iter().map(|(_, shape)| key.letters[*shape]);
        let known: Vec<_> = known.collect();
        // The best way to each place: whether it comes there with a pair, or
        // without a shape or a letter.
        let mut steps = vec![LETTER; table];
        let mut last = vec![0_i32; wide];
        let mut next = vec![0_i32; wide];
        for (i, letter) in self.letters.iter().enumerate() {
            next[0] = last[0] + PASSED;
            let steps = &mut steps[(i + 1) * wide..][..wide];
            for k in 1..wide {
                let pair = last[k - 1] + worth(letter, known[k - 1]);
                let (letter, shape) = (last[k] + PASSED, next[k - 1] + PASSED);
                (next[k], steps[k]) = match () {
                    () if pair >= letter && pair >= shape => (pair, PAIR),
                    () if letter >= shape => (letter, LETTER),
                    () => (shape, SHAPE),
                };
            }
            std::mem::swap(&mut last, &mut next);
        }
        let best = last.iter().copied().max().unwrap_or(i32::MIN);
        if best <= self.sum(&known) {
            return;
        }
        let mut k = last.iter().position(|sum| *sum == best).unwrap_or(0);
        let mut i = self.letters.len();
        self.pairs.fill(None);
        while i > 0 {
            match steps[i * wide + k] {
                PAIR => {
                    (i, k) = (i - 1, k - 1);
                    self.pairs[i] = Some(k);
                }
                LETTER => i -= 1,
                _ => k -= 1,
            }
        }
    }

    /// What the shape of a letter stands for.
    fn known(&self, letter: usize, key: &Key) -> Option<usize> {
        key.letters[self.shapes[self.pairs[letter]?].1]
    }

    /// What the shape of each letter tells: more than nothing if it stands for
    /// the letter, less if it stands for another one. So does a letter that
    /// comes again in the text without a shape of its own. Half as much tells a
    /// shape that stands for a sign, or lies at many letters, and a letter that
    /// comes again as a capital only: some of them look like the small ones.
    /// `count` holds nothing before and after.
    fn told(&self, key: &Key, count: &mut [[usize; 2]]) -> Vec<i32> {
        let drawn = || self.letters.iter().filter(|letter| letter.drawn);
        for letter in drawn() {
            count[letter.own][0] += 1;
            count[letter.id][1] += 1;
        }
        let told = self.letters.iter().enumerate().map(|(i, letter)| {
            let shape = self.pairs[i].map(|pair| self.shapes[pair].1);
            match self.known(i, key) {
                _ if letter.sign => 0,
                Some(id) if id == letter.like => 2,
                Some(_) if shape.is_some_and(|shape| key.signs[shape]) => -1,
                Some(_) => -2,
                None if count[letter.own][0] > 1 => -2,
                None if count[letter.id][1] > 1 => -1,
                None => -i32::from(shape.is_some_and(|shape| key.mixed[shape])),
            }
        });
        let told = told.collect();
        for letter in drawn() {
            (count[letter.own], count[letter.id]) = ([0; 2], [0; 2]);
        }
        told
    }

    /// Whether the text is of a script with so many letters that few come again, and
    /// each of them has a shape of its own. Boxes and bars look like each other.
    fn is_apart(&self) -> bool {
        let letters = self.letters.iter().zip(&self.pairs);
        let letters: Vec<_> = letters
            .filter(|(letter, _)| letter.drawn && !letter.sign)
            .collect();
        let many = letters.iter().filter(|(letter, _)| letter.parts).count();
        let mut shapes: Vec<_> = letters
            .iter()
            .filter_map(|(_, pair)| pair.map(|pair| self.shapes[pair].1))
            .collect();
        shapes.sort_unstable();
        shapes.dedup();
        let near = self.shapes.len().abs_diff(self.letters.len()) * 4 <= self.letters.len();
        many * 2 > letters.len() && shapes.len() == letters.len() && near
    }

    /// Whether three of four letters lie at shapes that stand for them. Then the
    /// text is drawn, even if not quite at its place.
    fn known_by(&self, key: &Key) -> bool {
        let letters = self.letters.iter().enumerate();
        let (mut count, mut right) = (0, 0);
        for (i, letter) in letters.filter(|(_, letter)| !letter.sign) {
            count += 1;
            right += usize::from(self.known(i, key) == Some(letter.like));
        }
        right > 0 && right * 4 >= count * 3
    }

    /// Note which letters are read, of a text that is drawn. A word that was
    /// added has no shapes between those of the words beside it, or others than
    /// its own.
    fn read(&mut self, told: &[i32], known: bool) {
        // Up to each letter, and from there on: the first shape after that of the
        // last letter that has one, and the shape of the next one that has.
        let count = self.letters.len();
        let mut from = vec![0; count + 1];
        let mut to = vec![self.shapes.len(); count + 1];
        for (i, pair) in self.pairs.iter().enumerate() {
            from[i + 1] = pair.map_or(from[i], |pair| pair + 1);
        }
        for (i, pair) in self.pairs.iter().enumerate().rev() {
            to[i] = pair.unwrap_or(to[i + 1]);
        }
        let shapes = |part: Range<usize>| to[part.end].saturating_sub(from[part.start]);
        // Where many letters have their own shapes and none has another one, a capital
        // that looks otherwise than its small letter says nothing.
        let proven = told.iter().filter(|told| **told == 2).count();
        let sure = proven >= PROVEN && !told.contains(&-2);
        for word in self.words() {
            let long = word.len();
            let told = &told[word.clone()];
            let own = told.iter().sum::<i32>() * 2 >= -(long as i32) || long < SHORT;
            let own = own || sure;
            if !own || shapes(word.clone()) * 4 < long {
                continue;
            }
            let mut at = word.start;
            while at < word.end {
                // Letters in a row without a shape were added too.
                let none = self.pairs[at..word.end].iter();
                let none = none.take_while(|pair| pair.is_none()).count();
                let next = at + none.max(1);
                let there = none < SHORT || shapes(at..next) * 4 >= none;
                for letter in self.letters[at..next].iter_mut().filter(|_| there) {
                    letter.read = known || letter.drawn;
                }
                at = next;
            }
        }
    }
}
