//! Visible Word field instructions that carry display text without a cached
//! result: `EQ` (ECMA-376 §17.16.5.17, including East Asian phonetic ruby
//! guides) and `MACROBUTTON` (ECMA-376 §17.16.5.33).

const MAX_DEPTH: usize = 32;

/// Render the display text of a resultless `EQ` or `MACROBUTTON` field
/// instruction. Returns `None` for any other field or an empty instruction.
/// When `unicode` is false (e.g. a single-byte legacy DOC piece), ASCII
/// fallbacks (`sqrt`, `int`, `sum`, `prod`) are used instead of math symbols.
pub(crate) fn format_visible_field(instr: &str, unicode: bool) -> Option<String> {
    let cleaned = instr.replace('\x01', "");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let end = trimmed
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(trimmed.len());
    let kw = &trimmed[..end];
    let rest = trimmed[end..].trim_start();
    if rest.is_empty() {
        return None;
    }
    if kw.eq_ignore_ascii_case("MACROBUTTON") {
        parse_macrobutton(rest)
    } else if kw.eq_ignore_ascii_case("EQ") {
        let rendered = parse_eq(rest, unicode, 0);
        let rendered = rendered.trim();
        (!rendered.is_empty()).then(|| rendered.to_owned())
    } else {
        None
    }
}

/// Fast negative pre-check on XML / UTF-8 text (DOCX): true only when the
/// text contains a candidate `EQ` or `MACROBUTTON` keyword.
pub(crate) fn has_utf8_keyword(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 3 {
        return false;
    }
    for i in 0..bytes.len() - 1 {
        let b0 = bytes[i];
        if (b0 == b'E' || b0 == b'e')
            && (bytes[i + 1] == b'Q' || bytes[i + 1] == b'q')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes
                .get(i + 2)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'\\')
        {
            return true;
        }
        if (b0 == b'M' || b0 == b'm')
            && bytes
                .get(i..i + 11)
                .is_some_and(|s| s.eq_ignore_ascii_case(b"MACROBUTTON"))
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes.get(i + 11).is_some_and(u8::is_ascii_whitespace)
        {
            return true;
        }
    }
    false
}

/// Fast negative pre-check on binary DOC `WordDocument` bytes: requires at
/// least one field-begin byte `0x13` plus a candidate ASCII or UTF-16LE `EQ`
/// or `MACROBUTTON` keyword.
pub(crate) fn has_doc_keyword(doc: &[u8]) -> bool {
    if memchr::memchr(0x13, doc).is_none() {
        return false;
    }
    if has_utf8_keyword_bytes(doc) {
        return true;
    }
    has_utf16le_keyword(doc)
}

fn has_utf8_keyword_bytes(bytes: &[u8]) -> bool {
    if bytes.len() < 3 {
        return false;
    }
    for i in 0..bytes.len() - 1 {
        let b0 = bytes[i];
        if (b0 == b'E' || b0 == b'e')
            && (bytes[i + 1] == b'Q' || bytes[i + 1] == b'q')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes
                .get(i + 2)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'\\')
        {
            return true;
        }
        if (b0 == b'M' || b0 == b'm')
            && bytes
                .get(i..i + 11)
                .is_some_and(|s| s.eq_ignore_ascii_case(b"MACROBUTTON"))
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes.get(i + 11).is_some_and(u8::is_ascii_whitespace)
        {
            return true;
        }
    }
    false
}

