//! Passwords that stand as values in a command in SQL or in a query in M: `WHERE pw='…'`. The value
//! stays out, and the rest of the command stays.
use crate::workflows::{mentions, password};
use std::{borrow::Cow, ops::Range};

const WITHHELD: &str = "[withheld]";
/// The longest name of a password, in signs.
const NAME: usize = 96;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Number,
    Name,
    /// A word that ends a condition.
    End,
    /// `=`, `LIKE`, `IN`
    Compares,
    Between,
    As,
    Other,
}

/// What a condition or an entry of a list holds so far.
#[derive(Default)]
struct Part {
    depth: usize,
    secret: bool,
    compares: bool,
    between: bool,
    values: Vec<Range<usize>>,
}
impl Part {
    /// It ends here, and the next one begins. `found` gets the values of a password.
    fn close(&mut self, depth: usize, found: &mut Vec<Range<usize>>) {
        let done = std::mem::take(self);
        self.depth = depth;
        if done.secret && done.compares {
            found.extend(done.values);
        }
    }
}

/// Whether the name of a field says that it holds a password. `KW` is a week in German.
pub(crate) fn secret(name: &str) -> bool {
    let name = name.trim_start_matches(['@', '#', '$', ':']);
    let known = ["kw", "login"]
        .iter()
        .any(|word| name.eq_ignore_ascii_case(word));
    !known && password(&name.replace([' ', '-'], "_"), true)
}

/// The same for a column, a measure or a description, where `Pass` is how a test went, `Login` a
/// user and `Clave` any code.
fn kept(name: &str) -> bool {
    password(&name.replace([' ', '-'], "_"), false)
}

/// Whether a text or a number is a password itself, by its name: `Kennwort` with `"x7Kq"`. The value
/// of a query in M is a setting, that of a measure in DAX can be about a test.
pub(crate) fn is_one(name: &str, code: &str, lang: &str) -> bool {
    match code.trim_start().chars().next() {
        Some('"') if lang == "m" => secret(name),
        Some(c) => (c == '"' || c.is_ascii_digit()) && kept(name),
        None => false,
    }
}

fn kind(word: &str) -> Kind {
    let is = |words: &[&str]| words.iter().any(|w| w.eq_ignore_ascii_case(word));
    if is(&["LIKE", "IN", "IS"]) {
        Kind::Compares
    } else if is(&["BETWEEN"]) {
        Kind::Between
    } else if is(&["AS"]) {
        Kind::As
    } else if is(&[
        "AND", "OR", "WHERE", "ON", "SET", "SELECT", "FROM", "HAVING", "GROUP", "ORDER", "UNION",
        "WHEN", "THEN", "ELSE", "END", "JOIN", "INNER", "LEFT", "RIGHT", "LIMIT", "VALUES",
    ]) {
        Kind::End
    } else {
        Kind::Name
    }
}

/// Where a token ends that begins at `at`, and what it is.
fn token(code: &str, at: usize) -> (usize, Kind) {
    let rest = &code[at..];
    let c = rest.chars().next().unwrap_or(' ');
    let close = |close: char| {
        let mut end = 1;
        while let Some(n) = rest[end..].find(close) {
            end += n + 1;
            if close == ']' || !rest[end..].starts_with(close) {
                return at + end;
            }
            end += 1;
        }
        code.len()
    };
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '@' | '#' | '$');
    match c {
        '\'' => (close('\''), Kind::Text),
        '"' | '`' => (close(c), Kind::Name),
        '[' => (close(']'), Kind::Name),
        '=' | '<' | '>' | '!' => (at + 1, Kind::Compares),
        _ if c.is_ascii_digit() => {
            let end = rest.find(|c: char| !word(c) && c != '.');
            (at + end.unwrap_or(rest.len()), Kind::Number)
        }
        _ if word(c) => {
            let end = at + rest.find(|c| !word(c)).unwrap_or(rest.len());
            (end, kind(&code[at..end]))
        }
        _ => (at + c.len_utf8(), Kind::Other),
    }
}

/// Whether a text sets a password as connections do: `Server=a;pw=b`.
fn sets(text: &str) -> bool {
    const VERBS: [&str; 7] = [
        "SELECT", "WITH", "UPDATE", "DELETE", "INSERT", "EXEC", "EXECUTE",
    ];
    let first = text.split_whitespace().next().unwrap_or_default();
    let command = VERBS.iter().any(|verb| verb.eq_ignore_ascii_case(first));
    let value = |at: usize| text[at + 1..].starts_with(char::is_alphanumeric);
    let mut signs = text.match_indices('=');
    !command && signs.any(|(at, _)| value(at) && ends_with(&text[..at], secret))
}

