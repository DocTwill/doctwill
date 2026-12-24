//! Convert facts into independently citable passages. A caller can quote
//! its callee's own actions once, never its callee's expanded passage.
use super::{
    analysis::{Procedure, Step},
    places::{CELL, Context, nearer, on_sheet},
};
use crate::folders;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

/// What Excel hands to an event, by the name of its procedure.
fn target(p: &Procedure) -> Option<&'static str> {
    let name = p.name.to_lowercase();
    Some(match name.split_once('_')?.1 {
        "change" | "sheetchange" => "the cells that changed",
        "selectionchange" | "sheetselectionchange" => "the cells that were selected",
        "beforedoubleclick" | "sheetbeforedoubleclick" => "the cells that were double-clicked",
        "beforerightclick" | "sheetbeforerightclick" => "the cells that were right-clicked",
        _ => return None,
    })
}

/// Which steps the description has. A value that no told step uses says nothing, and neither does
/// a condition around steps that are left out. Other procedures see a variable that they share, and
/// what a caller gets back.
fn shown(p: &Procedure, linked: bool) -> Vec<bool> {
    let steps = &p.steps;
    let seen = |name: &String| {
        let back = |(got, changes): &(String, bool)| *changes && got.to_lowercase() == *name;
        let shared = p.shares.iter().any(|(key, _)| key == name);
        shared || p.gets.iter().any(back) || linked && name == CELL
    };
    let mut parents = Vec::with_capacity(steps.len());
    // The condition before this one, when this one only holds where that does not.
    let mut before = vec![None; steps.len()];
    let mut open: Vec<usize> = vec![];
    let mut setters: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut last: HashMap<(Option<usize>, usize), usize> = HashMap::new();
    for (i, step) in steps.iter().enumerate() {
        open.truncate(step.depth);
        let parent = open.last().copied();
        parents.push(parent);
        if step.opens() {
            if step.text.starts_with("otherwise") {
                before[i] = last.get(&(parent, step.depth)).copied();
            }
            last.insert((parent, step.depth), i);
            open.push(i);
        }
        if let Some(name) = &step.sets {
            setters.entry(name).or_default().push(i);
        }
    }
    let mut shown = vec![false; steps.len()];
    let mut work: Vec<usize> = (0..steps.len())
        .filter(|&i| !steps[i].covered && !steps[i].opens())
        .filter(|&i| steps[i].sets.as_ref().is_none_or(seen))
        .collect();
    while let Some(i) = work.pop() {
        if std::mem::replace(&mut shown[i], true) {
            continue;
        }
        work.extend(parents[i]);
        work.extend(before[i]);
        for name in &steps[i].uses {
            work.extend(setters.remove(name.as_str()).into_iter().flatten());
        }
    }
    shown
}

/// `a, b and c`.
fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [all @ .., last] => format!("{} and {last}", all.join(", ")),
    }
}

/// What a procedure gets and shares, as far as its steps name it.
fn gets(p: &Procedure, named: &HashSet<&str>) -> String {
    let mut text = String::new();
    let used = p
        .gets
        .iter()
        .filter(|(name, _)| named.contains(name.to_lowercase().as_str()));
    let used: Vec<_> = used.collect();
    if let [(name, _), ..] = used[..]
        && name.eq_ignore_ascii_case("target")
        && let Some(what) = target(p)
    {
        return format!("\n{name} stands for {what}");
    }
    let names: Vec<_> = used.iter().map(|(name, _)| name.as_str()).collect();
    if !names.is_empty() {
        let _ = write!(text, "\nGets {}", list(&names));
        let changes = used.iter().filter(|(_, changes)| *changes);
        let changes: Vec<_> = changes.map(|(name, _)| name.as_str()).collect();
        if !changes.is_empty() {
            let _ = write!(text, ", and changes {} for its caller", list(&changes));
        }
    }
    let shares: Vec<_> = p.shares.iter().map(|(_, name)| name.as_str()).collect();
    if !shares.is_empty() {
        let _ = write!(text, "\nShares {} with other procedures", list(&shares));
    }
    text
}

