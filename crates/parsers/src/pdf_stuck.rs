//! Running lines inside a paragraph.
//!
//! A page number stands right below the last line of a column, or a running
//! foot between the ends of two columns, and the text of the page can be read
//! with it: "a school that could be situated 400 either in a town". The words
//! alone do not show that, since a sentence can have a number too. The place
//! does: the runs of the paragraph are known one by one, and those of the line
//! stand in its box.
use super::{
    Furniture, Line, MIN_LETTERS, NOT_LARGER, Shown, cjk, coded, fenced, holds, letters, squeeze,
};
use doctwill_pdf::geometry::Rect;

/// The most pieces of running lines that one paragraph can lose.
const MAX_PARTS: usize = 64;

/// Whether bold and italic type go on, after the stars of a text.
fn styles(signs: &[(usize, char)], mut on: (bool, bool)) -> (bool, bool) {
    let mut at = 0;
    while at < signs.len() {
        let stars = signs[at..].iter().take_while(|s| s.1 == '*').count();
        let blank = |i: Option<usize>| {
            i.and_then(|i| signs.get(i))
                .is_none_or(|s| s.1.is_whitespace())
        };
        // A star between blanks is a sign of its own.
        if stars > 0 && !(blank(at.checked_sub(1)) && blank(Some(at + stars))) {
            on.0 ^= stars >= 2;
            on.1 ^= stars % 2 == 1;
        }
        at += stars.max(1);
    }
    on
}

/// The stars that begin or end these styles.
fn stars((bold, italic): (bool, bool)) -> &'static str {
    match (bold, italic) {
        (true, true) => "***",
        (true, false) => "**",
        (false, true) => "*",
        (false, false) => "",
    }
}

/// Whether a sign without a letter is one of the page.
fn marks(c: &char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace() && *c != '*'
}

/// Whether two signs side by side are of one word or number: "FY2" and "3", or
/// "invest" and "ment", but not "Losses" and "4" or "for" and "Page".
fn one_word(a: char, b: char) -> bool {
    let word = a.is_alphabetic() && b.is_alphabetic() && !cjk(a) && !cjk(b);
    word && (a.is_uppercase() || !b.is_uppercase()) || a.is_numeric() && b.is_numeric()
}

impl Line {
    /// The signs right before and right behind some words of the line, if it
    /// has them.
    fn around(&self, part: &str) -> Option<(Vec<char>, Vec<char>)> {
        let own = Letters::of(&self.text, squeeze);
        let signs = |from: usize, to: usize| {
            let signs = own.signs[from..to].iter().map(|s| s.1);
            signs.filter(marks).collect()
        };
        self.key.match_indices(part).find_map(|(from, _)| {
            let (first, last) = own.span(from, from + part.len())?;
            let (before, after) = own.free(from, from + part.len(), self.key.len());
            let whole = own.whole(first, last) && before <= first && last <= after;
            whole.then(|| (signs(before, first), signs(last, after)))
        })
    }
}

/// The signs of a paragraph that the page shows, and what they spell.
struct Letters<'t> {
    text: &'t str,
    shown: Shown<'t>,
    /// Where each sign stands in the text.
    signs: Vec<(usize, char)>,
    /// How many bytes of the key the signs spell up to each of them.
    ends: Vec<usize>,
}

impl<'t> Letters<'t> {
    fn of(text: &'t str, key: fn(&str) -> String) -> Self {
        let shown = Shown::of(text);
        let signs: Vec<(usize, char)> = shown.signs().collect();
        // An accent has a key only where it stands alone.
        let spells = |c: char| match c.is_ascii() {
            true => usize::from(c.is_ascii_alphanumeric()),
            false => key(&String::from_iter(['a', c])).len() - 1,
        };
        let mut at = 0;
        let ends = signs.iter().map(|&(_, c)| {
            at += spells(c);
            at
        });
        Self {
            ends: ends.collect(),
            text,
            shown,
            signs,
        }
    }

    /// How many bytes of the key the first `n` signs spell.
    fn spelled(&self, n: usize) -> usize {
        n.checked_sub(1).map_or(0, |last| self.ends[last])
    }

