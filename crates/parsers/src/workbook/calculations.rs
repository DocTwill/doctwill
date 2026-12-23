//! Passages of formulas: which figure is calculated from which others.
//!
//! Equal formulas next to each other are one entry. It says in words what is calculated from what,
//! by the names that the sheet gives to its rows and columns. Below stand the formula of the first
//! cell as Excel shows it, its result and its inputs with what the sheet shows for them. Where an
//! input comes from a formula of another sheet, the words of that one follow, up to some steps
//! back. Of what the workbook hides an entry has the address, which the formula names anyway, and
//! nothing else.
use super::{
    formula::{Axis, Corner, Group, Token, pieces},
    labels::{Labels, Name, Visibility},
    model::{Cell, Kind, Sheet},
    overview::concealed_expr,
    packet::{Maker, Packet, letters, node, range},
    parts::{self, Parts, unquoted},
    rows::{clip, heading, quote},
    structured::{self, Tables},
    words::{self, Namer, aside, brief, is_dynamic, plain, spoken, whole},
};
use crate::folders;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
};

/// Different formulas of a workbook to tell in words. Nobody writes so many, and what is said about
/// one takes a hundred times its room in the file.
pub(super) const MOST: usize = 100_000;
/// Steps back over other sheets, and sentences about them in one entry.
const STEPS: usize = 3;
const BEFORE: usize = 6;
/// Values of inputs that an entry shows. A longer range stands with its address alone.
const VALUES: usize = 8;
/// Inputs of one formula in the evidence.
const INPUTS: usize = 64;
const INPUT_LIMIT: &str = "Some formula inputs are omitted from the evidence. See the expression.";
const VALUE_LIMIT: &str = "Some input values or results are abbreviated. See the cited cells.";
const NAMES_LIMIT: &str = "Only some input names are listed in the description.";
const STEP_LIMIT: &str = "Some earlier calculation steps are omitted. See the source sheets.";
const CONTEXT_LIMIT: &str = "The packet limit leaves out some input context.";
/// Bytes of the names of all rows or columns of an entry, of those of an input, and of one value.
const COVERED: usize = 160;
const WITHIN: usize = 80;
const VALUE: usize = 60;
/// Bytes of the text or the formula that a name stands for.
const MEANING: usize = 120;
/// Rows or columns to look at for such names. Of a longer range nobody reads them out.
const SEEN: usize = 64;

/// Places to name where cells call one function of the macros.
const CALLED: usize = 3;
/// The functions that a file writes without a mark before their name. Cells that call one of them
/// mean Excel's own function, also where a macro has one with the same name, as many have `Max`.
const EXCEL: &str = " ABS ACCRINT ACCRINTM ACOS ACOSH ADDRESS AMORDEGRC AMORLINC AND AREAS ASC ASIN \
    ASINH ATAN ATAN2 ATANH AVEDEV AVERAGE AVERAGEA AVERAGEIF AVERAGEIFS BAHTTEXT BESSELI BESSELJ \
    BESSELK BESSELY BETADIST BETAINV BIN2DEC BIN2HEX BIN2OCT BINOMDIST CEILING CELL CHAR CHIDIST \
    CHIINV CHITEST CHOOSE CLEAN CODE COLUMN COLUMNS COMBIN COMPLEX CONCATENATE CONFIDENCE CONVERT \
    CORREL COS COSH COUNT COUNTA COUNTBLANK COUNTIF COUNTIFS COUPDAYBS COUPDAYS COUPDAYSNC COUPNCD \
    COUPNUM COUPPCD COVAR CRITBINOM CUBEKPIMEMBER CUBEMEMBER CUBEMEMBERPROPERTY CUBERANKEDMEMBER \
    CUBESET CUBESETCOUNT CUBEVALUE CUMIPMT CUMPRINC DATE DATEDIF DATESTRING DATEVALUE DAVERAGE DAY \
    DAYS360 DB DBCS DCOUNT DCOUNTA DDB DEC2BIN DEC2HEX DEC2OCT DEGREES DELTA DEVSQ DGET DISC DMAX \
    DMIN DOLLAR DOLLARDE DOLLARFR DPRODUCT DSTDEV DSTDEVP DSUM DURATION DVAR DVARP EDATE EFFECT \
    EOMONTH ERF ERFC ERROR.TYPE EVEN EXACT EXP EXPONDIST FACT FACTDOUBLE FALSE FDIST FIND FINDB \
    FINV FISHER FISHERINV FIXED FLOOR FORECAST FREQUENCY FTEST FV FVSCHEDULE GAMMADIST GAMMAINV \
    GAMMALN GCD GEOMEAN GESTEP GETPIVOTDATA GROWTH HARMEAN HEX2BIN HEX2DEC HEX2OCT HLOOKUP HOUR \
    HYPERLINK HYPGEOMDIST IF IFERROR IMABS IMAGINARY IMARGUMENT IMCONJUGATE IMCOS IMDIV IMEXP IMLN \
    IMLOG10 IMLOG2 IMPOWER IMPRODUCT IMREAL IMSIN IMSQRT IMSUB IMSUM INDEX INDIRECT INFO INT \
    INTERCEPT INTRATE IPMT IRR ISBLANK ISERR ISERROR ISEVEN ISLOGICAL ISNA ISNONTEXT ISNUMBER \
    ISODD ISPMT ISREF ISTEXT KURT LARGE LCM LEFT LEFTB LEN LENB LINEST LN LOG LOG10 LOGEST LOGINV \
    LOGNORMDIST LOOKUP LOWER MATCH MAX MAXA MDETERM MDURATION MEDIAN MID MIDB MIN MINA MINUTE \
    MINVERSE MIRR MMULT MOD MODE MONTH MROUND MULTINOMIAL N NA NEGBINOMDIST NETWORKDAYS NOMINAL \
    NORMDIST NORMINV NORMSDIST NORMSINV NOT NOW NPER NPV NUMBERSTRING OCT2BIN OCT2DEC OCT2HEX ODD \
    ODDFPRICE ODDFYIELD ODDLPRICE ODDLYIELD OFFSET OR PEARSON PERCENTILE PERCENTRANK PERMUT \
    PHONETIC PI PMT POISSON POWER PPMT PRICE PRICEDISC PRICEMAT PROB PRODUCT PROPER PV QUARTILE \
    QUOTIENT RADIANS RAND RANDBETWEEN RANK RATE RECEIVED REPLACE REPLACEB REPT RIGHT RIGHTB ROMAN \
    ROUND ROUNDDOWN ROUNDUP ROW ROWS RSQ RTD SEARCH SEARCHB SECOND SERIESSUM SIGN SIN SINH SKEW \
    SLN SLOPE SMALL SQRT SQRTPI STANDARDIZE STDEV STDEVA STDEVP STDEVPA STEYX SUBSTITUTE SUBTOTAL \
    SUM SUMIF SUMIFS SUMPRODUCT SUMSQ SUMX2MY2 SUMX2PY2 SUMXMY2 SYD T TAN TANH TBILLEQ TBILLPRICE \
    TBILLYIELD TDIST TEXT TIME TIMEVALUE TINV TODAY TRANSPOSE TREND TRIM TRIMMEAN TRUE TRUNC TTEST \
    TYPE UPPER USDOLLAR VALUE VAR VARA VARP VARPA VDB VLOOKUP WEEKDAY WEEKNUM WEIBULL WORKDAY XIRR \
    XNPV YEAR YEARFRAC YIELD YIELDDISC YIELDMAT ZTEST ";

const LAST_ROW: u32 = 1_048_575;
const LAST_COLUMN: u32 = 16_383;

type Position = (u32, u32);

/// The formulas of all sheets that show, in groups.
pub(super) struct Calculations<'a> {
    labels: &'a Labels<'a>,
    parts: &'a Parts,
    tables: &'a Tables,
    groups: Vec<Vec<Group<'a>>>,
    /// The group of each formula of a sheet.
    owner: Vec<Vec<u32>>,
}

/// Where a reference leads.
enum Target {
    /// Cells of a sheet that shows, by its position.
    Cells(usize, Position, Position),
    /// Cells that the workbook hides.
    Hidden,
    /// Another file, several sheets at once, or nothing that this workbook has.
    Else,
}

/// One input of a formula.
struct Input<'f> {
    /// As the formula writes it.
    reference: &'f str,
    target: Target,
    /// What the sheet calls it.
    name: Option<String>,
    /// It only marks a pivot table and gives no value of its own.
    mark: bool,
}

/// One entry as it stands in a passage.
struct Told {
    lines: Vec<String>,
    /// What to search for, and the bytes of it that name the rows and columns of the entry.
    words: String,
    covers: Range<usize>,
    formula: Value,
    evidence: Value,
    nodes: Vec<Value>,
    partial: bool,
    limits: Vec<&'static str>,
    /// What the text and the evidence take.
    cost: (usize, usize),
}

