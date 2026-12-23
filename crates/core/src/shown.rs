//! What a cell holds, told by the characters that it shows.
use std::borrow::Cow;

/// The kind of a value in a table, as a reader sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// Words, and codes such as `A-12`, `007` or `1.2.1`.
    Text,
    /// Four digits from 1900 to 2100.
    Year,
    /// A date or a time of day.
    Date,
    Number,
    /// Nothing at all, or a dash or dots in the place of a value.
    Nothing,
}

impl Shown {
    pub fn of(text: &str) -> Self {
        Self::read(text).0
    }

    /// The kind, and the value and its raised text where one stands behind it.
    fn read(text: &str) -> (Self, Option<(&str, &str)>) {
        let text = text.trim();
        usual(text).map_or_else(|| Self::told(text), |kind| (kind, None))
    }

    /// The same, by all the ways to write one.
    fn told(text: &str) -> (Self, Option<(&str, &str)>) {
        let mark = |c| dash(c) || space(c) || matches!(c, '.' | '…' | '*');
        if text.chars().map(plain).all(mark) {
            return (Self::Nothing, None);
        }
        // No date, amount or number is this long.
        if text.len() > 64 {
            return (Self::Text, None);
        }
        let shown = &*latin(text);
        let kind = match () {
            _ if !shown.contains(|c: char| c.is_ascii_digit()) => Self::Text,
            _ if shown.len() == 4 && shown.parse().is_ok_and(|n| (1900..=2100).contains(&n)) => {
                Self::Year
            }
            _ if date(shown) => Self::Date,
            _ if number(shown) => Self::Number,
            _ => {
                let raised = unraised(text);
                return match raised.map(|(value, _)| Self::of(value)) {
                    None | Some(Self::Nothing) => (Self::Text, None),
                    Some(kind) => (kind, raised),
                };
            }
        };
        (kind, None)
    }
}

/// What most cells hold, told by a look at each byte: words of ASCII without a digit, or digits with
/// at most a minus before them and a point between them.
fn usual(text: &str) -> Option<Shown> {
    let bytes = text.as_bytes();
    if bytes.first()?.is_ascii_alphabetic() {
        let words = bytes.iter().all(|b| b.is_ascii() && !b.is_ascii_digit());
        return words.then_some(Shown::Text);
    }
    let amount = bytes.strip_prefix(b"-").unwrap_or(bytes);
    let run = |bytes: &[u8]| bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    let (whole, rest) = amount.split_at(run(amount));
    let decimals = rest.strip_prefix(b".").unwrap_or(rest);
    let number = !whole.is_empty()
        && decimals.len() == run(decimals)
        && decimals.is_empty() == rest.is_empty()
        // A code
        && (whole.len() == 1 || whole[0] != b'0')
        && bytes.len() <= 64;
    let year = whole.len() == bytes.len()
        && whole.len() == 4
        && (&b"1900"[..]..=&b"2100"[..]).contains(&whole);
    number.then_some(if year { Shown::Year } else { Shown::Number })
}

/// Stands before an amount that is merged over several columns, in each of them but its first: one
/// amount must not look like several. Alone in a cell it says that the cell at the left reaches here.
pub const SAME: char = '←';

/// Alone in a cell it says that the cell above reaches here.
pub const ABOVE: char = '↑';

/// Whether a cell holds nothing but the sign that another one covers it.
pub fn is_covered(cell: &str) -> bool {
    let mut signs = cell.trim().chars();
    matches!(signs.next(), Some(SAME | ABOVE)) && signs.next().is_none()
}

