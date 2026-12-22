//! The headings that the tags of a page name. A file of DocTwill.
use crate::layout::TextSpan;
use crate::structure::{McidScope, OrderedContent};
use std::collections::HashMap;

/// The marked content of a page that stands in a heading of the structure tree, with its level.
#[derive(Debug, Default)]
pub struct HeadingMarks {
    page: u32,
    levels: HashMap<(McidScope, u32), u8>,
}

impl HeadingMarks {
    pub(crate) fn new(page: u32, content: &[OrderedContent]) -> Self {
        let levels = (content.iter())
            .filter_map(|item| {
                let scope = item.mcid_scope.clone();
                let scope = scope.unwrap_or(McidScope::Page(item.page));
                Some(((scope, item.mcid?), item.heading_level?))
            })
            .collect();
        Self { page, levels }
    }

    /// The level of a text, if the tags put all of its runs into headings of one level.
    pub fn level<'a>(&self, runs: impl IntoIterator<Item = &'a TextSpan>) -> Option<u8> {
        if self.levels.is_empty() {
            return None;
        }
        let level = |run: &TextSpan| {
            let scope = run.mcid_scope.clone();
            let scope = scope.unwrap_or(McidScope::Page(self.page));
            self.levels.get(&(scope, run.mcid?)).copied()
        };
        let mut runs = (runs.into_iter()).filter(|run| !run.text.trim().is_empty());
        let first = level(runs.next()?)?;
        runs.all(|run| level(run) == Some(first)).then_some(first)
    }
}