impl Told {
    /// Repeated dependencies can be much larger than the entire input.
    /// Account for the retained text and JSON before keeping an entry.
    fn bytes(&self) -> usize {
        use doctwill_core::json_bytes;
        self.lines.iter().map(String::len).sum::<usize>()
            + self.words.len()
            + json_bytes(&self.formula)
            + json_bytes(&self.evidence)
            + self.nodes.iter().map(json_bytes).sum::<usize>()
    }
}

/// Whether an entry can have a value as it is: a long one is cut, and a local file loses its folders.
fn exact(value: &str) -> bool {
    value.len() <= VALUE && matches!(folders::text(value), Cow::Borrowed(_))
}

/// The name of a sheet in front of a cell.
fn quoted(sheet: &str) -> Cow<'_, str> {
    let plain = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let word = sheet.chars().all(plain) && !sheet.starts_with(|c: char| c.is_ascii_digit());
    match word {
        true => sheet.into(),
        false => format!("'{}'", sheet.replace('\'', "''")).into(),
    }
}

/// An address without the signs that keep it when it is copied.
fn cells(first: Corner, last: Corner) -> String {
    let corner = |corner: Corner| {
        let column = corner.column.map(|axis| letters(axis.at));
        let row = corner.row.map(|axis| (axis.at + 1).to_string());
        column.unwrap_or_default() + &row.unwrap_or_default()
    };
    let whole = first.row.is_none() || first.column.is_none();
    let same = |a: Option<Axis>, b: Option<Axis>| a.map(|a| a.at) == b.map(|b| b.at);
    match !whole && same(first.row, last.row) && same(first.column, last.column) {
        true => corner(first),
        false => format!("{}:{}", corner(first), corner(last)),
    }
}

/// The cells between two corners, from the upper left to the lower right.
pub(super) fn span(first: Corner, last: Corner) -> (Position, Position) {
    let at = |axis: Option<Axis>, whole: u32| axis.map_or(whole, |axis| axis.at);
    let rows = (at(first.row, 0), at(last.row, LAST_ROW));
    let columns = (at(first.column, 0), at(last.column, LAST_COLUMN));
    let (top, bottom) = (rows.0.min(rows.1), rows.0.max(rows.1));
    let (left, right) = (columns.0.min(columns.1), columns.0.max(columns.1));
    ((top, left), (bottom, right))
}

/// A name that could be read together with the signs of the formula stands between quotes.
pub(super) fn apart(name: String) -> String {
    let signs = [
        '+', '-', '−', '–', '*', '/', '=', '×', '÷', '(', '&', '<', '>',
    ];
    let between = |sign: &char| name.contains(&format!(" {sign} "));
    match name.starts_with(signs) || signs.iter().any(between) {
        true => format!("“{name}”"),
        false => name,
    }
}

/// A name, an address, and what else there is to say about the cells: the text next to those
/// without a name, and what their rows and columns are called. Where there are words for them, the
/// address is an aside. For an unnamed cross-sheet range with row/column labels, keep the sheet
/// name outside the aside so search can still find the referenced sheet.
fn compose(
    name: Option<String>,
    written: &str,
    landmark: Option<(&str, String)>,
    extent: Option<String>,
) -> String {
    let extent = extent.map(|s| whole(&s));
    if let Some(name) = name.map(|s| apart(whole(&s))) {
        return match extent {
            Some(extent) => format!("{name} ({}{extent})", aside(&format!("{written}: "))),
            None => name + &aside(&format!(" ({written})")),
        };
    }
    let landmark =
        landmark.map(|(side, words)| format!("{}“{}”", aside(&format!("{side} ")), whole(&words)));
    let about: Vec<_> = landmark.into_iter().chain(extent).collect();
    let about = about.join("; ");
    match written.rsplit_once('!') {
        _ if about.is_empty() => written.to_owned(),
        Some((sheet, cells)) => format!("{sheet}{} ({about})", aside(&format!("!{cells}"))),
        None => aside(&format!("{written} (")) + &about + &aside(")"),
    }
}

/// Different names in their order, as many as fit, and the last one after them. Where they count
/// on one by one, as years do, the first and the last of them say all.
fn some(
    names: impl Iterator<Item = Option<String>>,
    count: usize,
    last: impl FnOnce() -> Option<String>,
    most: usize,
) -> Option<String> {
    let mut seen = HashSet::new();
    // A lone label on one edge does not describe a whole area.
    // Larger incomplete lists are explicitly open-ended, even when
    // all the known names fit in the available space.
    let mut missing = false;
    let names: Vec<_> = names
        .take(SEEN.min(count))
        .inspect(|name| missing |= name.is_none())
        .flatten()
        .filter(|name| seen.insert(name.clone()))
        .collect();
    if missing && names.len() < 2 {
        return None;
    }
    let all = count <= SEEN && !missing;
    if let ([first, .., last], true) = (&names[..], all && names.len() > 2) {
        let numbers: Option<Vec<i64>> = names.iter().map(|name| name.parse().ok()).collect();
        let on = |pair: &[i64]| pair[0].checked_add(1) == Some(pair[1]);
        if numbers.is_some_and(|numbers| numbers.windows(2).all(on)) {
            return Some(format!("{first} to {last}"));
        }
    }
    let (mut text, mut told) = (String::new(), 0);
    for name in &names {
        if told > 0 && text.len() + name.len() + 2 > most {
            break;
        }
        if told > 0 {
            text.push_str(", ");
        }
        text.push_str(name);
        told += 1;
    }
    let end = match all {
        true => names.last().filter(|_| told < names.len()).cloned(),
        false => last().filter(|last| !names[..told].contains(last)),
    };
    if let Some(end) = end {
        text.push_str(" … ");
        text.push_str(&end);
    }
    if !all && !text.is_empty() {
        text.push_str(" and more");
    }
    (!text.is_empty()).then_some(text)
}

/// Dates that go on from cell to cell, or back, said by the first and the last of them.
fn dates<'c>(sheet: &Sheet, cells: impl Iterator<Item = Option<&'c Cell>>) -> Option<String> {
    let mut ends: Option<(&Cell, &Cell)> = None;
    let (mut count, mut step) = (0, 0.0);
    for cell in cells {
        let cell = cell?;
        if cell.kind != Kind::Date {
            return None;
        }
        if let Some((_, last)) = ends {
            let next = (cell.number - last.number).signum();
            if next == 0.0 || (count > 1 && next != step) {
                return None;
            }
            step = next;
        }
        ends = Some((ends.map_or(cell, |(first, _)| first), cell));
        count += 1;
    }
    let (first, last) = ends.filter(|_| count > 2)?;
    Some(format!("{} to {}", sheet.shown(first), sheet.shown(last)))
}

/// The words for a row and the ones before and after it, and the same for a column.
const ROWS: [&str; 3] = ["row", "above", "below"];
const COLUMNS: [&str; 3] = ["column", "to the left", "to the right"];

/// Where the rows or the columns of a reference lie for the cells of a group.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reach {
    /// The same for all of them, or a whole row or column.
    Still,
    /// So many rows or columns away from each of them, from the first to the last one.
    Along(i64, i64),
    /// From a place that stays up to one that lies so many rows or columns away from each of them.
    Until(u32, i64),
    /// The other way round.
    From(i64, u32),
}

impl Reach {
    /// `moves` says whether the cells of the group lie in different rows or columns, `own` is the
    /// one of the first of them.
    fn new(first: Option<Axis>, last: Option<Axis>, moves: bool, own: u32) -> Self {
        let (Some(first), Some(last)) = (first, last) else {
            return Reach::Still;
        };
        let away = |axis: Axis| i64::from(axis.at) - i64::from(own);
        match (moves && !first.fixed, moves && !last.fixed) {
            (false, false) => Reach::Still,
            (true, true) => Reach::Along(away(first), away(last)),
            (false, true) => Reach::Until(first.at, away(last)),
            (true, false) => Reach::From(away(first), last.at),
        }
    }
}

/// How far a row or column is away: `1 row above`, `2 columns to the left`.
fn away(n: i64, [line, before, after]: [&str; 3]) -> String {
    let side = if n < 0 { before } else { after };
    match n.abs() {
        1 => format!("1 {line} {side}"),
        n => format!("{n} {line}s {side}"),
    }
}

