//! What the statements of a macro do, in words: conditions, loops, values, lists, searches and
//! sorting. A statement whose words are not complete says so, and its line is listed as open.
use super::*;

/// `x = x + y`: the sign and what comes behind it. More than one sign of the same strength would
/// need brackets after a minus.
pub(super) fn grows<'t, 'a>(
    own: &Words<'a>,
    rhs: &'t Words<'a>,
) -> Option<(&'static str, &'t Words<'a>)> {
    let n = own.len();
    let same = rhs.len() > n + 1
        && own
            .iter()
            .zip(rhs)
            .all(|(a, b)| a.key == b.key && a.raw == b.raw);
    same.then_some(())?;
    let rest = &rhs[n + 1..];
    let free = |signs: &[&str]| signs.iter().all(|sign| rest.position(sign).is_none());
    let tests = free(&[
        "=", "<>", "<", ">", "<=", ">=", "and", "or", "xor", "like", "is",
    ]);
    let sign = match rhs.key(n) {
        "+" if tests && free(&["&"]) => "+",
        "-" if tests && free(&["&", "+", "-"]) => "-",
        "&" if tests => "&",
        _ => return None,
    };
    Some((sign, rest))
}

/// What one entry of a collection is called.
fn one_of(collection: &str) -> Option<&'static str> {
    Some(match collection {
        "worksheets" | "sheets" => "sheet",
        "workbooks" => "open workbook",
        "shapes" => "shape",
        "chartobjects" | "charts" => "chart",
        "seriescollection" | "fullseriescollection" => "data series",
        "pivottables" => "pivot table",
        "pivotfields" => "pivot field",
        "pivotitems" => "pivot item",
        "slicercaches" | "slicers" => "slicer",
        "listobjects" => "table",
        "listrows" => "table row",
        "listcolumns" => "table column",
        "querytables" => "query table",
        "connections" => "connection",
        "names" => "defined name",
        "comments" => "comment",
        "hyperlinks" => "link",
        "oleobjects" | "controls" => "control",
        "formatconditions" => "conditional format",
        "files" => "file",
        "subfolders" => "folder",
        "selecteditems" => "chosen item",
        "attachments" => "attachment",
        _ => return None,
    })
}

/// `For r = a To b Step c`, with the step empty where there is none.
pub(super) fn counted<'t, 'a>(
    t: &'t Words<'a>,
) -> Option<(&'t Words<'a>, &'t Words<'a>, &'t Words<'a>)> {
    let rest = t
        .get(3..)
        .filter(|_| t.key(2) == "=" && identifier(t.raw(1)))?;
    let to = rest.position("to")?;
    let end = rest.position("step").unwrap_or(rest.len());
    (to < end).then(|| {
        (
            &rest[..to],
            &rest[to + 1..end],
            rest.get(end + 1..).unwrap_or_default(),
        )
    })
}