fn event(p: &Procedure, context: &Context) -> Option<String> {
    let owner = p.module.to_lowercase();
    let name = p.name.to_lowercase();
    if context.forms.contains(&owner) && !p.standard {
        let form = match context.form_titles.get(&owner) {
            Some(title) if !title.eq_ignore_ascii_case(&p.module) => {
                format!("“{title}” ({})", p.module)
            }
            _ => p.module.clone(),
        };
        if let Some(rest) = name.strip_prefix("userform_") {
            let when = match rest {
                "initialize" => format!("when form {form} initializes"),
                "activate" => format!("when form {form} becomes active"),
                "deactivate" => format!("when form {form} loses focus"),
                "queryclose" => format!("before form {form} closes"),
                "terminate" => format!("when form {form} closes"),
                "resize" => format!("when form {form} is resized"),
                "click" => format!("when you click form {form}"),
                _ => return None,
            };
            return Some(when);
        }
        let suffixes: &[(&str, &str)] = &[
            ("_click", "when you click {ctrl} on form {form}"),
            ("_dblclick", "when you double-click {ctrl} on form {form}"),
            ("_change", "when {ctrl} changes on form {form}"),
            ("_afterupdate", "after {ctrl} is updated on form {form}"),
            ("_beforeupdate", "before {ctrl} is updated on form {form}"),
            ("_enter", "when you enter {ctrl} on form {form}"),
            ("_exit", "when you leave {ctrl} on form {form}"),
            ("_keydown", "when a key is pressed in {ctrl} on form {form}"),
            (
                "_keypress",
                "when a key is pressed in {ctrl} on form {form}",
            ),
            ("_keyup", "when a key is pressed in {ctrl} on form {form}"),
            ("_spinup", "when you spin {ctrl} up on form {form}"),
            ("_spindown", "when you spin {ctrl} down on form {form}"),
        ];
        for &(suffix, pattern) in suffixes {
            if name.ends_with(suffix)
                && let Some(ctrl) = p
                    .name
                    .len()
                    .checked_sub(suffix.len())
                    .and_then(|end| p.name.get(..end))
                    .filter(|ctrl| !ctrl.is_empty())
            {
                let ctrl_label = match context
                    .form_captions
                    .get(&(owner.clone(), ctrl.to_lowercase()))
                {
                    Some(cap) if !cap.eq_ignore_ascii_case(ctrl) => format!("“{cap}” ({ctrl})"),
                    _ => ctrl.to_owned(),
                };
                return Some(
                    pattern
                        .replace("{ctrl}", &ctrl_label)
                        .replace("{form}", &form),
                );
            }
        }
    }
    let when = if owner == context.workbook && !p.standard {
        match name.as_str() {
            "workbook_open" => "when the workbook opens",
            "workbook_beforeclose" => "before the workbook closes",
            "workbook_beforesave" => "before the workbook is saved",
            "workbook_aftersave" => "after the workbook is saved",
            "workbook_beforeprint" => "before the workbook is printed",
            "workbook_activate" => "when the workbook becomes active",
            "workbook_deactivate" => "when the workbook loses focus",
            "workbook_windowactivate" => "when a workbook window becomes active",
            "workbook_windowdeactivate" => "when a workbook window loses focus",
            "workbook_sheetchange" => "when cells change on a worksheet",
            "workbook_sheetselectionchange" => "when the selection changes on a worksheet",
            "workbook_sheetbeforedoubleclick" => "when you double-click on a worksheet",
            "workbook_sheetbeforerightclick" => "when you right-click on a worksheet",
            "workbook_sheetcalculate" => "after Excel recalculates a worksheet",
            "workbook_sheetactivate" => "when a sheet becomes active",
            "workbook_sheetdeactivate" => "when you leave a worksheet",
            "workbook_sheetfollowhyperlink" => "when you follow a hyperlink on a worksheet",
            "workbook_sheetpivottableupdate" => "after a pivot table updates on a worksheet",
            "workbook_sheettableupdate" => "after a table updates on a worksheet",
            "workbook_sheetbeforedelete" => "before a worksheet is deleted",
            "workbook_newsheet" => "when a sheet is created",
            "workbook_newchart" => "when a chart is created",
            "workbook_modelchange" => "when the data model changes",
            "workbook_pivottableopenconnection" => "after a pivot table opens its connection",
            "workbook_pivottablecloseconnection" => "after a pivot table closes its connection",
            _ => return None,
        }
    } else if let Some(sheet) = context.owners.get(&owner).filter(|_| !p.standard) {
        let when = match name.as_str() {
            "worksheet_activate" => "when you switch to",
            "worksheet_deactivate" => "when you leave",
            "worksheet_change" => "when cells change on",
            "worksheet_selectionchange" => "when the selection changes on",
            "worksheet_pivottableupdate" => "after a pivot table updates on",
            "worksheet_pivottableaftervaluechange" => "after a pivot table value changes on",
            "worksheet_pivottablechangesync" => "after a pivot table changes on",
            "worksheet_tableupdate" => "after a table updates on",
            "worksheet_beforedoubleclick" => "when you double-click on",
            "worksheet_beforerightclick" => "when you right-click on",
            "worksheet_calculate" => "after Excel recalculates",
            "worksheet_followhyperlink" => "when you follow a hyperlink on",
            _ => {
                if p.triggers.is_empty() && !name.starts_with("worksheet_") {
                    for (suffix, verb) in [
                        ("_click", "when you click"),
                        ("_dblclick", "when you double-click"),
                        ("_change", "when you change"),
                        ("_spinup", "when you click up on"),
                        ("_spindown", "when you click down on"),
                    ] {
                        if name.ends_with(suffix) && p.name.len() > suffix.len() {
                            let ctrl = &p.name[..p.name.len() - suffix.len()];
                            if !ctrl.is_empty() && !ctrl.contains('_') {
                                return Some(format!("{verb} {ctrl} on sheet {sheet}"));
                            }
                        }
                    }
                }
                return None;
            }
        };
        return Some(format!("{when} sheet {sheet}"));
    } else if p.standard {
        match name.as_str() {
            "auto_open" => "when the workbook opens",
            "auto_close" => "when the workbook closes",
            "auto_activate" => "when the workbook becomes active",
            "auto_deactivate" => "when the workbook loses focus",
            _ => return None,
        }
    } else {
        return None;
    };
    Some(when.into())
}