/// How the cells of a reference lie to those of a group that it moves with. Nothing for one that
/// is the same for all of them, and an error where there are no simple words for it. Cells of an
/// `other` sheet only lie somewhere from these ones in the same row or column.
fn along(
    first: Corner,
    last: Corner,
    reach: [Reach; 2],
    other: Option<&str>,
) -> Result<Option<String>, ()> {
    let name = |at: u32, words: [&str; 3]| match words == ROWS {
        true => (at + 1).to_string(),
        false => letters(at),
    };
    // The columns of a reference that moves over the rows, or the rows of one that moves over the
    // columns, and whether there are several.
    let lines = |first: Option<Axis>, last: Option<Axis>, words: [&str; 3]| {
        let (from, to) = (first.ok_or(())?.at, last.ok_or(())?.at);
        let [line, ..] = words;
        Ok(match from == to {
            true => (format!("{line} {}", name(from, words)), false),
            false => (
                format!("{line}s {}:{}", name(from, words), name(to, words)),
                true,
            ),
        })
    };
    let of = other.map_or_else(String::new, |sheet| format!(" of {sheet}"));
    let ((still, several), reach, words) = match reach {
        [Reach::Still, Reach::Still] => return Ok(None),
        [Reach::Along(0, 0), Reach::Along(0, 0)] => return Ok(Some(format!("the same cell{of}"))),
        [Reach::Along(a, b), Reach::Along(c, d)] if (a, c) == (b, d) && other.is_none() => {
            let parts = [(a, ROWS), (c, COLUMNS)]
                .into_iter()
                .filter(|(n, _)| *n != 0);
            let parts: Vec<_> = parts.map(|(n, words)| away(n, words)).collect();
            return Ok(Some(format!("the cell {}", parts.join(" and "))));
        }
        [reach, Reach::Still] => (lines(first.column, last.column, COLUMNS)?, reach, ROWS),
        [Reach::Still, reach] => (lines(first.row, last.row, ROWS)?, reach, COLUMNS),
        _ => return Err(()),
    };
    let still = still + &of;
    let [line, ..] = words;
    let here = |n: i64| match n {
        0 => format!("this {line}"),
        n => away(n, words),
    };
    Ok(Some(match reach {
        Reach::Along(0, 0) if several || other.is_some() => format!("{still} in the same {line}"),
        Reach::Along(0, 0) => still,
        _ if other.is_some() => return Err(()),
        Reach::Along(a, b) if a == b => format!("{still}, {}", away(a, words)),
        Reach::Along(a, 0) if a < 0 => format!("{still}, {} {line}s up to this one", 1 - a),
        Reach::Along(0, b) if b > 0 => format!("{still}, {} {line}s from this one on", b + 1),
        Reach::Until(from, to) => {
            format!("{still}, from {line} {} to {}", name(from, words), here(to))
        }
        Reach::From(from, to) => {
            format!("{still}, from {} to {line} {}", here(from), name(to, words))
        }
        _ => return Err(()),
    }))
}

/// One entry in the words of a passage.
struct Speaker<'s, 'a> {
    all: &'s Calculations<'a>,
    /// The sheet that the passage is about. Cells of all others have their sheet in front.
    home: usize,
    sheet: usize,
    group: Group<'a>,
    /// What all results are called.
    own: Name,
    /// How many inputs came with what stands next to them, or nothing where that makes a sentence
    /// too long.
    near: Option<usize>,
}

impl<'a> Calculations<'a> {
    pub fn new(labels: &'a Labels<'a>, parts: &'a Parts, tables: &'a Tables) -> Self {
        let sheets = &labels.book.sheets;
        let groups: Vec<Vec<Group<'a>>> = sheets
            .iter()
            .map(|sheet| {
                let told = sheet.formulas.iter();
                let mut groups =
                    sheet.groups(told.filter(|formula| !sheet.expression(formula).is_empty()));
                groups.sort_unstable_by_key(|group| group.first);
                groups
            })
            .collect();
        let owner = sheets.iter().zip(&groups).map(|(sheet, groups)| {
            let mut owner = vec![u32::MAX; sheet.formulas.len()];
            for (i, group) in groups.iter().enumerate() {
                // Walk only the anchors, never a spill's output rectangle.
                let (rows, columns) = group.formula.shape();
                for row in (group.first.0..=group.last.0).step_by(rows as usize) {
                    let key = (row, group.first.1);
                    let from = sheet.formulas.partition_point(|f| (f.row, f.column) < key);
                    if columns == 1 {
                        let wide = (group.last.1 - group.first.1 + 1) as usize;
                        owner[from..from + wide].fill(i as u32);
                    } else {
                        for col in (group.first.1..=group.last.1).step_by(columns as usize) {
                            let at = sheet
                                .formulas
                                .partition_point(|f| (f.row, f.column) < (row, col));
                            owner[at] = i as u32;
                        }
                    }
                }
            }
            owner
        });
        Self {
            labels,
            parts,
            tables,
            owner: owner.collect(),
            groups,
        }
    }

    /// The group that calculates all of these cells.
    fn behind(&self, sheet: usize, first: Position, last: Position) -> Option<usize> {
        let own = &self.labels.book.sheets[sheet];
        let anchor = own.at(first.0, first.1).and_then(|cell| own.anchor(cell));
        let start = anchor.map_or(first, |f| (f.row, f.column));
        let at = own
            .formulas
            .binary_search_by_key(&start, |f| (f.row, f.column));
        let group = self.owner[sheet][at.ok()?] as usize;
        let own = self.groups[sheet].get(group)?;
        (own.end().0 >= last.0 && own.end().1 >= last.1).then_some(group)
    }

    fn on_sheet(&self, sheet: usize, first: Position, last: Position) -> Target {
        let area = calamine::Dimensions {
            start: first,
            end: last,
        };
        if self.labels.visibility(sheet, area) == Visibility::Hidden {
            Target::Hidden
        } else {
            Target::Cells(sheet, first, last)
        }
    }

    fn target(&self, own: usize, sheet: Option<&str>, first: Position, last: Position) -> Target {
        let sheet = match sheet {
            None => Some(own),
            Some(sheet) => {
                let Some(name) = unquoted(sheet) else {
                    return Target::Else;
                };
                if self.parts.hides(&name) {
                    return Target::Hidden;
                }
                self.labels.sheet(&name)
            }
        };
        match sheet {
            None => Target::Else,
            Some(sheet) => self.on_sheet(sheet, first, last),
        }
    }

    /// The cells behind a defined name, where it stands for nothing else.
    fn named(
        &self,
        own: usize,
        caller: Position,
        sheet: Option<&str>,
        name: &str,
    ) -> Option<(&parts::Name, Target)> {
        let scope = match sheet {
            Some(sheet) => unquoted(sheet)?,
            None => self.labels.book.sheets[own].name.clone(),
        };
        let found = self.parts.name(&scope, name)?;
        // Never dereference a hidden name, even for inputs or a later step in a chain.
        if found.hidden || self.parts.hides(&scope) {
            return Some((found, Target::Hidden));
        }
        let target = match found.at(caller) {
            Some((sheet, first, last)) => {
                let (from, to) = span(first, last);
                self.target(own, sheet, from, to)
            }
            None => Target::Else,
        };
        Some((found, target))
    }
}

/// The formula as Excel shows it.
pub(super) fn shown(parts: &Parts, formula: &str) -> String {
    let mut text = String::with_capacity(formula.len() + 1);
    text.push('=');
    for (token, piece) in pieces(formula) {
        match token {
            Token::Function(name) => text.push_str(plain(name)),
            Token::Name { sheet: None, name } if name.starts_with("_xlpm.") => {
                text.push_str(plain(name));
            }
            Token::Table(None, _) if piece.contains("[[#This Row],") => {
                text.push_str(&piece.replacen("[[#This Row],", "[@", 1));
            }
            Token::Place { sheet, .. } | Token::Name { sheet, .. } | Token::Table(sheet, _) => {
                let file = sheet.and_then(|sheet| Some((sheet, parts.file(sheet)?)));
                match file {
                    Some((written, (file, sheet))) => {
                        let sheet = format!("[{file}]{sheet}");
                        text.push_str(&quoted(&sheet));
                        text.push_str(&piece[written.len()..]);
                    }
                    None => text.push_str(piece),
                }
            }
            Token::Text(_) => text.push_str(
                &piece
                    .replace('\n', "\\n")
                    .replace('\r', "\\r")
                    .replace('\t', "\\t"),
            ),
            Token::Mark(c) if c.is_whitespace() => text.push(' '),
            _ => text.push_str(piece),
        }
    }
    text
}

impl Speaker<'_, '_> {
    /// What a name stands for that leads to no cells: a number, a text, or a formula of its own.
    fn meaning(&self, text: &str) -> Option<String> {
        let text = text.trim();
        if text.parse::<f64>().is_ok() {
            return Some(text.to_owned());
        }
        if text.is_empty() || text.starts_with('#') || text.len() > MEANING {
            return None;
        }
        if let Some(quoted) = text
            .strip_prefix('"')
            .and_then(|text| text.strip_suffix('"'))
        {
            let inner = quoted.replace("\"\"", "");
            if !inner.contains('"') {
                let words: Vec<_> = quoted.split_whitespace().collect();
                return Some(format!("“{}”", words.join(" ").replace("\"\"", "\"")));
            }
        }
        let all = self.all;
        let shows = !concealed_expr(all.labels, all.parts, all.tables, text);
        shows.then(|| shown(all.parts, text))
    }

