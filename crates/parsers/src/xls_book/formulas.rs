//! The formulas of an old workbook, as Excel shows them.
//!
//! A formula is a list of tokens in reverse Polish order (MS-XLS 2.2.2). The parentheses that the
//! author typed are tokens too, so the text needs no rules of precedence. A formula with a token
//! that is not understood has no text: a wrong one would be worse than none.
use super::{charts::Area, spend};
use crate::{
    xls_pages::Page,
    xls_records::{characters, word},
};
use std::{fmt::Write, sync::LazyLock};

/// The functions by their number, with the count of the parameters where it is fixed (MS-XLS
/// 2.5.198.17). A dot stands for a number without a function.
const FUNCTIONS: &str = "\
COUNT IF ISNA/1 ISERROR/1 SUM AVERAGE MIN MAX ROW COLUMN NA/0 NPV STDEV DOLLAR FIXED SIN/1 \
COS/1 TAN/1 ATAN/1 PI/0 SQRT/1 EXP/1 LN/1 LOG10/1 ABS/1 INT/1 SIGN/1 ROUND/2 LOOKUP INDEX \
REPT/2 MID/3 LEN/1 VALUE/1 TRUE/0 FALSE/0 AND OR NOT/1 MOD/2 DCOUNT/3 DSUM/3 DAVERAGE/3 DMIN/3 \
DMAX/3 DSTDEV/3 VAR DVAR/3 TEXT/2 LINEST TREND LOGEST GROWTH GOTO/1 HALT RETURN PV FV NPER PMT \
RATE MIRR/3 IRR RAND/0 MATCH DATE/3 TIME/3 DAY/1 MONTH/1 YEAR/1 WEEKDAY HOUR/1 MINUTE/1 \
SECOND/1 NOW/0 AREAS/1 ROWS/1 COLUMNS/1 OFFSET ABSREF/2 RELREF/2 ARGUMENT SEARCH TRANSPOSE/1 \
ERROR STEP/0 TYPE/1 ECHO SET.NAME CALLER/0 DEREF/1 WINDOWS SERIES DOCUMENTS ACTIVE.CELL/0 \
SELECTION/0 RESULT ATAN2/2 ASIN/1 ACOS/1 CHOOSE HLOOKUP VLOOKUP LINKS INPUT ISREF/1 \
GET.FORMULA/1 GET.NAME SET.VALUE/2 LOG EXEC CHAR/1 LOWER/1 UPPER/1 PROPER/1 LEFT RIGHT EXACT/2 \
TRIM/1 REPLACE/4 SUBSTITUTE CODE/1 NAMES DIRECTORY FIND CELL ISERR/1 ISTEXT/1 ISNUMBER/1 \
ISBLANK/1 T/1 N/1 FOPEN FCLOSE/1 FSIZE/1 FREADLN/1 FREAD/2 FWRITELN/2 FWRITE/2 FPOS DATEVALUE/1 \
TIMEVALUE/1 SLN/3 SYD/4 DDB GET.DEF REFTEXT TEXTREF INDIRECT REGISTER CALL ADD.BAR ADD.MENU \
ADD.COMMAND ENABLE.COMMAND CHECK.COMMAND RENAME.COMMAND SHOW.BAR DELETE.MENU DELETE.COMMAND \
GET.CHART.ITEM DIALOG.BOX/1 CLEAN/1 MDETERM/1 MINVERSE/1 MMULT/2 FILES IPMT PPMT COUNTA \
CANCEL.KEY FOR WHILE/1 BREAK/0 NEXT/0 INITIATE/2 REQUEST/2 POKE/3 EXECUTE/2 TERMINATE/1 RESTART \
HELP GET.BAR PRODUCT FACT/1 GET.CELL GET.WORKSPACE/1 GET.WINDOW GET.DOCUMENT DPRODUCT/3 \
ISNONTEXT/1 GET.NOTE NOTE STDEVP VARP DSTDEVP/3 DVARP/3 TRUNC ISLOGICAL/1 DCOUNTA/3 \
DELETE.BAR/1 UNREGISTER/1 . . USDOLLAR FINDB SEARCHB REPLACEB/4 LEFTB RIGHTB MIDB/3 LENB/1 \
ROUNDUP/2 ROUNDDOWN/2 ASC/1 DBCS/1 RANK . . ADDRESS DAYS360 TODAY/0 VDB ELSE/0 ELSE.IF/1 \
END.IF/0 FOR.CELL MEDIAN SUMPRODUCT SINH/1 COSH/1 TANH/1 ASINH/1 ACOSH/1 ATANH/1 DGET/3 \
CREATE.OBJECT VOLATILE LAST.ERROR/0 CUSTOM.UNDO CUSTOM.REPEAT FORMULA.CONVERT GET.LINK.INFO \
TEXT.BOX INFO/1 GROUP/0 GET.OBJECT DB PAUSE . . RESUME FREQUENCY/2 ADD.TOOLBAR DELETE.TOOLBAR/1 \
. RESET.TOOLBAR/1 EVALUATE/1 GET.TOOLBAR GET.TOOL SPELLING.CHECK ERROR.TYPE/1 APP.TITLE \
WINDOW.TITLE SAVE.TOOLBAR ENABLE.TOOL/3 PRESS.TOOL/3 REGISTER.ID GET.WORKBOOK AVEDEV BETADIST \
GAMMALN/1 BETAINV BINOMDIST/4 CHIDIST/2 CHIINV/2 COMBIN/2 CONFIDENCE/3 CRITBINOM/3 EVEN/1 \
EXPONDIST/3 FDIST/3 FINV/3 FISHER/1 FISHERINV/1 FLOOR/2 GAMMADIST/4 GAMMAINV/3 CEILING/2 \
HYPGEOMDIST/4 LOGNORMDIST/3 LOGINV/3 NEGBINOMDIST/3 NORMDIST/4 NORMSDIST/1 NORMINV/3 NORMSINV/1 \
STANDARDIZE/3 ODD/1 PERMUT/2 POISSON/3 TDIST/3 WEIBULL/4 SUMXMY2/2 SUMX2MY2/2 SUMX2PY2/2 \
CHITEST/2 CORREL/2 COVAR/2 FORECAST/3 FTEST/2 INTERCEPT/2 PEARSON/2 RSQ/2 STEYX/2 SLOPE/2 \
TTEST/4 PROB DEVSQ GEOMEAN HARMEAN SUMSQ KURT SKEW ZTEST LARGE/2 SMALL/2 QUARTILE/2 PERCENTILE/2 \
PERCENTRANK MODE TRIMMEAN/2 TINV/2 . MOVIE.COMMAND GET.MOVIE CONCATENATE POWER/2 PIVOT.ADD.DATA \
GET.PIVOT.TABLE GET.PIVOT.FIELD GET.PIVOT.ITEM RADIANS/1 DEGREES/1 SUBTOTAL SUMIF COUNTIF/2 \
COUNTBLANK/1 SCENARIO.GET OPTIONS.LISTS.GET/1 ISPMT/4 DATEDIF/3 DATESTRING/1 NUMBERSTRING/2 \
ROMAN OPEN.DIALOG SAVE.DIALOG VIEW.GET GETPIVOTDATA HYPERLINK PHONETIC/1 AVERAGEA MAXA MINA \
STDEVPA VARPA STDEVA VARA BAHTTEXT/1 THAIDAYOFWEEK/1 THAIDIGIT/1 THAIMONTHOFYEAR/1 \
THAINUMSOUND/1 THAINUMSTRING/1 THAISTRINGLENGTH/1 ISTHAIDIGIT/1 ROUNDBAHTDOWN/1 ROUNDBAHTUP/1 \
THAIYEAR/1";

