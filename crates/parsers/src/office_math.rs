//! Structural plain-text formatting of Office Math Markup Language (OMML,
//! ECMA-376 §22.1.2) so equations keep their operators, delimiters, scripts,
//! radicals, n-ary symbols and matrix boundaries instead of gluing `<m:t>` runs.
use super::package;
use crate::tree::Node;

const OMML: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const STRICT_OMML: &str = "http://purl.oclc.org/ooxml/officeDocument/math";
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT_WORD: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const MAX_DEPTH: usize = 64;

pub(super) fn is_math(node: Node<'_, '_>) -> bool {
    matches!(node.tag_name().namespace(), Some(OMML | STRICT_OMML))
}

fn is_word(node: Node<'_, '_>) -> bool {
    matches!(node.tag_name().namespace(), Some(WORD | STRICT_WORD))
}

fn math_child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|n| is_math(*n) && n.has_tag_name(name))
}

fn prop_val<'a, 'input>(pr: Option<Node<'a, 'input>>, child: &str) -> Option<&'a str> {
    let el = math_child(pr?, child)?;
    package::attribute(el, "val")
}

fn is_on(val: Option<&str>) -> bool {
    match val {
        None => true,
        Some(v) => !matches!(v.trim(), "0" | "off" | "false" | "FALSE"),
    }
}

fn is_explicit_off(val: Option<&str>) -> bool {
    matches!(val.map(str::trim), Some("0" | "off" | "false" | "FALSE"))
}

fn needs_parens(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_whitespace() || matches!(c, '+' | '-' | '−' | '=' | '/' | '*' | ',' | ';'))
}

/// Format an `<m:oMath>` or `<m:oMathPara>` element as readable math text,
/// skipping hidden runs (`hidden(run) == true`) and deleted tracked changes.
pub(super) fn format(node: Node<'_, '_>, hidden: &impl Fn(Node<'_, '_>) -> bool) -> String {
    let mut out = String::new();
    render(node, hidden, 0, &mut out);
    out
}

fn sub(node: Node<'_, '_>, hidden: &impl Fn(Node<'_, '_>) -> bool, depth: usize) -> String {
    let mut buf = String::new();
    render(node, hidden, depth, &mut buf);
    buf
}

fn render_children(
    node: Node<'_, '_>,
    hidden: &impl Fn(Node<'_, '_>) -> bool,
    depth: usize,
    out: &mut String,
) {
    for child in node.children().filter(Node::is_element) {
        render(child, hidden, depth + 1, out);
    }
}