    fn moves(&self) -> [bool; 2] {
        let Group { first, last, .. } = self.group;
        [last.0 > first.0, last.1 > first.1]
    }

    /// Where the cells of a reference are. The formula of a group is the one of its first cell, and
    /// the words for it hold for all of them: a reference that moves with them is told by where it
    /// lies from each of them.
    fn lies(&self, sheet: Option<&str>, on: Option<usize>, first: Corner, last: Corner) -> String {
        let [rows, columns] = self.moves();
        let (row, column) = self.group.first;
        let reach = [
            Reach::new(first.row, last.row, rows, row),
            Reach::new(first.column, last.column, columns, column),
        ];
        let other = sheet.filter(|_| on != Some(self.sheet));
        let other = other.map(|_| self.named(sheet, on));
        match along(first, last, reach, other.as_deref()) {
            Ok(Some(words)) => words,
            Ok(None) => self.written(sheet, &cells(first, last)),
            Err(()) => format!("{} and so on", self.written(sheet, &cells(first, last))),
        }
    }

    fn external(&self, scope: &str, what: &str) -> String {
        match self.all.parts.file(scope) {
            Some((file, "")) => format!("{what} in the file {file}"),
            Some((file, sheet)) => format!("{}!{what} in the file {file}", quoted(sheet)),
            None => format!("{scope}!{what}"),
        }
    }

    /// The sheet of a reference in words.
    fn named(&self, sheet: Option<&str>, on: Option<usize>) -> String {
        let book = self.all.labels.book;
        match (sheet.and_then(|sheet| self.all.parts.file(sheet)), on) {
            (Some((file, sheet)), _) => format!("{} in the file {file}", quoted(sheet)),
            (None, Some(on)) => quoted(&book.sheets[on].name).into_owned(),
            (None, None) => sheet.unwrap_or_default().to_owned(),
        }
    }

    /// An address with its sheet, where that is not the one of the passage.
    fn written(&self, sheet: Option<&str>, cells: &str) -> String {
        let book = self.all.labels.book;
        let Some(sheet) = sheet else {
            return match self.sheet == self.home {
                true => cells.to_owned(),
                false => format!("{}!{cells}", quoted(&book.sheets[self.sheet].name)),
            };
        };
        if let Some((file, sheet)) = self.all.parts.file(sheet) {
            return format!("{}!{cells} in the file {file}", quoted(sheet));
        }
        let name = unquoted(sheet);
        match name.and_then(|name| self.all.labels.sheet(&name)) {
            Some(i) if i == self.home => cells.to_owned(),
            _ => format!("{sheet}!{cells}"),
        }
    }

    fn rows(&self, sheet: usize, from: u32, to: u32, column: u32, most: usize) -> Option<String> {
        let (labels, count) = (self.all.labels, (to - from) as usize + 1);
        let keys = labels.keys(sheet, from, column);
        if let &[key] = keys {
            let own = &labels.book.sheets[sheet];
            let days = (count <= SEEN)
                .then(|| dates(own, (from..=to).map(|row| own.at(row, key))))
                .flatten();
            if days.is_some() {
                return days;
            }
        }
        let keys = keys.len();
        if keys < 2 {
            let name = |row| labels.name(sheet, row, column).row;
            return some((from..=to).map(name), count, || name(to), most);
        }
        // Each of the columns that name the rows on its own: `North, South; Apples, Pears`.
        let lists = (0..keys).filter_map(|key| {
            let name = |row| labels.key(sheet, row, column, key);
            some((from..=to).map(name), count, || name(to), most / keys)
        });
        let lists: Vec<_> = lists.collect();
        (!lists.is_empty()).then(|| lists.join("; "))
    }

    fn columns(&self, sheet: usize, from: u32, to: u32, row: u32, most: usize) -> Option<String> {
        let name = |column| self.all.labels.name(sheet, row, column).column;
        let last = || name(to);
        some((from..=to).map(name), (to - from) as usize + 1, last, most)
    }

    /// Whether a reference moves over rows and over columns, and the last cell that it moves to.
    fn moved(&self, first: Corner, last: Corner) -> ([bool; 2], Position) {
        let [rows, columns] = self.moves();
        let moves = |a: Option<Axis>, b: Option<Axis>, over: bool| {
            over && [a, b].iter().flatten().any(|axis| !axis.fixed)
        };
        let down = moves(first.row, last.row, rows);
        let right = moves(first.column, last.column, columns);
        let (_, to) = span(first, last);
        let Group {
            first: own,
            last: end,
            ..
        } = self.group;
        let end = (
            (to.0 + if down { end.0 - own.0 } else { 0 }).min(LAST_ROW),
            (to.1 + if right { end.1 - own.1 } else { 0 }).min(LAST_COLUMN),
        );
        ([down, right], end)
    }

    /// The name of a cell or an area, and those of its rows and columns. Of a formula that was
    /// copied over several rows no row is the only one, so that only the column has a name.
    ///
    /// The rows and columns of a range are named, unless the formula only looks `through` them or
    /// there are too many.
    fn called(
        &self,
        sheet: usize,
        first: Corner,
        last: Corner,
        through: bool,
    ) -> (Name, Option<String>) {
        let labels = self.all.labels;
        let (from, to) = span(first, last);
        let ([down, right], (row, column)) = self.moved(first, last);
        if from == to {
            let name = labels.name(sheet, from.0, from.1);
            let name = name.common(&labels.name(sheet, row, column));
            let name = Name {
                row: name.row.filter(|_| !down),
                column: name.column.filter(|label| {
                    !right
                        && (!down
                            || if row - from.0 < SEEN as u32 {
                                (from.0 + 1..row).all(|r| {
                                    labels.name(sheet, r, column).column.as_ref() == Some(label)
                                })
                            } else {
                                labels.column(sheet, column, from.0, row).as_ref() == Some(label)
                            })
                }),
            };
            return (name, None);
        }
        let mut name = Name::default();
        if from.1 == to.1 && !right {
            name.column = labels.column(sheet, from.1, from.0, row);
        } else if from.0 == to.0 && !down {
            let own = labels.name(sheet, to.0, to.1);
            name.row = own.common(&labels.name(sheet, row, column)).row;
        }
        let mut about = Vec::new();
        let few = |from: u32, to: u32| !through && from < to && to - from < SEEN as u32;
        if !down && first.row.is_some() && few(from.0, to.0) {
            about.extend(self.rows(sheet, from.0, to.0, to.1, WITHIN));
        }
        if !right && first.column.is_some() && few(from.1, to.1) {
            about.extend(self.columns(sheet, from.1, to.1, to.0, WITHIN));
        }
        (name, (!about.is_empty()).then(|| about.join("; ")))
    }

    /// What the entry calculates, and the bytes without asides that name its rows and columns behind
    /// a name of its own.
    fn subject(&self) -> (String, Range<usize>) {
        let Group { first, last, .. } = self.group;
        let [rows, columns] = self.moves();
        let mut about = Vec::new();
        if rows {
            about.extend(self.rows(self.sheet, first.0, last.0, first.1, COVERED));
        }
        if columns {
            about.extend(self.columns(self.sheet, first.1, last.1, first.0, COVERED));
        }
        let about = (!about.is_empty()).then(|| whole(&about.join("; ")));
        let name = self.own.say();
        let landmark = match name {
            Some(_) => None,
            None => (self.all.labels).landmark(self.sheet, first, self.group.end()),
        };
        let covers = match (&name, &landmark, &about) {
            (Some(name), _, Some(about)) => {
                let from = apart(whole(name)).len();
                from..from + about.len() + " ()".len()
            }
            (None, Some((_, words)), Some(about)) => {
                let from = whole(words).len() + "“”".len();
                from..from + about.len() + "; ".len()
            }
            _ => 0..0,
        };
        let written = self.written(None, &range(first, self.group.end()));
        (compose(name, &written, landmark, about), covers)
    }

    fn expression(&self) -> &str {
        let sheet = &self.all.labels.book.sheets[self.sheet];
        sheet.expression(self.group.formula)
    }

