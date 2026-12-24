//! Visible Word field instructions that carry display text without a cached
//! result: `EQ` (ECMA-376 §17.16.5.17, including East Asian phonetic ruby
//! guides) and the buttons `MACROBUTTON` (ECMA-376 §17.16.5.33) and `GOTOBUTTON` (§17.16.5.23). Of the
//! other fields only the result shows, so what stands in their code is taken out.
use super::package::Edits;
use super::symbols::{kind, value};
use memchr::memmem;
use std::ops::Range;

pub(super) const PAGE_NOTICE: &str =
    "A page number had no saved result. Its label shows (page) in its place.";

/// A section label whose last component is a page field.
pub(super) fn numbered_prefix(text: &str) -> bool {
    let Some(label) = text.trim().strip_suffix(['-', '–']) else {
        return false;
    };
    label
        .split('.')
        .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

const MAX_DEPTH: usize = 32;
/// How many brackets without an end are looked for in one code. Each look goes on to the end of it.
const MAX_OPEN: usize = 64;

/// The edits that take out what stands in the code of the fields of a DOCX part. A field in the code
/// of another one has a result there, which Word does not show either: `{ IF { MERGEFIELD State } =
/// "TX" "yes" "no" }` shows `no` and not the name of the state before it. A field without an end
/// hides nothing.
pub(super) fn codes(xml: &str) -> Edits {
    const TAG: &str = "<w:fldChar ";
    let mut edits = Edits::new();
    // The parts of the code of each field that has not ended.
    let mut fields: Vec<Vec<Range<usize>>> = Vec::new();
    // Those of them that have no result yet, by their places in the list.
    let mut open: Vec<usize> = Vec::new();
    let mut from = 0;
    let mut last = None;
    for at in memmem::find_iter(xml.as_bytes(), TAG) {
        let Some(end) = xml[at..].find('>').map(|end| at + end + 1) else {
            break;
        };
        if let Some(&field) = open.last() {
            fields[field].push(from..at);
        }
        let before = std::mem::replace(&mut from, end);
        // Whether the innermost field is one without a result so far.
        let in_code = open.last().is_some_and(|field| field + 1 == fields.len());
        let tag = &xml[at + TAG.len()..end];
        let mark = match tag.strip_prefix("w:fldCharType=\"") {
            Some(tag) => tag.split_once('"').map(|(mark, _)| mark),
            None => value(tag, "w:fldCharType"),
        };
        match mark {
            Some("begin") => {
                open.push(fields.len());
                fields.push(Vec::new());
            }
            Some("separate") => {
                if in_code {
                    open.pop();
                }
            }
            Some("end") => {
                if in_code {
                    open.pop();
                }
                let code = fields.pop().unwrap_or_default();
                let count = edits.len();
                for part in &code {
                    if is_filled(&xml.as_bytes()[part.clone()]) {
                        texts(xml, part.clone(), &mut edits);
                    }
                }
                // The result, unless there are fields in it.
                let result = if last == Some("separate") {
                    &xml[before..at]
                } else {
                    ""
                };
                if edits.len() > count && shows_code(&xml[code[0].clone()], result) {
                    edits.truncate(count);
                }
            }
            // Nobody knows what this one does to the fields around it.
            _ => {
                fields.clear();
                open.clear();
            }
        }
        last = mark;
    }
    edits
}

/// The edits that take the address from each link field with another link in it. The shared reader makes
/// one run of the inner link and forgets how its letters look, so that hidden words came out. A click
/// follows the inner one.
pub(super) fn outer_links(xml: &str) -> Edits {
    const TAG: &str = "<w:fldChar ";
    #[derive(Default)]
    struct Field {
        /// The parts of its code. Mostly there is one, and more where other fields stand in it.
        code: Range<usize>,
        more: Vec<Range<usize>>,
        /// Where its result begins.
        result: Option<usize>,
        /// There is a link in its result.
        holds: bool,
    }
    let bytes = xml.as_bytes();
    let mut edits = Edits::new();
    let mut fields: Vec<Field> = Vec::new();
    let texts = memmem::Finder::new("<w:instrText");
    // The other links, by their places. They are looked for with the first field that ends.
    let (mut links, mut from) = (None, 0);
    for at in memmem::find_iter(bytes, TAG) {
        let Some(end) = xml[at..].find('>').map(|end| at + end + 1) else {
            break;
        };
        let part = std::mem::replace(&mut from, end)..at;
        if let Some(field) = fields.last_mut().filter(|field| field.result.is_none()) {
            match field.code.is_empty() {
                true => field.code = part,
                false => field.more.push(part),
            }
        }
        match value(&xml[at + TAG.len()..end], "w:fldCharType") {
            Some("begin") => fields.push(Field::default()),
            Some("separate") => {
                if let Some(field) = fields.last_mut() {
                    field.result.get_or_insert(end);
                }
            }
            Some("end") => {
                let Some(field) = fields.pop() else {
                    continue;
                };
                let Some(result) = field.result else {
                    continue;
                };
                let links = links.get_or_insert_with(|| other_links(xml));
                let first = links.partition_point(|link| *link < result);
                let holds = field.holds || links.get(first).is_some_and(|link| *link < at);
                let outer = fields.last_mut().filter(|outer| outer.result.is_some());
                // Most fields hold no link and stand in no other.
                if !holds && outer.is_none() {
                    continue;
                }
                let code: Vec<_> = std::iter::once(&field.code)
                    .chain(&field.more)
                    .flat_map(|part| instructions(xml, &texts, part.clone()))
                    .collect();
                let words = code.iter().map(|part| &xml[part.clone()]);
                let link = is_link(&words.collect::<String>());
                if let Some(outer) = outer {
                    outer.holds |= link || holds;
                }
                if link && holds {
                    edits.extend(code.into_iter().map(|part| (part, String::new())));
                }
            }
            // Nobody knows what this one does to the fields around it.
            _ => fields.clear(),
        }
    }
    edits
}

/// Where the links begin that are no fields of several runs.
fn other_links(xml: &str) -> Vec<usize> {
    let bytes = xml.as_bytes();
    let short = memmem::find_iter(bytes, "<w:fldSimple").filter(|at| {
        let tag = xml[*at..].split('>').next().unwrap_or_default();
        value(tag, "w:instr").is_some_and(is_link)
    });
    let mut links: Vec<_> = short.collect();
    links.extend(memmem::find_iter(bytes, "<w:hyperlink"));
    links.sort_unstable();
    links
}

/// Where the texts in a part of a code stand.
fn instructions(
    xml: &str,
    texts: &memmem::Finder<'_>,
    code: Range<usize>,
) -> impl Iterator<Item = Range<usize>> {
    let (text, first) = (&xml[code.clone()], code.start);
    texts.find_iter(text.as_bytes()).filter_map(move |at| {
        let start = at + text[at..].find('>')? + 1;
        let end = start + text[start..].find('<')?;
        (!text[at..start].ends_with("/>")).then_some(first + start..first + end)
    })
}

/// Whether the code of a field, as it stands in the markup, is that of a link.
pub(super) fn is_link(code: &str) -> bool {
    let plain = match memchr::memchr(b'&', code.as_bytes()) {
        Some(_) => quick_xml::escape::unescape(code).unwrap_or(code.into()),
        None => code.into(),
    };
    let word = plain.split_whitespace().next();
    word.is_some_and(|word| word.to_ascii_uppercase().starts_with("HYPERLINK"))
}

/// Whether Word shows the code of a field that begins with `part`, in its own way or as a picture.
fn shows_code(part: &str, result: &str) -> bool {
    let texts = part.split("<w:instrText").skip(1);
    let texts = texts.filter_map(|text| text.split_once('>')?.1.split('<').next());
    let code: String = texts.collect();
    let word = code.trim_start().split([' ', '\\']).next();
    let has = |tag: &str| memmem::find(result.as_bytes(), tag.as_bytes()).is_some();
    match word.unwrap_or_default().to_ascii_uppercase().as_str() {
        "EQ" | "MACROBUTTON" | "GOTOBUTTON" => true,
        // An equation, of which an older Word shows a picture.
        "QUOTE" => (has("<w:drawing") || has("<w:pict")) && !has("<w:t>") && !has("<w:t "),
        _ => false,
    }
}

/// Whether a part of a field can hold more than code, which is rare. Most time goes into this look, and
/// one from tag to tag is faster than a search for each name.
fn is_filled(part: &[u8]) -> bool {
    memchr::memchr_iter(b'<', part).any(|at| {
        matches!(
            part[at + 1..].strip_prefix(b"w:"),
            Some(
                [b't', b'>' | b' ' | b'a', ..]
                    | [b's', b'y', ..]
                    | [b'b' | b'c', b'r', ..]
                    | [b'p', b't', ..]
                    | [b'n', b'o', b'B', ..]
            )
        )
    })
}

/// Takes out the text of the runs in a part of a field, which begins within a run. Drawings stay.
fn texts(xml: &str, part: Range<usize>, edits: &mut Edits) {
    let code = &xml[..part.end];
    let mut run = true;
    let mut at = part.start;
    let behind = |at: usize, end: &str| Some(at + code[at..].find(end)? + end.len());
    while let Some(start) = code[at..].find('<').map(|start| at + start) {
        let Some(end) = behind(start, ">") else {
            return;
        };
        let tag = &code[start..end];
        let filled = !tag.ends_with("/>");
        let next = match kind(tag) {
            "w:t" if filled => behind(end, "</w:t>"),
            "w:drawing" if filled => behind(end, "</w:drawing>"),
            "w:pict" if filled => behind(end, "</w:pict>"),
            "w:object" if filled => behind(end, "</w:object>"),
            _ => Some(end),
        };
        let Some(next) = next else {
            return;
        };
        match kind(tag) {
            "w:r" => run = filled,
            "/w:r" => run = false,
            "w:t" | "w:sym" | "w:tab" | "w:ptab" | "w:br" | "w:cr" | "w:noBreakHyphen" if run => {
                edits.push((start..next, String::new()));
            }
            _ => {}
        }
        at = next;
    }
}

/// Render the display text of a resultless `EQ`, `MACROBUTTON` or `GOTOBUTTON`
/// field instruction. Returns `None` for any other field or an empty instruction.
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
    if is_button(kw) {
        parse_macrobutton(rest)
    } else if kw.eq_ignore_ascii_case("EQ") {
        let rendered = parse_eq(rest, unicode, 0);
        let rendered = rendered.trim();
        (!rendered.is_empty()).then(|| rendered.to_owned())
    } else {
        None
    }
}