static TABLE: LazyLock<Vec<(&str, Option<usize>)>> = LazyLock::new(|| {
    let words = FUNCTIONS.split_ascii_whitespace();
    let split = words.map(|word| match word.split_once('/') {
        Some((name, count)) => (name, count.parse().ok()),
        None => (word, None),
    });
    split.collect()
});

/// The functions that Excel 2007 brought. A workbook of the old format calls them with a mark for
/// functions of the future, a new one by their names.
const LATER: &[&str] = &[
    "AVERAGEIF",
    "AVERAGEIFS",
    "COUNTIFS",
    "CUBEKPIMEMBER",
    "CUBEMEMBER",
    "CUBEMEMBERPROPERTY",
    "CUBERANKEDMEMBER",
    "CUBESET",
    "CUBESETCOUNT",
    "CUBEVALUE",
    "IFERROR",
    "SUMIFS",
];

const SIGNS: [&str; 15] = [
    "+", "-", "*", "/", "^", "&", "<", "<=", "=", ">=", ">", "<>", " ", ",", ":",
];

/// Excel ends a formula at 8,192 characters.
const LONGEST: usize = 16 << 10;
/// So many letters may be moved while the parts of one formula are put together.
const WORK: usize = 1 << 20;
/// What each token takes from the room for what a file repeats.
const STEP: usize = 8;

/// The version of the records, which decides about the sizes of the tokens.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub(super) enum Version {
    Two,
    Three,
    Four,
    Five,
    Eight,
}

/// Another workbook that formulas refer to, or this one.
#[derive(Default)]
struct Linked {
    own: bool,
    /// The name of its file.
    file: String,
    /// The program that gives live data in its place, and what it is asked about.
    program: Option<(String, String)>,
    sheets: Vec<Option<String>>,
    names: Vec<Option<String>>,
}

/// What the numbers in the tokens of formulas stand for.
pub(super) struct Links {
    version: Version,
    page: Page,
    /// The sheets of this workbook in the order of its directory.
    sheets: Vec<String>,
    /// The names, each with the sheet that it belongs to where it is not one of the whole workbook.
    names: Vec<Option<(String, Option<usize>)>>,
    books: Vec<Linked>,
    places: Vec<(u16, i16, i16)>,
    /// The sheet whose formulas are being written.
    pub here: Option<usize>,
}

pub(super) fn error(code: u8) -> &'static str {
    match code {
        0x00 => "#NULL!",
        0x07 => "#DIV/0!",
        0x0f => "#VALUE!",
        0x17 => "#REF!",
        0x1d => "#NAME?",
        0x24 => "#NUM!",
        // No other code has a meaning in these files.
        _ => "#N/A",
    }
}

/// The letters of a column, counted from 0.
pub(crate) fn letters(column: u32) -> String {
    let last = char::from(b'A' + (column % 26) as u8);
    match column / 26 {
        0 => last.into(),
        more => letters(more - 1) + last.encode_utf8(&mut [0; 4]),
    }
}