    /// What the formula takes its values from, each once, and whether Excel finds some of it only
    /// when it calculates.
    fn inputs(&self) -> (Vec<Input<'_>>, bool, usize) {
        let (mut inputs, mut seen) = (Vec::new(), HashSet::new());
        let mut dynamic = false;
        // Commas to come before the cell that marks the pivot table of `GETPIVOTDATA(field, cell)`.
        let mut commas = None;
        for (token, piece) in pieces(self.expression()) {
            let mark = commas == Some(0) && matches!(token, Token::Place { .. });
            let (target, name) = match token {
                Token::Function(name) => {
                    dynamic |= is_dynamic(name);
                    commas = plain(name)
                        .eq_ignore_ascii_case("GETPIVOTDATA")
                        .then_some(1);
                    continue;
                }
                Token::Mark(',') => {
                    commas = commas.and_then(|commas: u32| commas.checked_sub(1));
                    continue;
                }
                Token::Place { sheet, first, last } => {
                    let (from, to) = span(first, last);
                    let target = self.all.target(self.sheet, sheet, from, to);
                    let name = match target {
                        Target::Cells(sheet, ..) if !mark => {
                            self.called(sheet, first, last, true).0.say()
                        }
                        _ => None,
                    };
                    (target, name)
                }
                Token::Table(qualifier, table) => {
                    // A qualified external table must never bind to a local table
                    // that happens to have the same display name.
                    let target = self
                        .all
                        .tables
                        .resolve(table, self.sheet, self.group.first)
                        .filter(|(on, _)| {
                            qualifier.is_none()
                                || qualifier
                                    .and_then(unquoted)
                                    .and_then(|name| self.all.labels.sheet(&name))
                                    == Some(*on)
                        })
                        .map_or(Target::Else, |(on, area)| {
                            self.all.on_sheet(on, area.start, area.end)
                        });
                    let name =
                        matches!(target, Target::Cells(..)).then(|| structured::words(table));
                    (target, name)
                }
                Token::Name { sheet, name } => {
                    let Some((found, target)) =
                        self.all.named(self.sheet, self.group.first, sheet, name)
                    else {
                        continue;
                    };
                    let visible = !matches!(target, Target::Hidden);
                    (target, visible.then(|| found.name.clone()))
                }
                _ => continue,
            };
            let key = match target {
                Target::Cells(sheet, from, to) => format!("{mark} {sheet} {from:?} {to:?}"),
                _ => piece.to_owned(),
            };
            if seen.insert(key) && inputs.len() < INPUTS {
                inputs.push(Input {
                    reference: piece,
                    target,
                    name,
                    mark,
                });
            }
        }
        (inputs, dynamic, seen.len())
    }

    /// What is calculated from what, in one sentence, with the bytes of it that name the rows and
    /// columns.
    fn say(
        &self,
        inputs: &[Input<'_>],
        count: usize,
        limits: &mut Vec<&'static str>,
    ) -> (String, Range<usize>) {
        let (subject, covers) = self.subject();
        let mut namer = Self {
            own: self.own.clone(),
            ..*self
        };
        let mut said = words::say(self.expression(), &mut namer);
        if said.is_none() && namer.near.take().is_some_and(|told| told > 0) {
            said = words::say(self.expression(), &mut namer);
        }
        if let Some(said) = said {
            return (format!("{subject} = {said}"), covers);
        }
        let names = inputs.iter().filter_map(|input| input.name.clone());
        let mut names: Vec<_> = names.take(VALUES).collect();
        if count > names.len() && !names.is_empty() {
            limits.push(NAMES_LIMIT);
            names.push(format!("{} more inputs", count - names.len()));
        }
        let said = match names.is_empty() {
            true => subject,
            false => format!("{subject}, calculated with {}", words::list(names, "and")),
        };
        (said, covers)
    }

    /// What the sheet shows in a cell.
    fn value(&self, sheet: usize, (row, column): Position) -> Option<Cow<'_, str>> {
        let sheet = &self.all.labels.book.sheets[sheet];
        let cell = sheet.at(row, column)?;
        Some(match cell.kind {
            Kind::Missing => "no stored result".into(),
            _ => quote(sheet.shown(cell), VALUE).into(),
        })
    }

    /// The values of the inputs, as far as there are few of them.
    fn values(&self, inputs: &[Input<'_>], limits: &mut Vec<&'static str>) -> Vec<String> {
        let (mut values, mut told) = (Vec::new(), HashSet::new());
        for input in inputs.iter().filter(|input| !input.mark) {
            let Target::Cells(sheet, from, to) = input.target else {
                continue;
            };
            let size = (u64::from(to.0 - from.0) + 1) * (u64::from(to.1 - from.1) + 1);
            if size > (VALUES - values.len()) as u64 {
                if !limits.contains(&VALUE_LIMIT) {
                    limits.push(VALUE_LIMIT);
                }
                continue;
            }
            for row in from.0..=to.0 {
                for column in from.1..=to.1 {
                    if self.all.labels.hides(sheet, (row, column)) {
                        continue;
                    }
                    let value = self.value(sheet, (row, column));
                    if value.as_deref().is_some_and(|v| v.ends_with('…'))
                        && !limits.contains(&VALUE_LIMIT)
                    {
                        limits.push(VALUE_LIMIT);
                    }
                    // That one input is empty can explain a result. Of a range, most cells can be.
                    if (value.is_none() && from != to) || !told.insert((sheet, row, column)) {
                        continue;
                    }
                    let cell = range((row, column), (row, column));
                    let cell = match sheet == self.home {
                        true => cell,
                        false => {
                            let name = &self.all.labels.book.sheets[sheet].name;
                            format!("{}!{cell}", quoted(name))
                        }
                    };
                    values.push(match value {
                        Some(value) => format!("{cell} = {value}"),
                        None => format!("{cell} shows nothing"),
                    });
                }
            }
        }
        values
    }

    /// A formula as Excel shows it, and its result.
    fn line(&self, at: Position) -> Option<String> {
        let sheet = &self.all.labels.book.sheets[self.sheet];
        let formula = shown(self.all.parts, sheet.expression(sheet.formula(at.0, at.1)?));
        let value = self.value(self.sheet, at);
        let value = value.map_or_else(|| "shows nothing".into(), |value| value.into_owned());
        Some(format!("{}: {formula} → {value}", range(at, at)))
    }
}

impl Namer for Speaker<'_, '_> {
    fn place(&mut self, sheet: Option<&str>, first: Corner, last: Corner, through: bool) -> String {
        let (from, to) = span(first, last);
        let target = self.all.target(self.sheet, sheet, from, to);
        let on = match target {
            Target::Cells(on, ..) => Some(on),
            _ => None,
        };
        let place = self.lies(sheet, on, first, last);
        match target {
            Target::Cells(on, ..) => {
                let (name, about) = self.called(on, first, last, through);
                // What an input has in common with the result goes without saying.
                let name = match from == to {
                    true => name.behind(&self.own),
                    false => name,
                };
                let name = name.say();
                let landmark = match (&name, self.near) {
                    (None, Some(told)) => {
                        let (_, end) = self.moved(first, last);
                        let found = self.all.labels.landmark(on, from, end);
                        self.near = Some(told + usize::from(found.is_some()));
                        found
                    }
                    _ => None,
                };
                compose(name, &place, landmark, about)
            }
            Target::Hidden => format!("{place} (hidden)"),
            Target::Else => place,
        }
    }

    fn address(&mut self, sheet: Option<&str>, first: Corner, last: Corner) -> String {
        let written = self.written(sheet, &cells(first, last));
        match sheet.and_then(unquoted) {
            Some(name) if self.all.parts.hides(&name) => format!("{written} (hidden)"),
            _ => written,
        }
    }

    fn table(&self, sheet: Option<&str>, table: &str) -> String {
        if sheet.is_none()
            && let Some((on, area)) = self.all.tables.resolve(table, self.sheet, self.group.first)
            && self.all.labels.visibility(on, area) == Visibility::Hidden
        {
            return "a hidden table reference".to_owned();
        }
        let words = structured::words(table);
        match sheet {
            Some(sheet) => self.external(sheet, &words),
            None => words,
        }
    }

    fn area_of(&self, node: &super::expression::Node<'_>) -> Option<(usize, calamine::Dimensions)> {
        use super::expression::Node;
        match node {
            Node::Table(None, table) => {
                self.all.tables.resolve(table, self.sheet, self.group.first)
            }
            Node::Name { sheet, name } => {
                let (defined, Target::Cells(on, start, end)) =
                    self.all.named(self.sheet, self.group.first, *sheet, name)?
                else {
                    return None;
                };
                if self.moves().contains(&true) && parts::moves(&defined.text) {
                    return None;
                }
                Some((on, calamine::Dimensions { start, end }))
            }
            _ => None,
        }
    }

