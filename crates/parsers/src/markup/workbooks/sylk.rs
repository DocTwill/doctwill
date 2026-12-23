//! SYLK (`.slk`), which Multiplan and Excel write for a single sheet, and programs on the web too. Each
//! line is a record of fields that begin with a letter: `C;Y2;X1;K"Bolt"`.
use super::{
    formula,
    loose::{Looks, Loose, Place, guessed},
};
use crate::xls_book::{
    Book, Caps,
    sheets::{Kind, Look, MAX_COLUMNS, Sheets},
};
use doctwill_core::Result;
use std::{borrow::Cow, collections::HashMap};
use unicode_normalization::char::compose;

/// The letters that ISO 6937 has in its second half, from `!` to `~`. Behind the sign for them (ESC and
/// `N`) stands one of these keys. A blank is a key without a letter.
const LETTERS: &str = concat!(
    "¡¢£ ¥ §¤‘“«←↑→↓",  // ! to /
    "°±²³×µ¶·÷’”»¼½¾¿", // 0 to ?
    "                ", // @ to O, the accents
    "―¹®©™♪¬¦    ⅛⅜⅝⅞", // P to _
    "ΩÆĐªĦ ĲĿŁØŒºÞŦŊŉ", // ` to o
    "ĸæđðħıĳŀłøœßþŧŋ",  // p to ~
);
/// The accents by their keys. The letter follows.
const ACCENTS: [(u8, char, char); 13] = [
    (b'A', '\u{300}', '`'),
    (b'B', '\u{301}', '´'),
    (b'C', '\u{302}', '^'),
    (b'D', '\u{303}', '~'),
    (b'E', '\u{304}', '¯'),
    (b'F', '\u{306}', '˘'),
    (b'G', '\u{307}', '˙'),
    (b'H', '\u{308}', '¨'),
    (b'J', '\u{30a}', '˚'),
    (b'K', '\u{327}', '¸'),
    (b'M', '\u{30b}', '˝'),
    (b'N', '\u{328}', '˛'),
    (b'O', '\u{30c}', 'ˇ'),
];

/// The records of a text. Programs end their lines in each of the three ways.
fn records(text: &str) -> impl Iterator<Item = &str> {
    text.split(['\n', '\r']).filter(|line| !line.is_empty())
}