/// Whether a cell holds nothing but an amount, or a dash or the sign of a merged cell in its place.
/// Amounts tell the rows of a table apart, not its subject, and there are many of them, so a text for
/// an encoder is better without. Years, dates and codes such as `007` are no amounts, and neither is
/// a whole number in the `first` cell of a row: it is often the key. Other numbers of orders or parts
/// look like amounts. A search for words in the whole text finds them.
pub fn is_amount(cell: &str, first: bool) -> bool {
    if is_covered(cell) {
        return true;
    }
    let again = cell.strip_prefix(SAME);
    let again = again.filter(|cell| Shown::of(cell) == Shown::Number);
    let cell = again.unwrap_or(cell);
    match Shown::read(cell) {
        // `10^3` and `2^n` are what people look for. Behind another amount a raised number is the
        // mark of a note.
        (Shown::Number, Some((value, mark)))
            if value == "10" && mark.contains(char::is_numeric)
                || mark.contains(char::is_alphabetic) =>
        {
            false
        }
        (Shown::Number, raised) => {
            !first || !digits(&latin(raised.map_or(cell.trim(), |(value, _)| value)))
        }
        (kind, _) => kind == Shown::Nothing,
    }
}

/// Whether a cell holds digits and nothing else. No year: those are names.
pub fn is_number(cell: &str) -> bool {
    digits(&latin(cell)) && Shown::of(cell) != Shown::Year
}

/// Whether a cell holds the sign of a currency and nothing else, as `$` or `US$`.
pub fn is_currency(cell: &str) -> bool {
    let sign = cell
        .trim()
        .trim_start_matches(|c: char| c.is_ascii_uppercase());
    let mut signs = sign.chars();
    cell.trim().len() - sign.len() <= 3
        && signs.next().is_some_and(currency)
        && signs.next().is_none()
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// A value and the raised text behind it, the mark of a note or an exponent, in each of the forms of
/// [`scripts`](crate::scripts): `1,234²`, `56^(a)`, `56^[1]`, `10^3` and `5<sup>2</sup>`. Stars and
/// daggers are marks of notes on the line as well, as in `0.081***`.
fn unraised(text: &str) -> Option<(&str, &str)> {
    let star = |c| matches!(c, '*' | '∗' | '⁎' | '†' | '‡');
    let end = text.trim_end_matches(star).len();
    if end < text.len() {
        return Some(text.split_at(end));
    }
    match text.as_bytes().last()? {
        b'0'..=b'9' => {
            let value = text.trim_end_matches(|c: char| c.is_ascii_digit());
            let value = value.strip_suffix('-').unwrap_or(value).strip_suffix('^')?;
            Some((value, &text[value.len() + 1..]))
        }
        b')' => (text.rsplit_once('^')).filter(|(_, mark)| mark.starts_with('(')),
        b']' => (text.rsplit_once('^')).filter(|(_, mark)| mark.starts_with('[')),
        b'>' => text.strip_suffix("</sup>")?.rsplit_once("<sup>"),
        0x80.. => {
            let raised = |c| matches!(c, '²' | '³' | '¹' | '\u{2070}'..='\u{207e}');
            let end = text.trim_end_matches(raised).len();
            (end < text.len()).then(|| text.split_at(end))
        }
        _ => None,
    }
}

/// The zeros of the scripts in use that have digits of their own. One to nine follow each.
const ZEROS: [char; 17] = [
    '٠', '۰', '०', '০', '੦', '૦', '୦', '௦', '౦', '೦', '൦', '๐', '໐', '༠', '၀', '០', '᠐',
];

/// The digit or mark of ASCII that stands for the same: full-width forms, and what other scripts
/// write in numbers.
fn plain(c: char) -> char {
    let ascii = |code: u32| char::from_u32(code).unwrap_or(c);
    match c {
        '\0'..='\u{7f}' => c,
        '\u{ff01}'..='\u{ff5e}' => ascii(c as u32 - 0xfee0),
        '٫' => '.',
        '٬' => ',',
        '٪' => '%',
        _ => (ZEROS.iter().map(|&zero| zero as u32))
            .find(|zero| (*zero..zero + 10).contains(&(c as u32)))
            .map_or(c, |zero| ascii(c as u32 - zero + '0' as u32)),
    }
}

fn latin(text: &str) -> Cow<'_, str> {
    match text.is_ascii() {
        true => Cow::Borrowed(text),
        false => text.chars().map(plain).collect(),
    }
}

fn dash(c: char) -> bool {
    matches!(c, '-' | '\u{2010}'..='\u{2015}' | '−')
}

/// A space, also one that a program puts between groups of digits. No line break.
fn space(c: char) -> bool {
    c.is_whitespace() && !c.is_control()
}

