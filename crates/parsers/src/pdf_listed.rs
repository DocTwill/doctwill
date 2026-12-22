//! The items of the lists on a PDF page, for the readings that write its lines again.
//!
//! The first view of a page looks at the lines around a dash or the letter "o" to tell whether it is the
//! sign of an item. Where that view tore or mixed up words, the lines come from the runs or the glyphs of
//! the page, and these hold the bare signs.
use super::{
    clean_key,
    compose::{displayed, marker},
};
use doctwill_pdf::pipeline::converters::{adorned, list_sign, may_mark, tick_box};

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
        Some((shown, if shown.sign { line } else { words }))
    }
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
    fn an_item_stands_no_further_in_than_the_words_of_the_one_above() {
        let listed = Listed::of("- Flour\n  - from the mill\n    - by the river");
        let lines = "The list goes on:\n\n– by the river\n– from the mill\n";
        let marked = "The list goes on:\n\n- by the river\n  - from the mill\n";
        assert_eq!(listed.mark(lines).as_deref(), Some(marked));
    }
}