/// Whether a text begins with a sheet of this kind. A table of IDs and prices can begin with `ID;P` too,
/// so a file whose `named` says nothing needs a record of cells.
pub(super) fn begins(text: &str, named: bool) -> bool {
    let place = |field: &str| {
        let number = field.strip_prefix(['X', 'Y']);
        number.is_some_and(|digits| {
            (1..=7).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
    };
    let cells = |line: &str| {
        let mut fields = line.split(';');
        match fields.next() {
            Some("B") => fields.take(2).filter(|field| place(field)).count() == 2,
            Some("C") => {
                fields.next().is_some_and(place) && fields.any(|field| field.starts_with('K'))
            }
            _ => false,
        }
    };
    text.starts_with("ID;P") && (named || records(text).skip(1).any(cells))
}

/// The fields of a record: the letter of each and what stands behind it, and whether that was a text in
/// quotes.
struct Fields<'t> {
    rest: &'t str,
    /// The program doubles the quotes in a text, and not the semicolons.
    quotes: bool,
}

impl<'t> Iterator for Fields<'t> {
    type Item = (char, Cow<'t, str>, bool);

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.rest.strip_prefix(';')?;
        let Some(letter) = rest.chars().next() else {
            self.rest = "";
            return None;
        };
        let body = &rest[letter.len_utf8()..];
        let bytes = body.as_bytes();
        // A formula and the code of a format can begin with a quote that is a part of them.
        let quoted = matches!(letter, 'K' | 'A') && bytes.first() == Some(&b'"');
        let mut at = usize::from(quoted);
        let single = |at: usize| bytes.get(at) == Some(&b';') && bytes.get(at + 1) != Some(&b';');
        let end = loop {
            match (bytes.get(at), quoted) {
                (None, _) => break at,
                (Some(b'"'), true) if self.quotes => match bytes.get(at + 1) {
                    Some(b'"') => at += 2,
                    _ => break at,
                },
                (Some(b'"'), true) if at + 1 == bytes.len() || single(at + 1) => break at,
                (Some(b';'), false) if single(at) => break at,
                // The second one of two does not begin a field.
                (Some(b';'), _) if !self.quotes && bytes.get(at + 1) == Some(&b';') => at += 2,
                _ => at += 1,
            }
        };
        let inside = &body[usize::from(quoted)..end];
        let after = &body[end..];
        self.rest = after.find(';').map_or("", |start| &after[start..]);
        let inside = match (self.quotes, quoted) {
            (true, true) if inside.contains("\"\"") => inside.replace("\"\"", "\"").into(),
            (false, _) if inside.contains(";;") => inside.replace(";;", ";").into(),
            _ => Cow::Borrowed(inside),
        };
        Some((letter, inside, quoted))
    }
}

/// A text with the signs that stand behind ESC: a byte in two halves, or a letter by its key.
fn signs(text: Cow<'_, str>) -> Cow<'_, str> {
    let Some((start, rest)) = text.split_once('\u{1b}') else {
        return text;
    };
    let mut out = String::from(start);
    for part in rest.split('\u{1b}') {
        let mut signs = part.chars();
        match (signs.next(), signs.next()) {
            (Some(high @ ' '..='/'), Some(low @ '0'..='?')) => {
                let byte = [(high as u8 & 15) << 4 | (low as u8 & 15)];
                out.push_str(
                    &encoding_rs::WINDOWS_1252
                        .decode_without_bom_handling(&byte)
                        .0,
                );
            }
            (Some('N'), Some(key @ '!'..='~')) => {
                let accent = ACCENTS.iter().find(|(own, ..)| char::from(*own) == key);
                let known = LETTERS.chars().nth(key as usize - usize::from(b'!'));
                match accent {
                    Some(&(_, mark, alone)) => match signs.next() {
                        Some(' ') | None => out.push(alone),
                        Some(letter) => match compose(letter, mark) {
                            Some(whole) => out.push(whole),
                            None => out.extend([letter, mark]),
                        },
                    },
                    None => out.extend(known.filter(|&sign| sign != ' ')),
                }
            }
            _ => signs = part.chars(),
        }
        out.push_str(signs.as_str());
    }
    match out.contains('\r') {
        true => out.replace("\r\n", "\n").replace('\r', "\n").into(),
        false => out.into(),
    }
}

/// How the cells of a place look, as far as something says so.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Form {
    /// The number of its format among those that the file lists.
    picture: Option<u32>,
    /// The kind of its format by one letter, and the digits behind the point.
    kind: Option<(u8, u8)>,
    bold: Option<bool>,
    /// The sheet does not tell the formula of the cell once it is protected.
    secret: bool,
}

impl Form {
    /// What this one leaves open the other one says.
    fn or(self, other: Self) -> Self {
        // A picture goes before a letter, but not one from further away.
        let own = self.picture.is_some() || self.kind.is_some();
        Self {
            picture: if own { self.picture } else { other.picture },
            kind: if own { self.kind } else { other.kind },
            bold: self.bold.or(other.bold),
            secret: self.secret || other.secret,
        }
    }

    fn look(self, pictures: &[String]) -> Look {
        let digits = |many: u8| match many {
            0 => "0".to_owned(),
            _ => format!("0.{}", "0".repeat(usize::from(many))),
        };
        let format = match (self.picture, self.kind) {
            (Some(number), _) => pictures.get(number as usize).cloned(),
            (None, Some((b'F', many))) => Some(digits(many)),
            (None, Some((b'$', many))) => Some(format!("\"$\"#,##{}", digits(many))),
            (None, Some((b'%', many))) => Some(digits(many) + "%"),
            (None, Some((b'E', many))) => Some(digits(many) + "E+00"),
            _ => None,
        };
        Look {
            format: format.filter(|code| !code.is_empty() && !code.eq_ignore_ascii_case("general")),
            bold: self.bold == Some(true),
            secret: self.secret,
            ..Look::default()
        }
    }
}

/// What a record of formats is about.
#[derive(Default)]
struct Forms {
    pictures: Vec<String>,
    /// Those of the sheet, of its rows, of its columns and of cells.
    sheet: Form,
    rows: HashMap<u32, Form>,
    columns: HashMap<u32, Form>,
    cells: HashMap<Place, Form>,
    /// The first and the last one of some that do not show.
    hidden_rows: Vec<(u32, u32)>,
    hidden_columns: Vec<(u32, u32)>,
}

/// The number of a line, from 0, by the one in the file.
fn line(number: &str) -> Option<u32> {
    number.trim().parse::<u32>().ok()?.checked_sub(1)
}

impl Forms {
    /// A record of formats. It moves the place of the next cell.
    fn read(&mut self, fields: Fields<'_>, place: &mut Place) {
        let mut form = Form::default();
        let (mut row, mut column, mut sheet, mut cell) = (None, None, false, false);
        let mut height = None;
        for (letter, value, _) in fields {
            match letter {
                'X' => (place.1, cell) = (line(&value).unwrap_or(place.1), true),
                'Y' => (place.0, cell) = (line(&value).unwrap_or(place.0), true),
                'R' => row = line(&value),
                'C' => column = line(&value),
                'D' => sheet = true,
                'P' => form.picture = value.trim().parse().ok(),
                'F' => {
                    let mut signs = value.bytes();
                    let kind = signs.next().unwrap_or_default();
                    let digits = signs.take_while(u8::is_ascii_digit);
                    let many = digits.fold(0u8, |many, digit| {
                        many.saturating_mul(10).saturating_add(digit - b'0')
                    });
                    form.kind = Some((kind, many.min(30)));
                }
                // Behind an M stands the number of a font.
                'S' => {
                    let style = value.split('M').next().unwrap_or_default();
                    form.bold = Some(style.contains('D'));
                }
                'M' => height = value.trim().parse::<u32>().ok(),
                'W' => {
                    let mut numbers = value.split_ascii_whitespace();
                    let ends = numbers
                        .next()
                        .and_then(line)
                        .zip(numbers.next().and_then(line));
                    if let Some((first, last)) = ends
                        && numbers.next() == Some("0")
                        && first <= last
                        && first < MAX_COLUMNS
                    {
                        self.hidden_columns.push((first, last.min(MAX_COLUMNS - 1)));
                    }
                }
                _ => {}
            }
        }
        if let Some(row) = row.filter(|_| height == Some(0)) {
            self.hidden_rows.push((row, row));
        }
        // The letter for the usual kind says as much as none.
        form.kind = form.kind.filter(|(kind, _)| *kind != b'D');
        let slot = match (cell, row, column) {
            (true, ..) => self.cells.entry(*place).or_default(),
            (_, Some(row), _) => self.rows.entry(row).or_default(),
            (.., Some(column)) => self.columns.entry(column).or_default(),
            _ if sheet => &mut self.sheet,
            _ => return,
        };
        *slot = form.or(*slot);
    }

    fn of(&self, place: Place) -> Form {
        let some = |form: Option<&Form>| form.copied().unwrap_or_default();
        some(self.cells.get(&place))
            .or(some(self.rows.get(&place.0)))
            .or(some(self.columns.get(&place.1)))
            .or(self.sheet)
    }
}

pub(super) fn read(text: &str, name: &str, caps: Caps, formulas: bool) -> Result<Book> {
    let mut book = Sheets::new(caps);
    let mut cells = Loose::new(caps.cells);
    let mut forms = Forms::default();
    let (mut place, mut date1904, mut quotes) = ((0, 0), false, false);
    book.begin(name.to_owned())?;
    for record in records(text) {
        let (kind, rest) = match record.find(';') {
            Some(end) => record.split_at(end),
            None => (record.trim_end(), ""),
        };
        let mut fields = Fields { rest, quotes };
        match kind {
            // LibreOffice wrote its texts in a way of its own until 2009.
            "ID" => quotes = rest.starts_with(";PSCALC3"),
            "P" => {
                if let Some(('P', code, _)) = fields.next() {
                    forms.pictures.push(signs(code).into_owned());
                }
            }
            "O" => {
                for (letter, value, _) in fields {
                    match letter {
                        'V' => date1904 = value.trim() == "4",
                        'P' => book.protect(),
                        _ => {}
                    }
                }
            }
            "F" => forms.read(fields, &mut place),
            "C" => {
                let (mut held, mut own, mut note, mut secret) = (None, None, None, false);
                for (letter, text, quoted) in fields {
                    match letter {
                        'X' => place.1 = line(&text).unwrap_or(place.1),
                        'Y' => place.0 = line(&text).unwrap_or(place.0),
                        'K' if quoted => held = Some((Kind::Text, signs(text))),
                        'K' => held = Some(guessed(signs(text))),
                        'E' | 'M' => own = Some(signs(text)),
                        'A' => note = Some(signs(text)),
                        'H' => secret = true,
                        _ => {}
                    }
                }
                if let Some(note) = note {
                    book.note(place, note.into_owned())?;
                }
                if secret {
                    forms.cells.entry(place).or_default().secret = true;
                }
                let own = own.filter(|_| formulas || held.is_none());
                let own = own.map(|text| formula::named(text.trim(), place.0, place.1));
                if own.is_some() || held.as_ref().is_some_and(|(_, text)| !text.is_empty()) {
                    let (kind, text) = held.unzip();
                    let kind = kind.unwrap_or(Kind::Number);
                    cells.add(place, kind, 0, text.as_deref(), own.as_deref())?;
                }
            }
            "E" => break,
            _ => {}
        }
    }
    for (first, last) in &forms.hidden_columns {
        book.hide_columns(*first, *last);
    }
    let (mut looks, mut numbers) = (Looks::new(), HashMap::new());
    let mut hidden = std::mem::take(&mut forms.hidden_rows);
    let outside = cells.outside;
    cells.write(&mut book, &mut hidden, &mut { super::GAPS }, |place, _| {
        let form = forms.of(place);
        *(numbers.entry(form)).or_insert_with(|| looks.number(form.look(&forms.pictures)))
    })?;
    let mut book = book.finish(&looks.list, date1904)?;
    book.warnings.extend(super::beyond(outside));
    Ok(book)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(record: &str, quotes: bool) -> Vec<(char, String)> {
        let fields = Fields {
            rest: record,
            quotes,
        };
        let text = |(letter, text, _): (char, Cow<'_, str>, bool)| (letter, signs(text).into());
        fields.map(text).collect()
    }

    #[test]
    fn a_record_ends_its_fields_at_single_semicolons() {
        let of = |record: &str| fields(record, false);
        let own = |list: &[(char, &str)]| -> Vec<(char, String)> {
            list.iter()
                .map(|(letter, text)| (*letter, (*text).into()))
                .collect()
        };
        assert_eq!(
            of(";Y2;X1;K42"),
            own(&[('Y', "2"), ('X', "1"), ('K', "42")])
        );
        assert_eq!(
            of(";K\"a;;b\";ERC[1]"),
            own(&[('K', "a;b"), ('E', "RC[1]")])
        );
        // Quotes inside of a text stand for themselves, and so does a semicolon that nobody doubled.
        assert_eq!(of(";K\"5\" pipe\""), own(&[('K', "5\" pipe")]));
        assert_eq!(of(";K\"\"a\"\";X2"), own(&[('K', "\"a\""), ('X', "2")]));
        assert_eq!(of(";K\"a;b\";X2"), own(&[('K', "a;b"), ('X', "2")]));
        assert_eq!(of(";K\"a\";;b\";X2"), own(&[('K', "a\";b"), ('X', "2")]));
        assert_eq!(
            of(";M{1,2;;3,4};R2"),
            own(&[('M', "{1,2;3,4}"), ('R', "2")])
        );
        assert_eq!(of(";P\"$\"0;;\"-\""), own(&[('P', "\"$\"0;\"-\"")]));
        assert_eq!(of(";E\"a\"&RC1;K1"), own(&[('E', "\"a\"&RC1"), ('K', "1")]));
        for record in ["", ";", ";;", ";K\"", ";K\"a", ";K;", "K1", ";é"] {
            of(record);
        }
        let old = fields(";K\"a \"\"b\"\"; c\";X2", true);
        assert_eq!(old, own(&[('K', "a \"b\"; c"), ('X', "2")]));
    }

    #[test]
    fn signs_behind_an_escape_are_letters_and_bytes() {
        let read = |text: &'static str| signs(text.into()).into_owned();
        assert_eq!(read("a\u{1b} :b"), "a\nb");
        assert_eq!(read("a\u{1b} =\u{1b} :b\u{1b} =c"), "a\nb\nc");
        assert_eq!(read("\u{1b}(0 5"), "€ 5");
        assert_eq!(
            read("K\u{1b}NHoln, Citro\u{1b}NHen, \u{1b}NAa, \u{1b}NKC"),
            "Köln, Citroën, à, Ç"
        );
        assert_eq!(read("\u{1b}NH "), "¨");
        assert_eq!(
            read("Stra\u{1b}N{e, 5 \u{1b}N5m, \u{1b}N<W, 1\u{1b}N1"),
            "Straße, 5 µm, ¼W, 1±"
        );
        assert_eq!(
            read("\u{1b}Na\u{1b}Nq\u{1b}Ni\u{1b}Ny\u{1b}N~\u{1b}NP"),
            "ÆæØøŋ―"
        );
        for text in [
            "\u{1b}",
            "\u{1b}N",
            "\u{1b}é",
            "\u{1b}NA",
            "\u{1b} é",
            "\u{1b}\u{1b}N@",
        ] {
            read(text);
        }
        assert_eq!(LETTERS.chars().count(), 94);
    }

    #[test]
    fn a_table_of_ids_and_prices_is_no_sheet() {
        assert!(begins(
            "ID;PWXL;N;E\r\nP;PGeneral\r\nB;Y2;X2;D0 0 1 1\r\n",
            false
        ));
        assert!(begins("ID;PPhp\nC;Y1;X1;K\"a\"\n", false));
        assert!(begins("ID;PWXL\rC;X1;K1\r", false));
        assert!(!begins(
            "ID;Preis;Menge\nA;2,50;4\nB;0,75;30\nC;Kabel;7\n",
            false
        ));
        assert!(begins("ID;P\nE\n", true));
        assert!(!begins("ID;P\nE\n", false));
        assert!(!begins("Name;P\n", true));
    }
}
