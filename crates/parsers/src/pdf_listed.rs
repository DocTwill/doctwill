//! The items of the lists on a PDF page, for the readings that write its lines again.
//!
//! The first view of a page looks at the lines around a dash or the letter "o" to tell whether it is the
//! sign of an item. Where that view tore or mixed up words, the lines come from the runs or the glyphs of
//! the page, and these hold the bare signs.
use super::{
    clean_key,
    compose::{displayed, marker},
};
use crate::pdf_evidence::right_to_left;
use doctwill_pdf::{
    geometry::Rect,
    pipeline::converters::{adorned, list_sign, may_mark, tick_box},
};

/// The first letters of each item, in the order of the alphabet, and how the first view shows it.
#[derive(Debug, Default)]
pub(super) struct Listed(Vec<(String, Shown)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Shown {
    /// The blanks before the item.
    pub indent: usize,
    /// Whether its sign says something, as the box before an answer does, and stays.
    pub sign: bool,
}

impl Listed {
    pub fn of(view: &str) -> Self {
        let mut code = false;
        let mut items = Vec::new();
        for line in view.lines() {
            let text = line.trim_start_matches(' ');
            code ^= text.starts_with("```");
            let words = text.strip_prefix("- ");
            let number = || text.split(' ').next().is_some_and(marker);
            if code || words.is_none() && !number() {
                continue;
            }
            let shown = Shown {
                indent: line.len() - text.len(),
                sign: words.is_some_and(|w| w.trim_start_matches('*').starts_with(list_sign)),
            };
            items.push((Self::key(words.unwrap_or(text)), shown));
        }
        items.sort();
        Self(items)
    }

    /// The letters that tell an item from others.
    fn key(text: &str) -> String {
        clean_key(&displayed(text)).chars().take(24).collect()
    }

    /// The item that begins with these words.
    pub fn find(&self, words: &str) -> Option<Shown> {
        if self.0.is_empty() || !words.contains(char::is_alphabetic) {
            return None;
        }
        let key = Self::key(words);
        let at = self.0.partition_point(|(item, _)| *item < key);
        let (item, shown) = self.0.get(at)?;
        item.starts_with(&key).then_some(*shown)
    }

    /// Lines with their bare signs, written as items: those that the first view knows, and those that
    /// begin with a sign that no sentence begins with.
    pub fn mark(&self, text: &str) -> Option<String> {
        let mut out = String::with_capacity(text.len() + 64);
        let (mut code, mut parted, mut changed) = (false, true, false);
        // Where the words of the item before start.
        let mut inside = 0;
        for line in text.split_inclusive('\n') {
            let bare = line.trim_start_matches(' ');
            let fence = bare.starts_with("```");
            code ^= fence;
            let item = (!code && !fence).then(|| self.item(bare)).flatten();
            if let Some((shown, words)) = item {
                let indent = shown.indent.min(inside);
                out.extend([&" ".repeat(indent), "- ", words]);
                inside = indent + 2;
                changed = true;
            } else {
                out.push_str(line);
                let sign = bare.split([' ', '\n']).next().unwrap_or("");
                if !code && (sign == "-" || marker(sign)) {
                    inside = line.len() - bare.len() + sign.len() + 1;
                } else if parted && !bare.trim().is_empty() {
                    inside = 0;
                }
            }
            parted = bare.trim().is_empty();
        }
        changed.then_some(out)
    }

    /// The words of a line that begins with the bare sign of an item. A sign that says something stays
    /// before them.
    fn item<'a>(&self, line: &'a str) -> Option<(Shown, &'a str)> {
        let sign = line.chars().next().filter(|c| *c == 'o' || may_mark(*c))?;
        let words = line[sign.len_utf8()..].trim_start_matches(|c| c == sign && list_sign(c));
        // "one" begins with the letter too, and "-5" with a dash.
        if !list_sign(sign) && !words.starts_with(char::is_whitespace) {
            return None;
        }
        let shown = self.find(words).or_else(|| {
            (list_sign(sign) && !adorned(line)).then_some(Shown {
                indent: 0,
                sign: tick_box(sign),
            })
        })?;
        let words = words.trim_start_matches([' ', '\t']);
        if !words.contains(char::is_alphanumeric) {
            return None;
        }
        // A line that is written as an item has the sign that stays behind its dash.
        let written = sign == '-' && words.trim_start_matches('*').starts_with(list_sign);
        Some((shown, if shown.sign && !written { line } else { words }))
    }
}

