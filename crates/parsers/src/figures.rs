//! What a model says about a figure beside its words, written where a reader of the text finds it: the
//! numbers of a chart as a table, the ticks of a form at their labels, the arrows of a diagram as lines.
use doctwill_core::{ChartValue, Found, Link, TickBox};
use std::collections::{HashMap, HashSet};

/// The text of a picture with what `found` adds to it. A text that shows it already stays as it is.
pub(crate) fn shown(text: &str, found: &Found) -> String {
    let text = ticked(text, &found.boxes);
    match found.kind.as_deref() {
        Some("chart") => charted(&text, &found.values),
        Some("diagram") => linked(&text, &found.links),
        _ => text,
    }
}

/// One line without the signs that would end a cell or an entry.
fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

const TICKS: [char; 14] = [
    '☐', '☑', '☒', '□', '■', '○', '●', '◯', '◉', '✓', '✔', '✗', '✘', '🗹',
];

/// Many models write a sign before each label. Where there is none at all, the ticks come from the list.
fn ticked(text: &str, boxes: &[TickBox]) -> String {
    let signs =
        text.contains(TICKS) || ["[x]", "[X]", "[ ]"].iter().any(|sign| text.contains(sign));
    if boxes.is_empty() || signs {
        return text.to_owned();
    }
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let find = |label: &str, from: usize| {
        text[from..]
            .match_indices(label)
            .map(|(at, _)| from + at)
            .find(|&at| {
                let (before, after) = (text[..at].chars().next_back(), &text[at + label.len()..]);
                !word(before) && !(word(label.chars().next_back()) && word(after.chars().next()))
            })
    };
    let mut places: Vec<(usize, &str)> = Vec::new();
    let mut from = 0;
    for TickBox { label, state } in boxes {
        let sign = match state.as_str() {
            "ticked" => "☒ ",
            "empty" => "☐ ",
            _ => continue,
        };
        let label = label.trim();
        if label.is_empty() {
            continue;
        }
        let free = |at: &usize| places.iter().all(|(taken, _)| taken != at);
        let Some(at) = find(label, from).or_else(|| find(label, 0)).filter(free) else {
            continue;
        };
        places.push((at, sign));
        from = at + label.len();
    }
    places.sort_unstable();
    let mut out = String::with_capacity(text.len() + 4 * places.len());
    let mut from = 0;
    for (at, sign) in places {
        // Behind the marks that begin a line, so that they stay marks.
        out.push_str(&text[from..at]);
        out.push_str(sign);
        from = at;
    }
    out.push_str(&text[from..]);
    out
}

/// The arrows behind the text of a diagram. Its words alone do not say what leads to what.
fn linked(text: &str, links: &[Link]) -> String {
    let links: Vec<String> = links
        .iter()
        .filter(|link| !link.from.trim().is_empty() && !link.to.trim().is_empty())
        .map(|link| {
            let (from, to, words) = (line(&link.from), line(&link.to), line(&link.words));
            match words.is_empty() {
                true => format!("- {from} → {to}"),
                false => format!("- {from} → {to} ({words})"),
            }
        })
        .collect();
    if links.is_empty() || 2 * text.matches(['→', '➔', '⟶']).count() >= links.len() {
        return text.to_owned();
    }
    format!("{}\n\n{}", text.trim_end(), links.join("\n"))
}

/// A word or a number as it is looked for: without marks, with small letters.
fn key(text: &str) -> String {
    let kept = text
        .chars()
        .filter(|c| c.is_alphanumeric() || "-−.,".contains(*c));
    let kept: String = kept.flat_map(char::to_lowercase).collect();
    kept.replace('−', "-").trim_matches(['.', ',']).to_owned()
}

fn keys(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| c.is_whitespace() || c == '|')
        .map(key)
        .filter(|word| !word.is_empty() && word != "-")
}