fn take<'a>(rest: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (data, more) = rest.split_at_checked(count)?;
    *rest = more;
    Some(data)
}

/// The name of a file without its folders, from the path in a link (MS-XLS 2.5.277), where signs
/// below the space stand for drives and folders.
fn file(path: &str) -> String {
    let name = path.rsplit(|c| c < ' ' || matches!(c, '\\' | '/')).next();
    name.unwrap_or_default().replace(['[', ']'], "")
}

/// The name of a sheet in front of a reference.
fn quoted(name: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']' | ':');
    let letters = name.trim_end_matches(|c: char| c.is_ascii_digit());
    // A name such as Q1 looks like a cell.
    let cell = letters.len() < name.len()
        && letters.len() <= 3
        && letters.bytes().all(|b| b.is_ascii_alphabetic());
    match !cell && name.chars().all(plain) && !name.starts_with(|c: char| c.is_ascii_digit()) {
        true => name.to_owned(),
        false => format!("'{}'", name.replace('\'', "''")),
    }
}

/// A number as the files of Excel have it.
pub(super) fn number(value: f64) -> String {
    match value.abs() {
        1e17.. => format!("{value:E}").replacen('E', "E+", 1),
        // Zero has no sign on a sheet.
        0. => "0".into(),
        ..1e-4 => format!("{value:E}"),
        _ => value.to_string(),
    }
}

impl Links {
    pub fn new(version: Version, page: Page) -> Self {
        Self {
            version,
            page,
            sheets: Vec::new(),
            names: Vec::new(),
            books: Vec::new(),
            places: Vec::new(),
            here: None,
        }
    }

    pub fn sheets(&mut self, names: Vec<String>) {
        self.sheets = names;
    }

    /// Text of `count` letters: in Excel 97 behind a byte that says how wide they are, before that
    /// in the code page of the workbook.
    fn letters(&self, data: &[u8], count: usize) -> Option<String> {
        match self.version {
            Version::Eight => {
                let (flags, text) = data.split_first()?;
                characters(text, count, flags & 1 != 0)
            }
            _ => Some(self.page.letters(data.get(..count)?)),
        }
    }

    /// A record of the workbook that formulas refer to, together with those that continue it.
    pub fn record(&mut self, tag: u16, data: &[u8]) {
        match tag {
            // NAME
            0x0018 | 0x0218 => self.names.push(self.name(data)),
            // SUPBOOK
            0x01ae => self.books.push(self.book(data).unwrap_or_default()),
            // EXTERNSHEET
            0x0017 if self.version == Version::Eight => {
                let places = data.get(2..).unwrap_or_default().as_chunks::<6>().0;
                let place = |place: &[u8; 6]| {
                    let [book, first, last] =
                        [0, 2, 4].map(|at| word(place, at).unwrap_or_default());
                    (book, first as i16, last as i16)
                };
                self.places.extend(places.iter().map(place));
            }
            // Before Excel 97 each such record names one sheet.
            0x0017 => {
                let text = data
                    .split_first()
                    .and_then(|(&count, text)| self.letters(text, count.into()));
                let text = text.unwrap_or_default();
                let mut book = Linked {
                    own: text.starts_with(['\u{2}', '\u{3}']),
                    ..Linked::default()
                };
                if let Some(path) = text.strip_prefix('\u{1}') {
                    // The path, the name of the file in brackets, and the sheet.
                    let (path, sheet) = path.rsplit_once(']').unwrap_or((path, ""));
                    book.file = file(path);
                    book.sheets
                        .push(Some(sheet.to_owned()).filter(|s| !s.is_empty()));
                }
                self.books.push(book);
            }
            // EXTERNNAME
            0x0023 | 0x0223 => {
                let name = data
                    .get(6..)
                    .and_then(<[u8]>::split_first)
                    .and_then(|(&count, text)| self.letters(text, count.into()));
                if let Some(book) = self.books.last_mut() {
                    book.names.push(name);
                }
            }
            _ => {}
        }
    }

    fn name(&self, data: &[u8]) -> Option<(String, Option<usize>)> {
        let (flags, count) = (word(data, 0)?, usize::from(*data.get(3)?));
        let late = self.version >= Version::Five;
        let name = self.letters(data.get(if late { 14 } else { 6 }..)?, count)?;
        let sheet = word(data, 8).filter(|_| late).unwrap_or_default();
        let sheet = usize::from(sheet).checked_sub(1);
        if flags & 0x20 == 0 {
            return Some((name, sheet)).filter(|(name, _)| !name.is_empty());
        }
        const OWN: [&str; 14] = [
            "Consolidate_Area",
            "Auto_Open",
            "Auto_Close",
            "Extract",
            "Database",
            "Criteria",
            "Print_Area",
            "Print_Titles",
            "Recorder",
            "Data_Form",
            "Auto_Activate",
            "Auto_Deactivate",
            "Sheet_Title",
            "_FilterDatabase",
        ];
        let name = OWN.get(name.chars().next()? as usize)?;
        Some((format!("_xlnm.{name}"), None))
    }