fn words(s: &Step) -> String {
    if s.lead.is_empty() {
        s.text.clone()
    } else {
        format!("{}, {}", s.lead, s.text)
    }
}

fn summary(p: &Procedure, visible: &[bool], cells: Option<usize>) -> String {
    if p.stopped_at.is_some() && p.steps.is_empty() {
        return "The procedure could not be read in full.".into();
    }
    if p.empty {
        return "Contains no executable statements.".into();
    }
    let mut told = HashSet::new();
    let mut included = Vec::new();
    let mut parts = vec![];
    // The condition on the line itself or right around it. All of them would hide the action.
    let when = |i: usize| {
        let s = &p.steps[i];
        // Behind the action, `otherwise` would belong to something before it.
        let behind = |text: &str| match text.strip_prefix("otherwise") {
            Some(rest) => format!("in other cases{}", rest.trim_start_matches(',')),
            None => text.to_owned(),
        };
        if !s.lead.is_empty() {
            return format!("{} {}", s.text, behind(&s.lead));
        }
        let around = p.steps[..i]
            .iter()
            .rev()
            .find(|b| b.opens() && b.depth < s.depth);
        match around.filter(|_| s.depth > 0) {
            Some(block) => format!("{} {}", s.text, behind(&block.text)),
            None if !s.condition.is_empty() => format!("{} {}", s.text, behind(&s.condition)),
            None => s.text.clone(),
        }
    };
    // All that a function can give belongs together.
    const BACK: &str = "sets the return value to ";
    let mut back: Vec<_> = (0..p.steps.len())
        .filter(|&i| p.steps[i].text.starts_with(BACK))
        .collect();
    let more = back.len() > 3;
    back.truncate(3);
    for (i, s) in p.steps.iter().enumerate() {
        if back.len() > 1 && back[0] == i && told.insert(s.action) {
            let one = |&i: &usize| when(i)[BACK.len()..].to_owned();
            let mut all: Vec<_> = back.iter().map(one).collect();
            if more {
                all.push("another value".into());
            }
            included.extend_from_slice(&back);
            parts.push(format!("{BACK}{}", all.join(", or to ")));
            if parts.len() == 3 {
                break;
            }
            continue;
        }
        if !matches!(
            s.action,
            "read"
                | "activate"
                | "toggle_filter"
                | "exit"
                | "set"
                | "flow"
                | "if"
                | "loop"
                | "format"
                | "member"
                | "wait"
        ) && told.insert(s.action)
        {
            included.push(i);
            parts.push(when(i));
            if parts.len() == 3 {
                break;
            }
        }
    }
    // Things without words of their own say it where there is nothing else.
    if parts.is_empty() {
        let things = (0..p.steps.len()).filter(|&i| p.steps[i].action == "member");
        for i in things.take(3) {
            included.push(i);
            parts.push(when(i));
        }
    }
    if parts.is_empty()
        && let Some(i) = p.steps.iter().position(|s| !s.opens() && !s.covered)
    {
        included.push(i);
        parts.push(when(i));
    }
    if parts.is_empty() {
        return "No action could be determined.".into();
    }
    // A condition or a loop qualifies the action, and a covered step is already
    // part of another one. Count only actions that the full description shows.
    let mut text = format!("This procedure {}.", parts.join(", then "));
    let mut writes = 0;
    let mut other = 0;
    for (i, step) in p.steps.iter().enumerate() {
        if visible[i] && !step.opens() && !included.contains(&i) {
            if step.action == "write" {
                writes += 1;
            } else {
                other += 1;
            }
        }
    }
    let plural = |n| if n == 1 { "" } else { "s" };
    let (more, others) = (plural(writes), plural(other));
    // One sentence, so that no count reads as a correction of the one before.
    let _ = match (cells == Some(writes + 1), writes, other) {
        (_, 0, 0) => Ok(()),
        (_, 0, _) => write!(text, " It has {other} more step{others}."),
        (true, _, 0) => write!(text, " It also writes to {writes} more cell{more}."),
        (true, ..) => write!(
            text,
            " It also writes to {writes} more cell{more} and has {other} other step{others}."
        ),
        (false, _, 0) => write!(text, " It has {writes} more write step{more}."),
        (false, ..) => write!(
            text,
            " It has {writes} more write step{more} and {other} other step{others}."
        ),
    };
    text
}