    /// The fewest signs that spell `n` bytes of the key.
    fn upto(&self, n: usize) -> usize {
        match n {
            0 => 0,
            _ => (self.ends.partition_point(|&end| end < n) + 1).min(self.signs.len()),
        }
    }

    /// The signs that spell the bytes `from..to` of the key, from the first
    /// letter to the last.
    fn span(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let (first, last) = (self.upto(from + 1).checked_sub(1)?, self.upto(to));
        (self.spelled(first) == from && self.spelled(last) == to).then_some((first, last))
    }

    /// Between which signs these letters stand: behind the last letter before
    /// them, and before the next one, of a key with `all` bytes.
    fn free(&self, from: usize, to: usize, all: usize) -> (usize, usize) {
        let after = match to < all {
            true => self.upto(to + 1) - 1,
            false => self.signs.len(),
        };
        (self.upto(from), after)
    }

    /// Whether these signs are whole words and numbers, unlike the 3 of "FY23"
    /// and the 2 of "CO2e".
    fn whole(&self, first: usize, last: usize) -> bool {
        let sign = |i: Option<usize>| Some(self.signs.get(i?)?.1);
        let [a, b] = [first.checked_sub(1), Some(first)].map(sign);
        let [c, d] = [last.checked_sub(1), Some(last)].map(sign);
        let one = |a: Option<char>, b| a.zip(b).is_some_and(|(a, b)| one_word(a, b));
        let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let number = b.is_some_and(char::is_numeric) && c.is_some_and(char::is_numeric);
        !one(a, b) && !one(c, d) && !(number && letter(a) && letter(d))
    }

    /// Where these signs begin in the text.
    fn place(&self, sign: usize) -> usize {
        self.signs.get(sign).map_or(self.text.len(), |s| s.0)
    }

    /// The signs `first..last` with those around them that the line has there
    /// too, as "- 5 -" and "| 5". Others belong to the text, which can end with
    /// a comma or with dots. A number that touches one is of the text, as "2."
    /// before an item and "10%".
    fn signed(
        &self,
        (before, after): (usize, usize),
        (mut first, mut last): (usize, usize),
        (line, several): (&Line, bool),
    ) -> Option<(usize, usize)> {
        let there = |i: &usize| marks(&self.signs[*i].1);
        let part = squeeze(&self.shows(first, last));
        // A few letters, or one number of a scale, are not the line. The foot
        // of a sheet with two pages has two numbers.
        let number = !part.chars().any(char::is_alphabetic);
        let numbers = line.text.split(|c: char| !c.is_numeric());
        let few = match number {
            true => {
                let scale = numbers.filter(|n| !n.is_empty()).count() > 2;
                scale && letters(&line.key) < MIN_LETTERS
            }
            false => part.chars().count() < MIN_LETTERS,
        };
        if part.is_empty() || few && part != line.key {
            return None;
        }
        // No blank parts a word from the one that is printed over it.
        if (number || line.under.is_none()) && !self.whole(first, last) {
            return None;
        }
        // The runs of the line can come in another order.
        let around = line.around(&part);
        let (left, right) = around.or_else(|| several.then(Default::default))?;
        for &c in left.iter().rev() {
            match (before..first).rev().find(there) {
                Some(i) if self.signs[i].1 == c => first = i,
                _ => break,
            }
        }
        for &c in &right {
            match (last..after).find(there) {
                Some(i) if self.signs[i].1 == c => last = i + 1,
                _ => break,
            }
        }
        let shows = |i: Option<usize>, signs: &str| {
            let sign = i.and_then(|i| self.signs.get(i));
            sign.is_some_and(|s| signs.contains(s.1))
        };
        let near = [(before..first).rev().find(there), (last..after).find(there)];
        let own = shows(first.checked_sub(1), "+(")
            || shows(near[0], "§$€£#№")
            || shows(Some(last), ".,:;)")
            || shows(near[1], "%‰°");
        (!number || !own).then_some((first, last))
    }

    fn shows(&self, from: usize, to: usize) -> String {
        self.signs[from..to].iter().map(|s| s.1).collect()
    }

