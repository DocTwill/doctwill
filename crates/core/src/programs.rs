//! Notices about the chosen output, separate from warnings about the read.
//! In particular they must not change a JSON document, its cache or its status.
use crate::Document;
use serde::{Deserialize, Serialize};

/// Counts from the visibility and code readers. Neither source nor names are retained here.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Programs {
    pub macros: usize,
    pub unreadable_vba: bool,
    pub formulas: usize,
    #[serde(default)]
    pub uncounted_formulas: bool,
    pub queries: usize,
    pub measures: usize,
}

impl Programs {
    /// Describe only the parts that the destination does not include.
    pub fn notice(self) -> Option<String> {
        let mut parts = Vec::new();
        let add = |n: usize, one: &str, many: &str| match n {
            0 => None,
            1 => Some(format!("1 {one}")),
            _ => Some(format!("{n} {many}")),
        };
        parts.extend(add(self.macros, "macro", "macros"));
        if self.unreadable_vba {
            parts.push("a VBA project whose macros could not be counted".into());
        }
        if self.uncounted_formulas {
            parts.push("workbook formulas that could not be counted".into());
        }
        match self.formulas {
            0 => (),
            1 => parts.push("a formula in 1 cell".into()),
            n => parts.push(format!("formulas in {n} cells")),
        }
        parts.extend(add(self.queries, "query", "queries"));
        parts.extend(add(self.measures, "measure", "measures"));
        let last = parts.pop()?;
        let what = if parts.is_empty() {
            last
        } else {
            format!("{} and {last}", parts.join(", "))
        };
        Some(format!(
            "This output omits {what}. Use --explain for a short account."
        ))
    }
}

impl Document {
    /// Return a note for this view alone. A requested inventory belongs to
    /// JSON and to the loaded document even when it is absent from their Markdown.
    #[doc(hidden)]
    pub fn program_notice(&self, view: &str) -> Option<String> {
        let mut omitted = self.programs;
        let fields = &self.metadata.fields;
        let inventory = matches!(view, "json" | "agent" | "load");
        if (inventory || view == "xml") && fields.contains_key("formulas") {
            omitted.formulas = 0;
        }
        if inventory && fields.contains_key("workflows") {
            omitted.macros = 0;
            omitted.unreadable_vba = false;
        }
        omitted.notice()
    }
}
