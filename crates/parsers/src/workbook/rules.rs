//! What a sheet lets people enter: lists to choose from, limits, and the hints beside a cell.
use super::{
    formula::{Token, pieces},
    labels::{Labels, Visibility},
    model::Sheet,
    packet::{CELL, Maker, Packet, node, range},
    parts::{Parts, moves, place, unquoted},
    rows::{clip, quote},
    structured::Tables,
};
use crate::{
    folders,
    spreadsheet::{address, area},
    visibility::{flagged, truth},
};
use calamine::Dimensions;
use quick_xml::{
    Reader,
    escape::unescape,
    events::{BytesStart, Event},
};
use serde_json::json;
use std::{cell::Cell, collections::HashMap};

/// Values of one list to tell, rows to look at for them, and rows for all lists of a sheet.
const LISTED: usize = 48;
const SEEN: usize = 512;
const WORK: usize = 64 * SEEN;
/// Areas of one rule to tell. Others are cited by the sheet alone.
pub(super) const AREAS: usize = 12;
/// Bytes of one hint or message. Excel takes 255 letters.
const HINT: usize = 1024;

/// One rule and the cells that it holds for, as the file writes them.
#[derive(Default)]
struct Rule {
    kind: String,
    operator: String,
    /// The hint that shows beside a chosen cell, and the message about a wrong value.
    hint: [String; 2],
    message: [String; 2],
    show_error: bool,
    style: String,
    /// The two values or formulas, and the cells.
    text: [String; 3],
}

impl Rule {
    fn new(tag: &BytesStart<'_>, prompts: bool) -> Self {
        let mut rule = Self::default();
        let mut show_input = false;
        for attribute in tag.attributes().flatten() {
            let field = match attribute.key.local_name().as_ref() {
                "showInputMessage" => {
                    show_input = truth(&attribute.value) == Some(true);
                    continue;
                }
                "showErrorMessage" => {
                    rule.show_error = truth(&attribute.value) == Some(true);
                    continue;
                }
                "errorStyle" => &mut rule.style,
                "type" => &mut rule.kind,
                "operator" => &mut rule.operator,
                "promptTitle" => &mut rule.hint[0],
                "prompt" => &mut rule.hint[1],
                "errorTitle" => &mut rule.message[0],
                "error" => &mut rule.message[1],
                "sqref" => &mut rule.text[2],
                _ => continue,
            };
            if let Ok(value) = unescape(&attribute.value) {
                // Excel writes a line end as a code of its own.
                *field = value.replace("_x000a_", "\n").replace("_x000d_", "");
            }
        }
        // Both flags default to false. A workbook can retain text that
        // Excel stopped showing when the prompt or alert was turned off.
        if !prompts || !show_input {
            rule.hint = Default::default();
        }
        if !rule.show_error {
            rule.message = Default::default();
        }
        rule
    }

    /// The areas of the rule.
    fn areas(&self) -> Vec<Dimensions> {
        self.text[2].split_whitespace().filter_map(area).collect()
    }
}

/// The rules in the part of a sheet that follows its cells, in the order of the file.
fn read(xml: &str) -> Vec<Rule> {
    let mut rules: Vec<Rule> = Vec::new();
    let Some(start) = xml.find("dataValidations") else {
        return rules;
    };
    let mut xml = Reader::from_str(&xml[xml[..start].rfind('<').unwrap_or(0)..]);
    xml.config_mut().allow_unmatched_ends = true;
    xml.config_mut().check_end_names = false;
    let (mut open, mut field) = (None, None);
    let mut prompts = true;
    // What is broken ends the list. The rest of the sheet does not depend on it.
    while let Ok(event) = xml.read_event() {
        let text = match event {
            Event::Start(tag) => {
                match tag.local_name().as_ref() {
                    "dataValidations" => {
                        prompts = match tag.try_get_attribute("disablePrompts") {
                            Ok(Some(a)) => !flagged(&a.value),
                            Ok(None) => true,
                            Err(_) => false,
                        }
                    }
                    "dataValidation" => open = Some(Rule::new(&tag, prompts)),
                    "formula1" => field = Some(0),
                    "formula2" => field = Some(1),
                    "sqref" => field = Some(2),
                    _ => (),
                }
                continue;
            }
            Event::Empty(tag) if tag.local_name().as_ref() == "dataValidation" => {
                rules.push(Rule::new(&tag, prompts));
                continue;
            }
            Event::End(tag) => {
                match tag.local_name().as_ref() {
                    "dataValidation" => {
                        if let Some(rule) = open.as_mut() {
                            for text in &mut rule.text[..2] {
                                *text = folders::formula(text).into_owned();
                            }
                        }
                        rules.extend(open.take());
                    }
                    "formula1" | "formula2" | "sqref" => field = None,
                    _ => (),
                }
                continue;
            }
            Event::Text(text) => text.xml10_content().into_owned(),
            Event::CData(text) => text.xml10_content().into_owned(),
            Event::GeneralRef(name) => {
                let text = format!("&{};", name.xml10_content());
                unescape(&text).map_or_else(|_| String::new(), |text| text.into_owned())
            }
            Event::Eof => break,
            _ => continue,
        };
        if let (Some(rule), Some(field)) = (open.as_mut(), field) {
            rule.text[field].push_str(&text);
        }
    }
    rules
}