fn has_utf16le_keyword(bytes: &[u8]) -> bool {
    if bytes.len() < 6 {
        return false;
    }
    let eq_unit = |at: usize, ch: u8| -> bool {
        bytes.get(at + 1) == Some(&0) && bytes[at].eq_ignore_ascii_case(&ch)
    };
    let prev_not_alnum = |at: usize| -> bool {
        at < 2 || bytes[at - 1] != 0 || !bytes[at - 2].is_ascii_alphanumeric()
    };
    for i in 0..bytes.len() - 5 {
        if bytes[i + 1] != 0 {
            continue;
        }
        if (bytes[i] == b'E' || bytes[i] == b'e')
            && eq_unit(i + 2, b'Q')
            && prev_not_alnum(i)
            && bytes.get(i + 5) == Some(&0)
            && (bytes[i + 4].is_ascii_whitespace() || bytes[i + 4] == b'\\')
        {
            return true;
        }
        if (bytes[i] == b'M' || bytes[i] == b'm')
            && i + 24 <= bytes.len()
            && prev_not_alnum(i)
            && b"MACROBUTTON"
                .iter()
                .enumerate()
                .all(|(k, &c)| eq_unit(i + k * 2, c))
            && bytes[i + 23] == 0
            && bytes[i + 22].is_ascii_whitespace()
        {
            return true;
        }
    }
    false
}

fn parse_macrobutton(rest: &str) -> Option<String> {
    let bytes = rest.as_bytes();
    let mut i = 0;
    if bytes.first() == Some(&b'"') {
        i += 1;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                i += 1;
                break;
            }
            i += 1;
        }
    } else {
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    let display = rest[i..].trim();
    if display.is_empty() {
        return None;
    }
    // Strip outer quotes only when the entire display text is a single quoted argument.
    if let Some(inner) = display
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .filter(|s| !s.contains('"'))
    {
        let inner = inner.trim();
        return (!inner.is_empty()).then(|| inner.to_owned());
    }
    Some(display.to_owned())
}

