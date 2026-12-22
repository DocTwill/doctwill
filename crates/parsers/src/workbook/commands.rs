//! Passwords that stand as values in a command in SQL or in a query in M: `WHERE pw='…'`. The value
//! stays out, and the rest of the command stays.
use crate::workflows::private;
use std::{borrow::Cow, ops::Range};

const WITHHELD: &str = "[withheld]";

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
pub(super) fn secret(name: &str) -> bool {
    let name = name.trim_start_matches(['@', '#', '$', ':']);
    let known = ["kw", "login"]
        .iter()
        .any(|word| name.eq_ignore_ascii_case(word));
    !known && private(&name.replace([' ', '-'], "_"))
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
    let password = |at: usize| {
        let mut words = text[..at].rsplit(|c: char| !c.is_alphanumeric() && c != '_');
        words.next().is_some_and(secret) && text[at + 1..].starts_with(char::is_alphanumeric)
    };
    !command && text.match_indices('=').any(|(at, _)| password(at))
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
                '=' | '<' | '>' => held = !name.is_empty() && secret(name),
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
    fn many_brackets_take_no_longer_than_their_number() {
        for start in ["let a = ", "let pw = ", "let pw = {\"zebra\"}, a = "] {
            let long = start.to_owned() + &"{".repeat(400_000);
            // On a busy machine one slow reading says nothing.
            let quick = |_| {
                let start = std::time::Instant::now();
                query(&long);
                start.elapsed().as_millis() < 1000
            };
            assert!((0..5).any(quick), "{start}");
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