    fn book(&self, data: &[u8]) -> Option<Linked> {
        let (sheets, count) = (word(data, 0)?, word(data, 2)?);
        let mut book = Linked {
            own: count == 0x0401,
            ..Linked::default()
        };
        // This workbook, or the functions of add-ins
        if matches!(count, 0x0401 | 0x3a01) {
            return Some(book);
        }
        let mut rest = &data[4..];
        let mut text = |count: u16| {
            let wide = rest.first()? & 1 != 0;
            let size = usize::from(count) << u8::from(wide);
            characters(take(&mut rest, 1 + size)?.get(1..)?, count.into(), wide)
                .map(|text| (text, word(rest, 0)))
        };
        let (path, mut next) = text(count)?;
        match path.split_once('\u{3}') {
            Some((program, topic)) if !path.starts_with('\u{1}') => {
                book.program = Some((program.to_owned(), topic.to_owned()));
            }
            _ => book.file = file(&path),
        }
        for _ in 0..sheets {
            let Some(count) = next else { break };
            take(&mut rest, 2)?;
            let mut text = || {
                let wide = rest.first()? & 1 != 0;
                let size = usize::from(count) << u8::from(wide);
                characters(take(&mut rest, 1 + size)?.get(1..)?, count.into(), wide)
            };
            let name = text();
            if name.is_none() {
                break;
            }
            book.sheets.push(name);
            next = word(rest, 0);
        }
        Some(book)
    }

    /// The sheets in front of a reference, with the mark after them.
    fn place(&self, book: Option<&Linked>, first: i16, last: i16) -> Option<String> {
        let name = |at: i16| {
            let at = usize::try_from(at).ok()?;
            match book {
                Some(book) if !book.own => book.sheets.get(at)?.as_deref(),
                _ => self.sheets.get(at).map(String::as_str),
            }
        };
        let file = match book {
            Some(book) if !book.own => format!("[{}]", book.file),
            _ => String::new(),
        };
        let sheets = match (first, last) {
            // The sheet is gone.
            (-1, _) => return Some("#REF!".into()),
            // The whole workbook
            (-2, _) => String::new(),
            _ if first == last => name(first)?.to_owned(),
            _ => format!("{}:{}", name(first)?, name(last)?),
        };
        match file.is_empty() && sheets.is_empty() {
            true => Some(String::new()),
            false => Some(quoted(&format!("{file}{sheets}")) + "!"),
        }
    }

    /// The place in front of a reference to another sheet.
    fn elsewhere(&self, rest: &mut &[u8]) -> Option<String> {
        let link = word(take(rest, 2)?, 0)?;
        if self.version == Version::Eight {
            let &(book, first, last) = self.places.get(usize::from(link))?;
            return self.place(Some(self.books.get(usize::from(book))?), first, last);
        }
        let data = take(rest, 12)?;
        let (first, last) = (word(data, 8)? as i16, word(data, 10)? as i16);
        match link as i16 {
            // A sheet of this workbook
            ..0 => self.place(None, first, last),
            link => {
                let book = self
                    .books
                    .get(usize::try_from(link).ok()?.checked_sub(1)?)?;
                match book.own {
                    true => self.place(None, first, last),
                    false => self.place(Some(book), 0, 0),
                }
            }
        }
    }

    /// The cells of this workbook that a reference names, in their order. None at all when a part of
    /// it is something else.
    pub fn areas(&self, mut rest: &[u8]) -> Vec<Area> {
        let mut areas = Vec::new();
        while let Some((&first, tail)) = rest.split_first() {
            rest = tail;
            match first & 0x1f | u8::from(first >= 0x20) << 5 {
                0x10 | 0x15 => {}
                0x26..=0x28 => rest = rest.get(6..).unwrap_or_default(),
                0x29 | 0x2e | 0x2f => rest = rest.get(2..).unwrap_or_default(),
                token @ (0x3a | 0x3b) => match self.cells(&mut rest, token == 0x3b) {
                    Some(area) => areas.push(area),
                    None => return Vec::new(),
                },
                _ => return Vec::new(),
            }
        }
        areas
    }

    fn cells(&self, rest: &mut &[u8], area: bool) -> Option<Area> {
        let link = word(take(rest, 2)?, 0)?;
        let wide = self.version == Version::Eight;
        let (first, last) = match wide {
            true => {
                let &(book, first, last) = self.places.get(usize::from(link))?;
                self.books.get(usize::from(book)).filter(|book| book.own)?;
                (first, last)
            }
            false => {
                let data = take(rest, 12)?;
                (link as i16).is_negative().then_some(())?;
                (word(data, 8)? as i16, word(data, 10)? as i16)
            }
        };
        let step = if area { 2 } else { 1 };
        let data = take(rest, step * if wide { 4 } else { 3 })?;
        let row = |at| word(data, at).map(|row| if wide { row } else { row & 0x3fff });
        let column = |at: usize| match wide {
            true => data.get(2 * step + 2 * at),
            false => data.get(2 * step + at),
        };
        let rows = [row(0)?, row(2 * step - 2)?];
        let columns = [column(0)?, column(step - 1)?].map(|&column| u16::from(column));
        let sheet = usize::try_from(first).ok().filter(|_| first == last)?;
        // Damaged ones may name the last cell first.
        let [[top, bottom], [left, right]] = [rows, columns].map(|[a, b]| [a.min(b), a.max(b)]);
        Some((sheet, [top, bottom, left, right]))
    }

