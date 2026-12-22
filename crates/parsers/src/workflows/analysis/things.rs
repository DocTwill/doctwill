//! Statements about things that have no words of their own, such as a mail, a document of Word or the
//! page setup of a sheet. Their names stand as the code writes them.
use super::{
    Held, Line, Syntax, Words, arguments, grows, identifier, value_member,
    values::{asked, guarded, private, public},
    words::{Built, Thing, list},
};
use crate::folders::{self, Last};

/// Stands for a value that the code computes in a way that has no words.
const NO_WORDS: &str = "a value that has no words here";

/// What only goes through records, ends something, or changes how the windows look.
fn idle(name: &str) -> bool {
    matches!(
        name,
        "movenext" | "movefirst" | "movelast" | "moveprevious" | "close" | "quit" | "volatile"
    ) || matches!(
        name,
        "setfocus" | "repaint" | "selstart" | "sellength" | "zorder"
    ) || matches!(
        name,
        "left" | "top" | "width" | "height" | "windowstate" | "zoom" | "view"
    ) || matches!(
        name,
        "tabindex" | "cutcopymode" | "cursor" | "enablecancelkey"
    ) || matches!(name, "interactive" | "printcommunication" | "freezepanes")
        || matches!(
            name,
            "asktoupdatelinks" | "enableanimations" | "splitrow" | "splitcolumn"
        )
        || name.starts_with("scroll")
        || name.starts_with("display") && name != "display"
}
/// How something looks. That is worth words only where a condition decides it.
fn look(name: &str) -> bool {
    matches!(
        name,
        "font" | "fill" | "line" | "interior" | "borders" | "border" | "shadow" | "forecolor"
    ) || matches!(
        name,
        "backcolor" | "bordercolor" | "borderstyle" | "backstyle" | "textalign"
    ) || matches!(
        name,
        "horizontalalignment" | "verticalalignment" | "verticalanchor"
    ) || matches!(
        name,
        "autosize" | "placement" | "columnwidths" | "specialeffect" | "autofit"
    ) || matches!(
        name,
        "ticklabels" | "numberformat" | "wordwrap" | "wraptext" | "legend"
    ) || matches!(
        name,
        "mouseicon" | "mousepointer" | "paragraphformat" | "tintandshade"
    )
}
/// Methods whose first argument is the name of a file or a folder.
fn files(name: &str) -> bool {
    name.starts_with("saveas") || name.contains("file") || name.contains("folder")
}
/// What a method does, where its name says it, and the word in front of the first argument.
fn does(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "delete" => ("deletes", ""),
        "select" => ("selects", ""),
        "activate" => ("activates", ""),
        "refresh" | "refreshtable" | "refreshall" => ("refreshes", ""),
        "update" => ("updates", ""),
        "show" => ("shows", ""),
        "hide" => ("hides", ""),
        "clear" | "removeall" => ("empties", ""),
        "clearcontents" => ("clears the contents of", ""),
        "print" | "printout" => ("prints", ""),
        "export" => ("exports", "to"),
        "copy" => ("copies", "to"),
        "cut" => ("moves", "to"),
        "save" | "saveas" | "saveas2" => ("saves", "as"),
        "savecopyas" => ("saves a copy of", "as"),
        _ => return None,
    })
}
/// `a, b and c`.
fn series(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [one] => one.clone(),
        [all @ .., last] => format!("{} and {last}", all.join(", ")),
    }
}
fn with(all: &[String]) -> String {
    match all {
        [] => String::new(),
        _ => format!(" with {}", series(all)),
    }
}
/// The last member that `t` names, in front of its arguments.
fn last_name<'t>(t: &'t Words) -> &'t str {
    let (mut i, mut last) = (0, 0);
    while i < t.len() {
        if t.key(i) == "(" {
            i = t.after(i);
            continue;
        }
        if identifier(t.raw(i)) {
            last = i;
        }
        i += 1;
    }
    t.key(last)
}
/// Names of cells, whose place is not known here, and calls of a macro that a text names.
fn unresolved(name: &str) -> bool {
    matches!(
        name,
        "range" | "cells" | "rows" | "columns" | "offset" | "resize" | "end" | "currentregion"
    ) || matches!(
        name,
        "entirerow" | "entirecolumn" | "specialcells" | "usedrange" | "union" | "databodyrange"
    ) || matches!(
        name,
        "selection" | "activecell" | "worksheets" | "sheets" | "workbooks" | "run"
    )
}
/// Words of the language at the beginning of a statement.
fn language(name: &str) -> bool {
    matches!(
        name,
        "print" | "write" | "line" | "input" | "get" | "put" | "lock" | "unlock" | "seek" | "width"
    ) || matches!(
        name,
        "erase" | "end" | "stop" | "beep" | "load" | "raiseevent" | "randomize"
    ) || matches!(
        name,
        "return" | "lset" | "rset" | "open" | "chdir" | "chdrive" | "reset"
    ) || matches!(
        name,
        "setattr" | "appactivate" | "savesetting" | "deletesetting" | "error"
    ) || matches!(
        name,
        "if" | "else" | "select" | "case" | "for" | "do" | "loop" | "while"
    ) || matches!(
        name,
        "redim" | "name" | "on" | "next" | "wend" | "with" | "option" | "mid"
    )
}