    fn name(&mut self, sheet: Option<&str>, name: &str) -> String {
        if let Some(sheet) = sheet
            && sheet.contains('[')
        {
            return self.external(sheet, name);
        }
        let Some((found, target)) = self.all.named(self.sheet, self.group.first, sheet, name)
        else {
            return name.strip_prefix("_xlpm.").unwrap_or(name).to_owned();
        };
        match target {
            Target::Cells(on, ..) => {
                let Some((sheet, first, last)) = found.at(self.group.first) else {
                    return name.to_owned();
                };
                let place = self.lies(sheet, Some(on), first, last);
                format!("{name}{}", aside(&format!(" ({place})")))
            }
            Target::Hidden => format!("{name} (hidden)"),
            Target::Else => match self.meaning(&found.text) {
                Some(meaning) => format!("{name} ({meaning})"),
                None => name.to_owned(),
            },
        }
    }
}

/// The table that a passage is about, and what its packets have in common.
struct Frame {
    head: String,
    /// The part of the head that another passage of the sheet has as well.
    lead: String,
    context: Vec<String>,
    /// The range of the table.
    table: Option<String>,
    nodes: Vec<Value>,
}

impl<'a> Calculations<'a> {
    /// Writes the passages about the formulas of one sheet, as long as there is room for more of
    /// them. Returns how many it leaves out.
    pub fn passages(
        &self,
        maker: &mut Maker<'_>,
        sheet: usize,
        id: &str,
        room: &mut usize,
        bytes: &mut usize,
    ) -> usize {
        // The groups of each table, in the order of the sheet.
        let mut tables: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
        let groups = &self.groups[sheet];
        if *bytes == 0 || *room == 0 {
            return groups.len();
        }
        let told = groups.len().min(*room);
        let mut included = 0;
        for (i, group) in groups[..told].iter().enumerate() {
            let table = self.labels.position(sheet, group.first.0, group.first.1);
            match tables
                .iter_mut()
                .rev()
                .take(SEEN)
                .find(|(own, _)| *own == table)
            {
                Some((_, groups)) => groups.push(i),
                None => tables.push((table, vec![i])),
            }
        }
        let name = &self.labels.book.sheets[sheet].name;
        let top = node(id, "sheet", name, "native", json!({"sheet": name}));
        let first = maker.packets.len();
        for (table, groups) in tables {
            let mut frame = Frame {
                head: clip(name, 160),
                lead: String::new(),
                context: vec![name.clone()],
                table: None,
                nodes: vec![top.clone()],
            };
            if let Some(table) = table.map(|table| self.labels.get(sheet, table)) {
                let (head, titles) = heading(maker, table, quote);
                frame.head = head;
                let lines = (&table.lines[0], &table.lines[table.lines.len() - 1]);
                let (left, right) = (table.columns[0], table.columns[table.columns.len() - 1]);
                let place = range((lines.0.row, left), (lines.1.row, right));
                let source = json!({"sheet": name, "range": place});
                let (title, signal) = match titles.last() {
                    Some(title) => (title.clone(), "native"),
                    None => (format!("{name}!{place}"), "grid"),
                };
                frame
                    .nodes
                    .push(node(&maker.id(), "grid", &title, signal, source));
                frame.context.extend(titles);
                frame.table = Some(place);
            }
            frame.head.push_str(" › Formulas");
            frame.lead = match frame.context.len() {
                1 => frame.head.clone(),
                _ => clip(name, 160),
            };
            included += self.table(maker, sheet, &frame, &groups, bytes);
            if *bytes == 0 {
                break;
            }
        }
        maker.join(first);
        *room -= included;
        groups.len() - included
    }

    fn table(
        &self,
        maker: &mut Maker<'_>,
        sheet: usize,
        frame: &Frame,
        groups: &[usize],
        bytes: &mut usize,
    ) -> usize {
        let mut included = 0;
        let top = maker.count(&frame.head) + 1;
        let mut open: Vec<Told> = Vec::new();
        let mut used = (top, 2 * top);
        let mut seen = HashSet::new();
        for &group in groups {
            let mut told = self.tell(maker, sheet, frame, group, &mut seen);
            let full = |told: &Told| {
                used.0 + told.cost.0 > maker.size || used.1 + told.cost.1 > maker.budget
            };
            if full(&told) && !open.is_empty() {
                // The next passage has to stand alone.
                seen.clear();
                told = self.tell(maker, sheet, frame, group, &mut seen);
                emit(maker, frame, std::mem::take(&mut open));
                used = (top, 2 * top);
            }
            let Some(left) = bytes.checked_sub(told.bytes()) else {
                *bytes = 0;
                break;
            };
            *bytes = left;
            included += 1;
            used = (used.0 + told.cost.0, used.1 + told.cost.1);
            open.push(told);
        }
        if !open.is_empty() {
            emit(maker, frame, open);
        }
        included
    }

    fn speaker(&self, home: usize, sheet: usize, group: usize) -> Speaker<'_, 'a> {
        let group = self.groups[sheet][group];
        let (first, last) = (group.first, group.end());
        let name = self.labels.name(sheet, first.0, first.1);
        let name = name.common(&self.labels.name(sheet, last.0, last.1));
        Speaker {
            all: self,
            home,
            sheet,
            group,
            own: Name {
                row: name.row.filter(|_| first.0 == last.0),
                column: name.column.filter(|_| first.1 == last.1),
            },
            near: Some(0),
        }
    }

    /// The cells that call the functions of the macros, as words: what the cells are called, where
    /// they are and on which sheet. `functions` has a number for each name in small letters. A
    /// formula that takes a function of another file writes that file before the name.
    pub fn callers(&self, functions: &HashMap<String, usize>) -> BTreeMap<usize, String> {
        let mut found: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
        for (sheet, groups) in self.groups.iter().enumerate() {
            for (at, group) in groups.iter().enumerate() {
                if self.labels.hides(sheet, group.first) {
                    continue;
                }
                let written = self.labels.book.sheets[sheet].expression(group.formula);
                let called: BTreeSet<usize> = pieces(written)
                    .filter_map(|(token, text)| {
                        let Token::Function(name) = token else {
                            return None;
                        };
                        let function = functions.get(&name.to_lowercase())?;
                        let here = matches!(text.strip_suffix(name), Some("" | "[0]!"));
                        let excel = EXCEL.contains(&format!(" {} ", name.to_uppercase()));
                        (here && !excel).then_some(*function)
                    })
                    .collect();
                for function in called {
                    found.entry(function).or_default().push((sheet, at));
                }
            }
        }
        let say = |places: Vec<(usize, usize)>| {
            let mut seen = HashSet::new();
            // The sheets in their order, each with its cells.
            let mut told: Vec<(usize, Vec<String>)> = Vec::new();
            let (all, mut shown) = (places.len(), 0);
            for (sheet, at) in places {
                if shown == CALLED {
                    break;
                }
                let speaker = self.speaker(sheet, sheet, at);
                let (first, last) = (speaker.group.first, speaker.group.end());
                let name = speaker.own.say().map(|name| clip(&name, WITHIN));
                let near = (name.is_none())
                    .then(|| self.labels.landmark(sheet, first, last))
                    .flatten()
                    .map(|(side, words)| (side, clip(&words, WITHIN)));
                let words = compose(name, &range(first, last), near, None);
                // Of cells with the same name the first ones stand for all.
                if !seen.insert((sheet, brief(&words))) {
                    continue;
                }
                shown += 1;
                match told.last_mut() {
                    Some((on, cells)) if *on == sheet => cells.push(whole(&words)),
                    _ => told.push((sheet, vec![whole(&words)])),
                }
            }
            let sheets = told.iter().map(|(sheet, cells)| {
                let name = clip(&self.labels.book.sheets[*sheet].name, COVERED);
                format!("{} on sheet {name}", cells.join(", "))
            });
            let mut words = sheets.collect::<Vec<_>>().join(" or ");
            match all - shown {
                0 => (),
                1 => words.push_str(" or 1 more place"),
                more => words.push_str(&format!(" or {more} more places")),
            }
            words
        };
        (found.into_iter())
            .map(|(function, places)| (function, say(places)))
            .collect()
    }

    /// The sentences about inputs that other sheets calculate. Those in `seen` stand in the
    /// passage already.
    fn before(
        &self,
        home: usize,
        inputs: &[Input<'_>],
        seen: &mut HashSet<(usize, usize)>,
        limits: &mut Vec<&'static str>,
    ) -> Vec<String> {
        let origin = |input: &Input<'_>| match input.target {
            Target::Cells(sheet, from, to) if sheet != home => {
                Some((sheet, self.behind(sheet, from, to)?))
            }
            _ => None,
        };
        let mut said = Vec::new();
        let mut next: Vec<_> = inputs.iter().filter_map(origin).collect();
        for _ in 0..STEPS {
            for (sheet, group) in std::mem::take(&mut next) {
                if seen.contains(&(sheet, group)) {
                    continue;
                }
                if said.len() == BEFORE {
                    limits.push(STEP_LIMIT);
                    return said;
                }
                seen.insert((sheet, group));
                let speaker = self.speaker(home, sheet, group);
                let (inputs, dynamic, count) = speaker.inputs();
                if count > inputs.len() || dynamic {
                    limits.push(STEP_LIMIT);
                }
                said.push(whole(&speaker.say(&inputs, count, limits).0));
                next.extend(inputs.iter().filter_map(origin));
            }
        }
        if next.iter().any(|step| !seen.contains(step)) {
            limits.push(STEP_LIMIT);
        }
        said
    }

