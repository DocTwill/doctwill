//! JSON that is longer than the text of a document may be: as the file has it, down to the last
//! record that fits.
//!
//! Most files of records hold them in a list inside of an object, next to a few words about them.
//! What is open where the text ends is closed, so what is left is JSON.
use crate::room::{self, Limit};
use doctwill_core::{Builder, Error, Result};

/// What stands around the text.
const FENCE: usize = "```json\n\n```".len();

/// Lists and objects that stand deeper are not taken apart.
const DEEPEST: usize = 128;

/// Writes the first part of a text that is valid JSON.
pub(crate) fn json(out: &mut Builder, text: &str, limit: Limit) -> Result<()> {
    let text = text.trim();
    let used = out.doc.content.len() + FENCE;
    let room = out.limits.max_output_bytes.saturating_sub(used);
    let Some(cut) = Cut::of(text, room) else {
        return Err(Error::Limit(limit.0, limit.1));
    };
    crate::data::verbatim(out, &[&text[..cut.end], &cut.close])?;
    if let Some(missing) = cut.missing {
        room::ends_before(out, &missing, limit);
    }
    Ok(())
}

/// A list or an object that is open.
struct Open {
    list: bool,
    /// Where the name of its current member begins.
    name: Option<usize>,
    /// Whether a value stands behind its last comma.
    value: bool,
    /// How many of its members are whole, and where the last one ends.
    whole: usize,
    end: usize,
}

impl Open {
    /// Its current member is whole.
    fn member(&mut self, end: usize) {
        (self.value, self.name, self.end) = (false, None, end);
        self.whole += 1;
    }
}

struct Cut {
    end: usize,
    /// The brackets that are missing then.
    close: String,
    missing: Option<String>,
}

impl Cut {
    fn of(text: &str, room: usize) -> Option<Self> {
        let open = open(text, room);
        let deepest = open.iter().rposition(|open| open.whole > 0)?;
        // A record that is only half there says something else. It goes as a whole where that costs
        // little.
        let last = open[deepest].end;
        let level = (open.iter())
            .position(|open| open.list && open.whole > 0 && open.end >= last - last / 16)
            .unwrap_or(deepest);
        let brackets = open[..=level].iter().rev();
        let brackets = brackets.map(|open| if open.list { ']' } else { '}' });
        Some(Self {
            end: open[level].end,
            close: brackets.collect(),
            missing: missing(text, &open[..=level]),
        })
    }
}