/// What Unicode calls a currency symbol.
fn currency(c: char) -> bool {
    matches!(
        c,
        '$' | '¢'..='¥' | '֏' | '؋' | '৲' | '৳' | '৻' | '૱' | '௹' | '฿' | '៛'
            | '\u{20a0}'..='\u{20cf}' | '﷼' | '﹩' | '￠' | '￡' | '￥' | '￦'
    )
}

/// `2024-01-31`, `31/1/24`, `31.1.2024 12:30` or `7:05 PM`.
fn date(text: &str) -> bool {
    let half = |c| matches!(c, 'A' | 'P' | 'M' | 'a' | 'p' | 'm');
    let text = text.trim_end_matches(half).trim_end();
    let known = |b: u8| b.is_ascii_digit() || b"/-.: ".contains(&b);
    if !text.bytes().all(known) {
        return false;
    }
    let mut parts = text.split(|c: char| !c.is_ascii_digit()).map(str::len);
    if text.contains(':') && parts.clone().all(|n| (1..=2).contains(&n)) {
        return true;
    }
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(1..=2), Some(1..=2), Some(2 | 4)) | (Some(4), Some(1..=2), Some(1..=2))
    )
}

/// A bracket or another sign that can stand beside an amount.
fn beside(c: char) -> bool {
    matches!(
        c,
        '(' | ')' | '+' | '▲' | '▼' | '△' | '▽' | '↑' | '↓' | '%' | '‰'
    )
}

/// A year with the mark of a note, as in `2016.1)` or `20161)`.
fn noted(text: &str) -> bool {
    let parts = text
        .strip_suffix(')')
        .and_then(|text| text.split_at_checked(4));
    parts.is_some_and(|(year, note)| {
        let note = note.trim_start_matches(['.', ' ', '(']);
        Shown::of(year) == Shown::Year && digits(note) && note.len() < 3
    })
}

/// Whether what stands behind the last digit says how many thousands or millions the amount has, as
/// in `$1.2M`, `3,4 Mio.` or `NT$3.5萬`. Codes, sizes and names end in the same letters, as `3M`,
/// `10K`, `5G`, `100m`, `1.1B` and `0.5 M` do. So a letter needs the sign of a currency, but `k`
/// stands alone, and so do `K`, `M` and `B` right behind a number that a point or a comma divides.
/// `3511 BN` is a part of Utrecht.
fn times(amount: &str, mark: &str, money: bool) -> bool {
    let divided = amount.contains(['.', ',']);
    let mark = match mark {
        "k" => return true,
        "K" | "M" if divided => return true,
        "B" if divided && amount.bytes().filter(u8::is_ascii_digit).count() > 2 => return true,
        // No word below is longer.
        _ if mark.len() > 24 => return false,
        _ => mark.trim_start_matches(space),
    };
    if mark == "BN" && !divided {
        return money;
    }
    let power = |c| "十百千万萬億亿兆백천만억조".contains(c);
    match &*mark.trim_end_matches('.').to_lowercase() {
        "k" | "m" | "b" | "t" | "l" | "mn" | "tn" | "mm" | "md" | "mi" | "bi" | "mil" => money,
        "cr" | "crore" | "lakh" => money,
        "bn" | "mio" | "mrd" | "mia" | "mln" | "mld" | "mlrd" | "tsd" => true,
        "тыс" | "млн" | "млрд" | "трлн" | "thousand" | "million" | "millions" => true,
        "billion" | "billions" | "trillion" | "trillions" => true,
        "" => false,
        mark => {
            // The words for yen, yuan and won stand behind the amount.
            let mark = mark.trim_end_matches(['元', '円', '圓', '圆', '원']);
            mark.chars().all(power)
        }
    }
}