    fn tell(
        &self,
        maker: &mut Maker<'_>,
        sheet: usize,
        frame: &Frame,
        group: usize,
        seen: &mut HashSet<(usize, usize)>,
    ) -> Told {
        let speaker = self.speaker(sheet, sheet, group);
        let Group { first, last, .. } = speaker.group;
        let (inputs, dynamic, count) = speaker.inputs();
        let mut limits = Vec::new();
        if count > inputs.len() {
            limits.push(INPUT_LIMIT);
        }
        let (words, covers) = speaker.say(&inputs, count, &mut limits);
        let mut lines = vec![whole(&words)];
        let values = speaker.values(&inputs, &mut limits);
        let from = match values.is_empty() {
            true => String::new(),
            false => format!(", from {}", values.join(", ")),
        };
        lines.extend(speaker.line(first).map(|line| line + &from));
        if last != first {
            lines.extend(speaker.line(last));
        }
        if dynamic {
            lines.push("Excel finds some of its cells only when it calculates.".into());
        }
        lines.extend(self.before(sheet, &inputs, seen, &mut limits));
        self.evidence(
            maker,
            frame,
            &speaker,
            (inputs, dynamic, limits),
            lines,
            (words, covers),
        )
    }

    /// The structured side of an entry.
    fn evidence(
        &self,
        maker: &mut Maker<'_>,
        frame: &Frame,
        speaker: &Speaker<'_, '_>,
        (inputs, dynamic, mut limits): (Vec<Input<'_>>, bool, Vec<&'static str>),
        lines: Vec<String>,
        (words, covers): (String, Range<usize>),
    ) -> Told {
        let book = self.labels.book;
        let sheet = &book.sheets[speaker.sheet];
        let (first, last) = (speaker.group.first, speaker.group.end());
        let cell = range(first, first);
        let mut formula = json!({"cell": cell, "sheet": sheet.name,
            "expression": format!("={}", speaker.expression()), "words": whole(&words)});
        let mut evidence = json!({"id": maker.id(), "sheet": sheet.name, "cell": cell});
        if last != first {
            formula["range"] = json!(range(first, last));
            evidence["range"] = json!(range(first, last));
        }
        if let Some(table) = &frame.table {
            evidence["table"] = json!(table);
        }
        if let Some(result) = sheet.at(first.0, first.1)
            && result.kind != Kind::Missing
        {
            let (value, shown) = (sheet.value(result, book.dates), sheet.plain(result));
            // The rows retain the full cached value. Do not present a
            // shortened preview as the exact cached result.
            if !exact(&value) || !exact(shown) {
                limits.push(VALUE_LIMIT);
            } else {
                if value != shown {
                    formula["shown"] = json!(shown);
                }
                formula["cached"] = json!(value);
            }
        }
        if dynamic {
            formula["dynamic"] = json!(true);
        }
        let (mut list, mut nodes) = (Vec::new(), Vec::new());
        for input in inputs {
            let mut item = json!({"relation": "depends_on", "reference": input.reference});
            match input.target {
                Target::Cells(on, from, to) => {
                    let id = maker.id();
                    let (on, place) = (&book.sheets[on], range(from, to));
                    let mut source = json!({"sheet": on.name, "range": place});
                    item["id"] = json!(id);
                    item["sheet"] = json!(on.name);
                    item["range"] = json!(place);
                    let mut kind = "range";
                    let mut value = None;
                    if from == to {
                        kind = "cell";
                        source = json!({"sheet": on.name, "cell": place});
                        let found = on.at(from.0, from.1).filter(|_| !input.mark);
                        value = found.filter(|cell| cell.kind != Kind::Missing);
                    }
                    let title = format!("{}!{place}", on.name);
                    let mut node = node(&id, kind, &title, "depends_on", source);
                    node["cell"] = json!(cell);
                    if let Some(name) = input.name {
                        item["name"] = json!(name);
                        node["field"] = json!(name);
                    }
                    if let Some(value) = value {
                        let value = on.plain(value);
                        if !exact(value) {
                            item["preview"] = json!(quote(value, VALUE));
                            limits.push(VALUE_LIMIT);
                        } else {
                            item["value"] = json!(value);
                            node["value"] = json!(value);
                        }
                    }
                    nodes.push(node);
                }
                Target::Hidden => item["hidden"] = json!(true),
                Target::Else => (),
            }
            list.push(item);
        }
        if !list.is_empty() {
            formula["inputs"] = Value::Array(list);
        }
        let own: usize = lines.iter().map(|line| maker.count(line) + 1).sum();
        let words = brief(&words);
        let shown = maker.count(&words) + maker.count(&spoken(&words)) + 2;
        let data = maker.proof(&formula) + maker.proof(&evidence);
        let nodes_cost: usize = nodes.iter().map(|node: &Value| maker.proof(node) + 1).sum();
        limits.sort_unstable();
        limits.dedup();
        Told {
            lines,
            words,
            covers,
            formula,
            evidence,
            nodes,
            partial: dynamic || !limits.is_empty(),
            limits,
            cost: (own, own + shown + data + nodes_cost + 4),
        }
    }
}

/// One passage with these entries. A single entry can be longer than a passage.
fn emit(maker: &mut Maker<'_>, frame: &Frame, told: Vec<Told>) {
    let top = maker.count(&frame.head) + 1;
    let used = told.iter().map(|told| told.cost.0).sum::<usize>() + top;
    let proof = told.iter().map(|t| t.cost.1).sum::<usize>() + 2 * top;
    if used > maker.size || proof > maker.budget {
        return told.into_iter().for_each(|told| long(maker, frame, told));
    }
    let mut packet = packet(frame, told.iter().any(|told| told.partial));
    packet.text = frame.head.clone();
    packet.cost = (top, 2 * top);
    let (mut formulas, mut entries, mut covers) = (Vec::new(), Vec::new(), Vec::new());
    for told in told {
        for limit in told.limits {
            if !packet.limitations.iter().any(|item| item == limit) {
                packet.limitations.push(limit.into());
            }
        }
        let start = packet.text.len() + 1;
        for line in &told.lines {
            packet.text.push('\n');
            packet.text.push_str(line);
        }
        entries.push((told.words, start..packet.text.len()));
        covers.push(told.covers);
        packet.evidence.push(told.evidence);
        packet.nodes.extend(told.nodes);
        packet.cost.0 += told.cost.0;
        packet.cost.1 += told.cost.1;
        formulas.push(told.formula);
    }
    // Most formulas of a table are about the same rows. What to search for names those once.
    let words = |i: usize, above: &str| {
        let (words, rows): (&str, Range<usize>) = (&entries[i].0, covers[i].clone());
        match rows.is_empty() || !above.contains(&words[rows.clone()]) {
            true => Cow::Borrowed(words),
            false => Cow::Owned(words[..rows.start].to_owned() + &words[rows.end..]),
        }
    };
    let mut index = frame.head.clone();
    for i in 0..entries.len() {
        let words = words(i, &index);
        index.push('\n');
        index.push_str(&words);
    }
    packet.index = Some(index);
    packet.units = maker.units_with(&packet.text, &frame.head, &entries, words);
    for unit in &mut packet.units {
        let before = |at: usize| entries.partition_point(|(_, place)| place.start < at);
        let first = before(unit.span.start + 1).max(1) - 1;
        unit.cites = first..before(unit.span.end).max(first + 1);
    }
    if let Some(program) = &mut packet.program {
        program["formulas"] = Value::Array(formulas);
    }
    maker.packets.push(packet);
}

fn packet(frame: &Frame, partial: bool) -> Packet {
    Packet {
        category: "program",
        kind: "formula",
        context: frame.context.clone(),
        nodes: frame.nodes.clone(),
        program: Some(json!({"mode": "static", "executed": false, "partial": partial})),
        lead: frame.lead.clone(),
        ..Default::default()
    }
}

/// An entry that goes on in further passages.
fn long(maker: &mut Maker<'_>, frame: &Frame, told: Told) {
    let texts = maker.pack(&frame.head, &told.lines);
    let parts = texts.len();
    let mut told = Some(told);
    let evidence = told.as_ref().map(|told| told.evidence.clone());
    for (n, (text, _)) in texts.into_iter().enumerate() {
        let mut own = packet(frame, false);
        let mut place = evidence.clone().unwrap_or_default();
        if parts > 1 {
            place["part"] = json!(n + 1);
            place["parts"] = json!(parts);
        }
        own.evidence.push(place);
        if let Some(told) = told.take() {
            own.limitations
                .extend(told.limits.into_iter().map(str::to_owned));
            let taken = 2 * maker.count(&text)
                + maker.proof(&own.evidence[0])
                + own
                    .nodes
                    .iter()
                    .map(|node| maker.proof(node))
                    .sum::<usize>();
            let mut formula = told.formula;
            let room = maker.budget.saturating_sub(taken);
            let mut program = json!({"mode": "static", "executed": false});
            program["partial"] = json!(told.partial);
            if maker.proof(&formula) > room
                && let Some(fields) = formula.as_object_mut()
            {
                fields.remove("inputs");
                own.limitations.push(INPUT_LIMIT.into());
                program["partial"] = json!(true);
            }
            if maker.proof(&formula) > room {
                let cell = formula["cell"].as_str().unwrap_or_default();
                own.limitations.push(format!(
                    "The formula of {cell} is too long for the evidence of this packet. It stands in the text."
                ));
                program["partial"] = json!(true);
                if let Some(fields) = formula.as_object_mut() {
                    fields.retain(|key, _| matches!(key.as_str(), "cell" | "sheet" | "range"));
                }
            } else if formula.get("inputs").is_some() {
                own.nodes.extend(told.nodes);
                let taken = taken + maker.proof(&formula);
                let nodes: usize = own.nodes.iter().map(|node| maker.proof(node) + 1).sum();
                if taken + nodes > maker.budget {
                    own.nodes.truncate(frame.nodes.len());
                    if let Some(list) = formula["inputs"].as_array_mut() {
                        for item in list {
                            if let Some(fields) = item.as_object_mut() {
                                fields.remove("id");
                            }
                        }
                    }
                    own.limitations.push(CONTEXT_LIMIT.into());
                    program["partial"] = json!(true);
                }
            }
            program["formulas"] = json!([formula]);
            own.program = Some(program);
        } else {
            own.program = None;
        }
        // Parts of one entry stay apart, as their evidence is the same cell.
        own.cost = (maker.size, maker.budget);
        own.text = text;
        maker.packets.push(own);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How a reference lies to the cells of a group that begins in D5 and goes down, to the right
    /// or both.
    fn lies(reference: &str, down: bool, right: bool, other: Option<&str>) -> String {
        let Some((Token::Place { first, last, .. }, _)) = pieces(reference).next() else {
            panic!("{reference}");
        };
        let reach = [
            Reach::new(first.row, last.row, down, 4),
            Reach::new(first.column, last.column, right, 3),
        ];
        match along(first, last, reach, other) {
            Ok(Some(words)) => words,
            Ok(None) => "the same for all".into(),
            Err(()) => "no words".into(),
        }
    }

    #[test]
    fn a_reference_that_moves_is_told_for_all_cells() {
        for (reference, expected) in [
            ("B5", "column B"),
            ("$B5", "column B"),
            ("B4", "column B, 1 row above"),
            ("B8", "column B, 3 rows below"),
            ("A5:C5", "columns A:C in the same row"),
            ("$A4:$C4", "columns A:C, 1 row above"),
            ("B$2:B5", "column B, from row 2 to this row"),
            ("B5:B$40", "column B, from this row to row 40"),
            ("B3:B5", "column B, 3 rows up to this one"),
            ("B5:B7", "column B, 3 rows from this one on"),
            ("B$5", "the same for all"),
            ("$B$2:$B$9", "the same for all"),
            ("B:B", "the same for all"),
            ("B$2:B4", "column B, from row 2 to 1 row above"),
            ("B7:B$40", "column B, from 2 rows below to row 40"),
            ("B3:B4", "no words"),
            ("5:5", "no words"),
        ] {
            assert_eq!(lies(reference, true, false, None), expected, "{reference}");
        }
        for (reference, expected) in [
            ("D3", "row 3"),
            ("C5", "row 5, 1 column to the left"),
            ("D2:D4", "rows 2:4 in the same column"),
            ("$B5:D5", "row 5, from column B to this column"),
            ("$D3", "the same for all"),
            ("4:4", "the same for all"),
            ("D:D", "no words"),
        ] {
            assert_eq!(lies(reference, false, true, None), expected, "{reference}");
        }
        for (reference, expected) in [
            ("D4", "the cell 1 row above"),
            ("F5", "the cell 2 columns to the right"),
            ("C4", "the cell 1 row above and 1 column to the left"),
            ("$B5", "column B"),
            ("D$3", "row 3"),
            ("$B$3", "the same for all"),
            ("A5:C5", "no words"),
        ] {
            assert_eq!(lies(reference, true, true, None), expected, "{reference}");
        }
    }

    #[test]
    fn cells_of_another_sheet_lie_only_in_the_same_row_or_column() {
        for (reference, down, right, expected) in [
            ("B5", true, false, "column B of Data in the same row"),
            ("A5:C5", true, false, "columns A:C of Data in the same row"),
            ("D3", false, true, "row 3 of Data in the same column"),
            ("D5", true, true, "the same cell of Data"),
            ("B$5", true, false, "the same for all"),
            // Nobody sees which rows of two sheets stand side by side.
            ("B4", true, false, "no words"),
            ("B$2:B5", true, false, "no words"),
            ("D4", true, true, "no words"),
        ] {
            let told = lies(reference, down, right, Some("Data"));
            assert_eq!(told, expected, "{reference}");
        }
    }

    #[test]
    fn many_names_are_cut_and_years_are_told_by_their_ends() {
        let some = |names: &[&str], most: usize| {
            let name = |i: usize| Some(names.get(i)?.to_string());
            let last = || name(names.len() - 1);
            super::some((0..names.len()).map(name), names.len(), last, most)
        };
        assert_eq!(some(&["a", "b", "a"], 80).unwrap(), "a, b");
        assert_eq!(
            some(&["2008", "2009", "2010", "2011"], 80).unwrap(),
            "2008 to 2011"
        );
        assert_eq!(
            some(&["2008", "2009", "2008", "2009", "2010"], 80).unwrap(),
            "2008 to 2010"
        );
        for names in [
            ["2008", "2009"].as_slice(),
            &["1", "2", "4"],
            &["3", "2", "1"],
            &["1", "2", "c"],
        ] {
            assert_eq!(some(names, 80).unwrap(), names.join(", "));
        }
        assert_eq!(
            some(&["north", "south", "east", "west"], 14).unwrap(),
            "north, south … west"
        );
        assert_eq!(some(&[], 80), None);
        assert_eq!(
            super::some([Some("first".to_owned()), None].into_iter(), 2, || None, 80),
            None
        );
        // Only the first ones are looked at. Nobody knows whether all the others count on as well.
        let numbers: Vec<_> = (1..=2 * SEEN).map(|n| n.to_string()).collect();
        let numbers: Vec<_> = numbers.iter().map(String::as_str).collect();
        assert_eq!(
            some(&numbers, 8).unwrap(),
            format!("1, 2, 3 … {} and more", 2 * SEEN)
        );
    }

    #[test]
    fn an_address_is_an_aside_where_the_sheet_has_words() {
        let told = |name: Option<&str>, extent: Option<&str>| {
            let said = compose(
                name.map(String::from),
                "B2:B9",
                None,
                extent.map(String::from),
            );
            (whole(&said), brief(&said))
        };
        let both = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let beside = |extent: Option<&str>| {
            let landmark = Some(("below", "Speed".to_owned()));
            let said = compose(None, "B2:B9", landmark, extent.map(String::from));
            (whole(&said), brief(&said))
        };
        assert_eq!(beside(None), both("B2:B9 (below “Speed”)", "“Speed”"));
        assert_eq!(
            beside(Some("North, South")),
            both(
                "B2:B9 (below “Speed”; North, South)",
                "“Speed”; North, South"
            )
        );
        assert_eq!(told(Some("Cost"), None), both("Cost (B2:B9)", "Cost"));
        assert_eq!(told(None, Some("a, b")), both("B2:B9 (a, b)", "a, b"));
        assert_eq!(told(None, None), both("B2:B9", "B2:B9"));
        assert_eq!(
            told(Some("Cost"), Some("a, b")),
            both("Cost (B2:B9: a, b)", "Cost (a, b)")
        );
        // Signs in a name are no signs of the formula.
        assert_eq!(
            told(Some("- Tax"), None),
            both("“- Tax” (B2:B9)", "“- Tax”")
        );
        assert_eq!(told(Some("Pre-tax"), None).1, "Pre-tax");
        assert_eq!(told(Some("\u{1}Open"), None).1, "Open");
    }
}