/// The cells of a rule, for what its formulas mean in each of them.
pub(super) struct Stand {
    several: bool,
    /// The cell that the formulas are written for. Programs do not agree on it where the first of
    /// several areas is not the one at the top left.
    first: Option<(u32, u32)>,
    last: u32,
    /// All cells stand in one column.
    narrow: bool,
}

impl Stand {
    pub(super) fn new(areas: &[Dimensions]) -> Self {
        let top = areas.iter().map(|area| area.start.0).min();
        let left = areas.iter().map(|area| area.start.1).min();
        let first = areas.first().map(|area| area.start);
        Self {
            several: !matches!(areas, [area] if area.start == area.end),
            first: first.filter(|first| (Some(first.0), Some(first.1)) == (top, left)),
            last: areas.iter().map(|area| area.end.0).max().unwrap_or(0),
            narrow: areas.iter().all(|area| Some(area.end.1) == left),
        }
    }

    /// Whether a formula means something else in each cell of the rule.
    pub(super) fn moves(&self, formula: &str) -> bool {
        self.several && moves(formula)
    }

    pub(super) fn written(&self, formula: &str) -> String {
        match self.first.filter(|_| self.moves(formula)) {
            Some((row, column)) => {
                format!("={formula} (written for {})", address(row, column))
            }
            None if self.moves(formula) => format!("={formula} (which moves with the cell)"),
            None => format!("={formula}"),
        }
    }
}

/// Where the values of a list stand.
enum Source {
    Cells(usize, Dimensions),
    Hidden,
    Else,
}

pub(super) struct Speaker<'a> {
    labels: &'a Labels<'a>,
    parts: &'a Parts,
    tables: &'a Tables,
    index: usize,
    sheet: &'a Sheet,
    /// Rows that were looked at for the values of lists.
    work: Cell<usize>,
    pub(super) redacted: Cell<bool>,
}

impl<'a> Speaker<'a> {
    pub(super) fn new(
        labels: &'a Labels<'a>,
        parts: &'a Parts,
        tables: &'a Tables,
        index: usize,
        sheet: &'a Sheet,
    ) -> Self {
        Self {
            labels,
            parts,
            tables,
            index,
            sheet,
            work: Cell::new(0),
            redacted: Cell::new(false),
        }
    }