    /// The signs that leave with the letters `from..to` of the key, where these
    /// begin and end with a word or a run: the stars around them, and what
    /// makes an item of a line that has no other words.
    fn cut(
        &self,
        (from, to): (usize, usize),
        all: usize,
        line: (&Line, bool),
    ) -> Option<(usize, usize)> {
        let (first, last) = self.span(from, to)?;
        let (before, after) = self.free(from, to, all);
        if before > first || last > after {
            return None;
        }
        let (first, last) = self.signed((before, after), (first, last), line)?;
        let star = |i: &usize| self.signs[*i].1 == '*';
        let opens = |i: &usize| {
            let at = self.signs[*i].0;
            star(i) || self.shown.links.iter().any(|(link, _)| link.start == at)
        };
        let begin = first - (before..first).rev().take_while(opens).count();
        let end = last + (last..after).take_while(star).count();
        let blank = |i: &usize| matches!(self.signs[*i].1, ' ' | '\t');
        let stop = end + (end..after).take_while(blank).count();
        if self.signs.get(stop).is_none_or(|s| s.1 == '\n') {
            if let Some(line) = (before..first).rev().find(|&i| self.signs[i].1 == '\n') {
                return Some((line, end));
            }
            if from == 0 && stop < self.signs.len() {
                return Some((0, stop + 1));
            }
        }
        Some((begin, end))
    }
}

impl Furniture {
    /// Whether a run stands in a line of furniture.
    pub fn stands(&self, run: &Rect) -> bool {
        self.lines.iter().any(|line| holds(&line.rect, run))
    }