/// The same for a code that holds fields and is given with the text that they show. The first of them
/// stands at `field`.
pub(crate) fn format_outer_field(code: &str, field: usize) -> Option<String> {
    let word = code.split_whitespace().next()?;
    if !is_button(word) {
        return format_visible_field(code, true);
    }
    // The target of a button is no text, wherever it comes from.
    let text = code.get(button_text(code.as_bytes(), field)?..)?;
    (!text.trim().is_empty()).then(|| text.to_owned())
}

fn is_button(word: &str) -> bool {
    ["MACROBUTTON", "GOTOBUTTON"]
        .iter()
        .any(|button| word.eq_ignore_ascii_case(button))
}

/// Where the text of a button that holds a field begins in the code of the button, which is given in
/// UTF-8 or UTF-16 and without that field. The field stood at `field`. Word 95 wrote the page numbers of a
/// table of contents this way, `{ GOTOBUTTON _Toc1 { PAGEREF _Toc1 } }`, and MathType the numbers of
/// equations. There is always a blank before the text.
pub(crate) fn button_text<T: Copy + Into<u32>>(code: &[T], field: usize) -> Option<usize> {
    let skip = |at: usize, blanks: bool| {
        let blank = |unit: &&T| matches!((**unit).into(), 0x09..=0x0d | 0x20) == blanks;
        at + code[at..].iter().take_while(blank).count()
    };
    let is = |at: usize, c: char| {
        code.get(at)
            .is_some_and(|&unit| unit.into() == u32::from(c))
    };
    let start = skip(0, true);
    let mut end = skip(start, false);
    let word = code[start..end].iter();
    let word = word.filter_map(|&unit| char::from_u32(unit.into()));
    if !is_button(&word.collect::<String>()) {
        return None;
    }
    end = skip(skip(end, true), false);
    // `\* MERGEFORMAT` says how the text looks.
    while let look = skip(end, true)
        && is(look, '\\')
        && is(look + 1, '*')
    {
        end = skip(skip(look + 2, true), false);
    }
    let text = skip(end, true).min(field);
    (text > end).then_some(text)
}