/// Whether the last word of a text is the name of a password, or its last three are: `mot de passe`.
fn ends_with(text: &str, name: fn(&str) -> bool) -> bool {
    let sign = |c: char| !c.is_alphanumeric() && c != '_';
    // No name is longer, and nobody waits for a text that has a million signs.
    let long = text.char_indices().rev().nth(NAME).map_or(0, |(at, _)| at);
    let text = &text[long..];
    let mut from = text.trim_end_matches(sign).len();
    let end = from;
    for word in [1, 2, 3] {
        let start = text[..from].trim_end_matches(|c| !sign(c)).len();
        if start == from {
            return false;
        }
        if word != 2 && name(&text[start..end]) {
            return true;
        }
        from = text[..start].trim_end().len();
    }
    false
}

/// Whether a text says what a password is: `Kennwort: x7Kq`. `PIN: postal code` does not.
pub(crate) fn tells(text: &str) -> bool {
    let mut signs = text.match_indices([':', '=', '：', '＝']);
    signs.any(|(at, sign)| {
        let (name, rest) = (text[..at].trim_end(), text[at + sign.len()..].trim_start());
        let mut value = rest.chars().take(NAME).take_while(|c| !c.is_whitespace());
        let last = name.rsplit(|c: char| !c.is_alphanumeric()).next();
        let told = match last.is_some_and(|word| word.eq_ignore_ascii_case("pin")) {
            true => value.any(|c| c.is_ascii_digit()),
            false => value.any(char::is_alphanumeric),
        };
        told && ends_with(name, kept) && !(sign == "=" && calculates(name, rest))
    })
}

/// Whether `VAR _pw = CALCULATE(` stands on both sides of a sign. A password would be in quotes there,
/// or a number.
fn calculates(name: &str, rest: &str) -> bool {
    let one = |word: &str, known: &[&str]| known.iter().any(|one| word.eq_ignore_ascii_case(one));
    // No name is longer.
    let from = name.floor_char_boundary(name.len().saturating_sub(4 * NAME));
    let before = name[from..].split_whitespace().rev().nth(1);
    let code = rest.starts_with(|c: char| c.is_alphabetic() || matches!(c, '[' | '_' | '('));
    let ends = |word: &&str| one(word, &["VAR", "RETURN"]);
    let mut words = rest.split_whitespace().take_while(|word| !ends(word));
    code && before.is_some_and(|word| one(word, &["VAR"])) && !words.any(|word| word.contains('"'))
}

/// `code` with `[withheld]` in these places.
fn withheld(code: &str, mut places: Vec<Range<usize>>) -> Cow<'_, str> {
    places.retain(|place| !place.is_empty() && code[place.clone()] != *WITHHELD);
    if places.is_empty() {
        return code.into();
    }
    places.sort_by_key(|place| place.start);
    let (mut out, mut done) = (String::with_capacity(code.len()), 0);
    for place in places {
        out.push_str(&code[done..place.start]);
        out.push_str(WITHHELD);
        done = place.end;
    }
    out.push_str(&code[done..]);
    out.into()
}

/// The values of passwords in a command in SQL. There is nothing where it does not say which of its
/// values they are.
fn values(code: &str) -> Option<Vec<Range<usize>>> {
    let (mut found, mut part) = (vec![], Part::default());
    let (mut at, mut depth, mut named, mut before) = (0, 0, false, Kind::Other);
    while at < code.len() {
        let (end, mut kind) = token(code, at);
        let word = &code[at..end];
        // Access writes texts in double quotes, too.
        let value = before == Kind::Compares || part.compares && before == Kind::Other;
        if word.starts_with('"') && value {
            kind = Kind::Text;
        }
        match kind {
            Kind::Text if before != Kind::As => {
                // The last text can lack its closing quote: `C:\O'Neill\報表`
                let inner = word[1..].strip_suffix(&word[..1]);
                let value = at + 1..at + 1 + inner.unwrap_or(&word[1..]).len();
                match sets(&code[value.clone()]) {
                    true => found.push(value),
                    false => part.values.push(value),
                }
            }
            Kind::Number => part.values.push(at..end),
            Kind::Name if secret(word.trim_matches(['"', '`', '[', ']'])) => {
                (part.secret, named) = (true, true);
            }
            Kind::Compares => part.compares = true,
            Kind::Between => (part.compares, part.between) = (true, true),
            Kind::End if part.between && word.eq_ignore_ascii_case("AND") => part.between = false,
            Kind::End => part.close(depth, &mut found),
            Kind::Other => match word {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                "," if depth <= part.depth => part.close(depth, &mut found),
                ";" => part.close(depth, &mut found),
                _ => {}
            },
            _ => {}
        }
        if !word.trim().is_empty() {
            before = kind;
        }
        at = end;
    }
    part.close(0, &mut found);
    // `INSERT INTO users (name, pw) VALUES ('a', 'b')`
    let first = code.trim_start().get(..6).unwrap_or_default();
    (!named || !first.eq_ignore_ascii_case("INSERT")).then_some(found)
}