/// `1,234.5`, `(12)`, `NT$ 1 200`, `-3 %`, `1.2E+05`, or `▲ 5.0` as Excel can write a negative number
/// in Japan. A leading zero shows a code, and so do groups of digits that are none of a number, as
/// in `1.2.1` or `555 12 34`. A plus behind a number means more than that number, as in `65+`.
fn number(text: &str) -> bool {
    let around = |c: char| dash(c) || space(c) || currency(c) || beside(c);
    let more = text.trim_end_matches(|c| c != '+' && around(c));
    if more.ends_with('+') || noted(text) {
        return false;
    }
    let digit = |c: char| c.is_ascii_digit();
    let inner = text.trim_matches(around);
    let (amount, mark) = inner.split_at(inner.rfind(digit).map_or(0, |at| at + 1));
    if !mark.is_empty() && !times(amount, mark, text.contains(currency)) {
        return false;
    }
    let mut text = amount;
    if let Some((unit, amount)) = text.split_once('$')
        && unit.len() <= 3
        && unit.bytes().all(|b| b.is_ascii_uppercase())
    {
        text = amount.trim_start_matches(around);
    }
    let (text, exponent) = text.split_once(['E', 'e']).unwrap_or((text, "0"));
    if !digits(exponent.trim_start_matches(['+', '-'])) {
        return false;
    }
    let (whole, decimals) = match text.rfind(['.', ',']) {
        // A mark that comes again stands between groups.
        Some(at) if !text[..at].contains(&text[at..=at]) => (&text[..at], &text[at + 1..]),
        _ => (text, "0"),
    };
    let code = |whole: &str| whole.len() > 1 && whole.starts_with('0');
    if !digits(decimals) || text.is_empty() {
        return false;
    }
    if whole.is_empty() || digits(whole) {
        return !code(whole);
    }
    let group = |c| space(c) || matches!(c, '.' | ',' | '\'' | '’');
    let Some(mark) = whole.chars().find(|&c| group(c)) else {
        return false;
    };
    // In India the groups in the middle have two digits.
    let mut groups = whole.split(mark);
    let first = groups
        .next()
        .is_some_and(|g| digits(g) && g.len() <= 3 && !code(g));
    let last = groups
        .next_back()
        .is_some_and(|g| digits(g) && g.len() == 3);
    first && last && groups.all(|g| digits(g) && matches!(g.len(), 2 | 3))
}

#[cfg(test)]
mod tests {
    use super::{
        Shown::{self, *},
        is_amount, is_covered, is_currency, usual,
    };

    #[test]
    fn the_quick_look_tells_what_the_long_one_does() {
        let mut told = 0;
        let mut look = |text: &str| {
            let text = text.trim();
            if let Some(kind) = usual(text) {
                assert_eq!((kind, None), Shown::told(text), "{text}");
                told += 1;
            }
        };
        // Every text of up to five of these signs
        let signs = [
            "", "0", "1", "2", "9", ".", "-", ",", " ", "A", "e", "%", "é", "٣", "$",
        ];
        for n in 0..signs.len().pow(5) {
            let sign = |place: u32| signs[n / signs.len().pow(place) % signs.len()];
            look(&[0, 1, 2, 3, 4].map(sign).concat());
        }
        for n in 0..12_000 {
            for text in [
                n.to_string(),
                format!("-{n}"),
                format!("{n}.{n}"),
                format!("0{n}"),
            ] {
                look(&text);
            }
        }
        for long in 60..70 {
            look(&"7".repeat(long));
            look(&"word ".repeat(long / 5));
            look(&format!("7.{}", "3".repeat(long)));
        }
        assert!(told > 50_000, "{told}");
        assert_eq!(
            [
                "1899", "1900", "2100", "2101", "-1950", "20.5", "Total", "12", "-0.5"
            ]
            .map(usual),
            [
                Number, Year, Year, Number, Number, Number, Text, Number, Number
            ]
            .map(Some)
        );
        assert_eq!(
            ["", "007", "1.", ".5", "A1", "1,2", "-"].map(usual),
            [None; 7]
        );
    }

    #[test]
    fn the_sign_of_a_currency_stands_alone() {
        for cell in ["$", " € ", "US$", "NT$", "R$", "￥", "₹"] {
            assert!(is_currency(cell), "{cell}");
        }
        for cell in ["", "USD", "$5", "$$", "ABCD$", "us$", "%", "$ -"] {
            assert!(!is_currency(cell), "{cell}");
        }
    }