    pub(super) fn concealed(&self, description: &str) -> String {
        self.redacted.set(true);
        description.to_owned()
    }
    /// Validation formulas are instructions, not text shown in the formula
    /// bar. Suppress the entire expression when a dependency is concealed.
    /// Bound indirect names by depth and total tokens, including cycles.
    pub(super) fn private(&self, formula: &str, stand: &Stand) -> bool {
        let mut pending = vec![(formula, 0u8)];
        let mut left = 8192usize;
        let caller = stand.first.unwrap_or_default();
        while let Some((text, depth)) = pending.pop() {
            if depth > 64 || text.len() > 4 * 8192 {
                return true;
            }
            for (token, _) in pieces(text) {
                let Some(next) = left.checked_sub(1) else {
                    return true;
                };
                left = next;
                let target = match token {
                    Token::Name { sheet, name } => {
                        let scope = sheet.and_then(unquoted);
                        let scope = scope.as_deref().unwrap_or(&self.sheet.name);
                        if self.parts.hides(scope) {
                            return true;
                        }
                        if let Some(name) = self.parts.name(scope, name) {
                            if name.hidden {
                                return true;
                            }
                            pending.push((&name.text, depth + 1));
                        }
                        continue;
                    }
                    Token::Place { sheet, first, last } => {
                        let on = match sheet {
                            Some(sheet) => {
                                let Some(name) = unquoted(sheet) else {
                                    return true;
                                };
                                if self.parts.hides(&name) {
                                    return true;
                                }
                                let Some(index) = self.labels.sheet(&name) else {
                                    continue;
                                };
                                index
                            }
                            None => self.index,
                        };
                        let shift = if depth == 0 { (0, 0) } else { caller };
                        let (Some(a), Some(b)) = (first.shifted(shift), last.shifted(shift)) else {
                            return true;
                        };
                        let (start, end) = super::calculations::span(a, b);
                        Some((on, Dimensions { start, end }))
                    }
                    Token::Table(sheet, table) => {
                        if sheet
                            .and_then(unquoted)
                            .is_some_and(|name| self.parts.hides(&name))
                        {
                            return true;
                        }
                        let Some(target) = self.tables.resolve(table, self.index, caller) else {
                            return true;
                        };
                        Some(target)
                    }
                    _ => None,
                };
                if let Some((on, area)) = target
                    && self.labels.visibility(on, area) != Visibility::Visible
                {
                    return true;
                }
            }
        }
        false
    }

    fn cells(&self, index: usize, area: Dimensions) -> Source {
        if self.labels.visibility(index, area) == Visibility::Hidden {
            Source::Hidden
        } else {
            Source::Cells(index, area)
        }
    }

    /// The cells that a formula names, alone or by a name of the workbook.
    fn source(&self, formula: &str) -> Source {
        if let Some(area) = area(formula) {
            return self.cells(self.index, area);
        }
        let named = self.parts.name(&self.sheet.name, formula);
        if named.is_some_and(|name| name.hidden) {
            return Source::Hidden;
        }
        let name = || {
            let name = named?;
            name.place().filter(|_| !moves(&name.text))
        };
        match place(formula).or_else(name) {
            Some((sheet, area)) => match self.labels.sheet(&sheet) {
                Some(index) => self.cells(index, area),
                None if self.parts.hides(&sheet) => Source::Hidden,
                None => Source::Else,
            },
            None => Source::Else,
        }
    }

    /// What the sheet calls some cells of a rule. On a page without a header a column has no name,
    /// for what stands in the first cell is rather its value.
    fn name(&self, area: &Dimensions, alone: bool) -> Option<String> {
        let ((top, left), (bottom, right)) = (area.start, area.end);
        if area.start == area.end {
            let name = self.labels.name(self.index, top, left);
            return match alone {
                true => name.say(),
                false => name.column.or(name.row),
            };
        }
        let table = self.labels.position(self.index, top, left)?;
        let headed = !self.labels.get(self.index, table).header.is_empty();
        let name = || self.labels.column(self.index, left, top, bottom);
        (headed && left == right).then(name)?
    }

    /// The cells of a rule, those with the same name together: `Region (B2:B5, B9), E4`.
    pub(super) fn places(&self, areas: &[Dimensions]) -> String {
        let mut found: Vec<(Option<String>, String)> = Vec::new();
        for area in areas.iter().take(AREAS) {
            let name = self.name(area, areas.len() == 1);
            let mut cells = range(area.start, area.end);
            if let ([_], Some(now)) = (areas, self.now(self.index, area)) {
                cells = format!("{cells}, now {now}");
            }
            match found.iter_mut().find(|(known, _)| *known == name) {
                Some((_, all)) => *all = format!("{all}, {cells}"),
                None => found.push((name, cells)),
            }
        }
        let mut places: Vec<_> = found
            .into_iter()
            .map(|(name, cells)| match name {
                Some(name) => format!("{name} ({cells})"),
                None => cells,
            })
            .collect();
        if areas.len() > AREAS {
            places.push("…".to_owned());
        }
        places.join(", ")
    }