    /// A name of this workbook. One that belongs to a sheet stands behind that sheet on all others.
    fn named(&self, at: usize) -> Option<String> {
        let (name, sheet) = self.names.get(at)?.as_ref()?;
        let away = sheet.filter(|&sheet| self.here != Some(sheet));
        Some(match away.and_then(|sheet| self.sheets.get(sheet)) {
            Some(sheet) => format!("{}!{name}", quoted(sheet)),
            None => name.clone(),
        })
    }

    /// A name that another workbook or an add-in defines.
    fn foreign(&self, rest: &mut &[u8]) -> Option<String> {
        let link = word(take(rest, 2)?, 0)?;
        let (book, at) = match self.version {
            Version::Eight => {
                let at = word(take(rest, 4)?, 0)?;
                let &(book, ..) = self.places.get(usize::from(link))?;
                (self.books.get(usize::from(book)), at)
            }
            _ => {
                let at = word(take(rest, 22)?, 8)?;
                let link = (link as i16).unsigned_abs();
                (self.books.get(usize::from(link).checked_sub(1)?), at)
            }
        };
        let (book, at) = (book?, usize::from(at).checked_sub(1)?);
        if book.own {
            return self.named(at);
        }
        let name = book.names.get(at)?.as_deref()?;
        // A program and what it is asked for, as Excel shows the source of live data
        if let Some((program, topic)) = &book.program {
            return Some(format!(
                "{}|{}!{}",
                quoted(program),
                quoted(topic),
                quoted(name)
            ));
        }
        if !book.file.is_empty() {
            return Some(quoted(&format!("[{}]", book.file)) + "!" + name);
        }
        let later = name.strip_prefix("_xlfn.");
        let later = later.filter(|name| LATER.contains(name));
        Some(later.unwrap_or(name).to_owned())
    }

    /// The row and the column of a reference, and whether each moves with the formula.
    fn spot(&self, row: u16, column: u16, near: Option<(u16, u16)>) -> [(u16, bool); 2] {
        let wide = self.version == Version::Eight;
        let flags = if wide { column } else { row };
        let (down, along) = (flags & 0x8000 != 0, flags & 0x4000 != 0);
        let last = if wide { 0xffff } else { 0x3fff };
        let (mut row, mut column) = (row & last, column & 0xff);
        if let Some((from, left)) = near {
            if down {
                row = from.wrapping_add(row) & last;
            }
            if along {
                column = left.wrapping_add(column) & 0xff;
            }
        }
        [(row, down), (column, along)]
    }

    /// A reference to one cell. `near` is the cell of the formula, for one that several cells share.
    fn cell(&self, rest: &mut &[u8], near: Option<(u16, u16)>) -> Option<String> {
        let (row, column) = match self.version {
            Version::Eight => {
                let data = take(rest, 4)?;
                (word(data, 0)?, word(data, 2)?)
            }
            _ => {
                let data = take(rest, 3)?;
                (word(data, 0)?, data[2].into())
            }
        };
        let [row, column] = self.spot(row, column, near);
        Some(across(column) + &down(row))
    }

    /// A reference to an area. One over all rows or all columns has only the names of the others.
    fn area(&self, rest: &mut &[u8], near: Option<(u16, u16)>) -> Option<String> {
        let wide = self.version == Version::Eight;
        let data = take(rest, if wide { 8 } else { 6 })?;
        let columns = match wide {
            true => [word(data, 4)?, word(data, 6)?],
            false => [data[4].into(), data[5].into()],
        };
        let [top, left] = self.spot(word(data, 0)?, columns[0], near);
        let [bottom, right] = self.spot(word(data, 2)?, columns[1], near);
        let last = if wide { 0xffff } else { 0x3fff };
        Some(if (left.0, right.0) == (0, 0xff) {
            format!("{}:{}", down(top), down(bottom))
        } else if (top.0, bottom.0) == (0, last) {
            format!("{}:{}", across(left), across(right))
        } else {
            let first = across(left) + &down(top);
            format!("{first}:{}{}", across(right), down(bottom))
        })
    }

    /// The values of a constant array, which stand behind the tokens (MS-XLS 2.5.198.8).
    fn array(&self, extra: &mut &[u8], room: &mut usize) -> Option<String> {
        let head = take(extra, 3)?;
        let (columns, rows) = (usize::from(head[0]), usize::from(word(head, 1)?));
        let (columns, rows) = match self.version {
            Version::Eight => (columns + 1, rows + 1),
            _ => (if columns == 0 { 256 } else { columns }, rows),
        };
        let mut text = String::from("{");
        for at in 0..columns * rows {
            if !spend(room, STEP) {
                return None;
            }
            if at > 0 {
                text.push(if at % columns == 0 { ';' } else { ',' });
            }
            match take(extra, 1)?[0] {
                0x00 => _ = take(extra, 8)?,
                0x01 => {
                    let value = f64::from_le_bytes(take(extra, 8)?.try_into().ok()?);
                    text.push_str(&number(value));
                }
                0x02 => text.push_str(&literal(&self.string(extra, 2)?)),
                0x04 => text.push_str(["FALSE", "TRUE"][usize::from(take(extra, 8)?[0] != 0)]),
                0x10 => text.push_str(error(take(extra, 8)?[0])),
                _ => return None,
            }
            if text.len() > LONGEST {
                return None;
            }
        }
        text.push('}');
        Some(text)
    }

