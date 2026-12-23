//! Contents whose numbers a page writes apart: a title is one paragraph, and the number of its page
//! is the next one, or stands with its leaders before the title that follows.
use super::{contents::Order, gaps};
use doctwill_pdf::pipeline::converters::{entry, leading, number, parted, values};
use std::cell::LazyCell;

/// Letters of a paragraph that can be the title of an entry.
const TITLE: usize = 300;
/// Titles with their numbers behind them, below a name such as "Contents".
const NAMED: usize = 3;
/// Different numbers that never fall, where no name stands above them.
const RISING: usize = 6;
/// One number in so many can fall.
const ODD: usize = 8;
/// One title in so many can read like a line of a text.
const PROSE: usize = 4;

/// A paragraph without the signs of a heading and of emphasis around it.
fn bare(text: &str) -> &str {
    text.trim_matches(|c: char| "#*".contains(c) || c.is_whitespace())
}

/// Whether a paragraph can be the title of an entry that lacks its number.
fn title(text: &str) -> bool {
    let bare = bare(text);
    bare.len() <= TITLE
        && bare.contains(char::is_alphabetic)
        && !text.starts_with(['|', '<', '`'])
        && !text.contains(['\n', '\t'])
        && !entry(bare)
        && !gaps::name(text)
}

/// The number of a page and its value, if a paragraph is nothing else.
fn value(text: &str) -> Option<(&str, u32)> {
    let bare = bare(text);
    let short = bare.len() <= 4 && bare.bytes().all(|b| b.is_ascii_digit());
    Some((bare, number(bare).filter(|_| short)?.1?))
}

/// The text with each number behind its title, or none if no number stands apart.
pub(super) fn settle(md: &str, page: &gaps::Page) -> Option<String> {
    // The numbers that stand by themselves, and the paragraphs that begin with leaders.
    let (mut numbers, mut leaders) = (0, 0);
    for text in md.split("\n\n") {
        let bare = text.trim_start_matches(|c: char| "#*".contains(c) || c.is_whitespace());
        match bare.chars().next() {
            Some('0'..='9') if text.len() <= 16 => numbers += usize::from(value(text).is_some()),
            Some('.' | '…' | '_' | '·' | '・') => leaders += 1,
            _ => (),
        }
    }
    if numbers < NAMED && leaders == 0 || md.contains("```") {
        return None;
    }
    let blocks: Vec<&str> = md
        .split("\n\n")
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .collect();
    fn behind(text: &str) -> Option<(&str, u32)> {
        let (page, _) = leading(bare(text)).filter(|(_, rest)| begins(rest))?;
        Some((page, number(page)?.1?))
    }
    let apart = numbers >= NAMED && numbered(&blocks, value, false, page);
    let run = leaders >= NAMED && numbered(&blocks, behind, true, page);
    let led = LazyCell::new(|| led(&blocks, page));
    let mut out: Vec<String> = Vec::with_capacity(blocks.len());
    // Whether the last paragraph is a title that lacks its number.
    let (mut open, mut changed) = (false, false);
    // The number of the last section.
    let mut section = 0;
    let mut at = 0;
    while let Some(&text) = blocks.get(at) {
        at += 1;
        // Leaders with nothing but the number of a page behind them have lost their title.
        if leaders > 0
            && open
            && let Some((number, rest)) = leading(bare(text))
            && (run || rest.is_empty() && *led)
            && out
                .last()
                .is_some_and(|title| page.leads(title, number, true))
        {
            close(&mut out, number);
            (open, changed) = (false, true);
            if !rest.is_empty() {
                out.push(rest.to_owned());
                open = title(rest);
            }
        } else if let Some((number, value)) = value(text).filter(|_| apart) {
            let next = blocks.get(at).filter(|text| !open && title(text));
            let behind = |title: &String| page.leads(title, number, false);
            if open && out.last().is_some_and(behind) {
                close(&mut out, plain(text));
                (open, changed) = (false, true);
            } else if let Some(next) = next.filter(|_| value == section + 1) {
                // The number of a section stands before its title.
                out.push(format!("{} {}", plain(text), plain(next)));
                (open, changed, section) = (true, true, value);
                at += 1;
            } else {
                out.push(text.to_owned());
                open = false;
            }
        } else {
            out.push(text.to_owned());
            open = title(text);
        }
    }
    changed.then(|| out.join("\n\n"))
}

