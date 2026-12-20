//! Read the declaration subset of TMDL used by Desktop. Only direct
//! children of a declaration own properties. Nested annotations, roles
//! and KPI expressions cannot become table or measure declarations.
use super::*;
use serde_json::json;

#[derive(Default)]
pub(super) struct Model {
    tables: Vec<Value>,
    expressions: Vec<Value>,
    relationships: Vec<Value>,
    roles: usize,
    label: Option<String>,
    lines: usize,
    omitted: bool,
}

struct Line<'a> {
    indent: usize,
    text: &'a str,
    description: String,
}

// Each call consumes the entire declaration before the caller asks for
// the next one. Inspect flags even when they follow the expression.
fn declarations<'a>(lines: &'a [Line<'a>]) -> impl Iterator<Item = (&'a Line<'a>, &'a [Line<'a>])> {
    let mut rest = lines;
    std::iter::from_fn(move || {
        let (head, tail) = rest.split_first()?;
        let size = tail.iter().take_while(|l| l.indent > head.indent).count();
        let (body, after) = tail.split_at(size);
        rest = after;
        Some((head, body))
    })
}

fn split_name(s: &str, separator: char) -> (&str, &str) {
    let mut quoted = false;
    for (index, ch) in s.char_indices() {
        if ch == '\'' {
            quoted = !quoted;
        }
        if ch == separator && !quoted {
            return (s[..index].trim(), s[index + 1..].trim());
        }
    }
    (s.trim(), "")
}

fn name(s: &str) -> String {
    if let Some(inner) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        inner.replace("''", "'")
    } else {
        s.to_owned()
    }
}

fn prop<'a>(lines: &'a [Line<'a>], key: &str) -> Option<&'a str> {
    declarations(lines).find_map(|(l, _)| {
        let (k, s) = split_name(l.text, ':');
        k.eq_ignore_ascii_case(key).then_some(s)
    })
}

fn concealed(lines: &[Line<'_>]) -> bool {
    ["isHidden", "isPrivate"]
        .iter()
        .any(|k| prop(lines, k).is_some_and(|s| !s.eq_ignore_ascii_case("false")))
}

fn formula(first: &str, body: &[Line<'_>]) -> Option<String> {
    let fenced = first == "```";
    if !first.is_empty() && !fenced {
        return Some(first.to_string());
    }
    let start = body.first()?.indent;
    let mut rows = Vec::new();
    for l in body {
        if fenced && l.text == "```" {
            return Some(rows.join("\n"));
        }
        if l.indent < start {
            break;
        }
        if !fenced
            && l.indent == start
            && (l.text.contains(':')
                && [
                    "formatString",
                    "displayFolder",
                    "lineageTag",
                    "dataType",
                    "description",
                ]
                .iter()
                .any(|k| l.text.starts_with(k))
                || l.text == "isHidden"
                || l.text.starts_with("annotation "))
        {
            break;
        }
        // Preserve relative indentation while avoiding expansion from
        // tab stops or from an untrusted indentation declaration.
        rows.push(format!("{}{}", " ".repeat(l.indent - start), l.text));
    }
    (!fenced && !rows.is_empty()).then(|| rows.join("\n"))
}

impl Model {
    pub(super) fn add(&mut self, raw: &str) -> Result<()> {
        let mut lines = Vec::new();
        let mut description = String::new();
        let mut level = 0;
        for row in raw.lines() {
            let text = row.trim();
            let indent = row.len() - row.trim_start().len();
            if indent != level || text.is_empty() {
                description.clear();
            }
            if text.is_empty() {
                continue;
            }
            if let Some(line) = text.strip_prefix("///") {
                level = indent;
                description.push_str(line.trim());
                description.push('\n');
                continue;
            }
            self.lines += 1;
            if self.lines > 250_000 {
                return Err(Error::Limit("powerbi_tmdl_lines", 250_000));
            }
            if let Some(id) = text
                .strip_prefix("sensitivityLabel:")
                .filter(|id| id.len() <= 1024)
            {
                self.label = Some(id.trim().to_owned());
            }
            lines.push(Line {
                indent,
                text,
                description: std::mem::take(&mut description),
            });
        }
        for (head, body) in declarations(&lines) {
            if head.indent != 0 {
                self.omitted = true;
                continue;
            }
            let Some((kind, rest)) = head.text.split_once(char::is_whitespace) else {
                continue;
            };
            let (id, first) = split_name(rest, '=');
            match kind {
                "table" => self.table(id, &head.description, body),
                "relationship" => {
                    let (from, fc) = split_name(prop(body, "fromColumn").unwrap_or(""), '.');
                    let (to, tc) = split_name(prop(body, "toColumn").unwrap_or(""), '.');
                    if fc.is_empty() || tc.is_empty() {
                        self.omitted = true;
                        continue;
                    }
                    self.relationships.push(json!({
                        "fromTable": name(from), "fromColumn": name(fc),
                        "toTable": name(to), "toColumn": name(tc),
                        "isActive": prop(body, "isActive") != Some("false"),
                        "crossFilteringBehavior": prop(body, "crossFilteringBehavior"),
                        "isHidden": concealed(body),
                    }));
                }
                "expression" => self.expressions.push(json!({
                    "name": name(id), "kind": "m",
                    "expression": formula(first, body), "isHidden": concealed(body),
                })),
                "role" => self.roles += 1,
                "dataSource" => self.omitted = true,
                _ => (),
            }
        }
        Ok(())
    }

    fn table(&mut self, id: &str, description: &str, body: &[Line<'_>]) {
        let mut columns = Vec::new();
        let mut measures = Vec::new();
        let mut partitions = Vec::new();
        let hidden = concealed(body);
        if !hidden {
            for (item, children) in declarations(body) {
                let Some((kind, rest)) = item.text.split_once(char::is_whitespace) else {
                    continue;
                };
                let (id, first) = split_name(rest, '=');
                match kind {
                    "column" | "measure" => {
                        let mut field = json!({
                            "name": name(id), "isHidden": concealed(children),
                            "description": item.description,
                            "dataType": prop(children, "dataType"),
                            "formatString": prop(children, "formatString"),
                        });
                        if kind == "measure" || !first.is_empty() || rest.ends_with('=') {
                            field["expression"] = formula(first, children).into();
                        }
                        if kind == "measure" {
                            measures.push(field);
                        } else {
                            columns.push(field);
                        }
                    }
                    "partition" => {
                        let source = declarations(children).find_map(|(l, inner)| {
                            let (k, body) = split_name(l.text, '=');
                            (k == "source").then(|| formula(body, inner)).flatten()
                        });
                        partitions.push(
                            json!({"name":name(id),"source":{"type":first,"expression":source}}),
                        );
                    }
                    "calculationGroup" | "calculationItem" => self.omitted = true,
                    _ => (),
                }
            }
        }
        self.tables.push(json!({
            "name": name(id), "description": description, "isHidden": hidden, "columns": columns,
            "measures": measures, "partitions": partitions,
        }));
    }

    pub(super) fn render(self, out: &mut Builder) -> Result<()> {
        if self.omitted
            || self.tables.is_empty()
                && self.expressions.is_empty()
                && self.relationships.is_empty()
        {
            incomplete(
                out,
                "Some TMDL definitions were unavailable or outside the supported subset.",
            );
        }
        if let Some(id) = self.label {
            out.field("sensitivity_label", id);
        }
        left_out(out, "roles", self.roles);
        model::read(
            out,
            &json!({"model": {
                "tables": self.tables, "expressions": self.expressions,
                "relationships": self.relationships,
            }}),
        )
    }
}