/// A command in SQL without the values of its passwords, or nothing where they cannot be told.
pub(crate) fn command(code: &str) -> Option<Cow<'_, str>> {
    Some(withheld(code, values(code)?))
}

/// A DAX text may hold a whole HTML page. Limit the exception to a
/// complete script declaration with a simple value and no other assignment
/// that would require withholding the text. Complex expressions keep the
/// conservative behavior of the regular literal check.
fn script_values(text: &str, offset: usize) -> Option<Vec<Range<usize>>> {
    use regex::Regex;
    use std::sync::LazyLock;
    if !text.contains('<') {
        return None;
    }
    static SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<script(?:\s[^>]*)?>(.*?)</script\s*>").expect("script element")
    });
    static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\b(?:var|let|const)\s+pw\s*=\s*(",
            r"[0-9]+|window\.(?:innerWidth|outerWidth)|document\.(?:body|documentElement)\.clientWidth",
            r#"|'[^'\\\n\r]*'|""[^"\\\n\r]*"")\s*(?:[,;]|$)"#,
        )).expect("script declaration")
    });
    let mut unchecked = 0;
    let mut hidden = Vec::new();
    for script in SCRIPT.captures_iter(text) {
        let body = script.get(1)?;
        for declaration in DECLARATION.captures_iter(body.as_str()) {
            let statement = declaration.get(0)?;
            let before = body.as_str()[..statement.start()].trim_end();
            if !before.is_empty() && !before.ends_with([';', '{', '}']) {
                return None;
            }
            let start = body.start() + statement.start();
            if tells(&text[unchecked..start]) {
                return None;
            }
            unchecked = body.start() + statement.end();
            let value = declaration.get(1)?;
            let raw = value.as_str();
            // A quoted number or four digits could be a passcode.
            let quotes = match raw.as_bytes()[0] {
                b'\'' => 1,
                b'"' => 2,
                b'0'..=b'9' if raw.len() >= 4 || raw.starts_with('0') => 0,
                _ => continue,
            };
            let at = offset + body.start();
            hidden.push(at + value.start() + quotes..at + value.end() - quotes);
        }
    }
    (unchecked != 0 && !tells(&text[unchecked..])).then_some(hidden)
}

/// A formula in DAX. Where it names a password, its texts and longer numbers stay out: a variable can
/// hold what another part of the formula compares.
pub(crate) fn formula(code: &str) -> Cow<'_, str> {
    if !mentions(code) {
        return code.into();
    }
    let (mut found, mut values, mut partial) = (vec![], vec![], vec![]);
    let (mut at, mut named) = (0, false);
    while at < code.len() {
        let rest = &code[at..];
        let long = rest.starts_with("/*");
        if long || rest.starts_with("//") || rest.starts_with("--") {
            let end = match long {
                true => rest[2..].find("*/").map(|n| n + 2),
                false => rest.find(['\r', '\n']),
            };
            let end = at + end.unwrap_or(rest.len());
            if tells(&code[at + 2..end]) {
                found.push(at + 2..end);
            }
            at = (end + if long { 2 } else { 0 }).min(code.len());
            continue;
        }
        let (end, kind) = token(code, at);
        let word = &code[at..end];
        if let Some(text) = word.strip_prefix('"') {
            let text = text.strip_suffix('"').unwrap_or(text);
            let place = at + 1..at + 1 + text.len();
            // A new column has its name in quotes: `DATATABLE("PIN", STRING, {{"x7Kq"}})`
            named = named || text.len() <= NAME && !text.contains(' ') && kept(text);
            if let Some(ranges) = script_values(text, place.start) {
                // A DAX variable elsewhere can make the whole value
                // sensitive. Do not overlap that range with a partial mask.
                partial.extend(ranges);
                values.push(place);
            } else if tells(text) {
                found.push(place);
            } else if text.chars().nth(2).is_some() {
                values.push(place);
            }
        } else if kind == Kind::Number && word.len() > 3 {
            values.push(at..end);
        } else if matches!(kind, Kind::Name | Kind::Text) {
            named = named || kept(word.trim_matches(['\'', '[', ']']));
        }
        at = end;
    }
    if named {
        found.append(&mut values);
    } else {
        found.append(&mut partial);
    }
    withheld(code, found)
}

