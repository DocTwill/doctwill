//! Same-row calculations occasionally continue past an empty spacer column.
//! A gap alone is never enough to associate two tables.
use calamine::DataRef;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct RowInputs {
    row: Option<u32>,
    previous: Option<u32>,
    label: Option<u32>,
    numbers: Vec<u32>,
    pivot: Option<(u32, String)>,
}

#[derive(Default)]
pub(super) struct Links {
    // (first calculation column, row label column) -> number of distinct evidence rows
    votes: BTreeMap<(u32, u32), Vec<u32>>,
    last_label: BTreeMap<u32, u32>,
}

impl Links {
    fn vote(&mut self, col: u32, label: u32, row: u32) {
        let votes = self.votes.entry((col, label)).or_default();
        if votes.last() != Some(&row) {
            votes.push(row);
        }
    }

    pub fn append(&mut self, other: Self) {
        for (key, values) in other.votes {
            self.votes.entry(key).or_default().extend(values);
        }
        for (key, row) in other.last_label {
            self.last_label.insert(key, row);
        }
    }

    pub fn rows(&self, left: u32, right: u32, n: usize) -> Option<&[u32]> {
        let rows = self.votes.get(&(right, left))?;
        if rows.len() < 3 || rows.len() * 2 < n {
            return None;
        }
        // A second label column in the body is evidence of an independent table.
        if self.last_label.get(&right).is_some_and(|&r| r >= rows[0]) {
            return None;
        }
        Some(rows)
    }
}

impl RowInputs {
    pub fn observe(
        &mut self,
        links: &mut Links,
        r: u32,
        c: u32,
        value: &DataRef<'_>,
        formula: Option<&str>,
    ) {
        if self.row != Some(r) {
            self.row = Some(r);
            self.label = None;
            self.previous = None;
            self.pivot = None;
            self.numbers.clear();
        }
        if matches!(value, DataRef::Float(_) | DataRef::Int(_)) {
            if c >= 3
                && self.previous.is_some_and(|prev| prev + 1 < c)
                && let Some(label) = self.label
                && let Some(f) = formula
                && reads_current_row(f, r, &self.numbers)
            {
                links.vote(c, label, r);
            }
            // Multiple measures referencing the same fixed pivot on one row
            // are another positive signal. Never open or evaluate the pivot.
            if let Some(label) = self.label
                && let Some(anchor) = formula.and_then(pivot_anchor)
            {
                if let Some((first, ref id)) = self.pivot {
                    if id == anchor {
                        links.vote(first, label, r);
                        if self.previous.is_some_and(|p| p + 1 < c) {
                            links.vote(c, label, r);
                        }
                    } else {
                        // A new pivot is not evidence for continuing the old
                        // panel even when several columns share the new pivot.
                        self.label = None;
                        self.pivot = None;
                    }
                } else {
                    self.pivot = Some((c, anchor.to_string()));
                }
            }
            self.numbers.push(c);
        } else if matches!(value, DataRef::SharedString(_) | DataRef::String(_))
            && formula.is_none()
        {
            if !self.numbers.is_empty() {
                self.label = None;
                self.numbers.clear();
                self.pivot = None;
            }
            self.label.get_or_insert(c);
            if c >= 3 && self.previous.is_none_or(|p| p + 1 < c) {
                links.last_label.insert(c, r);
            }
        }
        self.previous = Some(c);
    }
}

// Only the two-argument form with a literal field name and a fixed
// sheet-local or workbook-local pivot cell. Exclude links, strings that
// merely mention the function, extra filters and dynamic references.
fn pivot_anchor(expr: &str) -> Option<&str> {
    use std::sync::LazyLock;
    static SIMPLE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r#"(?i)^=?GETPIVOTDATA\(\s*"[^"]+"\s*,\s*((?:('(?:[^'\[\]]|'')+'|[\w.]+)!)?\$[A-Z]{1,3}\$[1-9][0-9]{0,6})\s*\)$"#).unwrap()
    });
    let f = expr.trim_start_matches('=');
    if !f
        .get(..12)
        .is_some_and(|start| start.eq_ignore_ascii_case("GETPIVOTDATA"))
    {
        return None;
    }
    Some(SIMPLE.captures(expr)?.get(1)?.as_str())
}

// Accept a relative A1 operand outside quoted literals. Ignore named ranges,
// remote sheets, structured references and dynamic or multi-cell expressions.
fn reads_current_row(expr: &str, row: u32, numbers: &[u32]) -> bool {
    if numbers.is_empty()
        || expr.len() > 8192
        || !expr.is_ascii()
        || expr.contains(['!', ':', '[', ']', '\''])
    {
        return false;
    }
    let s = expr.to_ascii_uppercase();
    if s.contains("INDIRECT") || s.contains("OFFSET") {
        return false;
    }
    let mut found = false;
    let mut quoted = false;
    for (i, fragment) in s.split('"').enumerate() {
        quoted = i % 2 != 0;
        if quoted {
            continue;
        }
        for term in fragment.split(|c: char| " +-*/^&,;=<>()%\t\n".contains(c)) {
            let cell = term.strip_prefix('$').unwrap_or(term);
            let n = cell.bytes().take_while(u8::is_ascii_uppercase).count();
            if !(1..=3).contains(&n)
                || cell.len() > 10
                || cell[n..].starts_with('0')
                || cell[n..].parse::<u32>().ok() != Some(row + 1)
            {
                continue;
            }
            let col = cell[..n]
                .bytes()
                .fold(0u32, |a, b| a * 26 + u32::from(b - b'A') + 1)
                - 1;
            if numbers.binary_search(&col).is_ok() {
                found = true;
            }
        }
    }
    found && !quoted
}

#[cfg(test)]
mod tests {
    use super::reads_current_row;
    #[test]
    fn only_references_to_occupied_local_positions_count() {
        let items = &[1, 5];
        assert!(reads_current_row("=IF(b15=0,\"0.0\",$F15/B15)", 14, items));
        for formula in [
            "=$B$15",
            "=OTHER!B15",
            "=B16",
            "=C15",
            "=\"B15\"",
            "=INDIRECT(\"B15\")",
            "=SUM(B15:F15)",
            "=OFFSET(F15,1,0)",
            "=Table1[B15]",
            "=A.B15",
            "=B15*\"open",
        ] {
            assert!(!reads_current_row(formula, 14, items), "{formula}");
        }
    }
}