    /// What a single cell shows.
    fn now(&self, index: usize, area: &Dimensions) -> Option<String> {
        let sheet = &self.labels.book.sheets[index];
        let cell = sheet.at(area.start.0, area.start.1);
        let shown = quote(sheet.shown(cell.filter(|_| area.start == area.end)?), 80);
        (!shown.is_empty()).then_some(shown)
    }

    /// The name of some cells with their address, as in `Region (Lists!A2:A9)`.
    fn place(&self, index: usize, area: &Dimensions, now: bool) -> String {
        let sheet = &self.labels.book.sheets[index];
        let (start, end) = (area.start, area.end);
        let name = match start == end {
            true => self.labels.name(index, start.0, start.1).say(),
            false if start.1 == end.1 => self.labels.column(index, start.1, start.0, end.0),
            false => None,
        };
        let mut cells = range(start, end);
        if index != self.index {
            cells = format!("{}!{cells}", sheet.name);
        }
        if let Some(now) = self.now(index, area).filter(|_| now) {
            cells = format!("{cells}, now {now}");
        }
        match name {
            Some(name) => format!("{name} ({cells})"),
            None => cells,
        }
    }

    /// The first values that show in some cells.
    fn values(&self, index: usize, area: &Dimensions) -> String {
        let sheet = &self.labels.book.sheets[index];
        let mut more = self.labels.visibility(index, *area) != Visibility::Visible;
        let (mut values, mut row) = (Vec::new(), area.start.0);
        let most = SEEN.min(WORK - self.work.get());
        for seen in 0.. {
            let at = sheet.cells.partition_point(|cell| cell.row < row);
            let next = sheet.cells.get(at).filter(|cell| cell.row <= area.end.0);
            let Some(next) = next.filter(|_| values.len() <= LISTED) else {
                break;
            };
            if seen == most {
                more = true;
                break;
            }
            self.work.set(self.work.get() + 1);
            let cells = sheet.row(next.row, area.start.1, area.end.1).iter();
            let shown = cells.map(|cell| quote(sheet.shown(cell), 80));
            values.extend(shown.filter(|value| !value.is_empty()).take(LISTED + 1));
            row = next.row + 1;
        }
        some(values.into_iter(), more)
    }

    /// The column that has a value for each cell of a rule in the same row.
    fn beside(&self, formula: &str, stand: &Stand) -> Option<String> {
        let mut all = pieces(formula);
        let Some((Token::Place { sheet, first, last }, _)) = all.next() else {
            return None;
        };
        let alone = sheet.is_none() && first == last && all.next().is_none();
        let (row, column) = (first.row?, first.column?);
        let (top, _) = stand.first.filter(|_| alone)?;
        if row.fixed || row.at != top || !column.fixed && !stand.narrow {
            return None;
        }
        let letters = address(0, column.at);
        let letters = letters.trim_end_matches('1');
        let name = self.labels.column(self.index, column.at, top, stand.last);
        Some(match name {
            Some(name) => format!("{name} (column {letters}) in the same row"),
            None => format!("column {letters} in the same row"),
        })
    }

    /// The values to choose from.
    fn list(&self, formula: &str, stand: &Stand) -> String {
        let quoted = formula.strip_prefix('"').and_then(|f| f.strip_suffix('"'));
        if let Some(list) = quoted {
            let list = list.replace("\"\"", "\"");
            let values = list.split(',').map(str::trim);
            let values = values.filter(|value| !value.is_empty()).map(str::to_owned);
            return format!("one of {}", some(values, false));
        }
        let source = self.source(formula);
        if matches!(source, Source::Hidden)
            || ((matches!(source, Source::Else) || stand.moves(formula))
                && self.private(formula, stand))
        {
            return self.concealed("one of a list that the workbook hides");
        }
        if stand.moves(formula) {
            return format!("one of the values that {} gives", stand.written(formula));
        }
        match source {
            Source::Cells(index, area) => {
                let values = self.values(index, &area);
                let place = self.place(index, &area, false);
                match values.is_empty() {
                    true => format!("one of the values in {place}"),
                    false => format!("one of the values in {place}: {values}"),
                }
            }
            Source::Hidden => self.concealed("one of a list that the workbook hides"),
            Source::Else if formula.contains("#REF!") => "one of a list that is gone".into(),
            Source::Else => format!("one of the values that ={formula} gives"),
        }
    }

