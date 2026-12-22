//! Shorter lines of column names, for search units that repeat them above their rows.
use crate::scripts;

/// Characters that a name keeps where long names are cut. With fewer it names nothing.
const SHORTEST: usize = 6;
/// Words with fewer characters than this are no gain when they go.
const GAIN: usize = 4;

/// The names, with `…` for the words that each has in common with the one before it: those at its
/// start and, with `ends`, also those that both end with.
pub fn brief_names(names: &[&str], ends: bool) -> Vec<String> {
    // No tag of raised or lowered text is cut in two.
    let names: Vec<_> = names.iter().map(|name| scripts::untagged(name)).collect();
    let words = names.iter().map(|name| scripts::words(name).collect());
    let words: Vec<Vec<_>> = words.collect();
    let name = |i: usize| brief(&words[i], if i > 0 { &words[i - 1] } else { &[] }, ends);
    let name = |i| scripts::tagged(&name(i)).into_owned();
    (0..words.len()).map(name).collect()
}

/// Column names that together have room, by `fits`. Where they need more, `…` stands for the words
/// that a name has in common with the name before it: first those at its start, as in `2023 / Plan`
/// and `… Actual`, then also those at its end. If that is not enough, the longest names end early.
/// None where they would name nothing.
pub fn shorter_names(names: &[&str], fits: impl Fn(&[String]) -> bool) -> Option<Vec<String>> {
    let own: Vec<_> = names.iter().map(|&name| name.to_owned()).collect();
    if fits(&own) {
        return Some(own);
    }
    let mut short = Vec::new();
    for ends in [false, true] {
        short = brief_names(names, ends);
        if fits(&short) {
            return Some(short);
        }
    }
    let short: Vec<_> = short.iter().map(|name| scripts::untagged(name)).collect();
    let cut = |most: usize| -> Vec<String> {
        let end = |name: &str| match name.char_indices().nth(most) {
            Some((end, _)) => {
                let start = scripts::uncut(&name[..end]);
                format!("{}…", start.trim_end_matches([' ', '…']))
            }
            None => name.to_owned(),
        };
        let end = |name| scripts::tagged(&end(name)).into_owned();
        short.iter().map(|name| end(name)).collect()
    };
    // The most characters of a name with which all of them have room.
    let longest = short.iter().map(|name| name.chars().count()).max()?;
    let (mut low, mut high) = (SHORTEST - 1, longest);
    while low + 1 < high {
        let middle = (low + high) / 2;
        if fits(&cut(middle)) {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low >= SHORTEST).then(|| cut(low))
}

/// A name without the words that it starts with as the name before it does, and with `ends` without
/// those that both end with.
fn brief(name: &[&str], before: &[&str], ends: bool) -> String {
    if !name.is_empty() && name == before {
        return "…".into();
    }
    let gain =
        |words: &[&str]| words.iter().map(|word| word.chars().count()).sum::<usize>() >= GAIN;
    let pairs = name.iter().zip(before);
    let mut first = pairs.take_while(|(a, b)| a == b).count();
    first = first.min(name.len().saturating_sub(1));
    if !gain(&name[..first]) {
        first = 0;
    }
    let pairs = name[first..].iter().rev().zip(before.iter().rev());
    let same = pairs.take_while(|(a, b)| a == b).count();
    let mut last = name.len() - same.min((name.len() - first).saturating_sub(1));
    if !ends || !gain(&name[last..]) {
        last = name.len();
    }
    let mut words = Vec::new();
    words.extend((first > 0).then_some("…"));
    words.extend(&name[first..last]);
    words.extend((last < name.len()).then_some("…"));
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names in this many characters, side by side.
    fn short(names: &[&str], room: usize) -> Option<String> {
        let size = |names: &[String]| names.join(" | ").chars().count();
        let found = shorter_names(names, |names| size(names) <= room)?;
        assert!(size(&found) <= room && found.len() == names.len());
        Some(found.join(" | "))
    }

    #[test]
    fn names_get_shorter_step_by_step() {
        let sums = [
            "Site",
            "Sum of 2023 / Plan",
            "Sum of 2023 / Actual",
            "Sum of 2023 / Actual",
        ];
        assert_eq!(short(&sums, 200).as_deref(), Some(&*sums.join(" | ")));
        // Words that a name shares with the one before it, at its start
        let first = "Site | Sum of 2023 / Plan | … Actual | …";
        assert_eq!(short(&sums, 60).as_deref(), Some(first));
        // Then those that both end with
        let metals = [
            "Lead / measured in ppm",
            "Zinc / measured in ppm",
            "Iron / measured in ppm",
        ];
        let last = "Lead / measured in ppm | Zinc … | Iron …";
        assert_eq!(short(&metals, 50).as_deref(), Some(last));
        // Then the longest names end early
        let long = [
            "Site",
            "Number of all the persons who left",
            "Average age of all who came in",
        ];
        let cut = "Site | Number of all the… | Average age of all…";
        assert_eq!(short(&long, 48).as_deref(), Some(cut));
        assert_eq!(short(&long, 20), None);
    }

    #[test]
    fn raised_text_stays_whole() {
        let names = [
            "Emission in 10<sup>12</sup> t",
            "Emission of CO<sub>2</sub> in 10<sup>12</sup> t",
            "Emission of CO<sub>2</sub> in 10<sup>12</sup> t",
        ];
        let first = "Emission in 10<sup>12</sup> t | … of CO<sub>2</sub> in 10<sup>12</sup> t | …";
        assert_eq!(short(&names, 90).as_deref(), Some(first));
        for room in 20..first.chars().count() {
            let line = short(&names, room).unwrap_or_default();
            let whole = line
                .replace("<sup>12</sup>", "")
                .replace("<sub>2</sub>", "");
            assert!(!whole.contains(['<', '>']), "{room}: {line}");
        }
        // The two tags around several words stay together, and so do these words.
        let notes = [
            "Sales<sup>see note 1</sup> of all plants",
            "Sales<sup>see note 2</sup> of all plants",
        ];
        let line = "Sales<sup>see note 1</sup> of all plants | Sales<sup>see note 2</sup> …";
        assert_eq!(short(&notes, 75).as_deref(), Some(line));
    }

    #[test]
    fn a_year_or_a_short_word_stays() {
        let names = ["2023 Plan", "2023 Actual", "a b c", "a b d", "", ""];
        assert_eq!(
            short(&names, 42).as_deref(),
            Some("2023 Plan | … Actual | a b c | a b d |  | ")
        );
        assert_eq!(short(&[], 0).as_deref(), Some(""));
    }
}