    #[test]
    fn the_characters_of_a_cell_tell_its_kind() {
        for (kind, cells) in [
            (
                Number,
                &[
                    "0",
                    "7",
                    "1,2",
                    "3120",
                    "306194861",
                    "0.5",
                    ".05",
                    "-5.2",
                    "(1,234.50)",
                    "1.234,5",
                    "12,34,567",
                    "1 200",
                    "1\u{202f}234\u{a0}€",
                    "1'234.5",
                    "NT$ 1,200",
                    "US$1 300",
                    "-3 %",
                    "12.5‰",
                    "1.2E+05",
                    "2.0e-11",
                    "1.234.567",
                    "▼5.0%",
                    "△ 1,200",
                    "−5.0",
                    "₹ 12,34,567",
                    "1 234,50 ₽",
                    "฿500",
                    "1\u{2009}234\u{2009}567",
                    "１２",
                    "（１，２３４．５０）",
                    "－５",
                    "٣٬٤٥٦٫٧",
                    "۱۲٪",
                    "१२,३४,५६७",
                    "๑๒๓",
                    "+5",
                    "+ 1.5 %",
                    "$(1,200)",
                    "(5.0)%",
                    // With the mark of a note, or an exponent
                    "1,234²",
                    "56^(a)",
                    "56^[1]",
                    "5.0% ⁽¹⁾",
                    "$ 12<sup>a, b</sup>",
                    "10^-3",
                    "0.081***",
                    "-1.45 *",
                    "(0.31)**",
                    "12†",
                    "1,204‡",
                    "0.5∗∗",
                    // A point of a list, and halves of a bracket that a page has in two cells
                    "1)",
                    "(1,234",
                    "2,016.1)",
                    "(20161)",
                    "20161",
                ][..],
            ),
            (
                Year,
                &["1900", "2024", " 2100 ", "２０２４", "٢٠٢٤", "2024*"],
            ),
            (
                Date,
                &[
                    "2024-01-31",
                    "31/1/24",
                    "31.1.2024 12:30",
                    "7:05 PM",
                    "23:59:01",
                    "2024/1/5",
                    "２０２４／１／５",
                    "31.12.2015*",
                ],
            ),
            (
                Nothing,
                &["", " ", "-", "—", "...", "…", "**", "－", "−", "―"],
            ),
            (
                Text,
                &[
                    "Net",
                    "007",
                    "02 9123 4567",
                    "555 12 34",
                    "1.2.1",
                    "A-12",
                    "510-841-8484",
                    "5 kg",
                    "Q1",
                    "1 2",
                    "12,",
                    "1,23,",
                    "E5",
                    "5E",
                    "1 234,",
                    "^(1)",
                    "²",
                    "x²",
                    "Net<sup>2</sup>",
                    "2^n",
                    "1,234^",
                    "- ²",
                    "n/a",
                    "1-5%",
                    "1.2.1.1",
                    "0123.5",
                    "45CR",
                    "100.00 Cr",
                    "EUR 12.50",
                    "5%%a",
                    "1\n200",
                    "००७",
                    "三",
                    "½",
                    "▼",
                    "minus 5",
                    "65+",
                    "1,000 +",
                    "６５＋",
                    "$100+",
                    "2016.1)",
                    "2016 2)",
                    "2016 (3)",
                    "202012)",
                    "Net*",
                    "A4*",
                    "3*4",
                    "*5",
                    "†",
                ],
            ),
        ] {
            for cell in cells {
                assert_eq!(Shown::of(cell), kind, "{cell:?}");
            }
        }
    }