pub(super) fn describe(
    procedures: &mut [Procedure],
    context: &Context,
    limit: usize,
) -> Option<()> {
    let mut room = limit.min(super::MAX_PART);
    let bindings: Vec<_> = procedures
        .iter()
        .flat_map(|p| {
            p.steps.iter().filter_map(|s| {
                s.binding
                    .as_ref()
                    .map(|(i, what)| (*i, format!("from {what} if assigned by {}", p.id())))
            })
        })
        .collect();
    for (target, trigger) in bindings {
        room = room.checked_sub(trigger.len())?;
        procedures[target].triggers.push(trigger);
    }
    for index in 0..procedures.len() {
        let p = &mut procedures[index];
        for step in &mut p.steps {
            // The words leave the folders of a path out where it is known as one. This is for all
            // the other texts.
            for text in [&mut step.text, &mut step.lead, &mut step.condition] {
                folders::clear(text);
            }
            if step.uses.iter().any(|name| name == CELL) {
                for text in [&mut step.text, &mut step.lead, &mut step.condition] {
                    *text = nearer(text);
                }
            }
        }
        if let [sheet] = &p.sheets[..] {
            for step in p.steps.iter_mut().filter(|step| step.active) {
                for text in [&mut step.text, &mut step.lead, &mut step.condition] {
                    *text = on_sheet(text, sheet);
                }
            }
        }
        if let Some(event) = event(p, context) {
            p.triggers.push(event);
        }
        if p.entry && p.triggers.is_empty() {
            p.triggers.push("from Excel’s Macros dialog".into())
        }
        p.triggers.iter_mut().for_each(folders::clear);
        p.entry |= !p.triggers.is_empty();
        let id = p.id();
        let calls: Vec<_> = p.steps.iter().filter_map(|s| s.target).collect();
        for target in calls {
            room = room.checked_sub(id.len())?;
            procedures[target].callers.insert(id.clone());
        }
    }
    // Procedures that call each other and go on from the cell that the other one selected.
    let goes = |p: &Procedure| {
        p.steps
            .iter()
            .any(|s| s.uses.iter().any(|name| name == CELL))
    };
    let sets = |p: &Procedure| p.steps.iter().any(|s| s.sets.as_deref() == Some(CELL));
    let moving: Vec<_> = procedures.iter().map(|p| (goes(p), sets(p))).collect();
    let mut linked = vec![false; procedures.len()];
    for (index, p) in procedures.iter().enumerate() {
        let called = p.steps.iter().filter_map(|step| step.target);
        for other in called.filter(|&other| other != index) {
            let (a, b) = (moving[index], moving[other]);
            if a.0 && b.1 || a.1 && b.0 {
                linked[index] = true;
                linked[other] = true;
            }
        }
    }
    // A button can call a helper through a procedure whose only action is that
    // call. Its overview needs the same scope as the helper, without expanding a
    // call chain recursively.
    let visible: Vec<_> = procedures
        .iter()
        .zip(&linked)
        .map(|(procedure, &link)| shown(procedure, link))
        .collect();
    let effects: Vec<_> = procedures
        .iter()
        .zip(&visible)
        .map(|(procedure, listed)| {
            let mut writes = 0;
            let mut other = 0;
            for (step, &show) in procedure.steps.iter().zip(listed) {
                if show && !step.opens() {
                    if step.action == "write" {
                        writes += 1;
                    } else {
                        other += 1;
                    }
                }
            }
            (procedure.written_cells(), writes, other)
        })
        .collect();
    for (index, p) in procedures.iter_mut().enumerate() {
        p.summary = summary(p, &visible[index], effects[index].0);
        if let [call] = &p.steps[..]
            && call.action == "call"
            && !call.guarded()
            && let Some(target) = call.target.filter(|&id| id != index)
        {
            let (cells, writes, other) = effects[target];
            if writes + other <= 1 {
                continue;
            }
            let plural = |n| if n == 1 { "" } else { "s" };
            let (more, others) = (plural(writes), plural(other));
            let what = match (cells == Some(writes), writes, other) {
                (_, 0, _) => format!("has {other} step{others}"),
                (true, _, 0) => format!("writes to {writes} cells"),
                (true, ..) => {
                    format!("writes to {writes} cells and has {other} other step{others}")
                }
                (false, _, 0) => format!("has {writes} write step{more}"),
                (false, ..) => {
                    format!("has {writes} write step{more} and {other} other step{others}")
                }
            };
            let _ = write!(p.summary, " The called procedure {what}.");
        }
    }
    for (index, shown) in visible.into_iter().enumerate() {
        let p = &procedures[index];
        let mut text = format!("Macro {} · {}", p.cite(), p.kind);
        if !p.triggers.is_empty() {
            let _ = write!(text, "\nStarts {}", p.triggers.join(" or "));
        }
        if !p.callers.is_empty() {
            let _ = write!(
                text,
                "\nCalled by {}",
                p.callers.iter().cloned().collect::<Vec<_>>().join(", ")
            );
        }
        let named: HashSet<_> = p
            .steps
            .iter()
            .zip(&shown)
            .filter(|(_, shown)| **shown)
            .flat_map(|(step, _)| step.uses.iter().chain(&step.sets).map(String::as_str))
            .collect();
        text.push_str(&gets(p, &named));
        if !shown.contains(&true) {
            let _ = write!(text, "\n{}", p.summary);
        }
        if p.steps
            .iter()
            .zip(&shown)
            .any(|(step, shown)| step.active && *shown)
        {
            text.push_str("\nCells without a sheet belong to the active one");
            if let [sheet] = &p.sheets[..] {
                let _ = write!(text, ", which is {sheet} after a click there");
            }
        }
        let compares = |step: &Step| step.opens() || !step.lead.is_empty();
        if p.same_case
            && p.steps
                .iter()
                .zip(&shown)
                .any(|(step, shown)| *shown && compares(step))
        {
            text.push_str("\nCapitals and small letters are the same in its comparisons");
        }
        let mut expanded = HashSet::new();
        // What a called procedure does stands behind the step that names it.
        let mut helpers: Vec<usize> = vec![];
        let told = shown.clone();
        for (i, (step, shown)) in p.steps.iter().zip(shown).enumerate() {
            let deep = "  ".repeat(step.depth);
            if shown {
                let end = if step.opens() { ":" } else { "" };
                let _ = write!(text, "\n{deep}• {} (line {}){end}", words(step), step.line);
            }
            if p.entry
                && let Some(target) = step.target
                && target != index
                && expanded.insert(target)
            {
                helpers.push(target);
            }
            if shown || p.steps.get(i + 1).is_none_or(|next| next.line != step.line) {
                for target in helpers.drain(..) {
                    let other = &procedures[target];
                    let _ = write!(text, "\n{deep}  {}. {}", other.cite(), other.summary);
                }
            }
            if text.len() > room {
                return None;
            }
        }
        if let Some(line) = p.stopped_at {
            let _ = write!(text, "\nThe rest, from line {line}, could not be read.");
        } else if p.incomplete {
            text.push_str("\nThe procedure ends without a closing declaration.");
        }
        let mut untold = p.untold.clone();
        let steps = p.steps.iter().zip(&told);
        untold.extend(
            steps
                .filter(|(s, told)| s.open && **told)
                .map(|(s, _)| s.line),
        );
        if !untold.is_empty() {
            let lines: Vec<_> = untold.iter().map(usize::to_string).collect();
            if let [line] = lines.as_slice() {
                let _ = write!(
                    text,
                    "\nLine {line} has unresolved actions or runtime values."
                );
            } else {
                let _ = write!(
                    text,
                    "\nLines {} have unresolved actions or runtime values.",
                    lines.join(", ")
                );
            }
        }
        room = room.checked_sub(text.len() + p.summary.len())?;
        let mut keep = told.into_iter();
        let p = &mut procedures[index];
        // Nothing needs the value of a variable that no step names.
        p.steps
            .retain(|step| keep.next().unwrap_or(true) || step.sets.is_none());
        p.description = text;
    }
    Some(())
}