fn render(
    node: Node<'_, '_>,
    hidden: &impl Fn(Node<'_, '_>) -> bool,
    depth: usize,
    out: &mut String,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let name = node.tag_name().name();
    if is_word(node) {
        match name {
            "del" | "moveFrom" | "rPr" | "pPr" => {}
            "r" => {
                if !hidden(node) {
                    render_run(node, out);
                }
            }
            "ins" | "moveTo" | "hyperlink" | "sdt" | "sdtContent" | "smartTag" | "dir" | "bdo" => {
                render_children(node, hidden, depth, out);
            }
            _ => {}
        }
        return;
    }
    if !is_math(node) {
        return;
    }
    match name {
        "oMathPara" => {
            let mut first = true;
            for child in node.children().filter(Node::is_element) {
                if !is_math(child) || child.tag_name().name().ends_with("Pr") {
                    continue;
                }
                let piece = sub(child, hidden, depth + 1);
                if piece.is_empty() {
                    continue;
                }
                if !first {
                    out.push('\n');
                }
                out.push_str(&piece);
                first = false;
            }
        }
        "oMath" | "e" | "num" | "den" | "sub" | "sup" | "deg" | "lim" | "fName" => {
            render_children(node, hidden, depth, out);
        }
        "r" => {
            if !hidden(node) {
                render_run(node, out);
            }
        }
        "f" => {
            let pr = math_child(node, "fPr");
            let num = math_child(node, "num")
                .map(|n| sub(n, hidden, depth + 1))
                .unwrap_or_default();
            let den = math_child(node, "den")
                .map(|n| sub(n, hidden, depth + 1))
                .unwrap_or_default();
            if prop_val(pr, "type") == Some("noBar") {
                out.push('(');
                out.push_str(num.trim());
                out.push_str(", ");
                out.push_str(den.trim());
                out.push(')');
            } else {
                let n = num.trim();
                let d = den.trim();
                if needs_parens(n) {
                    out.push('(');
                    out.push_str(n);
                    out.push(')');
                } else {
                    out.push_str(n);
                }
                out.push('/');
                if needs_parens(d) {
                    out.push('(');
                    out.push_str(d);
                    out.push(')');
                } else {
                    out.push_str(d);
                }
            }
        }
        "sSup" => {
            if let Some(e) = math_child(node, "e") {
                render(e, hidden, depth + 1, out);
            }
            if let Some(s) = math_child(node, "sup") {
                let sup = sub(s, hidden, depth + 1);
                if !sup.is_empty() {
                    out.push_str("^{");
                    out.push_str(&sup);
                    out.push('}');
                }
            }
        }
        "sSub" => {
            if let Some(e) = math_child(node, "e") {
                render(e, hidden, depth + 1, out);
            }
            if let Some(s) = math_child(node, "sub") {
                let lower = sub(s, hidden, depth + 1);
                if !lower.is_empty() {
                    out.push_str("_{");
                    out.push_str(&lower);
                    out.push('}');
                }
            }
        }
        "sSubSup" => {
            if let Some(e) = math_child(node, "e") {
                render(e, hidden, depth + 1, out);
            }
            if let Some(s) = math_child(node, "sub") {
                let lower = sub(s, hidden, depth + 1);
                if !lower.is_empty() {
                    out.push_str("_{");
                    out.push_str(&lower);
                    out.push('}');
                }
            }
            if let Some(s) = math_child(node, "sup") {
                let upper = sub(s, hidden, depth + 1);
                if !upper.is_empty() {
                    out.push_str("^{");
                    out.push_str(&upper);
                    out.push('}');
                }
            }
        }
        "sPre" => {
            if let Some(s) = math_child(node, "sub") {
                let lower = sub(s, hidden, depth + 1);
                if !lower.is_empty() {
                    out.push_str("_{");
                    out.push_str(&lower);
                    out.push('}');
                }
            }
            if let Some(s) = math_child(node, "sup") {
                let upper = sub(s, hidden, depth + 1);
                if !upper.is_empty() {
                    out.push_str("^{");
                    out.push_str(&upper);
                    out.push('}');
                }
            }
            if let Some(e) = math_child(node, "e") {
                render(e, hidden, depth + 1, out);
            }
        }
        "limLow" => {
            if let Some(e) = math_child(node, "e") {
                render(e, hidden, depth + 1, out);
            }
            if let Some(l) = math_child(node, "lim") {
                let lim = sub(l, hidden, depth + 1);
                if !lim.is_empty() {
                    out.push_str("_{");
                    out.push_str(&lim);
                    out.push('}');
                }
            }
        }
        "limUpp" => {
            if let Some(e) = math_child(node, "e") {
                render(e, hidden, depth + 1, out);
            }
            if let Some(l) = math_child(node, "lim") {
                let lim = sub(l, hidden, depth + 1);
                if !lim.is_empty() {
                    out.push_str("^{");
                    out.push_str(&lim);
                    out.push('}');
                }
            }
        }
        "rad" => {
            let pr = math_child(node, "radPr");
            let deg_hidden = pr
                .and_then(|p| math_child(p, "degHide"))
                .is_some_and(|el| is_on(package::attribute(el, "val")));
            let deg = if deg_hidden {
                String::new()
            } else {
                math_child(node, "deg")
                    .map(|d| sub(d, hidden, depth + 1))
                    .unwrap_or_default()
            };
            let base = math_child(node, "e")
                .map(|e| sub(e, hidden, depth + 1))
                .unwrap_or_default();
            out.push('√');
            if !deg.trim().is_empty() {
                out.push('[');
                out.push_str(deg.trim());
                out.push_str("] ");
            }
            out.push('(');
            out.push_str(base.trim());
            out.push(')');
        }
        "d" => {
            let pr = math_child(node, "dPr");
            let beg = prop_val(pr, "begChr").unwrap_or("(");
            let sep = prop_val(pr, "sepChr").unwrap_or("|");
            let end = prop_val(pr, "endChr").unwrap_or(")");
            out.push_str(beg);
            let mut first = true;
            for child in node
                .children()
                .filter(|n| is_math(*n) && n.has_tag_name("e"))
            {
                if !first {
                    out.push_str(sep);
                }
                render(child, hidden, depth + 1, out);
                first = false;
            }
            out.push_str(end);
        }
        "nary" => {
            let pr = math_child(node, "naryPr");
            let chr = prop_val(pr, "chr").filter(|s| !s.is_empty()).unwrap_or("∫");
            let sub_hidden = pr
                .and_then(|p| math_child(p, "subHide"))
                .is_some_and(|el| is_on(package::attribute(el, "val")));
            let sup_hidden = pr
                .and_then(|p| math_child(p, "supHide"))
                .is_some_and(|el| is_on(package::attribute(el, "val")));
            out.push_str(chr);
            if !sub_hidden && let Some(s) = math_child(node, "sub") {
                let lower = sub(s, hidden, depth + 1);
                if !lower.is_empty() {
                    out.push_str("_{");
                    out.push_str(&lower);
                    out.push('}');
                }
            }
            if !sup_hidden && let Some(s) = math_child(node, "sup") {
                let upper = sub(s, hidden, depth + 1);
                if !upper.is_empty() {
                    out.push_str("^{");
                    out.push_str(&upper);
                    out.push('}');
                }
            }
            if let Some(e) = math_child(node, "e") {
                let arg = sub(e, hidden, depth + 1);
                if !arg.is_empty() {
                    if !arg.starts_with(char::is_whitespace) {
                        out.push(' ');
                    }
                    out.push_str(&arg);
                }
            }
        }
        "func" => {
            let fname = math_child(node, "fName")
                .map(|n| sub(n, hidden, depth + 1))
                .unwrap_or_default();
            let arg = math_child(node, "e")
                .map(|n| sub(n, hidden, depth + 1))
                .unwrap_or_default();
            out.push_str(&fname);
            if !arg.is_empty() {
                let spaced = !fname.is_empty()
                    && !fname.ends_with(char::is_whitespace)
                    && !arg.starts_with(|c: char| {
                        c.is_whitespace() || matches!(c, '(' | '[' | '{' | '|')
                    });
                if spaced {
                    out.push(' ');
                }
                out.push_str(&arg);
            }
        }
        "m" => {
            let mut first_row = true;
            for row in node
                .children()
                .filter(|n| is_math(*n) && n.has_tag_name("mr"))
            {
                let mut cells = Vec::new();
                for cell in row
                    .children()
                    .filter(|n| is_math(*n) && n.has_tag_name("e"))
                {
                    cells.push(sub(cell, hidden, depth + 1));
                }
                if cells.is_empty() {
                    continue;
                }
                if !first_row {
                    out.push(' ');
                }
                out.push('[');
                out.push_str(&cells.join(" "));
                out.push(']');
                first_row = false;
            }
        }
        "eqArr" => {
            let mut first = true;
            for child in node
                .children()
                .filter(|n| is_math(*n) && n.has_tag_name("e"))
            {
                if !first {
                    out.push('\n');
                }
                render(child, hidden, depth + 1, out);
                first = false;
            }
        }
        "acc" => {
            let pr = math_child(node, "accPr");
            let chr = prop_val(pr, "chr").unwrap_or("\u{0302}");
            let base = math_child(node, "e")
                .map(|n| sub(n, hidden, depth + 1))
                .unwrap_or_default();
            out.push_str(&base);
            if base.chars().count() == 1 && !chr.is_empty() {
                out.push_str(chr);
            }
        }
        "phant" => {
            let pr = math_child(node, "phantPr");
            if is_explicit_off(prop_val(pr, "show")) {
                return;
            }
            if let Some(e) = math_child(node, "e") {
                render(e, hidden, depth + 1, out);
            }
        }
        "bar" | "box" | "borderBox" | "groupChr" => {
            if let Some(e) = math_child(node, "e") {
                render(e, hidden, depth + 1, out);
            }
        }
        other if other.ends_with("Pr") => {}
        _ => render_children(node, hidden, depth, out),
    }
}

fn render_run(run: Node<'_, '_>, out: &mut String) {
    for child in run.children().filter(Node::is_element) {
        let name = child.tag_name().name();
        if is_math(child) && name == "t" {
            out.push_str(child.text().unwrap_or_default());
        } else if is_word(child) {
            match name {
                "t" => out.push_str(child.text().unwrap_or_default()),
                "tab" | "ptab" => out.push('\t'),
                "br" | "cr" => out.push('\n'),
                "noBreakHyphen" => out.push('\u{2011}'),
                _ => {}
            }
        }
    }
}