/// The numbers of a line that holds nothing else. `1 000` is one number.
fn numbers(text: &str) -> Option<Vec<f64>> {
    let number = |word: &str| {
        let plain = word
            .trim_end_matches('%')
            .replace('−', "-")
            .replace(',', "");
        plain.parse::<f64>().ok().filter(|n| n.is_finite())
    };
    let words: Vec<&str> = text.split_whitespace().filter(|w| *w != "%").collect();
    let thousands = words.len() > 1
        && words[0].trim_start_matches(['-', '−']).len() <= 3
        && words[1..]
            .iter()
            .all(|w| w.trim_end_matches('%').len() == 3);
    if thousands && let Some(one) = number(&words.concat()) {
        return Some(vec![one]);
    }
    let all: Option<Vec<f64>> = words.iter().map(|word| number(word)).collect();
    all.filter(|all| !all.is_empty())
}

/// The numbers at an axis: three or more in even steps, or each so many times the one before.
fn axis(numbers: &[f64]) -> bool {
    let even = |steps: Vec<f64>| {
        steps[0] != 0.
            && steps
                .iter()
                .all(|s| (s - steps[0]).abs() <= steps[0].abs() * 1e-6)
    };
    numbers.len() > 2
        && (even(numbers.windows(2).map(|w| w[1] - w[0]).collect())
            || !numbers.contains(&0.)
                && numbers[1] != numbers[0]
                && even(numbers.windows(2).map(|w| w[1] / w[0]).collect()))
}

/// The numbers of a chart as a table: a row for each name at the axis, a column for each name in the
/// legend. The loose numbers and names that the table holds go. The numbers of an axis stay, on one line.
fn charted(text: &str, values: &[ChartValue]) -> String {
    let values: Vec<&ChartValue> = values
        .iter()
        .filter(|v| !v.value.trim().is_empty())
        .collect();
    if values.is_empty() {
        return text.to_owned();
    }
    // Most answers have the table already.
    let in_table: HashSet<String> = text
        .lines()
        .filter(|l| l.trim_start().starts_with('|') || l.contains("<td"))
        .flat_map(|l| keys(&l.replace(['<', '>'], " ")).collect::<Vec<_>>())
        .collect();
    let there = |v: &&&ChartValue| keys(&v.value).all(|word| in_table.contains(&word));
    if 5 * values.iter().filter(there).count() >= 4 * values.len() {
        return text.to_owned();
    }
    let table = table(&values);
    let mut held: HashSet<String> = HashSet::new();
    for v in &values {
        for part in [&v.label, &v.series, &v.value] {
            held.extend(keys(part));
        }
        held.extend(keys(&line(&v.value).replace(' ', "")));
    }
    let lines: Vec<&str> = text.lines().collect();
    let title = |l: &str| l.starts_with('#') || l.starts_with("**");
    let mut goes: Vec<bool> = lines
        .iter()
        .map(|l| {
            let words = l.trim().trim_start_matches(['-', '*', '•']);
            !title(l.trim())
                && keys(words).next().is_some()
                && keys(words).all(|w| held.contains(&w))
        })
        .collect();
    // The numbers of an axis that stand below each other, by the line on which the first one stands.
    let mut axes: HashMap<usize, String> = HashMap::new();
    let mut i = 0;
    while i < lines.len() {
        let (mut end, mut found) = (i, Vec::new());
        while end < lines.len()
            && (lines[end].trim().is_empty() && !found.is_empty() || numbers(lines[end]).is_some())
        {
            found.extend(numbers(lines[end]).into_iter().flatten());
            end += 1;
        }
        if axis(&found) {
            let printed = lines[i..end].iter().map(|l| line(l));
            let printed: Vec<String> = printed.filter(|l| !l.is_empty()).collect();
            axes.insert(i, printed.join(" "));
            goes[i..end].fill(true);
        }
        i = end.max(i + 1);
    }
    let first = (0..lines.len()).find(|i| goes[*i] && !axes.contains_key(i));
    let mut out: Vec<&str> = Vec::with_capacity(lines.len() + 3);
    for (i, l) in lines.iter().enumerate() {
        if first == Some(i) {
            out.extend(["", &table, ""]);
        }
        match axes.get(&i) {
            Some(axis) => out.extend(["", axis, ""]),
            None if goes[i] => {}
            None => out.push(l),
        }
    }
    if first.is_none() {
        out.extend(["", &table]);
    }
    // One empty line between two parts.
    out.dedup_by(|a, b| a.trim().is_empty() && b.trim().is_empty());
    out.join("\n").trim().to_owned()
}