impl Line<'_> {
    /// What a variable holds, where that belongs to another program.
    fn holds(&self, name: &str) -> Option<Held> {
        let declared = || {
            let held = self.state.places.holds(name);
            held.filter(|held| matches!(held, Held::Foreign | Held::Outlook | Held::Mail))
        };
        self.state.foreign.get(name).copied().or_else(declared)
    }
    /// What `t` gives, where that belongs to another program: Outlook, a mail or anything else.
    pub(super) fn foreign(&self, t: &Words) -> Option<Held> {
        if !matches!(t.key(1), "" | "." | "(" | "!") && t.key(0) != "new" {
            return None;
        }
        // Excel itself, and the shell, which can open a workbook in it.
        let excel = |text: &str| {
            let text = text.to_ascii_lowercase();
            text.contains("excel") || text.contains("shell")
        };
        self.outlook(t).or_else(|| match t.key(0) {
            "createobject" => {
                let known = t.key(2) == "string literal" && !excel(t.raw(2));
                known.then_some(Held::Foreign)
            }
            "new" => {
                let library = t.key(2) == "." && t.key(1) != "vba" && !excel(t.raw(1));
                (library || t.key(1) == "filesystemobject").then_some(Held::Foreign)
            }
            name => self.holds(name).map(|_| Held::Foreign),
        })
    }
    /// Whether `t` gives Outlook itself or a mail.
    fn outlook(&self, t: &Words) -> Option<Held> {
        let program = |at: usize| t.raw(at).eq_ignore_ascii_case("\"Outlook.Application\"");
        // How far the words for Outlook go.
        let end = match (t.key(0), t.key(1)) {
            ("createobject", "(") if program(2) => t.after(1),
            ("getobject", "(") if program(3) => t.after(1),
            ("new", "outlook") if t.key(3) == "application" => 4,
            (name, _) => match self.holds(name) {
                Some(Held::Outlook) => 1,
                // A mail that is there already, or one that answers it.
                Some(Held::Mail) => {
                    let answers = matches!(t.key(2), "reply" | "replyall" | "forward" | "copy");
                    return (t.len() == 1 || t.len() == 3 && answers).then_some(Held::Mail);
                }
                _ => return None,
            },
        };
        let rest = &t[end..];
        match (rest.key(0), rest.key(1), rest.len()) {
            ("", ..) => Some(Held::Outlook),
            (".", "createitem", 5) if matches!(rest.key(3), "0" | "olmailitem") => Some(Held::Mail),
            (".", "createitemfromtemplate", _) => Some(Held::Mail),
            _ => None,
        }
    }
    /// Whether the names that end at `i` begin with something of another program.
    pub(super) fn outside(&self, t: &Words, mut i: usize) -> bool {
        while i > 0 && t.key(i - 1) == "." {
            if i == 1 || !(identifier(t.raw(i - 2)) || t.key(i - 2) == ")") {
                let thing = self.state.places.things.last();
                return thing.is_some_and(|it| it.as_ref().is_some_and(|it| it.kind.is_some()));
            }
            i -= 2;
            // Back over the arguments to the name in front of them.
            let mut depth = 0;
            while i > 0 {
                depth += i32::from(t.key(i) == ")");
                let opens = t.key(i) == "(";
                depth -= i32::from(opens);
                if depth == 0 && !opens {
                    break;
                }
                i -= 1;
            }
        }
        self.foreign(&t[i..]).is_some()
    }

    /// The parts of a mail: who gets it, its subject, its text and what is attached to it.
    pub(super) fn mail(&mut self, t: &Words) -> bool {
        let thing = self.state.places.things.last();
        let inside = || thing.and_then(|thing| thing.as_ref()?.kind);
        let at = usize::from(t.key(0) != ".");
        let kind = if at == 0 {
            inside()
        } else {
            self.holds(t.key(0))
        };
        if kind != Some(Held::Mail) || t.key(at) != "." {
            return false;
        }
        let rest = &t[at + 2..];
        let (verb, value) = match (t.key(at + 1), rest.key(0)) {
            ("send", "") => ("sends an email through Outlook", &rest[..0]),
            ("display", _) => ("displays an email through Outlook", &rest[..0]),
            ("to", "=") => ("addresses the email to", &rest[1..]),
            ("cc", "=") => ("sends a copy of the email (CC) to", &rest[1..]),
            ("bcc", "=") => ("sends a blind copy of the email (BCC) to", &rest[1..]),
            ("subject", "=") => ("gives the email the subject", &rest[1..]),
            ("body" | "htmlbody", "=") => ("gives the email the text", &rest[1..]),
            ("recipients", ".") if rest.key(1) == "add" => (
                "addresses the email to",
                arguments(&rest[2..]).arg("name", 0),
            ),
            ("attachments", ".") if rest.key(1) == "add" => (
                "attaches to the email",
                arguments(&rest[2..]).arg("source", 0),
            ),
            _ => return false,
        };
        if value.is_empty() {
            self.add("email", verb.into());
            return true;
        }
        let path = match verb.starts_with("attaches") {
            true => self.state.places.path_text(value),
            false => None,
        };
        let told = match grows(&t[..at + 2], value) {
            _ if path.is_some() => path.map(|path| {
                let file = folders::path(&path, Last::File);
                (format!("{verb} {file}"), vec![])
            }),
            Some((_, more)) => self.words(|teller| teller.part(more)).map(|(text, uses)| {
                (
                    format!("puts {text} behind the {} of the email", t.raw(at + 1)),
                    uses,
                )
            }),
            None if verb.starts_with("attaches") => self
                .built(Built::File, value)
                .map(|(text, uses)| (format!("{verb} {text}"), uses)),
            None => self
                .say(value)
                .map(|(text, uses)| (format!("{verb} {text}"), uses)),
        };
        self.covers(told.is_some(), value);
        let (text, uses) = told.unwrap_or_else(|| {
            self.proc.untold.insert(self.number);
            (format!("{verb} something that is not shown"), vec![])
        });
        self.tell("email", text, uses);
        true
    }
    /// What `With` names. Where that makes something new, it is a step as well.
    pub(super) fn names(&mut self, t: &Words) -> Option<Thing> {
        let mut found = None;
        let (text, uses) = self.words(|teller| {
            let (thing, n) = teller.thing(t, 0)?;
            let text = (n == t.len()).then(|| format!("calls {}", thing.words()))?;
            found = Some(thing);
            Some(text)
        })?;
        let mut thing = found?;
        thing.kind = self.foreign(t);
        let last = last_name(t);
        let made = ["add", "create", "open", "insert"];
        let object = |t: &Words| self.state.places.values.text(t).filter(|text| public(text));
        if let ("createobject", Some(object)) = (last, object(arguments(&t[1..]))) {
            self.add("object", format!("creates a {object} object"));
        } else if made.iter().any(|verb| last.starts_with(verb)) {
            self.tell("member", text, uses);
        }
        thing.shorten();
        Some(thing)
    }

    /// `sets olMail.Subject to “Late”`, `calls wdDoc.SaveAs with name`. False if that has no words.
    pub(super) fn thing(&mut self, t: &Words) -> bool {
        let (mut end, mut found) = (0, Thing::default());
        let told = self.words(|teller| {
            (found, end) = teller.thing(t, 0)?;
            Some(found.words())
        });
        let Some((target, mut uses)) = told else {
            return false;
        };
        let name = last_name(&t[..end]);
        let rest = &t[end..];
        // A statement of the language, or something else than a name with its arguments.
        let argument = |key: &str| {
            let sign = matches!(
                key,
                "" | "=" | "(" | "." | "-" | "string literal" | "date literal"
            );
            sign || key.starts_with(char::is_alphanumeric)
        };
        if end == 1 && language(name) || !argument(rest.key(0)) {
            return false;
        }
        // Cells that nothing here resolves, or a macro that is not in this file.
        let resolved = !t[..end].iter().any(|word| unresolved(&word.key));
        if !resolved || end == 1 && rest.key(0) != "=" {
            self.proc.dynamic_lines.insert(self.number);
        }
        // Whether a condition decides that this happens.
        let choice = !self.state.lead.is_empty() || self.state.blocks.iter().any(|b| !b.looped);
        if idle(name) || t[..end].iter().any(|word| look(&word.key)) && !choice {
            return true;
        }
        if name == "additem" && end > 2 {
            let list = self.words(|teller| Some(teller.thing(&t[..end - 2], 0)?.0.words()));
            let entry = arguments(rest).arg("item", 0);
            if let (Some((list, _)), Some((entry, more))) =
                (list, self.words(|teller| teller.part(entry)))
            {
                uses.extend(more);
                self.adds(
                    "member",
                    format!("adds {entry} to the list of {list}"),
                    uses,
                );
                return true;
            }
        }
        if let Some(text) = self.switches(t, end) {
            self.tell("member", text, uses);
            return true;
        }
        if rest.key(0) == "=" {
            let told = self.gains(&target, &t[..end], &rest[1..]);
            self.covers(told.is_some(), &rest[1..]);
            let written = value_member(name) || unresolved(name);
            let text = match told {
                Some((text, more)) => {
                    uses.extend(more);
                    // Cells get values, all else has them.
                    match text.strip_prefix(&format!("sets {target} to ")) {
                        Some(value) if written => format!("writes {value} to {target}"),
                        _ => text,
                    }
                }
                None => {
                    self.proc.untold.insert(self.number);
                    match written {
                        true => format!("writes to {target}"),
                        false => format!("sets {target} to {NO_WORDS}"),
                    }
                }
            };
            self.tell("member", text, uses);
            return true;
        }
        let args = arguments(rest);
        // Beside a word such as `password` everything can be one.
        let parts = list(args);
        let speaks = |arg: &&Words| match arg.key(1) {
            ":=" => !private(arg.raw(0)) && guarded(&arg[2..], &self.state.places.values),
            _ => guarded(arg, &self.state.places.values),
        };
        let from = match asked(name, args) {
            from if from < parts.len() => from,
            _ if private(name) || parts.iter().any(speaks) => 0,
            from => from,
        };
        let (mut all, mut unknown) = (vec![], 0);
        let method = name;
        for (at, arg) in parts.into_iter().enumerate() {
            let (name, value) = match arg.key(1) {
                ":=" => (format!("{} = ", arg.raw(0)), &arg[2..]),
                _ => (String::new(), arg),
            };
            if value.is_empty() {
                continue;
            }
            let hidden = at >= from || !name.is_empty() && private(arg.raw(0));
            let told = match hidden && !matches!(value.key(0), "true" | "false") {
                true => Some(("a value that is not shown".to_owned(), vec![])),
                false if at == 0 && files(method) => {
                    let folder = method.contains("folder");
                    self.built(if folder { Built::Folder } else { Built::File }, value)
                }
                false => self.words(|teller| teller.part(value)),
            };
            unknown += usize::from(told.is_none());
            let (text, more) = told.unwrap_or_else(|| (NO_WORDS.to_owned(), vec![]));
            uses.extend(more);
            all.push(match name.as_str() {
                // These two are the first argument of `SaveAs` and `Copy`.
                "Filename = " | "Destination = " => text,
                _ => name + &text,
            });
        }
        if unknown > 0 {
            self.proc.untold.insert(self.number);
        }
        self.covers(unknown == 0, args);
        if unknown == all.len() {
            all.clear();
        }
        let last = found.without(name);
        let form = || self.state.places.form && end < 4;
        let what = last.or_else(|| form().then(|| "this form".into()));
        let text = match (does(name), what) {
            (Some((verb, "")), Some(what)) => format!("{verb} {what}{}", with(&all)),
            (Some((verb, word)), Some(what)) => match all.split_first() {
                None => format!("{verb} {what}"),
                Some((first, more)) => format!("{verb} {what} {word} {first}{}", with(more)),
            },
            (None, Some(what)) if !all.is_empty() && matches!(name, "add" | "remove") => match name
            {
                "add" => format!("adds {} to {what}", series(&all)),
                _ => format!("removes {} from {what}", series(&all)),
            },
            (_, Some(what)) if name == "addnew" => format!("adds a record to {what}"),
            _ => format!("calls {target}{}", with(&all)),
        };
        self.tell("member", text, uses);
        true
    }

    /// `X.Visible = msoFalse` hides X, and `X.Enabled = True` enables it.
    fn switches(&self, t: &Words, end: usize) -> Option<String> {
        let verb = match (t.key(end - 1), t.key(end + 1)) {
            ("visible", "true" | "msotrue" | "msoctrue") => "shows",
            ("visible", "false" | "msofalse") => "hides",
            ("enabled", "true" | "msotrue") => "enables",
            ("enabled", "false" | "msofalse") => "disables",
            _ => return None,
        };
        let whole = end > 2 && t.key(end) == "=" && t.len() == end + 2;
        let (text, _) = whole
            .then(|| self.words(|teller| Some(teller.thing(&t[..end - 2], 0)?.0.words())))??;
        let text = if text == "Application" {
            "Excel"
        } else {
            &text
        };
        Some(format!("{verb} {text}"))
    }

    /// What waits, starts later, or changes files.
    pub(super) fn deeds(&mut self, t: &Words) -> bool {
        let application = usize::from(t.key(0) == "application" && t.key(1) == ".") * 2;
        let (name, args) = (t.key(application), arguments(&t[application + 1..]));
        if t.key(application + 1) == "=" || self.state.places.holds(name).is_some() {
            return false;
        }
        let none = &args[..0];
        let (action, before, value, after, target) = match (name, application) {
            ("ontime", 2) => {
                let text = self.state.places.values.text(args.arg("procedure", 1));
                let mac = text.filter(|text| public(text));
                let verb = match args.arg("schedule", 3).key(0) {
                    "false" => "no longer runs",
                    _ => "runs",
                };
                let before = format!("{verb} {} at", mac.as_deref().unwrap_or("a macro"));
                ("schedule", before, args.arg("earliesttime", 0), "", none)
            }
            ("wait", 2) => ("wait", "waits until".into(), args.arg("time", 0), "", none),
            ("sleep", 0) => {
                let time = args.arg("dwmilliseconds", 0);
                ("wait", "waits".into(), time, " milliseconds", none)
            }
            ("kill", 0) => {
                let file = args.arg("pathname", 0);
                ("file", "deletes the file".into(), file, "", none)
            }
            ("mkdir", 0) => {
                let folder = args.arg("path", 0);
                ("file", "creates the folder".into(), folder, "", none)
            }
            ("rmdir", 0) => {
                let folder = args.arg("path", 0);
                ("file", "deletes the folder".into(), folder, "", none)
            }
            ("filecopy", 0) => {
                let (from, to) = (args.arg("source", 0), args.arg("destination", 1));
                ("file", "copies the file".into(), from, "", to)
            }
            ("name", 0) => {
                let Some(at) = args.position("as") else {
                    return false;
                };
                let (from, to) = (&args[..at], &args[at + 1..]);
                ("file", "renames the file".into(), from, "", to)
            }
            _ => return false,
        };
        if value.is_empty() {
            return false;
        }
        let what = match name {
            "mkdir" | "rmdir" => Built::Folder,
            "name" => Built::Either,
            _ if action == "file" => Built::File,
            _ => Built::Words,
        };
        let mut uses = vec![];
        let mut known = true;
        let mut part = |value: &Words| {
            if let Some(last) = what.last()
                && let Some(path) = self.state.places.path_text(value)
            {
                return folders::path(&path, last).into_owned();
            }
            let told = self.built(what, value);
            known &= told.is_some();
            let (text, more) = told.unwrap_or_else(|| (NO_WORDS.to_owned(), vec![]));
            uses.extend(more);
            text
        };
        let mut text = format!("{before} {}{after}", part(value));
        if text.ends_with(NO_WORDS) && action == "file" {
            // `deletes a file`
            text = before.replace(" the ", " a ");
        }
        if !target.is_empty() {
            text.push_str(&format!(" to {}", part(target)));
        }
        self.covers(known, args);
        if !known {
            self.proc.untold.insert(self.number);
        }
        self.tell(action, text, uses);
        true
    }
}