    /// A limit as the sheet would show it.
    pub(super) fn limit(&self, formula: &str, date: bool, stand: &Stand) -> String {
        if let Ok(number) = formula.parse::<f64>() {
            let date = date.then(|| self.labels.book.dates.write(number)).flatten();
            return date.unwrap_or_else(|| formula.to_owned());
        }
        if self.private(formula, stand) {
            return self.concealed("a value that the workbook hides");
        }
        if stand.moves(formula) {
            let beside = self.beside(formula, stand);
            return beside.unwrap_or_else(|| stand.written(formula));
        }
        match self.source(formula) {
            Source::Cells(index, area) => self.place(index, &area, true),
            Source::Hidden => self.concealed("a value that the workbook hides"),
            Source::Else => format!("={formula}"),
        }
    }

    /// What the rule allows. Nothing when it allows everything.
    fn allows(&self, rule: &Rule, stand: &Stand) -> Option<String> {
        let formulas = [0, 1].map(|i| rule.text[i].trim().trim_start_matches('='));
        let kind = match rule.kind.as_str() {
            "list" | "custom" if formulas[0].is_empty() => return None,
            "list" => return Some(self.list(formulas[0], stand)),
            "custom" => {
                if self.private(formulas[0], stand) {
                    return Some(self.concealed("only what a rule on hidden cells allows"));
                }
                return Some(format!(
                    "only what makes {} true",
                    stand.written(formulas[0])
                ));
            }
            "whole" => "a whole number",
            "decimal" => "a number",
            "date" => "a date",
            "time" => "a time",
            "textLength" => "a text with a length",
            _ => return None,
        };
        let both = matches!(rule.operator.as_str(), "" | "between" | "notBetween");
        if formulas[0].is_empty() || both && formulas[1].is_empty() {
            return Some(kind.into());
        }
        let date = matches!(rule.kind.as_str(), "date" | "time");
        let [one, two] = formulas.map(|formula| self.limit(formula, date, stand));
        let limit = match rule.operator.as_str() {
            "" | "between" => format!("from {one} to {two}"),
            "notBetween" => format!("not from {one} to {two}"),
            "equal" => format!("equal to {one}"),
            "notEqual" => format!("other than {one}"),
            "greaterThan" if date => format!("after {one}"),
            "lessThan" if date => format!("before {one}"),
            "greaterThanOrEqual" if date => format!("not before {one}"),
            "lessThanOrEqual" if date => format!("not after {one}"),
            "greaterThan" => format!("greater than {one}"),
            "lessThan" => format!("less than {one}"),
            "greaterThanOrEqual" => format!("of at least {one}"),
            "lessThanOrEqual" => format!("of at most {one}"),
            _ => return Some(kind.into()),
        };
        Some(format!("{kind} {limit}"))
    }
}

/// The first values of a list, with a sign where there are more.
fn some(mut values: impl Iterator<Item = String>, more: bool) -> String {
    let mut told: Vec<_> = values.by_ref().take(LISTED).collect();
    if !told.is_empty() && (more || values.next().is_some()) {
        told.push("…".to_owned());
    }
    told.join(", ")
}

/// A hint with its title, in one line.
fn remark([title, text]: &[String; 2]) -> Option<String> {
    let [title, text] = [title, text].map(|text| clip(text, HINT));
    match (title.is_empty(), text.is_empty()) {
        (_, true) => (!title.is_empty()).then_some(title),
        (true, _) => Some(text),
        _ => Some(format!("{title}: {text}")),
    }
}

/// Whether an area stands right below another one in the same columns.
pub(super) fn goes_on(above: &Dimensions, area: &Dimensions) -> bool {
    (above.start.1, above.end.1) == (area.start.1, area.end.1) && area.start.0 == above.end.0 + 1
}