    /// A text with its length in front, which has `size` bytes from Excel 97 on.
    fn string(&self, rest: &mut &[u8], size: usize) -> Option<String> {
        let wide = self.version == Version::Eight;
        let count = match wide && size == 2 {
            true => word(take(rest, 2)?, 0)?.into(),
            false => usize::from(take(rest, 1)?[0]),
        };
        let bytes = match wide {
            true => 1 + (count << u8::from(rest.first()? & 1 != 0)),
            false => count,
        };
        self.letters(take(rest, bytes)?, count)
    }

    /// The text of a formula without the sign in front. `extra` is what follows its tokens, and
    /// `near` the cell that it stands in, for a formula that several cells share. The text and the
    /// work for it come out of the room for what a file repeats.
    pub fn text(
        &self,
        mut rest: &[u8],
        mut extra: &[u8],
        near: Option<(u16, u16)>,
        room: &mut usize,
    ) -> Option<String> {
        let mut stack: Vec<String> = Vec::new();
        let mut work = 0;
        while let Some((&first, tail)) = rest.split_first() {
            rest = tail;
            if !spend(room, STEP) {
                return None;
            }
            // Each token of an operand has three numbers, for a reference, a value and an array.
            let token = match first {
                0x20..0x80 => first & 0x1f | 0x20,
                _ => first,
            };
            let value = match token {
                0x03..=0x11 => {
                    let right = stack.pop()?;
                    let mut left = stack.pop()?;
                    left.push_str(SIGNS[usize::from(token) - 3]);
                    left.push_str(&right);
                    left
                }
                0x12 | 0x13 => format!("{}{}", ['+', '-'][usize::from(token) - 0x12], stack.pop()?),
                0x14 => stack.pop()? + "%",
                0x15 => format!("({})", stack.pop()?),
                0x16 => String::new(),
                0x17 => literal(&self.string(&mut rest, 1)?),
                0x19 => {
                    // BIFF2 encodes the attribute operand and every
                    // CHOOSE jump in one byte instead of two.
                    let width = if self.version == Version::Two { 1 } else { 2 };
                    let data = take(&mut rest, width + 1)?;
                    if data[0] & 0x04 != 0 {
                        let n = if width == 1 {
                            u16::from(data[1])
                        } else {
                            word(data, 1)?
                        };
                        take(&mut rest, width * (usize::from(n) + 1))?;
                    }
                    if data[0] & 0x10 == 0 {
                        continue;
                    }
                    format!("SUM({})", stack.pop()?)
                }
                0x1c => error(take(&mut rest, 1)?[0]).into(),
                0x1d => ["FALSE", "TRUE"][usize::from(take(&mut rest, 1)?[0] != 0)].into(),
                0x1e => word(take(&mut rest, 2)?, 0)?.to_string(),
                0x1f => number(f64::from_le_bytes(take(&mut rest, 8)?.try_into().ok()?)),
                0x20 => {
                    take(&mut rest, if self.version == Version::Two { 6 } else { 7 })?;
                    self.array(&mut extra, room)?
                }
                0x21 | 0x22 => {
                    let count = match token {
                        0x22 => Some(usize::from(take(&mut rest, 1)?[0] & 0x7f)),
                        _ => None,
                    };
                    let function = match self.version >= Version::Four {
                        true => word(take(&mut rest, 2)?, 0)?,
                        false => take(&mut rest, 1)?[0].into(),
                    };
                    let named = function == 255;
                    let (name, fixed) = match named {
                        true => ("", None),
                        // The highest bit is for the commands of a sheet of macros.
                        false => *TABLE.get(usize::from(function)).filter(|f| f.0 != ".")?,
                    };
                    let count = count.or(fixed).or(match function {
                        // Later versions take more arguments for these than the first ones: the
                        // day of the week and TRUNC, the days between two dates, a pivot table.
                        70 | 197 => Some(1),
                        220 | 358 => Some(2),
                        _ => None,
                    });
                    let from = stack.len().checked_sub(count?)?;
                    let mut values = stack.drain(from..);
                    let name = match named {
                        true => values.next().filter(|name| !name.is_empty())?,
                        false => name.to_owned(),
                    };
                    let values: Vec<_> = values.collect();
                    format!("{name}({})", values.join(","))
                }
                0x23 => {
                    let size = match self.version {
                        Version::Eight => 4,
                        Version::Five => 14,
                        Version::Two => 7,
                        _ => 10,
                    };
                    let at = usize::from(word(take(&mut rest, size)?, 0)?);
                    self.named(at.checked_sub(1)?)?
                }
                0x24 => self.cell(&mut rest, None)?,
                0x25 => self.area(&mut rest, None)?,
                0x2c => self.cell(&mut rest, Some(near?))?,
                0x2d => self.area(&mut rest, Some(near?))?,
                // Areas that Excel has worked out. The tokens for them follow.
                0x26..=0x28 => {
                    take(&mut rest, if self.version == Version::Two { 4 } else { 6 })?;
                    if token == 0x26 {
                        let count = usize::from(word(take(&mut extra, 2)?, 0)?);
                        let wide = self.version == Version::Eight;
                        take(&mut extra, count * if wide { 8 } else { 6 })?;
                    }
                    continue;
                }
                0x29 | 0x2e | 0x2f => {
                    take(&mut rest, if self.version == Version::Two { 1 } else { 2 })?;
                    continue;
                }
                0x2a | 0x2b => {
                    self.gone(&mut rest, token == 0x2b)?;
                    error(0x17).into()
                }
                0x39 => self.foreign(&mut rest)?,
                0x3a => self.elsewhere(&mut rest)? + &self.cell(&mut rest, None)?,
                0x3b => self.elsewhere(&mut rest)? + &self.area(&mut rest, None)?,
                0x3c | 0x3d => {
                    let place = self.elsewhere(&mut rest);
                    self.gone(&mut rest, token == 0x3d)?;
                    match place {
                        Some(place) if place != error(0x17) => place + error(0x17),
                        _ => error(0x17).into(),
                    }
                }
                _ => return None,
            };
            work += value.len();
            if value.len() > LONGEST || work > WORK || !spend(room, value.len() / 16) {
                return None;
            }
            stack.push(value);
        }
        let text = stack.pop().filter(|text| !text.is_empty())?;
        (stack.is_empty() && spend(room, text.len())).then_some(text)
    }