/// Fast negative pre-check on XML / UTF-8 text (DOCX): true only when the
/// text contains a candidate `EQ`, `MACROBUTTON` or `GOTOBUTTON` keyword.
pub(crate) fn has_utf8_keyword(text: &str) -> bool {
    has_utf8_keyword_bytes(text.as_bytes())
}

/// Fast negative pre-check on binary DOC `WordDocument` bytes: requires at
/// least one field-begin byte `0x13` plus a candidate ASCII or UTF-16LE `EQ`,
/// `MACROBUTTON` or `GOTOBUTTON` keyword.
pub(crate) fn has_doc_keyword(doc: &[u8]) -> bool {
    memchr::memchr(0x13, doc).is_some() && (has_utf8_keyword_bytes(doc) || has_utf16le_keyword(doc))
}

// Both searches go from one `Q` or `B` to the next, which are rare in text.

fn has_utf8_keyword_bytes(bytes: &[u8]) -> bool {
    let begins = |at: usize| at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
    memchr::memchr2_iter(b'Q', b'q', bytes).any(|q| {
        q > 0
            && bytes[q - 1].eq_ignore_ascii_case(&b'E')
            && begins(q - 1)
            && bytes
                .get(q + 1)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'\\')
    }) || memchr::memchr2_iter(b'B', b'b', bytes).any(|at| {
        let before = |name: &[u8]| {
            let start = at.checked_sub(name.len());
            start.filter(|&start| bytes[start..at].eq_ignore_ascii_case(name))
        };
        bytes
            .get(at..at + 6)
            .is_some_and(|s| s.eq_ignore_ascii_case(b"BUTTON"))
            && bytes.get(at + 6).is_some_and(u8::is_ascii_whitespace)
            && before(b"MACRO").or(before(b"GOTO")).is_some_and(begins)
    })
}