    /// Cut the lines of furniture out of a paragraph that says more than them.
    /// `printed` are its runs from its start on: the letters of each, spelled
    /// by `key`, its place and its size. Gives the rest, and where it stands.
    pub fn cut_out(
        &mut self,
        text: &str,
        printed: &[(&str, Rect, f32)],
        key: fn(&str) -> String,
    ) -> Option<(String, Option<Rect>)> {
        if let Some(lines) = coded(text) {
            let (rest, at) = self.cut_out(lines, printed, key)?;
            return Some((fenced(rest), at));
        }
        // The text can be printed over a line.
        let keys: Vec<String> = self.lines.iter().map(|l| key(&l.text)).collect();
        let find = |parts: bool| -> Vec<Option<usize>> {
            let line = |(letters, r, size): &(&str, Rect, f32)| {
                let mut lines = self.lines.iter().zip(&keys);
                lines.position(|(line, key)| {
                    let own = line.under.is_none_or(|own| (own - size).abs() <= 0.25);
                    own && (parts || !line.part) && holds(&line.rect, r) && key.contains(letters)
                })
            };
            printed.iter().map(line).collect()
        };
        // A part of a line leaves only if nothing but such parts and lines stand in the paragraph.
        let lines = find(true);
        let lines = match lines.iter().all(Option::is_some) {
            true => lines,
            false => find(false),
        };
        if lines.iter().all(Option::is_none) || text.trim_start().starts_with(['|', '<']) {
            return None;
        }
        let letters = Letters::of(text, key);
        let all = key(&letters.shows(0, letters.signs.len()));
        let known: String = printed.iter().map(|(letters, ..)| *letters).collect();
        if !all.starts_with(&known) || lines.iter().all(Option::is_some) && all == known {
            return None;
        }
        if letters.spelled(letters.signs.len()) != all.len() {
            return None;
        }
        // The runs of each line, one behind the other.
        let mut parts: Vec<(usize, usize, usize, bool)> = Vec::new();
        let mut at = 0;
        for ((run, ..), line) in printed.iter().zip(&lines) {
            let end = at + run.len();
            if let Some(line) = *line {
                match parts.last_mut().filter(|p| p.0 == line && p.2 == at) {
                    Some(part) => (part.2, part.3) = (end, true),
                    None => parts.push((line, at, end, false)),
                }
            }
            at = end;
        }
        if parts.len() > MAX_PARTS {
            return None;
        }
        // Lines without a word of the text between them leave in one piece.
        let mut cuts: Vec<(usize, usize)> = Vec::new();
        let mut gone = Vec::new();
        for (i, from, to, several) in parts {
            let line = (&self.lines[i], several);
            let Some((begin, end)) = letters.cut((from, to), all.len(), line) else {
                continue;
            };
            let begin = cuts.last().map_or(begin, |cut| begin.max(cut.1));
            let (start, stop) = (letters.place(begin), letters.place(end));
            let inside = |at: usize| letters.shown.within(at).0;
            // A link can be the only address of a letterhead.
            let tied = || text[start..stop].contains("](") && !self.lines[i].repeated;
            if start >= stop || inside(start) || inside(stop) || tied() {
                continue;
            }
            let blank = |cut: &&mut (usize, usize)| letters.shows(cut.1, begin).trim().is_empty();
            match cuts.last_mut().filter(blank) {
                Some(cut) => cut.1 = end,
                None => cuts.push((begin, end)),
            }
            gone.push((from, to));
            let line = &mut self.lines[i];
            line.used |= line.key.len() == to - from;
            let header = line.header;
            self.keep(header, &text[start..stop]);
        }
        if gone.is_empty() {
            return None;
        }
        let mut out = String::new();
        let mut done = 0;
        for (begin, end) in cuts {
            let on = styles(&letters.signs[..begin], (false, false));
            let off = styles(&letters.signs[begin..end], on);
            out.push_str(&text[done..letters.place(begin)]);
            out.truncate(out.trim_end_matches(' ').len());
            out.push_str(stars((on.0 && !off.0, on.1 && !off.1)));
            let rest = &text[letters.place(end)..];
            let mut next = rest.trim_start_matches(' ');
            if out.is_empty() || out.ends_with('\n') {
                next = next.trim_start();
            } else if !next.starts_with('\n') {
                out.push(' ');
            }
            out.push_str(stars((off.0 && !on.0, off.1 && !on.1)));
            done = text.len() - next.len();
        }
        out.push_str(&text[done..]);
        let mut at = 0;
        let (leave, stay): (Vec<_>, Vec<_>) = printed.iter().partition(|(run, ..)| {
            at += run.len();
            gone.iter().any(|&(from, to)| from < at && at <= to)
        });
        let size = |runs: &[&(&str, Rect, f32)]| runs.iter().map(|r| r.2).fold(0., f32::max);
        let mut rest = out.trim();
        // The large words that made it a heading are not its own.
        if size(&stay) * NOT_LARGER < size(&leave) {
            let title = rest.trim_start_matches('#');
            if title.starts_with(' ') {
                rest = title.trim_start();
            }
        }
        let rect = stay.iter().map(|r| r.1).reduce(|a, b| a.union(&b));
        Some((rest.to_owned(), rect))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What stays of a paragraph and what leaves, on a page with these running
    /// lines. Each run tells which of them it stands in.
    fn cut(
        lines: &[&str],
        text: &str,
        runs: &[(&str, Option<usize>)],
    ) -> Option<(String, Vec<String>)> {
        let mut page = Furniture::default();
        for (i, words) in lines.iter().enumerate() {
            page.lines.push(Line {
                rect: Rect::new(0., 30. - 15. * i as f32, 600., 12.),
                text: (*words).to_owned(),
                key: squeeze(words),
                header: false,
                repeated: true,
                used: false,
                under: None,
                sure: false,
                doubt: false,
                opening: false,
                parts: Vec::new(),
                first: None,
                part: false,
            });
        }
        let keys: Vec<String> = runs.iter().map(|run| squeeze(run.0)).collect();
        let place = |(i, line): (usize, Option<usize>)| {
            let y = line.map_or(300., |line| 30. - 15. * line as f32);
            Rect::new(20. * i as f32, y, 20., 10.)
        };
        let size = |words: &str| if words.starts_with("Large") { 16. } else { 10. };
        let printed: Vec<_> = (runs.iter().zip(&keys).enumerate())
            .map(|(i, (run, key))| (key.as_str(), place((i, run.1)), size(run.0)))
            .collect();
        let (rest, _) = page.cut_out(text, &printed, squeeze)?;
        Some((rest, page.taken.into_iter().map(|line| line.1).collect()))
    }

    #[test]
    fn a_running_line_leaves_the_sentence_that_holds_it() {
        let rest = |lines: &[&str], text: &str, runs: &[(&str, Option<usize>)]| {
            let (rest, gone) = cut(lines, text, runs).unwrap();
            format!("{rest} / {}", gone.join(" / "))
        };
        let foot = Some(0);
        // Between the words, at their end and right behind them.
        let runs = [("could stand", None), ("400", foot), ("in a town", None)];
        let said = rest(&["Read online 400"], "could stand 400 in a town", &runs);
        assert_eq!(said, "could stand in a town / 400");
        let runs = [("Gains and", None), ("Losses", None), ("4", foot)];
        assert_eq!(
            rest(&["4"], "Gains and Losses4", &runs),
            "Gains and Losses / 4"
        );
        // The signs of the line leave, those of the text stay.
        let runs = [("more steps", None), ("1", foot)];
        assert_eq!(
            rest(&["| 1"], "more steps, | 1", &runs),
            "more steps, / | 1"
        );
        let runs = [("the end", None), ("Page 3/9", foot)];
        assert_eq!(
            rest(&["Page 3/9"], "the end - Page 3/9", &runs),
            "the end - / Page 3/9"
        );
        // Bold and italic type go on where they did.
        let runs = [("so he said", None), ("12", foot), ("and went", None)];
        let said = rest(&["12"], "*so he said **12** and went* on", &runs);
        assert_eq!(said, "*so he said and went* on / 12");
        let said = rest(&["12"], "**so he said 12** and went", &runs);
        assert_eq!(said, "**so he said** and went / 12");
        let runs = [
            ("Taken from x.org", foot),
            ("by a guest", Some(1)),
            ("The text", None),
        ];
        let lines = ["Taken from x.org", "by a guest"];
        let said = rest(&lines, "***Taken from x.org by a guest*** The text", &runs);
        assert_eq!(said, "The text / Taken from x.org / by a guest");
        let said = rest(
            &lines,
            "***Taken from [x.org](http://x.org/) by a guest*** The text",
            &runs,
        );
        assert_eq!(said, "The text / Taken from x.org / by a guest");
        // The last line of a list, and a heading with a number behind it.
        let runs = [("one", None), ("two", None), ("5", foot)];
        assert_eq!(
            rest(&["- 5 -"], "- one\n- two\n- 5 -", &runs),
            "- one\n- two / - 5 -"
        );
        let runs = [("Royalties", None), ("8", foot)];
        assert_eq!(rest(&["8"], "### Royalties 8", &runs), "### Royalties / 8");
        let runs = [("Large words", foot), ("of the text", None)];
        let said = rest(&["Large words"], "# Large words of the text", &runs);
        assert_eq!(said, "of the text / Large words");
    }

    #[test]
    fn a_number_of_the_text_stays_though_the_page_has_it_too() {
        let foot = Some(0);
        for (text, runs) in [
            ("2. Summary", [("2", foot), ("Summary", None)]),
            ("+10% in 2019", [("10", foot), ("in 2019", None)]),
            ("§ 7 The board", [("7", foot), ("The board", None)]),
        ] {
            let line = squeeze(runs[0].0);
            assert_eq!(cut(&[&line], text, &runs), None);
        }
        // A part of a word or a number is not the line, a word right beside one is.
        let runs = [("by FY2", None), ("3", foot), ("E at last", None)];
        assert_eq!(cut(&["3"], "by FY23E at last", &runs), None);
        let runs = [("other", None), ("investment", foot), ("s", None)];
        assert_eq!(cut(&["investment"], "other investments", &runs), None);
        let runs = [("sign up for", None), ("Page 3", foot)];
        assert!(cut(&["Page 3"], "sign up forPage 3", &runs).is_some());
        // One letter of a line is not the line, nor is one number of a scale.
        let runs = [("D", foot), ("Rosset", None)];
        assert_eq!(cut(&["Garden of roses"], "D. Rosset", &runs), None);
        let runs = [("Pin of the plug", None), ("28", foot)];
        assert!(cut(&["28  29"], "Pin of the plug 28", &runs).is_some());
        let runs = [("Pin of the plug", None), ("3", foot)];
        assert_eq!(cut(&["5 4 3 2 1"], "Pin of the plug 3", &runs), None);
    }
}