/// Whether the leaders of the page lead to the numbers of pages. Those of a price list lead to prices,
/// and the title before them can be the one of a group.
fn led(blocks: &[&str], page: &gaps::Page) -> bool {
    let (mut order, mut others) = (Order::default(), 0);
    let mut add = |value: &str| {
        let value = value.split_whitespace().next().unwrap_or_default();
        match number(value.trim_end_matches([',', ';'])) {
            Some((part, value)) => order.add(part, value, false),
            None => others += 1,
        }
    };
    for text in blocks {
        if let Some((page, _)) = leading(bare(text)) {
            add(page);
        }
        values(text).for_each(|at| add(&text[at..]));
    }
    others * PROSE <= order.all && page.lists(&order)
}

/// A paragraph without the signs of a heading.
fn plain(text: &str) -> &str {
    text.trim_start_matches('#').trim_start()
}

/// Puts the number of its page behind the last title, which is no heading then. An entry with its own
/// number can stand before that title in the same paragraph.
fn close(out: &mut Vec<String>, page: &str) {
    if let Some((entry, title)) = out.last().and_then(|last| parted(last)) {
        let title = title.to_owned();
        let end = entry.len();
        out.last_mut().unwrap().truncate(end);
        out.push(title);
    }
    if let Some(last) = out.last_mut() {
        *last = format!("{}\t{page}", plain(last));
    }
}

/// Whether the words behind the number of a page can be the next title. "5 /4 x 19 inches" is a size.
fn begins(rest: &str) -> bool {
    let first = rest.chars().next();
    first.is_none_or(|c| c.is_alphanumeric() || "*([„“\"'«‹".contains(c))
}

/// Whether a line belongs to a sentence: it begins with a small letter, or ends in a comma or a
/// semicolon, as the lines of a letter to a court do between the numbers at its margin.
pub(super) fn goes_on(line: &str) -> bool {
    let first = line.chars().find(|c| c.is_alphabetic());
    first.is_some_and(char::is_lowercase) || line.ends_with([',', ';'])
}

/// Whether the numbers behind titles are those of pages. `value` reads the one of a paragraph, and
/// `led` tells whether leaders stand before it.
fn numbered(
    blocks: &[&str],
    value: fn(&str) -> Option<(&str, u32)>,
    led: bool,
    page: &gaps::Page,
) -> bool {
    let (mut order, mut others, mut lines) = (Order::default(), 0, 0);
    // Titles that read like lines of a text.
    let mut prose = 0;
    for pair in blocks.windows(2) {
        match value(pair[1]) {
            Some((number, value)) if title(pair[0]) && page.leads(pair[0], number, led) => {
                order.add("", Some(value), false);
                prose += usize::from(goes_on(bare(pair[0])));
                // The lines at the margin of a letter to a court have numbers too: each one follows
                // the number that the text before it begins with.
                let first = bare(pair[0]).split_whitespace().next();
                let before = first.and_then(|word| word.parse::<u32>().ok());
                lines += usize::from(before.is_some_and(|line| line + 1 == value));
            }
            None if order.all > 0 => others += usize::from(!title(pair[1])),
            _ => (),
        }
    }
    let rising = || {
        order.different >= RISING
            && order.falls == 0
            && others * ODD <= order.values
            && prose * PROSE <= order.values
            && !order.counts()
            && page.holds(order.greatest)
    };
    order.values >= NAMED
        && order.falls * ODD <= order.values
        && lines * 2 <= order.values
        && (page.named() || rising())
}

#[cfg(test)]
mod tests {
    use super::{super::gaps, settle};

    fn joined(blocks: &[&str], pages: usize) -> Option<Vec<String>> {
        let md = blocks.join("\n\n");
        let text = settle(&md, &gaps::Page::new(&md, &|| pages, &[]))?;
        Some(text.split("\n\n").map(str::to_owned).collect())
    }