/// The rules of one sheet share a passage, and each is cited by its cells. One that holds only for
/// cells that do not show stays out.
pub(super) fn passages(
    maker: &mut Maker<'_>,
    labels: &Labels<'_>,
    parts: &Parts,
    tables: &Tables,
    index: usize,
    id: &str,
) {
    let sheet = &labels.book.sheets[index];
    let Some(hidden) = labels.book.hidden.get(&sheet.name) else {
        return;
    };
    let rules = read(&hidden.rest);
    if rules.is_empty() || hidden.unclear {
        return;
    }
    let shows = |area: &Dimensions| labels.visibility(index, *area) != Visibility::Hidden;
    let speaker = Speaker {
        labels,
        parts,
        tables,
        index,
        sheet,
        work: Cell::new(0),
        redacted: Cell::new(false),
    };
    // Some programs write a rule for each cell. What says the same is one.
    let mut found: Vec<(Option<String>, String, Vec<Dimensions>)> = Vec::new();
    let mut known = HashMap::new();
    for rule in &rules {
        let mut areas = rule.areas();
        let stand = Stand::new(&areas);
        areas.retain(shows);
        speaker.redacted.set(false);
        let allows = speaker.allows(rule, &stand).map(|condition| {
            let suggestion = condition.strip_prefix("only ").unwrap_or(&condition);
            match (rule.show_error, rule.style.as_str()) {
                (false, _) => format!("suggests {suggestion}. Other entries are allowed"),
                (true, "warning") => {
                    format!("suggests {suggestion}. Other entries require confirmation")
                }
                (true, "information") => {
                    format!("suggests {suggestion}. Other entries are allowed after a notice")
                }
                _ => condition,
            }
        });
        let hint = remark(&rule.hint).map(|hint| format!("Hint: {hint}"));
        let message = allows.as_ref().and_then(|_| remark(&rule.message));
        let message = message.map(|message| format!("Otherwise: {message}"));
        if areas.is_empty() || allows.is_none() && hint.is_none() {
            continue;
        }
        let below: Vec<_> = hint.into_iter().chain(message).collect();
        let key = (allows, below.join("\n"));
        // Different expressions can become identical after removing a
        // hidden dependency. Merge only rules with the same actual limits.
        let original = speaker
            .redacted
            .get()
            .then_some((&rule.text[0], &rule.text[1]));
        let identity = (original, key.clone());
        let at = *known.entry(identity).or_insert(found.len());
        if at == found.len() {
            found.push((key.0, key.1, Vec::new()));
        }
        let all = &mut found[at].2;
        for area in areas {
            match all.last_mut() {
                Some(last) if goes_on(last, &area) => last.end = area.end,
                _ => all.push(area),
            }
        }
    }
    let from = maker.packets.len();
    let head = format!("{} › Rules for input", clip(&sheet.name, 160));
    for (allows, below, areas) in found {
        let mut line = speaker.places(&areas);
        if let Some(allows) = allows {
            line = format!("{line}: {allows}");
        }
        let below = Some(below).filter(|below| !below.is_empty());
        let lines: Vec<_> = std::iter::once(line).chain(below).collect();
        for (text, _) in maker.pack(&head, &lines) {
            let evidence = areas.iter().take(AREAS).map(|area| {
                let cells = range(area.start, area.end);
                let key = if area.start == area.end {
                    "cell"
                } else {
                    "range"
                };
                json!({"id": maker.id(), "sheet": sheet.name, key: cells})
            });
            let evidence: Vec<_> = evidence.collect();
            let mut units = maker.units_of(&text);
            units
                .iter_mut()
                .for_each(|unit| unit.cites.end = evidence.len());
            let used = maker.count(&text) + 1;
            let proof = (2 * CELL + maker.count(&sheet.name)) * evidence.len();
            let source = json!({"sheet": sheet.name});
            maker.packets.push(Packet {
                category: "prose",
                kind: "rule",
                context: vec![sheet.name.clone()],
                units,
                text,
                evidence,
                nodes: vec![node(id, "sheet", &sheet.name, "native", source)],
                lead: head.clone(),
                cost: (used, 2 * used + proof),
                ..Default::default()
            });
        }
    }
    maker.join(from);
}