/// Runs of text from the top of a page, with the sign of each item before the words beside it, which are a
/// run of their own behind a tab. No sentence begins with such a sign, but one can part two words.
pub(super) fn joined(runs: Vec<(Rect, String)>) -> Vec<(Rect, String)> {
    let sign = |text: &str| {
        let mut chars = text.trim().chars();
        (chars.next()).filter(|c| list_sign(*c) && chars.next().is_none())
    };
    // How far words on the line of a sign stand behind it and before it, as one reads them.
    let gaps = |sign: &Rect, (rect, text): &(Rect, String)| {
        let em = rect.height.max(1.);
        let words = text.chars().filter(|c| c.is_alphabetic()).nth(1).is_some();
        let (left, right) = (sign.x - rect.right(), rect.x - sign.right());
        let (behind, before) = match text.contains(right_to_left) {
            true => (left, right),
            false => (right, left),
        };
        let level = (sign.y - rect.y).abs() < 0.5 * em;
        (words && level).then_some((behind / em, before / em))
    };
    let near = |gap: f32| (-0.1..4.).contains(&gap);
    let mut out: Vec<(Rect, String)> = Vec::with_capacity(runs.len());
    let mut runs = runs.into_iter().peekable();
    while let Some((rect, text)) = runs.next() {
        let Some(sign) = sign(&text) else {
            out.push((rect, text));
            continue;
        };
        let words = match out.last().and_then(|last| gaps(&rect, last)) {
            // The line of a sign that stands lower than its words comes behind them.
            Some((behind, _)) if near(behind) => out.pop(),
            Some((_, before)) if near(before) => None,
            _ => runs.next_if(|next| gaps(&rect, next).is_some_and(|(behind, _)| near(behind))),
        };
        match words {
            Some((place, words)) => {
                let shown = tick_box(sign).then(|| format!("{sign} "));
                let shown = shown.unwrap_or_default();
                out.push((rect.union(&place), format!("- {shown}{words}")));
            }
            None => out.push((rect, text)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_that_are_written_again_keep_the_items_of_the_first_view() {
        let view = "In store:\n\n- Flour from the mill\n  - Butter in jars\n- ☐ Honey\n\n1. Count";
        let listed = Listed::of(view);
        let lines = "In store:\n\no Flour from the mill\n– Butter in jars\n☐ Honey\n\n1. Count";
        assert_eq!(listed.mark(lines).as_deref(), Some(view));
        // No sentence begins with a bullet.
        assert_eq!(listed.mark("• Salt\n").as_deref(), Some("- Salt\n"));
        // A line can be written as an item already.
        for line in ["- ☐ Honey\n", "- **☐ Honey**\n", "- Flour from the mill\n"] {
            assert_eq!(listed.mark(line).as_deref(), Some(line));
        }
        // The first view has no such items, or the sign is something else.
        for line in [
            "– Come in, said the cook.",
            "o Salt",
            "one more",
            "-5 degrees",
            "○○市",
            "☐ yes ☐ no ☐ never",
            "•",
            "```\n• code\n```",
        ] {
            assert_eq!(listed.mark(line), None, "{line}");
        }
    }

    #[test]
    fn a_sign_stands_before_the_words_beside_it() {
        let lines = |runs: &[(f32, f32, f32, &str)]| {
            let rect = |&(x, y, width, text): &(f32, f32, f32, &str)| {
                (Rect::new(x, y, width, 10.), text.to_owned())
            };
            let lines = joined(runs.iter().map(rect).collect()).into_iter();
            lines.map(|line| line.1).collect::<Vec<_>>()
        };
        let runs = [
            (50., 100., 5., "•"),
            (66., 100., 90., "Flour from the mill"),
            // The sign is of another font and lower than its words.
            (66., 86., 60., "Butter in jars"),
            (50., 83., 5., "❖"),
            (50., 70., 8., "☐"),
            (66., 70., 30., "Honey"),
            // Words that run from right to left stand on the other side.
            (300., 50., 5., "•"),
            (200., 50., 90., "دقيق من المطحنة"),
        ];
        let items = ["- Flour from the mill", "- Butter in jars", "- ☐ Honey"];
        assert_eq!(lines(&runs), [&items[..], &["- دقيق من المطحنة"]].concat());
        // Such signs also stand between words, far from any word or in a chart.
        let others = [
            (50., 100., 25., "Home"),
            (80., 100., 5., "•"),
            (90., 100., 25., "About"),
            (50., 80., 5., "•"),
            (150., 80., 30., "Honey"),
            (50., 60., 5., "•"),
            (60., 60., 20., "2015"),
            (50., 40., 5., "•"),
        ];
        assert_eq!(lines(&others), others.map(|run| run.3));
    }

    #[test]
    fn an_item_stands_no_further_in_than_the_words_of_the_one_above() {
        let listed = Listed::of("- Flour\n  - from the mill\n    - by the river");
        let lines = "The list goes on:\n\n– by the river\n– from the mill\n";
        let marked = "The list goes on:\n\n- by the river\n  - from the mill\n";
        assert_eq!(listed.mark(lines).as_deref(), Some(marked));
    }
}