fn has_utf16le_keyword(bytes: &[u8]) -> bool {
    let unit = |at: usize| (bytes.get(at + 1) == Some(&0)).then(|| bytes[at]);
    let eq_unit = |at: usize, ch: u8| unit(at).is_some_and(|b| b.eq_ignore_ascii_case(&ch));
    let begins = |at: usize| at < 2 || !unit(at - 2).is_some_and(|b| b.is_ascii_alphanumeric());
    memchr::memchr2_iter(b'Q', b'q', bytes).any(|q| {
        q >= 2
            && eq_unit(q, b'Q')
            && eq_unit(q - 2, b'E')
            && begins(q - 2)
            && unit(q + 2).is_some_and(|b| b.is_ascii_whitespace() || b == b'\\')
    }) || memchr::memchr2_iter(b'B', b'b', bytes).any(|at| {
        let word =
            |at: usize, word: &[u8]| (0..).step_by(2).zip(word).all(|(k, &c)| eq_unit(at + k, c));
        let before = |name: &[u8]| {
            let start = at.checked_sub(2 * name.len());
            start.filter(|&start| word(start, name))
        };
        word(at, b"BUTTON")
            && unit(at + 12).is_some_and(|b| b.is_ascii_whitespace())
            && before(b"MACRO").or(before(b"GOTO")).is_some_and(begins)
    })
}

