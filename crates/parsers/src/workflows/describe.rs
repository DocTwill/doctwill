//! Convert facts into independently citable passages. A caller can quote
//! its callee's own actions once, never its callee's expanded passage.
use super::{
    analysis::{Procedure, Step},
    places::Context,
};
use std::{collections::HashSet, fmt::Write};

fn event(p: &Procedure, context: &Context) -> Option<String> {
    let owner = p.module.to_lowercase();
    let name = p.name.to_lowercase();
    if context.forms.contains(&owner) && !p.standard {
        if let Some(control) = name.strip_suffix("_click") {
            return (!control.is_empty()).then_some(format!(
                "when you click {} on form {}",
                p.name.get(..p.name.len().checked_sub(6)?)?,
                p.module
            ));
        }
        if name == "userform_initialize" {
            return Some(format!("when form {} initializes", p.module));
        }
    }
    let when = if owner == context.workbook && !p.standard {
        match name.as_str() {
            "workbook_open" => "when the workbook opens",
            "workbook_beforeclose" => "before the workbook closes",
            "workbook_beforesave" => "before the workbook is saved",
            "workbook_beforeprint" => "before the workbook is printed",
            "workbook_activate" => "when the workbook becomes active",
            "workbook_deactivate" => "when the workbook loses focus",
            "workbook_windowactivate" => "when a workbook window becomes active",
            "workbook_windowdeactivate" => "when a workbook window loses focus",
            "workbook_sheetchange" => "when cells change on a worksheet",
            "workbook_sheetactivate" => "when a sheet becomes active",
            "workbook_newsheet" => "when a sheet is created",
            _ => return None,
        }
    } else if let Some(sheet) = context.owners.get(&owner).filter(|_| !p.standard) {
        let when = match name.as_str() {
            "worksheet_activate" => "when you switch to",
            "worksheet_deactivate" => "when you leave",
            "worksheet_change" => "when cells change on",
            "worksheet_selectionchange" => "when the selection changes on",
            "worksheet_pivottableupdate" => "after a pivot table updates on",
            "worksheet_beforedoubleclick" => "when you double-click on",
            "worksheet_beforerightclick" => "when you right-click on",
            "worksheet_calculate" => "after Excel recalculates",
            "worksheet_followhyperlink" => "when you follow a hyperlink on",
            _ => return None,
        };
        return Some(format!("{when} sheet {sheet}"));
    } else if p.standard {
        match name.as_str() {
            "auto_open" => "when the workbook opens",
            "auto_close" => "when the workbook closes",
            _ => return None,
        }
    } else {
        return None;
    };
    Some(when.into())
}

fn words(s: &Step) -> String {
    if s.condition.is_empty() {
        s.text.clone()
    } else {
        format!("{}, {}", s.condition, s.text)
    }
}

fn summary(p: &Procedure) -> String {
    if p.stopped_at.is_some() && p.steps.is_empty() {
        return "The procedure could not be read in full.".into();
    }
    if p.empty {
        return "Contains no executable statements.".into();
    }
    let mut shown = HashSet::new();
    let mut parts = vec![];
    for s in &p.steps {
        if !matches!(s.action, "read" | "activate" | "toggle_filter" | "exit")
            && shown.insert(s.action)
        {
            parts.push(if s.condition.is_empty() {
                s.text.clone()
            } else {
                format!("{} {}", s.text, s.condition)
            });
            if parts.len() == 3 {
                break;
            }
        }
    }
    if parts.is_empty()
        && let Some(s) = p.steps.first()
    {
        parts.push(words(s))
    }
    if parts.is_empty() {
        return "No action could be determined.".into();
    }
    format!("This procedure {}.", parts.join(", then "))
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
        if let Some(event) = event(p, context) {
            p.triggers.push(event);
        }
        if p.entry && p.triggers.is_empty() {
            p.triggers.push("from Excel’s Macros dialog".into())
        }
        p.entry |= !p.triggers.is_empty();
        p.summary = summary(p);
        let id = p.id();
        let calls: Vec<_> = p.steps.iter().filter_map(|s| s.target).collect();
        for target in calls {
            room = room.checked_sub(id.len())?;
            procedures[target].callers.insert(id.clone());
        }
    }
    for index in 0..procedures.len() {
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
        if p.steps.is_empty() {
            let _ = write!(text, "\n{}", p.summary);
        }
        let mut expanded = HashSet::new();
        for step in &p.steps {
            let _ = write!(text, "\n• {} (line {})", words(step), step.line);
            if p.entry
                && let Some(target) = step.target
                && target != index
                && expanded.insert(target)
            {
                let other = &procedures[target];
                let _ = write!(text, "\n  {}. {}", other.cite(), other.summary);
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
        if !p.dynamic_lines.is_empty() {
            let lines: Vec<_> = p.dynamic_lines.iter().map(usize::to_string).collect();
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
        procedures[index].description = text;
    }
    Some(())
}