impl Line<'_> {
    /// What `say` makes of an expression, with the variables that it names. The first pass only
    /// collects what the second one has to know, and nobody reads its words.
    pub(super) fn words(
        &self,
        say: impl FnOnce(&mut Teller<'_>) -> Option<String>,
    ) -> Option<(String, Vec<String>)> {
        if self.state.collect {
            return None;
        }
        self.state.places.work.get().checked_sub(1)?;
        let places = &self.state.places;
        let mut teller = places.teller(self.context, self.symbols, &self.proc.module);
        let text = say(&mut teller).filter(|_| teller.open())?;
        Some((text, teller.used.into_iter().collect()))
    }
    /// The words for the name of a file or for a formula that the code puts together.
    pub(super) fn built(&self, what: Built, t: &Words) -> Option<(String, Vec<String>)> {
        self.words(|teller| {
            teller.built = what;
            if let Some(last) = what.last() {
                teller.masks = paths::path(&teller.places.values, t, last);
            }
            teller.part(t)
        })
    }
    pub(super) fn say(&self, t: &Words) -> Option<(String, Vec<String>)> {
        self.words(|teller| teller.say(t))
    }
    /// Read an expression whose words are known or not. Known words tell its cells and calls.
    pub(super) fn covers(&mut self, told: bool, t: &Words) {
        let from = self.proc.steps.len();
        let before = std::mem::replace(&mut self.state.quiet, told);
        self.reads(t);
        self.state.quiet = before;
        for step in &mut self.proc.steps[from..] {
            step.covered |= told && matches!(step.action, "read" | "call");
        }
    }
    /// A condition or a loop with a line of its own.
    pub(super) fn opens(&mut self, looped: bool, told: Option<(String, Vec<String>)>) {
        let (text, uses) = told.map_or((None, vec![]), |(text, uses)| (Some(text), uses));
        let shown = text.clone().unwrap_or_else(|| {
            self.proc.untold.insert(self.number);
            if looped {
                "for each iteration".into()
            } else {
                UNKNOWN.to_owned()
            }
        });
        self.tell(if looped { "loop" } else { "if" }, shown, uses);
        self.state.blocks.push(Block {
            text,
            looped,
            subject: None,
        });
    }
    /// The next branch of the same condition.
    pub(super) fn turns(&mut self, told: Option<(String, Vec<String>)>) {
        self.state.blocks.pop();
        let told = told.map(|(text, uses)| (format!("otherwise, {text}"), uses));
        self.opens(false, told);
    }
    /// ` with a, b and c`, if all of them have words.
    pub(super) fn arguments(
        &self,
        args: &Words,
        called: usize,
        secret: bool,
    ) -> Option<(String, Vec<String>)> {
        let args = arguments(args);
        if args.is_empty() {
            return Some(Default::default());
        }
        let (mut all, mut uses) = (vec![], vec![]);
        let mut rest = args;
        while !rest.is_empty() {
            let first = rest.first_arg();
            let (name, value) = match first.key(1) {
                ":=" => (format!("{} = ", first.raw(0)), &first[2..]),
                _ => (String::new(), first),
            };
            let hidden = match first.key(1) {
                ":=" => {
                    let mut names = self.symbols.params.get(called).into_iter().flatten();
                    let at = names.position(|name| name.eq_ignore_ascii_case(first.raw(0)));
                    values::private(first.raw(0))
                        || at.is_some_and(|at| self.symbols.asks(called, at))
                }
                _ => self.symbols.asks(called, all.len()),
            };
            let sheet = || {
                let (place, n) = self.state.places.path(value, self.context)?;
                let whole = n == value.len() && place.is_sheet() && !place.vague;
                whole.then(|| (place.display(), place.uses))
            };
            let (text, used) = match value.is_empty() {
                true => ("nothing".to_owned(), vec![]),
                false if hidden || secret => ("a value that is not shown".to_owned(), vec![]),
                false => match sheet() {
                    Some(sheet) => sheet,
                    None if self.symbols.within(called, all.len()) => {
                        self.built(Built::Within, value)?
                    }
                    None => self.words(|teller| teller.part(value))?,
                },
            };
            all.push(name + &text);
            uses.extend(used);
            rest = rest.get(first.len() + 1..).unwrap_or_default();
        }
        let last = all.pop()?;
        Some((
            match all.is_empty() {
                true => format!(" with {last}"),
                false => format!(" with {} and {last}", all.join(", ")),
            },
            uses,
        ))
    }
    /// The least value of a counter, where the loop gives it as a number.
    pub(super) fn least(&self, t: &Words) -> Option<i32> {
        let (from, to, step) = counted(t)?;
        let number = |t: &Words| self.state.places.values.number(t);
        match step.is_empty() {
            true => number(from),
            false => match number(step)? {
                step if step > 0 => number(from),
                step if step < 0 => number(to),
                _ => None,
            },
        }
    }
    /// How often a loop runs.
    pub(super) fn repeats(&mut self, t: &Words) -> Option<(String, Vec<String>)> {
        match (t.key(0), t.key(1)) {
            ("while", _) => {
                let (text, uses) = self.words(|teller| teller.test(&t[1..]))?;
                Some((format!("as long as {text}"), uses))
            }
            ("do", "while" | "until") => {
                let word = if t.key(1) == "until" {
                    "until"
                } else {
                    "as long as"
                };
                let (text, uses) = self.words(|teller| teller.test(&t[2..]))?;
                Some((format!("{word} {text}"), uses))
            }
            ("do", _) => Some(("again and again".into(), vec![])),
            ("for", "each") => self.through(t),
            ("for", _) => {
                let (from, to, step) = counted(t)?;
                let (from, mut uses) = self.words(|teller| teller.part(from))?;
                let (to, more) = self.words(|teller| teller.part(to))?;
                uses.extend(more);
                let name = t.raw(1);
                let text = match self.state.places.values.number(step) {
                    None if step.is_empty() => format!("for each {name} from {from} to {to}"),
                    Some(1) => format!("for each {name} from {from} to {to}"),
                    Some(-1) => format!("for each {name} from {from} down to {to}"),
                    Some(n) if n < 0 => {
                        format!(
                            "for each {name} from {from} down to {to} in steps of {}",
                            -n
                        )
                    }
                    Some(n) => format!("for each {name} from {from} to {to} in steps of {n}"),
                    None => return None,
                };
                Some((text, uses))
            }
            _ => None,
        }
    }
    /// `for each shape s of sheet Plan`: one by one through cells, sheets or anything else.
    fn through(&mut self, t: &Words) -> Option<(String, Vec<String>)> {
        let name = t.raw(2);
        let all = t
            .get(4..)
            .filter(|_| t.key(3) == "in" && identifier(name))?;
        let n = all.len();
        // The collection, and whether something stands in front of it.
        let (last, alone) = match n {
            1 => (all.key(0), true),
            2.. if all.key(n - 2) == "." => (all.key(n - 1), n == 3 && all.key(0) == "application"),
            _ => ("", false),
        };
        let sheets = matches!(last, "worksheets" | "sheets");
        let found = match sheets && alone {
            // The sheets of the workbook that is active here.
            true => Some((
                Place {
                    book: self.state.places.book.clone(),
                    workbook: true,
                    ..Place::default()
                },
                0,
            )),
            false => self.state.places.path(all, self.context),
        };
        let found = found.filter(|(place, _)| !place.vague && place.facet.is_none());
        if let Some((place, end)) = found {
            let whole = end == n;
            let member = sheets && alone || end + 2 == n && all.key(end) == ".";
            let cells = !place.is_sheet() && !place.workbook;
            // Cells one by one, whole rows or columns of the area, or its parts.
            let (each, held) = match last {
                _ if whole && cells => ("cell", Some(Held::Cells)),
                _ if !member => ("", None),
                "cells" if !place.workbook => ("cell", Some(Held::Cells)),
                "rows" if !place.workbook => ("row", Some(Held::Cells)),
                "columns" if !place.workbook => ("column", Some(Held::Cells)),
                "areas" if cells => ("area", Some(Held::Cells)),
                _ if sheets && place.workbook => ("sheet", Some(Held::Sheet)),
                _ if sheets => ("", None),
                _ => (one_of(last).unwrap_or_default(), None),
            };
            if !each.is_empty() {
                self.holds_one(t.key(2), held);
                let mut uses = place.uses.clone();
                uses.extend(place.somewhere().then(|| ACTIVE.to_owned()));
                return Some((format!("for each {each} {name} of {}", place.words()), uses));
            }
        }
        if let Some(each) = one_of(last) {
            let owner = match alone {
                true => Some((String::new(), vec![])),
                false => self.words(|teller| {
                    let (thing, end) = teller.thing(all, 0)?;
                    let owner = thing.without(last).filter(|_| end == n)?;
                    Some(
                        match self.state.places.form && owner.eq_ignore_ascii_case("me") {
                            true => " of the form".into(),
                            false => format!(" of {owner}"),
                        },
                    )
                }),
            };
            if let Some((owner, uses)) = owner {
                self.holds_one(t.key(2), sheets.then_some(Held::Sheet));
                return Some((format!("for each {each} {name}{owner}"), uses));
            }
        }
        let (text, uses) = self.words(|teller| teller.part(all))?;
        Some((format!("for each {name} in {text}"), uses))
    }
    /// A variable goes through sheets or cells, or through something that is neither.
    fn holds_one(&mut self, key: &str, held: Option<Held>) {
        let all = &mut self.state.places.held;
        match (held, all.get(key)) {
            (Some(held), _) => all.insert(key.to_owned(), held),
            (None, Some(Held::Sheet | Held::Cells)) => all.insert(key.to_owned(), Held::Value),
            _ => None,
        };
    }
    /// What becomes of a variable or an entry: it gets a value, or more or less than it has.
    pub(super) fn gains(
        &self,
        name: &str,
        own: &Words,
        rhs: &Words,
    ) -> Option<(String, Vec<String>)> {
        if let Some((sign, more)) = grows(own, rhs)
            && let Some((text, uses)) = self.words(|teller| teller.part(more))
        {
            let text = match sign {
                "+" => format!("adds {text} to {name}"),
                "-" => format!("takes {text} from {name}"),
                _ => format!("puts {text} behind {name}"),
            };
            return Some((text, uses));
        }
        // An area goes into an array, which the code reads by the numbers of its columns.
        let places = &self.state.places;
        if let Some((place, n)) = places.path(rhs, self.context)
            && matches!(
                (rhs.len() - n, rhs.key(n + 1)),
                (0, _) | (2, "value" | "value2")
            )
            && !place.vague
            && !place.is_sheet()
            && place.facet.is_none()
        {
            let mut uses = place.uses.clone();
            uses.extend(place.somewhere().then(|| ACTIVE.to_owned()));
            return Some((format!("sets {name} to {}", place.columns()), uses));
        }
        let (text, uses) = match own.last().map(|word| &*word.key) {
            Some("pattern") => self.built(Built::Pattern, rhs)?,
            Some(key) if own.len() == 1 && places.values.among(key) => self.words(|teller| {
                teller.built = Built::Within;
                teller.say(rhs)
            })?,
            _ => self.say(rhs)?,
        };
        Some((format!("sets {name} to {text}"), uses))
    }
    /// A cell that Excel looks for, and where it does.
    pub(super) fn found(&self, t: &Words) -> Option<(String, Vec<String>, Option<Place>)> {
        let (place, n) = self.state.places.path(t, self.context)?;
        if t.key(n) != "." || t.key(n + 1) != "find" || place.vague || place.workbook {
            return None;
        }
        let (args, rest) = t[n + 2..].arguments();
        rest.is_empty().then_some(())?;
        // The usual way to the last cell with anything in it.
        let back = matches!(args.arg("searchdirection", 5).key(0), "xlprevious" | "2");
        if back && args.arg("what", 0).raw(0) == "\"*\"" {
            let text = format!("the last filled cell of {}, or to nothing", place.words());
            return Some((text, place.uses, None));
        }
        let (what, mut uses) = self.words(|teller| teller.part(args.arg("what", 0)))?;
        let how = match args.arg("lookat", 3).key(0) {
            "xlwhole" => "a cell of",
            "xlpart" => "a cell with a part of",
            _ => return None,
        };
        uses.extend(place.uses.iter().cloned());
        let where_ = place.words();
        Some((
            match how {
                "a cell of" => format!("a cell of {where_} that holds {what}, or to nothing"),
                _ => format!("a cell of {where_} that contains {what}, or to nothing"),
            },
            uses,
            Some(place),
        ))
    }
    /// Lists of keys and entries, which a macro keeps in a dictionary or a collection.
    pub(super) fn list(&mut self, t: &Words, is_set: bool) -> bool {
        let (name, key) = (t.raw(0), t.key(0));
        if is_set && t.key(1) == "=" {
            let rhs = &t[2..];
            let rhs = match (rhs.key(0), rhs.key(1), rhs.key(2)) {
                ("new", "scripting" | "vba", ".") => &rhs[3..],
                ("new", ..) => &rhs[1..],
                ("createobject", "(", _) => &rhs[2..],
                _ => return false,
            };
            let list = matches!(rhs.key(0), "dictionary" | "collection")
                || rhs.raw(0).eq_ignore_ascii_case("\"Scripting.Dictionary\"");
            if list {
                self.state.change(Update::Variable(key));
                self.state.places.held.insert(key.into(), Held::List);
                self.sets(key, format!("starts an empty list {name}"), vec![]);
            }
            return list;
        }
        if is_set || t.key(1) != "." || self.state.places.holds(key) != Some(Held::List) {
            return false;
        }
        let (mut args, mut rest) = t[3..].arguments();
        if args.is_empty() && t.key(3) != "(" {
            (args, rest) = (&t[3..], &[]);
        }
        let own = &t[..t.len() - rest.len()];
        let told = match t.key(2) {
            "item" if rest.key(0) == "=" => {
                let entry = self.words(|teller| teller.part(own));
                entry.and_then(|(entry, mut uses)| {
                    let (text, more) = self.gains(&entry, own, &rest[1..])?;
                    uses.extend(more);
                    Some((text, uses))
                })
            }
            "comparemode" => match t.key(4) {
                "vbtextcompare" | "textcompare" | "1" => Some((
                    format!(
                        "makes no difference between capitals and small letters in the keys of {name}"
                    ),
                    vec![],
                )),
                _ => None,
            },
            "removeall" => Some((format!("empties {name}"), vec![])),
            "remove" => self
                .words(|teller| teller.part(args))
                .map(|(text, uses)| (format!("takes the entry for {text} out of {name}"), uses)),
            "add" => {
                let (a, b) = (args.arg("key", 0), args.arg("item", 1));
                let one = self.words(|teller| teller.part(a));
                match b.is_empty() {
                    true => one.map(|(text, uses)| (format!("adds {text} to {name}"), uses)),
                    false => one.and_then(|(one, mut uses)| {
                        let (two, more) = self.words(|teller| teller.part(b))?;
                        uses.extend(more);
                        // A collection takes the entry first, a dictionary the key.
                        Some((
                            format!("adds an entry to {name} with {one} and {two}"),
                            uses,
                        ))
                    }),
                }
            }
            _ => return false,
        };
        self.covers(told.is_some(), &t[3..]);
        match told {
            Some((text, uses)) => self.sets(key, text, uses),
            None => {
                self.proc.untold.insert(self.number);
                let text = format!("changes {name} in a way that has no words here");
                self.sets(key, text, vec![]);
            }
        }
        true
    }
    /// One more entry of the list that the step before filled goes into that step:
    /// `adds “A”, “B” to the list of x`.
    pub(super) fn adds(&mut self, action: &'static str, text: String, uses: Vec<String>) {
        const LIST: &str = " to the list of ";
        let depth = self.state.depth();
        let same = |step: &&mut Step| {
            step.action == action && step.depth == depth && step.lead == self.state.lead
        };
        if let Some(step) = self.proc.steps.last_mut().filter(same)
            && let Some(at) = text.rfind(LIST).filter(|_| text.starts_with("adds "))
            && let Some(before) = step.text.strip_suffix(&text[at..])
            && before.starts_with("adds ")
        {
            if before.len() + at < 600 {
                step.text = format!("{before}, {}", &text["adds ".len()..]);
                step.uses.extend(uses);
            } else if !before.ends_with('…') {
                step.text = format!("{before}, …{}", &text[at..]);
            }
            return;
        }
        self.tell(action, text, uses);
    }
    /// What a form does with its own controls. `SetFocus` and the like change nothing.
    pub(super) fn control(&mut self, t: &Words) -> bool {
        let Some((name, at)) = self.state.places.control(t) else {
            return false;
        };
        let rest = &t[at..];
        let told = match (rest.key(1), rest.key(2)) {
            ("value" | "text" | "caption", "=") => {
                let what = match rest.key(1) {
                    "caption" => "the caption of ",
                    _ => "",
                };
                let told = self.say(&rest[3..]);
                self.covers(told.is_some(), &rest[3..]);
                told.map(|(text, uses)| (format!("sets {what}{name} on the form to {text}"), uses))
                    .ok_or_else(|| format!("changes {what}{name} on the form"))
            }
            ("enabled" | "visible", "=") if rest.len() == 4 => {
                let verb = match (rest.key(1), rest.key(3)) {
                    ("enabled", "true") => "enables",
                    ("enabled", "false") => "disables",
                    ("visible", "true") => "shows",
                    ("visible", "false") => "hides",
                    _ => return false,
                };
                Ok((format!("{verb} {name} on the form"), vec![]))
            }
            ("additem", _) => {
                let entry = arguments(&rest[2..]);
                let told = self.words(|teller| teller.part(entry.arg("item", 0)));
                self.covers(told.is_some(), entry);
                told.map(|(text, uses)| (format!("adds {text} to the list of {name}"), uses))
                    .ok_or_else(|| format!("adds an entry to the list of {name}"))
            }
            ("clear", "") => Ok((format!("empties the list of {name}"), vec![])),
            ("setfocus", "") => return true,
            _ => return false,
        };
        let (text, uses) = told.unwrap_or_else(|text| {
            self.proc.untold.insert(self.number);
            (text, vec![])
        });
        self.adds("control", text, uses);
        true
    }
    /// What a filter leaves in sight: ` by column C for “Open” or “New”`. An error holds no more
    /// than the column, where the rest has no words.
    pub(super) fn filter(&self, p: &Place, args: &Words) -> Result<(String, Vec<String>), String> {
        let field = args.arg("field", 0);
        let by = match self.state.places.values.number(field) {
            Some(n) => {
                let column = u32::try_from(n).ok().and_then(|n| p.field(n));
                column.map_or_else(|| format!(" by field {n}"), |name| format!(" by {name}"))
            }
            None => match self.words(|teller| teller.part(field)) {
                Some((text, _)) => format!(" by field {text}"),
                None => return Err(String::new()),
            },
        };
        let mut uses = vec![];
        let mut value = |t: &Words| -> Option<String> {
            Some(match self.state.places.values.text(t).as_deref() {
                Some("=") => "empty cells".to_owned(),
                Some("<>") => "cells that are not empty".to_owned(),
                _ => {
                    let (text, used) = self.words(|teller| teller.part(t))?;
                    uses.extend(used);
                    text
                }
            })
        };
        let (one, two) = (args.arg("criteria1", 1), args.arg("criteria2", 3));
        let values = match (args.arg("operator", 2).key(0), two.is_empty()) {
            _ if one.is_empty() && two.is_empty() => Some("all values".to_owned()),
            ("", true) => value(one),
            ("xland" | "1" | "", false) => {
                value(one).and_then(|one| Some(format!("{one} and {}", value(two)?)))
            }
            ("xlor" | "2", false) => {
                value(one).and_then(|one| Some(format!("{one} or {}", value(two)?)))
            }
            ("xlfiltervalues" | "7", true) if one.key(0) == "array" && one.key(1) == "(" => {
                let mut all = vec![];
                let mut rest = one[1..].arguments().0;
                while !rest.is_empty() && all.len() < 24 {
                    let first = rest.first_arg();
                    all.push(value(first));
                    rest = rest.get(first.len() + 1..).unwrap_or_default();
                }
                let all: Option<Vec<_>> = all.into_iter().collect();
                all.filter(|all| !all.is_empty() && rest.is_empty())
                    .map(|all| match &all[..] {
                        [one] => one.clone(),
                        [all @ .., last] => format!("{} or {last}", all.join(", ")),
                        [] => String::new(),
                    })
            }
            _ => None,
        };
        match values {
            Some(values) => Ok((format!("{by} for {values}"), uses)),
            None => Err(by),
        }
    }
    /// How a sort orders its rows.
    pub(super) fn order(&self, args: &Words) -> Option<(String, Vec<String>)> {
        let (mut text, mut uses) = (String::new(), vec![]);
        for (n, (key, at, order, by)) in [
            ("key1", 0, "order1", 1),
            ("key2", 2, "order2", 4),
            ("key3", 5, "order3", 6),
        ]
        .into_iter()
        .enumerate()
        {
            let key = args.arg(key, at);
            if key.is_empty() {
                if n == 0 {
                    return None;
                }
                break;
            }
            let (place, used) = self.state.places.path(key, self.context)?;
            let column = place.one_column().filter(|_| used == key.len())?;
            let order = match args.arg(order, by).key(0) {
                "" | "xlascending" | "1" => "smallest first",
                "xldescending" | "2" => "largest first",
                _ => return None,
            };
            uses.extend(place.uses);
            let word = if n == 0 { " by" } else { ", then by" };
            text.push_str(&format!("{word} {column}, {order}"));
        }
        text.push_str(match args.arg("header", 7).key(0) {
            "xlyes" | "1" => ", with a heading in the first row",
            "xlno" | "" | "2" => "",
            _ => return None,
        });
        Some((text, uses))
    }
}