    #[test]
    fn thousands_and_millions_can_stand_behind_an_amount() {
        for cell in "$1.2M|$3M|$5B|US$3.4bn|NT$ 12 k|£165m|£1,094m|($0.4M)|-$2.5K|▲ 1.2M|3,4 M€|\
            1,2 Md €|12 k€|R$ 50 mil|₹127Cr|₹18.71L|$2 million|12k|1,235k|736.29M|3,366K|0.2M|\
            150.69B|28.70B|1.2bn|1.2 BN|£3BN|5 billion|10 Million|120 Mio.|€3,4 Mio.|3 Mrd. €|2,5 млн ₽|\
            500 тыс.|NT$3.5萬|¥120億|120億円|3.5萬元|５億|1,200円|12,000원|3억|2千萬"
            .split('|')
        {
            assert_eq!(Shown::of(cell), Number, "{cell:?}");
            assert!(is_amount(cell, true), "{cell:?}");
        }
        for cell in "M12|3M|5G|A4|1st|Q1|v1.2|4x4|10K|401K|7B|1.1B|100m|1.5 m|0.5 M|77.4 K|2.0T|\
            12 h|$5/h|$10k+|10-K|1.2.1M|$045K|12MM|3D|1613418362M|2M5|3511 BN|3千人|2024年|$5 off|$k|k"
            .split('|')
        {
            assert_eq!(Shown::of(cell), Text, "{cell:?}");
        }
    }

    #[test]
    fn the_lengths_of_its_numbers_tell_a_date() {
        let mut texts = vec![String::new()];
        for from in 0..29_524 {
            // All texts of up to ten of these signs.
            texts.extend(['1', '-', ':'].map(|sign| format!("{}{sign}", texts[from])));
        }
        assert_eq!(texts.last().unwrap(), "::::::::::");
        for text in texts {
            let parts: Vec<_> = text.split(['-', ':']).map(str::len).collect();
            let clock = text.contains(':') && parts.iter().all(|n| matches!(n, 1 | 2));
            let day = matches!(parts[..], [1 | 2, 1 | 2, 2 | 4, ..] | [4, 1 | 2, 1 | 2, ..]);
            assert_eq!(super::date(&text), clock || day, "{text}");
        }
        for c in '\0'..=char::MAX {
            assert_eq!(super::beside(c), "()+▲▼△▽↑↓%‰".contains(c), "{c:?}");
        }
    }

    #[test]
    fn a_whole_number_can_be_the_key_of_its_row() {
        assert!(is_amount("306194861", false) && !is_amount("306194861", true));
        assert!(is_amount("1,200", true) && is_amount("-5", true) && is_amount("0.5", true));
        assert!(!is_amount("2024", false) && !is_amount("007", false) && !is_amount("Net", true));
        assert!(is_amount("-", false) && is_amount("…", true));
        assert!(is_amount("१२३४", false) && !is_amount("१२३४", true) && is_amount("－", true));
        assert!(is_amount("1,234^2", true) && is_amount("56²", false) && !is_amount("56²", true));
        assert!(is_amount("0.081***", true) && is_amount("10*", false) && !is_amount("56*", true));
        for power in ["10³", "10^-3", "10<sup>3</sup>", "2^(n)", "2<sup>n</sup>"] {
            assert_eq!(Shown::of(power), Shown::Number);
            assert!(!is_amount(power, false), "{power}");
        }
    }

    #[test]
    fn an_amount_over_several_columns_is_one_in_each_of_them() {
        assert!(is_amount("←0.5", false) && is_amount("←0.5", true) && is_amount("←$1,200", false));
        assert!(is_amount("←7", false) && !is_amount("←7", true));
        assert!(!is_amount("←2024", false) && !is_amount("←North", false));
        assert!(!is_amount("←←0.5", false));
    }

    #[test]
    fn the_sign_of_a_merged_cell_says_nothing_of_its_own() {
        for sign in ["←", "↑", " ← "] {
            assert!(is_covered(sign) && is_amount(sign, false) && is_amount(sign, true));
        }
        for text in ["", "→", "←←", "↑ 5", "←0.5", "North ↑"] {
            assert!(!is_covered(text), "{text}");
        }
    }

    #[test]
    fn long_cells_are_text() {
        assert_eq!(Shown::of(&"9".repeat(65)), Text);
        assert_eq!(Shown::of(&"1,".repeat(1 << 20)), Text);
        assert_eq!(Shown::of(&"１".repeat(1 << 20)), Text);
        assert_eq!(Shown::of(&"-".repeat(1 << 20)), Nothing);
    }
}