/// A query in M without the values of its passwords: `[pw = "…"]`, also in the commands in it.
pub(crate) fn query(code: &str) -> Cow<'_, str> {
    let mut found = vec![];
    let (mut at, mut name, mut held) = (0, "", false);
    // The next sign that ends an entry of a list, looked for once only.
    let mut stop = 0;
    while let Some(c) = code[at..].chars().next() {
        let rest = &code[at..];
        // Two quotes stand for one in a text.
        let quoted = |from: usize| {
            let mut end = from;
            while let Some(n) = code[end..].find('"') {
                end += n;
                if !code[end + 1..].starts_with('"') {
                    return end;
                }
                end += 2;
            }
            code.len()
        };
        let word = |c: char| c.is_alphanumeric() || c == '_';
        if rest.starts_with("//") {
            at += rest.find(['\r', '\n']).unwrap_or(rest.len());
        } else if rest.starts_with("#\"") {
            let end = quoted(at + 2);
            name = &code[at + 2..end];
            at = (end + 1).min(code.len());
        } else if c == '"' {
            let (from, end) = (at + 1, quoted(at + 1));
            let text = &code[from..end];
            let doubled = text.contains("\"\"");
            let inner = match doubled {
                true => values(&text.replace("\"\"", "\"")),
                false => values(text),
            };
            match inner.filter(|found| !held && !sets(text) && (found.is_empty() || !doubled)) {
                Some(places) => {
                    found.extend(places.into_iter().map(|p| from + p.start..from + p.end));
                }
                None => found.push(from..end),
            }
            at = (end + 1).min(code.len());
        } else if word(c) {
            let end = at + rest.find(|c| !word(c)).unwrap_or(rest.len());
            if held && c.is_ascii_digit() {
                found.push(at..end);
            }
            name = &code[at..end];
            held &= !["and", "or", "then", "else", "in", "meta"].contains(&name);
            at = end;
        } else {
            match c {
                '=' | '<' | '>' if rest.starts_with("=>") => held = false,
                '=' | '<' | '>' => {
                    held = !name.is_empty() && (secret(name) || ends_with(&code[..at], secret));
                }
                ',' | ';' => (name, held) = ("", false),
                // `Clave` is a password in Spanish, and also a key: `Clave = {"Fecha", "Hora"}`.
                '{' if held => {
                    if stop < at {
                        stop = at + rest.find(['}', ',']).unwrap_or(rest.len());
                    }
                    held = !code[stop..].starts_with(',');
                }
                _ => {}
            }
            at += c.len_utf8();
        }
    }
    withheld(code, found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_value_of_a_password_stays_out_of_a_command() {
        for (from, to) in [
            (
                "SELECT * FROM Orders WHERE pw='zebra123' AND State = 'open'",
                "SELECT * FROM Orders WHERE pw='[withheld]' AND State = 'open'",
            ),
            (
                "SELECT * FROM `a`.t t WHERE (t.`PIN` = 1234) OR (t.user_pw LIKE 'ze''bra%')",
                "SELECT * FROM `a`.t t WHERE (t.`PIN` = [withheld]) OR (t.user_pw LIKE '[withheld]')",
            ),
            (
                "SELECT a FROM t WHERE a = 1 AND LOWER([App Pin]) IN ('zebra', 'zebra2') ORDER BY 1",
                "SELECT a FROM t WHERE a = 1 AND LOWER([App Pin]) IN ('[withheld]', '[withheld]') ORDER BY 1",
            ),
            (
                "SELECT a FROM t WHERE 'zebra' = pw AND b BETWEEN 1 AND 2",
                "SELECT a FROM t WHERE '[withheld]' = pw AND b BETWEEN 1 AND 2",
            ),
            (
                "SELECT a FROM t WHERE pin BETWEEN 1000 AND 2000 AND b = 3",
                "SELECT a FROM t WHERE pin BETWEEN [withheld] AND [withheld] AND b = 3",
            ),
            (
                "UPDATE t SET a = 'x', pw = 'zebra', b = 2 WHERE c = 'y'",
                "UPDATE t SET a = 'x', pw = '[withheld]', b = 2 WHERE c = 'y'",
            ),
            (
                "EXEC read_all @name = 'a', @pw = 'zebra'",
                "EXEC read_all @name = 'a', @pw = '[withheld]'",
            ),
            (
                "SELECT a FROM t WHERE pw = \"zebra\"",
                "SELECT a FROM t WHERE pw = \"[withheld]\"",
            ),
            (
                "SELECT * FROM OPENROWSET('SQLNCLI', 'Server=a;pw=zebra', 'SELECT 1')",
                "SELECT * FROM OPENROWSET('SQLNCLI', '[withheld]', 'SELECT 1')",
            ),
        ] {
            assert_eq!(command(from).as_deref(), Some(to));
        }
        assert_eq!(command("INSERT INTO t (a, pw) VALUES ('x', 'zebra')"), None);
    }

    #[test]
    fn a_formula_that_names_a_password_keeps_its_texts_to_itself() {
        for (from, to) in [
            (
                "IF(SELECTEDVALUE(T[Kennwort]) = \"zebra\", 1, 0)",
                "IF(SELECTEDVALUE(T[Kennwort]) = \"[withheld]\", 1, 0)",
            ),
            (
                "VAR 비밀번호 = 90210 RETURN 1 // PIN: 4711\n+ 2",
                "VAR 비밀번호 = [withheld] RETURN 1 //[withheld]\n+ 2",
            ),
            (
                "'my pw'[a] IN {\"zeb\"\"ra\", \"ja\"} /* mot de passe : zebra */ + 1",
                "'my pw'[a] IN {\"[withheld]\", \"ja\"} /*[withheld]*/ + 1",
            ),
            (
                "\"PIN: \" & \"a\" & \"pw=zebra\"",
                "\"PIN: \" & \"a\" & \"[withheld]\"",
            ),
            ("COUNTROWS(FILTER(T, T[pw", "COUNTROWS(FILTER(T, T[pw"),
            (
                "DATATABLE(\"PIN\", STRING, {{\"zebra\"}})",
                "DATATABLE(\"[withheld]\", STRING, {{\"[withheld]\"}})",
            ),
        ] {
            assert_eq!(formula(from), to);
        }
        for same in [
            "T[Pinned] = \"zebra\" -- KW: 2026",
            "IF(T[Pass_mark] < 5000, \"Below\", \"Fine\")",
            "CALCULATE([Below pass], PHCLogin[Status] = \"Working\")",
            "T[Total Sales Amount for Fiscal Year 2024] = \"zebra\"",
            "RANKX(T, [a]) // a blank would pass \"<=75\", so test for it first",
            "\"First Data FD10 PIN Pad\" & \"zebra\"",
            "ADDCOLUMNS(T, \"@Sales\", [Sales], \"https://a.example/?q=\", [Client ID] = 4711)",
        ] {
            assert_eq!(formula(same), same);
        }
        for (name, code, lang) in [
            ("dbPass", "\"x7Kq\"", "m"),
            ("비밀번호", " 4711 meta [IsParameterQuery=true]", "m"),
            ("Kennwort", "\"x7Kq\"", "dax"),
            ("user pin", "4711", "dax"),
        ] {
            assert!(is_one(name, code, lang), "{name}");
        }
        for (name, code, lang) in [
            ("Pass_mark", "50", "dax"),
            ("Pass", "50", "m"),
            ("Below pass", "\"Yes\"", "dax"),
            ("Leistung KW", "1500", "dax"),
            ("Total Sales Amount for Fiscal Year 2024", "12", "dax"),
            ("Kennwort", "SUM(T[a])", "dax"),
            ("Kennwort", "", "m"),
        ] {
            assert!(!is_one(name, code, lang), "{name}");
        }
        for text in [
            "Kennwort: x7",
            "数据库密码：x7",
            "Dein PIN = 12",
            "mot de passe : ça",
            "PIN=560001",
            "userPin: zebra",
            "pw = SUM(T[a])",
            "VAR pw: zebra",
            "VAR pw = \"zebra\" RETURN 1",
            "VAR pw = LOWER ( \"Zebra\" ) RETURN 1",
            "var pw = 'zebra'",
            "VAR pin = 4711",
        ] {
            assert!(tells(text), "{text}");
        }
        for text in [
            "Kennwort:",
            "Status: x7",
            "KW: 12",
            "Login: maria",
            "PIN: postal code",
            "Would pass: 1200",
            "Ein Kennwort",
            "VAR _pw = SELECTEDVALUE ( T[week] ) RETURN \"zebra\"",
            "var\n  pw =\n  [Sales of last week]",
            "",
        ] {
            assert!(!tells(text), "{text}");
        }
    }

    #[test]
    fn many_brackets_take_no_longer_than_their_number() {
        for (start, more, count) in [
            ("let a = ", "{", 400_000),
            ("let pw = ", "{", 400_000),
            ("let pw = {\"zebra\"}, a = ", "{", 400_000),
            ("let a = ", "a=", 40_000),
            ("let a = \"", "={a", 40_000),
            ("let a = ", "[a]=", 40_000),
        ] {
            let long = start.to_owned() + &more.repeat(count);
            // On a busy machine one slow reading says nothing.
            let quick = |_| {
                let start = std::time::Instant::now();
                query(&long);
                formula(&long);
                tells(&long);
                start.elapsed().as_millis() < 5000
            };
            assert!((0..5).any(quick), "{start}{more}");
        }
    }

    #[test]
    fn the_value_of_a_password_stays_out_of_a_query() {
        for (from, to) in [
            (
                r#"Table.SelectRows(a, each [pw] = "zebra" and [State] = "open") // pw"#,
                r#"Table.SelectRows(a, each [pw] = "[withheld]" and [State] = "open") // pw"#,
            ),
            (
                r#"Table.SelectRows(a, each [mot de passe] <> "zebra" and [b] = "c")"#,
                r#"Table.SelectRows(a, each [mot de passe] <> "[withheld]" and [b] = "c")"#,
            ),
            (
                r#"Odbc.DataSource("dsn=a;mot de passe=zebra")"#,
                r#"Odbc.DataSource("[withheld]")"#,
            ),
            (
                r#"f("a", [#"App PIN" = "zebra", b = "c", pin = 1234, pw = {"zebra"}])"#,
                r#"f("a", [#"App PIN" = "[withheld]", b = "c", pin = [withheld], pw = {"[withheld]"}])"#,
            ),
            (
                r#"Odbc.Query("dsn=a", "SELECT * FROM t WHERE pw='zebra' AND b = 'c'")"#,
                r#"Odbc.Query("dsn=a", "SELECT * FROM t WHERE pw='[withheld]' AND b = 'c'")"#,
            ),
            (
                r#"Odbc.Query("dsn=a;pw=zebra", "SELECT * FROM t WHERE pw=""zebra""")"#,
                r#"Odbc.Query("[withheld]", "[withheld]")"#,
            ),
        ] {
            assert_eq!(query(from), to);
        }
        for s in [
            r#"Table.RenameColumns(a, {{"PIN", "PIN = number"}})"#,
            r#"Odbc.Query("dsn=a", "SELECT a.b FROM a JOIN c ON a.pin = c.pin")"#,
            r#"let pw = File in pw"#,
            r#"let Clave = {"Fecha", "Hora"}, b = Table.Distinct(a, Clave) in b"#,
        ] {
            assert_eq!(query(s), s);
        }
    }

    #[test]
    fn other_commands_stay() {
        for s in [
            "",
            "Orders",
            "Plan$",
            "SELECT pin AS 'PIN of the card', name FROM t WHERE State = 'open'",
            "SELECT TOP 10 pin, a FROM t WHERE a > 5",
            "SELECT a FROM t WHERE pw = ? AND KW = 12",
            "SELECT a FROM t WHERE spinning = 'x' AND keyword LIKE 'y%'",
            "SELECT t.'open",
            "SELECT * FROM `C:\\O'Neill\\報表`",
            "'",
            "\"",
            "'報",
        ] {
            assert_eq!(command(s).as_deref(), Some(s));
        }
    }
}