    /// Steps over a reference to cells that are gone.
    fn gone(&self, rest: &mut &[u8], area: bool) -> Option<()> {
        let size = match (self.version, area) {
            (Version::Eight, false) => 4,
            (Version::Eight, true) => 8,
            (_, false) => 3,
            (_, true) => 6,
        };
        take(rest, size).map(drop)
    }
}

/// A text in quotes.
fn literal(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

fn across((column, moves): (u16, bool)) -> String {
    let fixed = if moves { "" } else { "$" };
    fixed.to_owned() + &letters(column.into())
}

fn down((row, moves): (u16, bool)) -> String {
    let mut text = String::from(if moves { "" } else { "$" });
    _ = write!(text, "{}", u32::from(row) + 1);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(version: Version) -> Links {
        let mut links = Links::new(version, Page::default());
        links.sheets(vec!["Plan".into(), "Jan 24".into(), "Q1".into()]);
        links
    }

    const ROOM: usize = 1 << 20;

    fn told(links: &Links, tokens: &[u8]) -> Option<String> {
        links.text(tokens, &[], None, &mut ROOM.clone())
    }

    #[test]
    fn nothing_is_built_once_the_room_is_used_up() {
        let links = links(Version::Eight);
        // 40 & 40 & 40 ...
        let tokens = [&b"\x1e\x28\0"[..], &b"\x1e\x28\0\x08".repeat(20)].concat();
        let mut room = 1000;
        for _ in 0..2 {
            assert_eq!(links.text(&tokens, &[], None, &mut room).unwrap().len(), 62);
        }
        assert!((100..200).contains(&room), "{room}");
        assert_eq!(links.text(&tokens, &[], None, &mut room), None);
        assert_eq!(room, 0);
        assert_eq!(links.text(b"\x1e\x28\0", &[], None, &mut room), None);
    }

    #[test]
    fn the_functions_have_their_numbers() {
        let named = |at: usize| TABLE[at];
        assert_eq!(TABLE.len(), 379);
        assert_eq!(named(0), ("COUNT", None));
        assert_eq!(named(27), ("ROUND", Some(2)));
        assert_eq!(named(65), ("DATE", Some(3)));
        assert_eq!(named(102), ("VLOOKUP", None));
        assert_eq!(named(212), ("ROUNDUP", Some(2)));
        assert_eq!(named(255).0, ".");
        assert_eq!(named(336), ("CONCATENATE", None));
        assert_eq!(named(345), ("SUMIF", None));
        assert_eq!(named(359), ("HYPERLINK", None));
        assert_eq!(named(378), ("THAIYEAR", Some(1)));
    }

    #[test]
    fn tokens_become_the_text_that_excel_shows() {
        let wide = links(Version::Eight);
        // (A1+$B$2)*1.5
        let mut tokens = vec![0x44, 0, 0, 0, 0xc0, 0x44, 1, 0, 1, 0, 0x03, 0x15, 0x1f];
        tokens.extend(1.5f64.to_le_bytes());
        tokens.push(0x05);
        assert_eq!(told(&wide, &tokens).unwrap(), "(A1+$B$2)*1.5");
        // The token for a sum with one argument, over a whole column
        let sum = [0x25, 0, 0, 0xff, 0xff, 2, 0xc0, 2, 0xc0, 0x19, 0x10, 0, 0];
        assert_eq!(
            told(&wide, &sum).unwrap(),
            "SUM(C1:C65536)".replace("C1:C65536", "C:C")
        );
        // IF(TRUE,"a ""b""",) with the tokens that Excel puts in for its own use
        let text = [
            0x1d, 1, 0x19, 2, 9, 0, 0x17, 5, 0, b'a', b' ', b'"', b'b', b'"', 0x19, 8, 3, 0, 0x16,
            0x42, 3, 1, 0,
        ];
        assert_eq!(told(&wide, &text).unwrap(), r#"IF(TRUE,"a ""b""",)"#);
        // -5% and an error
        let minus = [0x1e, 5, 0, 0x14, 0x13, 0x1c, 0x2a, 0x08];
        assert_eq!(told(&wide, &minus).unwrap(), "-5%&#N/A");
        // The same cells in the smaller tokens of Excel 95
        let bytes = links(Version::Five);
        let small = [0x44, 0, 0xc0, 0, 0x44, 1, 0, 1, 0x03];
        assert_eq!(told(&bytes, &small).unwrap(), "A1+$B$2");
    }

    #[test]
    fn a_formula_that_is_not_understood_has_no_text() {
        let wide = links(Version::Eight);
        for tokens in [
            &[][..],
            &[0x03],
            &[0x1e, 5],
            &[0x1e, 5, 0, 0x1e, 5, 0],
            &[0x18, 1, 0, 0, 0, 0],
            &[0x21, 0xff, 0x0f],
            &[0x42, 3, 1, 0],
            &[0x23, 1, 0, 0, 0],
            &[0x5a, 0, 0, 0, 0, 0, 0],
            &[0x90],
        ] {
            assert_eq!(told(&wide, tokens), None, "{tokens:x?}");
        }
        // A text that doubles in no step can still not grow beyond all bounds.
        let long = [&[0x1e, 5, 0][..], &[0x15; 60_000]].concat();
        assert_eq!(told(&wide, &long), None);
    }

    #[test]
    fn a_shared_formula_moves_with_its_cell() {
        let wide = links(Version::Eight);
        // One row up in the same column, and the column to the left on this row
        let tokens = [0x4c, 0xff, 0xff, 0, 0xc0, 0x4c, 0, 0, 0xff, 0xc0, 0x04];
        let text = |near| {
            wide.text(&tokens, &[], Some(near), &mut ROOM.clone())
                .unwrap()
        };
        assert_eq!(text((4, 2)), "C4-B5");
        assert_eq!(text((0, 0)), "A65536-IV1");
        let bytes = links(Version::Five);
        let small = [0x4c, 0xff, 0xff, 0, 0x4c, 0, 0xc0, 0xff, 0x04];
        let shared = bytes.text(&small, &[], Some((4, 2)), &mut ROOM.clone());
        assert_eq!(shared.unwrap(), "C4-B5");
    }

    #[test]
    fn references_name_their_sheets_and_files() {
        let mut wide = links(Version::Eight);
        // This workbook, another one with a sheet, and the functions of add-ins
        wide.record(0x01ae, &[3, 0, 1, 4]);
        let path = b"\x01\x01C\x03work\x03Costs 24.xls";
        let mut other = vec![1, 0, path.len() as u8, 0, 0];
        other.extend(path);
        other.extend([3, 0, 0, b'S', b'u', b'm']);
        wide.record(0x01ae, &other);
        wide.record(0x01ae, &[1, 0, 1, 0x3a]);
        for name in ["_xlfn.IFERROR", "EDATE", "_xlfn.STDEV.S"] {
            let head = [0, 0, 0, 0, 0, 0, name.len() as u8, 0];
            wide.record(0x0023, &[&head[..], name.as_bytes()].concat());
        }
        let places: [[u16; 3]; 6] = [
            [0, 0, 0],
            [0, 1, 1],
            [0, 0, 2],
            [0, 0xffff, 0xffff],
            [1, 0, 0],
            [2, 0xfffe, 0xfffe],
        ];
        let mut data = vec![6, 0];
        data.extend(places.as_flattened().iter().flat_map(|n| n.to_le_bytes()));
        wide.record(0x0017, &data);
        let cell = |place| told(&wide, &[0x5a, place, 0, 0, 0, 0, 0xc0]).unwrap();
        assert_eq!(cell(0), "Plan!A1");
        assert_eq!(cell(1), "'Jan 24'!A1");
        assert_eq!(cell(2), "Plan:Q1!A1");
        assert_eq!(cell(3), "#REF!A1");
        assert_eq!(cell(4), "'[Costs 24.xls]Sum'!A1");
        assert_eq!(quoted("Q1"), "'Q1'");
        let call = |name| {
            told(
                &wide,
                &[0x39, 5, 0, name, 0, 0, 0, 0x1e, 7, 0, 0x42, 2, 255, 0],
            )
        };
        assert_eq!(call(1).unwrap(), "IFERROR(7)");
        assert_eq!(call(2).unwrap(), "EDATE(7)");
        assert_eq!(call(3).unwrap(), "_xlfn.STDEV.S(7)");
        assert_eq!(call(4), None);
    }

    #[test]
    fn names_and_arrays() {
        let mut wide = links(Version::Eight);
        let name = |flags: u8, name: &[u8]| {
            let mut data = vec![flags, 0, 0, name.len() as u8];
            data.resize(15, 0);
            data.extend(name);
            data
        };
        wide.record(0x0018, &name(0, b"Rate"));
        wide.record(0x0018, &name(0x20, &[6]));
        assert_eq!(told(&wide, &[0x23, 1, 0, 0, 0]).unwrap(), "Rate");
        assert_eq!(
            told(&wide, &[0x23, 2, 0, 0, 0]).unwrap(),
            "_xlnm.Print_Area"
        );
        // {1,"x";TRUE,#N/A}
        let mut extra = vec![1, 1, 0, 1];
        extra.extend(1f64.to_le_bytes());
        extra.extend([2, 1, 0, 0, b'x', 4, 1, 0, 0, 0, 0, 0, 0, 0]);
        extra.extend([0x10, 0x2a, 0, 0, 0, 0, 0, 0, 0]);
        let tokens = [0x60, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            wide.text(&tokens, &extra, None, &mut ROOM.clone()).unwrap(),
            r#"{1,"x";TRUE,#N/A}"#
        );
        let cut = wide.text(&tokens, &extra[..20], None, &mut ROOM.clone());
        assert_eq!(cut, None);
    }
}