fn table(values: &[&ChartValue]) -> String {
    let cell = |text: &str| line(text).replace('|', "\\|");
    let amount = |v: &ChartValue| {
        let (value, unit) = (cell(&v.value), v.unit.trim());
        match unit == "%" && !value.contains('%') {
            true => value + "%",
            false => value,
        }
    };
    let mut rows: Vec<String> = Vec::new();
    let mut columns: Vec<String> = Vec::new();
    let mut places = HashSet::new();
    let mut clash = false;
    for v in values {
        let (row, column) = (cell(&v.label), cell(&v.series));
        clash |= !places.insert((row.clone(), column.clone()));
        if !rows.contains(&row) {
            rows.push(row);
        }
        if !columns.contains(&column) {
            columns.push(column);
        }
    }
    let row = |cells: Vec<String>| format!("| {} |", cells.join(" | "));
    let mut out = Vec::new();
    // Two numbers for one place in the grid: each stands in a line of its own.
    if clash {
        let named = columns.iter().any(|c| !c.is_empty());
        let width = if named { 3 } else { 2 };
        out.push(row(vec![String::new(); width]));
        out.push(row(vec!["---".into(); width]));
        out.extend(values.iter().map(|v| {
            let mut cells = vec![cell(&v.label), amount(v)];
            if named {
                cells.insert(1, cell(&v.series));
            }
            row(cells)
        }));
        return out.join("\n");
    }
    // The unit names a column that has no other name.
    let unit = cell(&values[0].unit);
    let same = unit != "%" && values.iter().all(|v| cell(&v.unit) == unit);
    let names = columns.iter().map(|name| match name.is_empty() && same {
        true => unit.clone(),
        false => name.clone(),
    });
    out.push(row(std::iter::once(String::new()).chain(names).collect()));
    out.push(row(vec!["---".into(); columns.len() + 1]));
    for name in &rows {
        let cells = columns.iter().map(|column| {
            let here = |v: &&&ChartValue| cell(&v.label) == *name && cell(&v.series) == *column;
            values
                .iter()
                .find(here)
                .map_or(String::new(), |v| amount(v))
        });
        out.push(row(std::iter::once(name.clone()).chain(cells).collect()));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(all: &[(&str, &str, &str, &str)]) -> Vec<ChartValue> {
        all.iter()
            .map(|&(label, value, unit, series)| ChartValue {
                label: label.into(),
                value: value.into(),
                unit: unit.into(),
                series: series.into(),
            })
            .collect()
    }

    #[test]
    fn the_shares_of_a_pie_stand_beside_their_names() {
        let text = "# Where the water goes\n\n46%\n27%\n18%\n9%\n\n- Homes\n- Industry\n- Farms\n- Leaks\n\nSource: town";
        let all = values(&[
            ("Homes", "46", "%", ""),
            ("Industry", "27", "%", ""),
            ("Farms", "18", "%", ""),
            ("Leaks", "9%", "%", ""),
        ]);
        let expected = "# Where the water goes\n\n|  |  |\n| --- | --- |\n| Homes | 46% |\n| Industry | 27% |\n| Farms | 18% |\n| Leaks | 9% |\n\nSource: town";
        assert_eq!(charted(text, &all), expected);
    }

    #[test]
    fn the_numbers_of_an_axis_stay_on_one_line() {
        let text =
            "Bednights\n1 000\n800\n600\n400\n200\n0\nParis 850\nRome 430\n17 of 20 towns\n2024";
        let all = values(&[
            ("Paris", "850", "nights", ""),
            ("Rome", "430", "nights", ""),
        ]);
        let out = charted(text, &all);
        assert_eq!(
            out,
            "Bednights\n\n1 000 800 600 400 200 0\n\n|  | nights |\n| --- | --- |\n| Paris | 850 |\n| Rome | 430 |\n\n17 of 20 towns\n2024"
        );
        assert!(axis(&[1., 10., 100., 1000.]) && axis(&[0., 0.5, 1., 1.5]));
        assert!(!axis(&[3., 5., 6.]) && !axis(&[4., 4., 4.]) && !axis(&[0., 80.]));
    }

    #[test]
    fn a_table_that_is_there_stays_as_it_is() {
        let text = "| | A | B |\n|---|---|---|\n| 2023 | 1,200 | 7 |\n| 2024 | 1,350 | 9 |";
        let all = values(&[
            ("2023", "1,200", "", "A"),
            ("2023", "7", "", "B"),
            ("2024", "1,350", "", "A"),
            ("2024", "9", "", "B"),
        ]);
        assert_eq!(charted(text, &all), text);
        assert_eq!(charted("Nothing printed", &[]), "Nothing printed");
    }

    #[test]
    fn two_series_are_two_columns_and_two_numbers_for_one_place_two_rows() {
        let grid = charted(
            "Staff\nOslo 12\nBergen 7",
            &values(&[
                ("2022", "12", "", "Oslo"),
                ("2022", "7", "", "Bergen|Os"),
                ("2023", "14", "", "Oslo"),
            ]),
        );
        assert!(grid.contains("|  | Oslo | Bergen\\|Os |\n| --- | --- | --- |\n| 2022 | 12 | 7 |\n| 2023 | 14 |  |"), "{grid}");
        let list = charted(
            "Staff",
            &values(&[("Hall", "12", "", ""), ("Hall", "7", "", "")]),
        );
        assert!(
            list.ends_with("|  |  |\n| --- | --- |\n| Hall | 12 |\n| Hall | 7 |"),
            "{list}"
        );
    }

    #[test]
    fn a_tick_stands_at_its_label() {
        let boxes = |all: &[(&str, &str)]| -> Vec<TickBox> {
            all.iter()
                .map(|&(label, state)| TickBox {
                    label: label.into(),
                    state: state.into(),
                })
                .collect()
        };
        let all = boxes(&[
            ("Non-Union", "empty"),
            ("Union", "empty"),
            ("Small Business (SBE)", "ticked"),
        ]);
        assert_eq!(
            ticked("Labor: Non-Union / Union / Small Business (SBE)", &all),
            "Labor: ☐ Non-Union / ☐ Union / ☒ Small Business (SBE)"
        );
        let all = boxes(&[
            ("Yes", "ticked"),
            ("No", "empty"),
            ("Maybe", "unclear"),
            ("Gone", "ticked"),
        ]);
        assert_eq!(
            ticked("Yesterday\n- Yes\n- No\n- Maybe", &all),
            "Yesterday\n- ☒ Yes\n- ☐ No\n- Maybe"
        );
        assert_eq!(ticked("☑ Yes ☐ No", &all), "☑ Yes ☐ No");
        assert_eq!(ticked("- [x] Yes\n- [ ] No", &all), "- [x] Yes\n- [ ] No");
    }

    #[test]
    fn the_arrows_of_a_diagram_follow_its_words() {
        let link = |from: &str, to: &str, words: &str| Link {
            from: from.into(),
            to: to.into(),
            words: words.into(),
        };
        let links = [
            link("Order", "Stock\nenough?", ""),
            link("Stock enough?", "Send", "yes"),
            link("", "x", ""),
        ];
        assert_eq!(
            linked("Order\nStock enough?\nSend", &links),
            "Order\nStock enough?\nSend\n\n- Order → Stock enough?\n- Stock enough? → Send (yes)"
        );
        assert_eq!(
            linked("Order → Stock enough? → Send", &links),
            "Order → Stock enough? → Send"
        );
    }
}