fn parse_eq(input: &str, unicode: bool, depth: usize) -> String {
    if depth >= MAX_DEPTH {
        return String::new();
    }
    let mut out = String::new();
    let mut pos = 0;
    let bytes = input.as_bytes();
    while pos < bytes.len() {
        if bytes[pos] == b'\\' && pos + 1 < bytes.len() {
            let next = bytes[pos + 1];
            match next {
                b'*' => {
                    pos += 2;
                    skip_ws(bytes, &mut pos);
                    skip_token(bytes, &mut pos);
                    skip_ws(bytes, &mut pos);
                }
                b'\\' | b',' | b';' | b'(' | b')' => {
                    out.push(next as char);
                    pos += 2;
                }
                b'o' | b'O' => {
                    pos += 2;
                    skip_letter_subswitches(bytes, &mut pos);
                    skip_ws(bytes, &mut pos);
                    if let Some(inner) = take_parens(input, &mut pos) {
                        let args = split_args(inner);
                        if args.len() == 2 {
                            if let (Some(rt_raw), None) =
                                (ruby_shift_inner(args[0]), ruby_shift_inner(args[1]))
                            {
                                let base = parse_eq(args[1], unicode, depth + 1);
                                let rt = parse_eq(rt_raw, unicode, depth + 1);
                                push_ruby(&mut out, base.trim(), rt.trim());
                                continue;
                            }
                            if let (None, Some(rt_raw)) =
                                (ruby_shift_inner(args[0]), ruby_shift_inner(args[1]))
                            {
                                let base = parse_eq(args[0], unicode, depth + 1);
                                let rt = parse_eq(rt_raw, unicode, depth + 1);
                                push_ruby(&mut out, base.trim(), rt.trim());
                                continue;
                            }
                        }
                        for arg in args {
                            let part = parse_eq(arg, unicode, depth + 1);
                            out.push_str(part.trim());
                        }
                    }
                }
                b'f' | b'F' => {
                    pos += 2;
                    skip_ws(bytes, &mut pos);
                    if let Some(inner) = take_parens(input, &mut pos) {
                        let args = split_args(inner);
                        if args.len() == 2 {
                            let num = parse_eq(args[0], unicode, depth + 1);
                            let den = parse_eq(args[1], unicode, depth + 1);
                            let num = num.trim();
                            let den = den.trim();
                            if !num.is_empty() && !den.is_empty() {
                                push_atom(&mut out, num);
                                out.push('/');
                                push_atom(&mut out, den);
                            } else {
                                out.push_str(num);
                                out.push_str(den);
                            }
                        } else {
                            for arg in args {
                                out.push_str(parse_eq(arg, unicode, depth + 1).trim());
                            }
                        }
                    }
                }
                b'r' | b'R' => {
                    pos += 2;
                    skip_ws(bytes, &mut pos);
                    if let Some(inner) = take_parens(input, &mut pos) {
                        let args = split_args(inner);
                        if args.len() == 2 {
                            let deg = parse_eq(args[0], unicode, depth + 1);
                            let rad = parse_eq(args[1], unicode, depth + 1);
                            let (deg, rad) = (deg.trim(), rad.trim());
                            if unicode {
                                out.push_str(&format!("√[{deg}] ({rad})"));
                            } else {
                                out.push_str(&format!("root({deg}, {rad})"));
                            }
                        } else if let Some(arg) = args.first() {
                            let rad = parse_eq(arg, unicode, depth + 1);
                            let rad = rad.trim();
                            if unicode {
                                out.push_str(&format!("√({rad})"));
                            } else {
                                out.push_str(&format!("sqrt({rad})"));
                            }
                        }
                    }
                }
                b's' | b'S' => {
                    pos += 2;
                    let mut script: Option<char> = None;
                    loop {
                        skip_ws(bytes, &mut pos);
                        if bytes.get(pos) != Some(&b'\\') || pos + 2 >= bytes.len() {
                            break;
                        }
                        if bytes[pos + 1].is_ascii_alphabetic()
                            && bytes[pos + 2].is_ascii_alphabetic()
                        {
                            let tag = [
                                bytes[pos + 1].to_ascii_lowercase(),
                                bytes[pos + 2].to_ascii_lowercase(),
                            ];
                            pos += 3;
                            if tag == *b"up" {
                                script = Some('^');
                            } else if tag == *b"do" {
                                script = Some('_');
                            }
                            skip_ws(bytes, &mut pos);
                            skip_signed_int(bytes, &mut pos);
                        } else {
                            break;
                        }
                    }
                    skip_ws(bytes, &mut pos);
                    if let Some(inner) = take_parens(input, &mut pos) {
                        let args = split_args(inner);
                        let joined: String = args
                            .iter()
                            .map(|a| parse_eq(a, unicode, depth + 1))
                            .collect::<Vec<_>>()
                            .join(" ");
                        let joined = joined.trim();
                        if !joined.is_empty() {
                            if let Some(op) = script {
                                out.push(op);
                                out.push('{');
                                out.push_str(joined);
                                out.push('}');
                            } else {
                                out.push_str(joined);
                            }
                        }
                    }
                }
                b'b' | b'B' => {
                    pos += 2;
                    let mut left = '(';
                    let mut right = ')';
                    loop {
                        skip_ws(bytes, &mut pos);
                        if bytes.get(pos) != Some(&b'\\') || pos + 2 >= bytes.len() {
                            break;
                        }
                        let tag = [
                            bytes[pos + 1].to_ascii_lowercase(),
                            bytes[pos + 2].to_ascii_lowercase(),
                        ];
                        if matches!(&tag, b"lc" | b"rc" | b"bc") {
                            pos += 3;
                            if bytes.get(pos) == Some(&b'\\') {
                                pos += 1;
                            }
                            if let Some(ch) = input[pos..].chars().next() {
                                pos += ch.len_utf8();
                                match &tag {
                                    b"lc" => left = ch,
                                    b"rc" => right = ch,
                                    b"bc" => {
                                        left = ch;
                                        right = matching_delim(ch);
                                    }
                                    _ => {}
                                }
                            }
                        } else {
                            break;
                        }
                    }
                    skip_ws(bytes, &mut pos);
                    if let Some(inner) = take_parens(input, &mut pos) {
                        let body = parse_eq(inner, unicode, depth + 1);
                        out.push(left);
                        out.push_str(body.trim());
                        out.push(right);
                    }
                }
                b'i' | b'I' => {
                    pos += 2;
                    let mut sym = if unicode { "∫" } else { "int" };
                    loop {
                        skip_ws(bytes, &mut pos);
                        if bytes.get(pos) != Some(&b'\\') || pos + 2 >= bytes.len() {
                            break;
                        }
                        if bytes[pos + 1].is_ascii_alphabetic()
                            && bytes[pos + 2].is_ascii_alphabetic()
                        {
                            let tag = [
                                bytes[pos + 1].to_ascii_lowercase(),
                                bytes[pos + 2].to_ascii_lowercase(),
                            ];
                            pos += 3;
                            if tag == *b"su" {
                                sym = if unicode { "∑" } else { "sum" };
                            } else if tag == *b"pr" {
                                sym = if unicode { "∏" } else { "prod" };
                            } else if matches!(&tag, b"fc" | b"vc") {
                                skip_ws(bytes, &mut pos);
                                if let Some(ch) = input[pos..].chars().next() {
                                    pos += ch.len_utf8();
                                }
                            }
                        } else {
                            break;
                        }
                    }
                    skip_ws(bytes, &mut pos);
                    if let Some(inner) = take_parens(input, &mut pos) {
                        let args = split_args(inner);
                        out.push_str(sym);
                        if let Some(lo) = args.first() {
                            let lo = parse_eq(lo, unicode, depth + 1);
                            let lo = lo.trim();
                            if !lo.is_empty() {
                                out.push_str(&format!("_{{{lo}}}"));
                            }
                        }
                        if let Some(hi) = args.get(1) {
                            let hi = parse_eq(hi, unicode, depth + 1);
                            let hi = hi.trim();
                            if !hi.is_empty() {
                                out.push_str(&format!("^{{{hi}}}"));
                            }
                        }
                        if let Some(body) = args.get(2) {
                            let body = parse_eq(body, unicode, depth + 1);
                            let body = body.trim();
                            if !body.is_empty() {
                                out.push(' ');
                                out.push_str(body);
                            }
                        }
                    }
                }
                b'a' | b'A' | b'l' | b'L' | b'x' | b'X' | b'd' | b'D' => {
                    let kind = next.to_ascii_lowercase();
                    pos += 2;
                    skip_letter_subswitches(bytes, &mut pos);
                    skip_ws(bytes, &mut pos);
                    if let Some(inner) = take_parens(input, &mut pos) {
                        let sep = if kind == b'l' { ", " } else { " " };
                        let parts: Vec<String> = split_args(inner)
                            .into_iter()
                            .map(|a| parse_eq(a, unicode, depth + 1).trim().to_owned())
                            .filter(|s| !s.is_empty())
                            .collect();
                        out.push_str(&parts.join(sep));
                    }
                }
                _ => {
                    pos += 2;
                }
            }
            continue;
        }
        if let Some(ch) = input[pos..].chars().next() {
            out.push(ch);
            pos += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn push_ruby(out: &mut String, base: &str, reading: &str) {
    if !base.is_empty() {
        out.push_str(base);
        if !reading.is_empty() {
            out.push('(');
            out.push_str(reading);
            out.push(')');
        }
    } else if !reading.is_empty() {
        out.push_str(reading);
    }
}

fn push_atom(out: &mut String, text: &str) {
    let body = text.trim_start_matches('-');
    let complex =
        body.contains(['+', '-', '/', ' ']) && !(text.starts_with('(') && text.ends_with(')'));
    if complex {
        out.push('(');
        out.push_str(text);
        out.push(')');
    } else {
        out.push_str(text);
    }
}

fn matching_delim(open: char) -> char {
    match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        other => other,
    }
}

/// If `raw` is a `\s\up N(...)` or `\s\do N(...)` ruby shift, return the text
/// inside its parentheses.
fn ruby_shift_inner(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() < 6 || bytes[0] != b'\\' || !bytes[1].eq_ignore_ascii_case(&b's') {
        return None;
    }
    let mut pos = 2;
    skip_ws(bytes, &mut pos);
    if bytes.get(pos) != Some(&b'\\') || pos + 3 > bytes.len() {
        return None;
    }
    let tag = [
        bytes[pos + 1].to_ascii_lowercase(),
        bytes[pos + 2].to_ascii_lowercase(),
    ];
    if !matches!(&tag, b"up" | b"do") {
        return None;
    }
    pos += 3;
    skip_ws(bytes, &mut pos);
    skip_signed_int(bytes, &mut pos);
    skip_ws(bytes, &mut pos);
    let inner = take_parens(trimmed, &mut pos)?;
    trimmed[pos..].trim().is_empty().then_some(inner)
}

fn skip_ws(bytes: &[u8], pos: &mut usize) {
    while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
        *pos += 1;
    }
}

fn skip_signed_int(bytes: &[u8], pos: &mut usize) {
    if bytes.get(*pos).is_some_and(|b| matches!(b, b'+' | b'-')) {
        *pos += 1;
    }
    while *pos < bytes.len() && bytes[*pos].is_ascii_digit() {
        *pos += 1;
    }
}

fn skip_token(bytes: &[u8], pos: &mut usize) {
    if bytes.get(*pos) == Some(&b'"') {
        *pos += 1;
        while *pos < bytes.len() {
            if bytes[*pos] == b'\\' && *pos + 1 < bytes.len() {
                *pos += 2;
                continue;
            }
            if bytes[*pos] == b'"' {
                *pos += 1;
                break;
            }
            *pos += 1;
        }
    } else {
        while *pos < bytes.len() && !bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
    }
}

fn skip_letter_subswitches(bytes: &[u8], pos: &mut usize) {
    loop {
        skip_ws(bytes, pos);
        if bytes.get(*pos) != Some(&b'\\') {
            break;
        }
        let next = bytes.get(*pos + 1).copied();
        if !next.is_some_and(|b| b.is_ascii_alphabetic()) {
            break;
        }
        *pos += 2;
        while *pos < bytes.len() && bytes[*pos].is_ascii_alphabetic() {
            *pos += 1;
        }
        skip_ws(bytes, pos);
        skip_signed_int(bytes, pos);
    }
}

fn take_parens<'a>(input: &'a str, pos: &mut usize) -> Option<&'a str> {
    let bytes = input.as_bytes();
    if bytes.get(*pos) != Some(&b'(') {
        return None;
    }
    let start = *pos + 1;
    let mut depth = 1usize;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    *pos = i + 1;
                    return Some(&input[start..i]);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn split_args(inner: &str) -> Vec<&str> {
    let bytes = inner.as_bytes();
    let sep = if has_top_level(bytes, b';') {
        b';'
    } else {
        b','
    };
    let mut args = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b if b == sep && depth == 0 => {
                args.push(&inner[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    args.push(&inner[start..]);
    args
}

fn has_top_level(bytes: &[u8], target: u8) -> bool {
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b if b == target && depth == 0 => return true,
            _ => i += 1,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_phonetic_ruby_and_equations_and_macrobuttons() {
        assert_eq!(
            format_visible_field(
                r#"EQ \* jc2 \* "Font:MS Mincho" \* hps11 \o\ad(\s\up 10(とうきょう),東京)"#,
                true
            ),
            Some("東京(とうきょう)".to_owned())
        );
        assert_eq!(
            format_visible_field(r#"EQ \o(\s\up 9(かんじ);漢字)"#, true),
            Some("漢字(かんじ)".to_owned())
        );
        assert_eq!(
            format_visible_field(r#"EQ x = \f(-b + \r(b\s\up 2(2) - 4ac), 2a)"#, true),
            Some("x = (-b + √(b^{2} - 4ac))/2a".to_owned())
        );
        assert_eq!(
            format_visible_field(r#"EQ \r(x)"#, false),
            Some("sqrt(x)".to_owned())
        );
        assert_eq!(
            format_visible_field("MACROBUTTON NoMacro [Document Title]", false),
            Some("[Document Title]".to_owned())
        );
        assert_eq!(
            format_visible_field("MACROBUTTON \"My Macro\" \"Click Here\"", true),
            Some("Click Here".to_owned())
        );
        assert_eq!(format_visible_field("PAGE \\* MERGEFORMAT", true), None);
    }
}