/// The lists and objects that are open where the last member ends for which there is room, with the
/// brackets that close them.
fn open(text: &str, room: usize) -> Vec<Open> {
    let bytes = text.as_bytes();
    let mut stack: Vec<Open> = Vec::new();
    // How many more are open, and where the last sign ends that is not blank
    let (mut deeper, mut last) = (0usize, 0);
    let mut at = 0;
    while at < bytes.len().min(room) {
        let begin = at;
        let byte = bytes[at];
        at += 1;
        let depth = stack.len();
        match byte {
            b'"' => {
                while bytes.get(at).is_some_and(|&byte| byte != b'"') {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at += 1;
            }
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => {}
        }
        match (byte, stack.last_mut()) {
            (b'[' | b'{', _) if depth == DEEPEST => deeper += 1,
            (b'[' | b'{', _) => stack.push(Open {
                list: byte == b'[',
                name: None,
                value: false,
                whole: 0,
                end: 0,
            }),
            (b']' | b'}', _) if deeper > 0 => deeper -= 1,
            (_, Some(_)) if deeper > 0 => {}
            (b',' | b']' | b'}', Some(open)) => {
                if open.value {
                    if last + depth > room {
                        break;
                    }
                    open.member(last);
                }
                if byte != b',' {
                    if at + depth - 1 > room {
                        break;
                    }
                    stack.pop();
                    if let Some(around) = stack.last_mut() {
                        around.member(at);
                    }
                }
            }
            (b'"', Some(open)) if !open.list && open.name.is_none() => open.name = Some(begin),
            (_, Some(open)) => open.value |= byte != b':',
            (_, None) => {}
        }
        last = at;
    }
    stack
}

/// `the records from record 7001 of data.items`, or `everything from data.total`. Nothing where the
/// text holds only blanks and brackets behind the last member.
fn missing(text: &str, mut open: &[Open]) -> Option<String> {
    let mut rest = text[open.last()?.end..].trim_start();
    let mut whole = 0;
    while let Some(behind) = rest.strip_prefix([']', '}']) {
        rest = behind.trim_start();
        open = &open[..open.len() - 1];
        // This one was the current member of the next.
        whole = 1;
    }
    let (last, around) = open.split_last()?;
    let name = |text: &str| {
        let mut names = serde_json::Deserializer::from_str(text).into_iter::<String>();
        let name = names.next().and_then(|name| name.ok());
        name.unwrap_or_default()
            .chars()
            .take(60)
            .collect::<String>()
    };
    let steps = around.iter().map(|open| match open.name {
        Some(at) => name(&text[at..]),
        None => (open.whole + 1).to_string(),
    });
    let mut way: Vec<String> = steps.collect();
    if !last.list {
        way.push(name(rest.trim_start_matches(',')));
        return Some(format!("everything from {}", way.join(".")));
    }
    let record = last.whole + whole + 1;
    Some(match way.is_empty() {
        true => format!("the records from record {record}"),
        false => format!("the records from record {record} of {}", way.join(".")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn cut(text: &str, room: usize) -> Option<(Value, String)> {
        let cut = Cut::of(text, room)?;
        let left = text[..cut.end].to_owned() + &cut.close;
        assert!(left.len() <= room, "{left}");
        let left = serde_json::from_str(&left).unwrap_or_else(|error| panic!("{left}: {error}"));
        Some((left, cut.missing.unwrap_or_default()))
    }

    /// The text with each room, and where it ends then. More room never gives less.
    fn ends(text: &str) -> Vec<String> {
        let (mut last, mut ends) = (0, Vec::new());
        for room in 0..text.len() {
            let Some((left, missing)) = cut(text, room) else {
                assert_eq!(last, 0, "{room}");
                continue;
            };
            let size = left.to_string().len();
            assert!(size >= last, "{room}: {left}");
            last = size;
            if ends.last() != Some(&missing) {
                ends.push(missing);
            }
        }
        ends
    }

    #[test]
    fn a_text_ends_with_the_last_member_that_fits() {
        let value = json!({
            "about": {"source": "ERP, \\ \"Süd\" ]}", "tags": []},
            "data": {"items": [{"id": 1, "of": [7, 8]}, {"id": 2}, "word", {}], "total": 4},
            "next": null
        });
        let expected = [
            "everything from about.tags",
            "everything from data",
            "everything from data.items.1.of",
            "the records from record 2 of data.items.1.of",
            "the records from record 2 of data.items",
            "the records from record 3 of data.items",
            "the records from record 4 of data.items",
            "everything from data.total",
            "everything from next",
        ];
        assert_eq!(ends(&value.to_string()), expected);
        assert_eq!(
            ends(&serde_json::to_string_pretty(&value).unwrap()),
            expected
        );
        assert_eq!(cut(&value.to_string(), 5), None);
        assert_eq!(
            ends("[1, 2, 3]"),
            ["the records from record 2", "the records from record 3"]
        );
        assert!(ends("\"a text\"").is_empty() && ends("[[[\"a text\"]]]").is_empty());
        assert!(ends("[]").is_empty() && ends("4711").is_empty());
        // Only blanks are missing.
        assert_eq!(
            cut("[[1, 2 ] ]", 8).unwrap(),
            (json!([[1, 2]]), String::new())
        );
    }

    #[test]
    fn a_record_is_whole_where_that_costs_little() {
        let record = json!({"id": 1, "name": "bolt", "sizes": [1, 2, 3], "price": 4});
        let records = json!({"kind": "parts", "rows": vec![record.clone(); 200]}).to_string();
        for room in records.len() * 3 / 4..records.len() {
            let (left, missing) = cut(&records, room).unwrap();
            let rows = left["rows"].as_array().unwrap();
            assert!(rows.iter().all(|row| *row == record));
            assert_eq!(
                missing,
                format!("the records from record {} of rows", rows.len() + 1)
            );
        }
        // The first table is whole and small. The rows of the second one count, not its name.
        let rows = vec![json!([1, 2, 3]); 300];
        let tables = json!([{"rows": [[1, 2, 3]]}, {"name": "b", "rows": rows}]).to_string();
        let (left, missing) = cut(&tables, tables.len() / 2).unwrap();
        let rows = left[1]["rows"].as_array().unwrap();
        assert!(rows.len() > 100 && rows.iter().all(|row| *row == json!([1, 2, 3])));
        assert_eq!(
            missing,
            format!("the records from record {} of 2.rows", rows.len() + 1)
        );
    }

    #[test]
    fn what_stands_very_deep_is_not_taken_apart() {
        let deep = "[1,".repeat(100_000) + "2" + &"]".repeat(100_000);
        for room in [500, 50_000, 350_000, 399_999] {
            let cut = Cut::of(&deep, room).unwrap();
            let left = deep[..cut.end].to_owned() + &cut.close;
            assert!(left.len() < 3 * DEEPEST + DEEPEST, "{room}");
            serde_json::from_str::<serde::de::IgnoredAny>(&left).unwrap();
        }
    }
}