fn parse_macrobutton(rest: &str) -> Option<String> {
    let bytes = rest.as_bytes();
    let mut i = 0;
    // A button without a target
    if bytes.first() == Some(&b'\\') {
        return None;
    }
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
    let mut display = rest[i..].trim();
    // `\* MERGEFORMAT` says how the text looks.
    while let Some(look) = display.strip_prefix("\\*") {
        let look = look.trim_start();
        let end = look.find(char::is_whitespace).unwrap_or(look.len());
        display = look[end..].trim_start();
    }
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
    let mut open = 0;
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
                    if let Some(inner) = take_parens(input, &mut pos, &mut open) {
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
                    if let Some(inner) = take_parens(input, &mut pos, &mut open) {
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
                    if let Some(inner) = take_parens(input, &mut pos, &mut open) {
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
                    if let Some(inner) = take_parens(input, &mut pos, &mut open) {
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
                    if let Some(inner) = take_parens(input, &mut pos, &mut open) {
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
                    if let Some(inner) = take_parens(input, &mut pos, &mut open) {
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
                    if let Some(inner) = take_parens(input, &mut pos, &mut open) {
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
    let inner = take_parens(trimmed, &mut pos, &mut 0)?;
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

/// What stands in the bracket at `pos`, which moves behind it. `open` counts those that never end.
fn take_parens<'a>(input: &'a str, pos: &mut usize, open: &mut usize) -> Option<&'a str> {
    let bytes = input.as_bytes();
    if bytes.get(*pos) != Some(&b'(') || *open >= MAX_OPEN {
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
    *open += 1;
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

    /// The rule itself: no letter or digit before a keyword, and white space behind it, or a backslash
    /// behind `EQ`. In UTF-16 every character of these has a zero byte.
    fn keyword(bytes: &[u8], step: usize) -> bool {
        let unit = |at: usize| {
            let high = step == 1 || bytes.get(at + 1) == Some(&0);
            bytes.get(at).copied().filter(|_| high)
        };
        (0..bytes.len()).any(|at| {
            let is = |word: &str| {
                let mut letters = word.bytes().enumerate();
                letters
                    .all(|(k, c)| unit(at + k * step).is_some_and(|b| b.eq_ignore_ascii_case(&c)))
            };
            let behind = |count: usize| unit(at + count * step);
            let begins = at < step || !unit(at - step).is_some_and(|b| b.is_ascii_alphanumeric());
            let equation =
                is("EQ") && behind(2).is_some_and(|b| b.is_ascii_whitespace() || b == b'\\');
            let button = ["MACROBUTTON", "GOTOBUTTON"].into_iter().any(|word| {
                is(word) && behind(word.len()).is_some_and(|b| b.is_ascii_whitespace())
            });
            begins && (equation || button)
        })
    }

    #[test]
    fn the_quick_search_finds_every_keyword_of_a_field() {
        let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut parts: Vec<Vec<u8>> = vec![vec![0], vec![0xff], vec![0x13], b"Q".to_vec()];
        for text in [
            "EQ",
            "eq ",
            "Eq\\",
            "x",
            " ",
            "\t",
            "9",
            "M",
            "m",
            "MACROBUTTON",
            "macrobutton\n",
            "GotoButton ",
        ] {
            parts.extend([text.as_bytes().to_vec(), wide(text)]);
        }
        parts.extend(["MACRO", "GOTO", "BUTTON "].map(|part| part.as_bytes().to_vec()));
        parts.push(wide("\u{5408}"));
        let mut random = 7_u64;
        let mut next = |below: usize| {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (random >> 33) as usize % below
        };
        let mut found = [0; 4];
        for _ in 0..40_000 {
            let bytes: Vec<u8> = (0..next(9))
                .flat_map(|_| parts[next(parts.len())].clone())
                .collect();
            let (narrow, broad) = (keyword(&bytes, 1), keyword(&bytes, 2));
            assert_eq!(has_utf8_keyword_bytes(&bytes), narrow, "{bytes:?}");
            assert_eq!(has_utf16le_keyword(&bytes), broad, "{bytes:?}");
            let field = bytes.contains(&0x13) && (narrow || broad);
            assert_eq!(has_doc_keyword(&bytes), field, "{bytes:?}");
            if let Ok(text) = std::str::from_utf8(&bytes) {
                assert_eq!(has_utf8_keyword(text), narrow);
            }
            for (count, is) in found
                .iter_mut()
                .zip([narrow, broad, field, !narrow && !broad])
            {
                *count += usize::from(is);
            }
        }
        assert!(found.iter().all(|&count| count > 2000), "{found:?}");
    }

    #[test]
    fn a_code_of_brackets_without_an_end_takes_no_longer_than_its_length() {
        let start = std::time::Instant::now();
        let shown = format_visible_field(&format!("EQ {}", r"\o(".repeat(300_000)), true);
        assert_eq!(shown.map(|shown| shown.len()), Some(300_000));
        assert!(start.elapsed().as_secs() < 20);
    }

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
        assert_eq!(
            format_visible_field("GOTOBUTTON page2 Go to page 2", true),
            Some("Go to page 2".to_owned())
        );
        assert_eq!(format_visible_field("PAGE \\* MERGEFORMAT", true), None);
    }
}