    #[test]
    fn a_number_goes_behind_its_title() {
        let blocks = [
            "# Contents",
            "**1**",
            "**The Flood**",
            "**4**",
            "## 1.1 The Mill",
            "4",
            "1.2 The Oven",
            "9",
            "2",
            "Bread",
            "12",
        ];
        let want = [
            "# Contents",
            "**1** **The Flood**\t**4**",
            "1.1 The Mill\t4",
            "1.2 The Oven\t9",
            "2 Bread\t12",
        ];
        assert_eq!(joined(&blocks, 0).unwrap(), want);
        // Without the name they can be anything.
        assert_eq!(joined(&blocks[1..], 40), None);
    }

    #[test]
    fn leaders_and_a_number_belong_to_the_title_before_them() {
        let blocks = [
            "# Contents",
            "1.1 The Mill",
            "......... 8 1.2 The Oven",
            ".......... **10**",
            "## 2 Bread",
            "........ 12",
            "Text.",
        ];
        let want = [
            "# Contents",
            "1.1 The Mill\t8",
            "1.2 The Oven\t10",
            "2 Bread\t12",
            "Text.",
        ];
        assert_eq!(joined(&blocks, 0).unwrap(), want);
    }

    #[test]
    fn leaders_and_a_price_do_not_belong_to_the_title_of_a_group() {
        let blocks = [
            "**Green teas**",
            ".......... 530",
            "Jasmine .......... 610",
            "## Black teas",
            ".......... 460",
            "Assam .......... 480",
            "Darjeeling .......... 390",
        ];
        assert_eq!(joined(&blocks, 900), None);
    }

    #[test]
    fn a_title_can_stand_behind_the_entry_before_it() {
        let blocks = [
            "# Contents",
            "The Mill ........ 8 The Oven",
            "10",
            "Flour ........ 11 The Flood",
            "12",
            "Bread ........ 14 The Wheel",
            "17",
        ];
        let want = [
            "# Contents",
            "The Mill ........ 8",
            "The Oven\t10",
            "Flour ........ 11",
            "The Flood\t12",
            "Bread ........ 14",
            "The Wheel\t17",
        ];
        assert_eq!(joined(&blocks, 0).unwrap(), want);
    }

    #[test]
    fn the_numbers_of_lines_are_no_pages() {
        let lines = [
            "# Contents",
            "5 the agent agrees to keep secrets",
            "6",
            "7 and to give them to nobody else",
            "8",
            "9 for as long as the contract runs",
            "10",
            "11 and two years after its end",
            "12",
        ];
        assert_eq!(joined(&lines, 40), None);
    }

    #[test]
    fn the_lines_of_a_sentence_are_no_titles() {
        let lines = [
            "Account File: the number of the account and the time of its",
            "2",
            "zone, if the user has one;",
            "4",
            "Creation File: the address of the first visit;",
            "5",
            "Device File: the day when the device was first seen, type of",
            "6",
            "device, and the number that was proved;",
            "7",
            "Audit: the number of the account and the times",
            "8",
            "users, and their searches in the books",
            "13",
        ];
        assert_eq!(joined(&lines, 40), None);
    }

    #[test]
    fn leaders_with_a_number_alone_have_lost_their_title() {
        let blocks = [
            "# Contents",
            "The Mill ........ 2",
            "What to do after the flood",
            "**. . . . . . . . 4**",
            "Notes ........ 9",
        ];
        let mut want = blocks.to_vec();
        want.splice(2..4, ["What to do after the flood\t4"]);
        assert_eq!(joined(&blocks, 0).unwrap(), want);
        let size = [
            "Size",
            ". . . . . ....... 5 /4 x 19 inches Weight",
            "4 pounds",
        ];
        assert_eq!(joined(&size, 40), None);
    }

    #[test]
    fn numbers_that_fall_are_no_pages() {
        let blocks = [
            "# Contents",
            "Tea",
            "4",
            "Cake",
            "3",
            "Soup",
            "12",
            "Bread",
            "2",
        ];
        assert_eq!(joined(&blocks, 40), None);
    }

    #[test]
    fn a_number_behind_a_whole_entry_is_no_section() {
        let blocks = [
            "# Contents",
            "Tea",
            "4",
            "Cake",
            "7",
            "9",
            "11",
            "Soup",
            "12",
            "Bread",
        ];
        let want = [
            "# Contents",
            "Tea\t4",
            "Cake\t7",
            "9",
            "11",
            "Soup\t12",
            "Bread",
        ];
        assert_eq!(joined(&blocks, 40).unwrap(), want);
    }
}
