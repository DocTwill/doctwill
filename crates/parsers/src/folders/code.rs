//! The same for code that quotes its texts: formulas, queries in M and commands in SQL.
use super::*;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq)]
enum Language {
    /// Of the cells.
    Formula,
    /// Of a Power BI model.
    Dax,
    /// Of Power Query.
    M,
}

/// What stands between two signs `&`.
enum Shape {
    Text(Range<usize>),
    Gap,
    Home,
}

/// Whether `[Folder Path]`, the column with the folders of files, stands in a comparison.
#[derive(Clone, Copy, PartialEq)]
enum Column {
    Other,
    /// In the text that is open.
    Here,
    /// Before it, so that the text names folders, too.
    Before,
}

/// What stands between two brackets.
struct Frame<'a> {
    /// The pieces of the text that is open, and whether the next word begins another one.
    pieces: Vec<Shape>,
    fresh: bool,
    /// What the function takes, behind whose bracket it stands.
    last: Last,
    /// Whether it is a record or a list, and no function.
    record: bool,
    column: Column,
    /// The word right before, and the one before the sign `=`.
    word: &'a str,
    name: Option<&'a str>,
}
impl<'a> Frame<'a> {
    fn new(last: Last, record: bool, name: Option<&'a str>) -> Self {
        Self {
            pieces: vec![],
            fresh: true,
            last,
            record,
            column: Column::Other,
            word: "",
            name,
        }
    }
    fn piece(&mut self, shape: Shape) {
        match self.pieces.last_mut().filter(|_| !self.fresh) {
            Some(open) => *open = Shape::Gap,
            None => self.pieces.push(shape),
        }
        self.fresh = false;
    }
}

struct Walk<'a, 'b> {
    code: &'a str,
    language: Language,
    /// The name of the query.
    title: &'a str,
    /// The names that stand for local paths, and those that this code adds.
    homes: &'b HashSet<String>,
    more: Vec<&'a str>,
    changed: Vec<(Range<usize>, String)>,
}
impl<'a, 'b> Walk<'a, 'b> {
    fn new(code: &'a str, language: Language, title: &'a str, homes: &'b HashSet<String>) -> Self {
        let mut walk = Self {
            code,
            language,
            title,
            homes,
            more: vec![],
            changed: vec![],
        };
        walk.all();
        walk
    }

    fn change(&mut self, place: Range<usize>, last: Last) {
        if let Cow::Owned(text) = path(&self.code[place.clone()], last) {
            self.changed.push((place, text));
        }
    }

    /// The text that is open is complete.
    fn finish(&mut self, frame: &mut Frame<'a>) {
        let code = self.code;
        let pieces = std::mem::take(&mut frame.pieces);
        let last = match frame.column {
            Column::Before => Last::Folder,
            _ => frame.last,
        };
        if frame.column == Column::Here {
            frame.column = Column::Before;
        }
        frame.fresh = true;
        let home = pieces.first().is_some_and(|piece| match piece {
            Shape::Text(at) => local(&code[at.clone()]),
            Shape::Home => true,
            Shape::Gap => false,
        });
        self.more.extend(frame.name.take().filter(|_| home));
        if let [Shape::Text(at)] = &pieces[..] {
            return self.alone(at.clone(), last);
        }
        let texts: Vec<_> = pieces
            .iter()
            .map(|piece| match piece {
                Shape::Text(at) => Piece::Text(&code[at.clone()]),
                Shape::Gap => Piece::Value(Value::GAP),
                Shape::Home => Piece::Value(Value::HOME),
            })
            .collect();
        for (i, change) in joined(&texts, last) {
            if let (Shape::Text(at), Change::Text(text)) = (&pieces[i], change) {
                self.changed.push((at.clone(), text));
            }
        }
    }

    /// A text of one piece. Where code takes paths only, a part of one is a path, too.
    fn alone(&mut self, at: Range<usize>, last: Last) {
        let text = &self.code[at.clone()];
        let web = behind(text, "http").is_some() && personal(text).is_none();
        if last == Last::Unknown || web || text.trim_matches(['\\', '/']).is_empty() {
            self.change(at, Last::Unknown);
        } else if local(text) {
            self.change(at, last);
        } else if last == Last::Folder {
            self.changed.push((at, FOLDER.to_owned()));
        } else if let Some(folders) = text.rfind(['\\', '/']) {
            self.changed
                .push((at.start..at.start + folders, FOLDER.to_owned()));
        }
    }

    fn name(&mut self, frame: &mut Frame<'a>, name: &'a str) {
        frame.piece(match self.homes.contains(name) {
            true => Shape::Home,
            false => Shape::Gap,
        });
    }

    fn all(&mut self) {
        let code = self.code;
        let m = self.language == Language::M;
        let mut above = vec![];
        let mut here = Frame::new(Last::Unknown, false, Some(self.title));
        let mut at = 0;
        while let Some(c) = code[at..].chars().next() {
            let rest = &code[at..];
            let next = at + c.len_utf8();
            // Behind what a quote opens.
            let behind = |end: usize| (end + 1).min(code.len());
            let mut word = "";
            match c {
                '"' => {
                    let end = quoted(code, next, '"');
                    here.piece(Shape::Text(next..end));
                    at = behind(end);
                }
                '\'' if !m => {
                    let end = quoted(code, next, '\'');
                    self.change(next..end, Last::Unknown);
                    here.piece(Shape::Gap);
                    at = behind(end);
                }
                '#' if m && rest.starts_with("#\"") => {
                    let end = quoted(code, next + 1, '"');
                    word = &code[next + 1..end];
                    // The step behind the choice of a file is named `C:\Data\_prices xlsx`.
                    let file = word.rsplit(['\\', '/']).next().unwrap_or_default();
                    let file = file.starts_with('_') && local(word);
                    self.change(next + 1..end, if file { Last::File } else { Last::Unknown });
                    self.name(&mut here, word);
                    if word == "Folder Path" {
                        here.column = Column::Here;
                    }
                    at = behind(end);
                }
                '/' | '-' if comment(self.language, rest).is_some() => {
                    let end = at + comment(self.language, rest).unwrap_or_default();
                    self.change(at..end, Last::Unknown);
                    word = here.word;
                    at = end;
                }
                '[' if !m => {
                    here.piece(Shape::Gap);
                    at += column(rest);
                }
                '&' => {
                    here.fresh = true;
                    at = next;
                }
                '(' | '[' | '{' => {
                    let last = match here.word {
                        "File.Contents" if c == '(' => Last::File,
                        "Folder.Files" | "Folder.Contents" if c == '(' => Last::Folder,
                        _ => Last::Unknown,
                    };
                    let inner = Frame::new(last, c != '(', None);
                    above.push(std::mem::replace(&mut here, inner));
                    at = next;
                }
                ')' | ']' | '}' => {
                    self.finish(&mut here);
                    let inner = here.column != Column::Other;
                    here = above
                        .pop()
                        .unwrap_or(Frame::new(Last::Unknown, false, None));
                    here.piece(Shape::Gap);
                    // `Text.Lower([Folder Path])`
                    let same = inner && here.word.starts_with("Text.");
                    if same || c == ']' && code[..at].ends_with("[Folder Path") {
                        here.column = Column::Here;
                    }
                    at = next;
                }
                _ if letter(c) => {
                    let end = rest.find(|c| !letter(c) && c != '.');
                    word = &rest[..end.unwrap_or(rest.len())];
                    at += word.len();
                    if m && KEYWORDS.contains(&word) {
                        self.finish(&mut here);
                        here.column = Column::Other;
                        if word == "in" && above.is_empty() {
                            here.name = Some(self.title);
                        }
                        word = "";
                    } else {
                        self.name(&mut here, word);
                    }
                }
                _ if c.is_whitespace() => {
                    word = here.word;
                    at = next;
                }
                _ => {
                    self.finish(&mut here);
                    if c == ',' && here.record || c == ';' {
                        here.column = Column::Other;
                    }
                    if c == '=' && !code[next..].starts_with('>') && !here.record {
                        here.name = Some(here.word).filter(|name| !name.is_empty());
                    }
                    at = next;
                }
            }
            here.word = word;
        }
        while let Some(frame) = above.pop() {
            self.finish(&mut here);
            here = frame;
        }
        self.finish(&mut here);
    }

    fn done(mut self) -> Cow<'a, str> {
        if self.changed.is_empty() {
            return self.code.into();
        }
        self.changed.sort_by_key(|(place, _)| place.start);
        let (mut out, mut done) = (String::with_capacity(self.code.len()), 0);
        for (place, text) in self.changed {
            out.push_str(&self.code[done..place.start]);
            out.push_str(&text);
            done = place.end;
        }
        out.push_str(&self.code[done..]);
        out.into()
    }
}

/// These end a text in M.
const KEYWORDS: [&str; 18] = [
    "and",
    "as",
    "each",
    "else",
    "error",
    "if",
    "in",
    "is",
    "let",
    "meta",
    "not",
    "or",
    "otherwise",
    "section",
    "shared",
    "then",
    "try",
    "type",
];

/// Where a text ends that begins at `at`. Two quotes stand for one in it.
fn quoted(code: &str, at: usize, quote: char) -> usize {
    let mut end = at;
    while let Some(n) = code[end..].find(quote) {
        end += n;
        if !code[end + 1..].starts_with(quote) {
            return end;
        }
        end += 2;
    }
    code.len()
}

/// How long the comment is with which some code begins. `--1` is a number in a cell.
fn comment(language: Language, code: &str) -> Option<usize> {
    let line = code.starts_with("//") || code.starts_with("--") && language == Language::Dax;
    let end = match language {
        Language::Formula => return None,
        _ if line => code.find(['\r', '\n']),
        _ if code.starts_with("/*") => code.find("*/").map(|end| end + 2),
        _ => return None,
    };
    Some(end.unwrap_or(code.len()))
}

/// How long the name of a column is: `[[#This Row],[Price]]`. A sign `'` stands before each bracket
/// that belongs to the name.
fn column(code: &str) -> usize {
    let (mut depth, mut sign) = (0, false);
    for (at, c) in code.char_indices() {
        match c {
            _ if sign => sign = false,
            '\'' => sign = true,
            '[' => depth += 1,
            ']' if depth == 1 => return at + 1,
            ']' => depth -= 1,
            _ => {}
        }
    }
    code.len()
}

/// Whether something that the code quotes can hold a path. Most formulas divide with a slash.
fn quotes(mut code: &str) -> bool {
    if code.contains('\\') {
        return true;
    }
    while let Some(at) = memchr::memchr2(b'"', b'\'', code.as_bytes()) {
        let quote = char::from(code.as_bytes()[at]);
        let (text, more) = code[at + 1..]
            .split_once(quote)
            .unwrap_or((&code[at + 1..], ""));
        if may(text) {
            return true;
        }
        code = more;
    }
    false
}

/// A formula of a cell. It names files in texts and in references to other workbooks. Other words
/// can look like a path: `LET(\\Name, 1, …)`.
pub(crate) fn formula(code: &str) -> Cow<'_, str> {
    if !quotes(code) {
        return code.into();
    }
    Walk::new(code, Language::Formula, "", &HashSet::new()).done()
}

/// A formula of a Power BI model.
pub(crate) fn dax(code: &str) -> Cow<'_, str> {
    if !may(code) {
        return code.into();
    }
    Walk::new(code, Language::Dax, "", &HashSet::new()).done()
}

/// A query in M, with the names that stand for local paths.
pub(crate) fn query<'a>(code: &'a str, homes: &HashSet<String>) -> Cow<'a, str> {
    if !may(code) && !code.contains("Folder") {
        return code.into();
    }
    Walk::new(code, Language::M, "", homes).done()
}

/// The names of queries, of their parameters and of their steps that stand for local paths.
/// `queries` are names and code.
pub(crate) fn homes<'a>(queries: &[(&'a str, &'a str)]) -> HashSet<String> {
    let mut known = HashSet::new();
    if !queries.iter().any(|(_, code)| may(code)) {
        return known;
    }
    // One name can stand for another one that follows.
    for _ in 0..4 {
        let mut more = vec![];
        for (name, code) in queries {
            more.extend(Walk::new(code, Language::M, name, &known).more);
        }
        let before = known.len();
        known.extend(
            more.into_iter()
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
        );
        if known.len() == before {
            break;
        }
    }
    known
}

/// A command in SQL. The driver for Access writes a database without its ending, which the
/// connection tells.
pub(crate) fn statement<'a>(code: &'a str, connection: &str) -> Cow<'a, str> {
    if !may(code) {
        return code.into();
    }
    let mut named = Cow::Borrowed(code);
    for (_, file) in connection
        .split(';')
        .filter_map(|part| part.split_once('='))
    {
        let file = file.trim().trim_matches('"');
        let Some((database, _)) = file.rsplit_once('.').filter(|(_, end)| ending(end)) else {
            continue;
        };
        if !local(file) || !code.contains(database) {
            continue;
        }
        let short = path(database, Last::File);
        for (open, close) in [('`', '`'), ('"', '"'), ('\'', '\''), ('[', ']')] {
            let from = format!("{open}{database}{close}");
            if named.contains(&from) {
                named = named
                    .replace(&from, &format!("{open}{short}{close}"))
                    .into();
            }
        }
    }
    match named {
        Cow::Borrowed(code) => text(code),
        Cow::Owned(code) => text(&code).into_owned().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_name_files_without_their_folders() {
        for (from, to) in [
            (
                r#"=HYPERLINK("C:\Users\zebra\a.pdf","Open")"#,
                r#"=HYPERLINK("[folder]\a.pdf","Open")"#,
            ),
            (
                r#"HYPERLINK("C:\Users\zebra\"&B2&"\Maria Zebra\a "&C2&".pdf",B2/C2)"#,
                r#"HYPERLINK("[folder]\"&B2&"\[folder]\a "&C2&".pdf",B2/C2)"#,
            ),
            (
                r#"HYPERLINK("file:///"&A1&"\Slips\a.pdf")"#,
                r#"HYPERLINK("file:///"&A1&"\Slips\a.pdf")"#,
            ),
            (
                r"SUM('C:\Users\O''Neill\[a.xlsx]Plan 1'!$A$1:$A$9)/2",
                r"SUM('[folder]\[a.xlsx]Plan 1'!$A$1:$A$9)/2",
            ),
            (
                "'file:///C:/Users/zebra/a.ods'#$Sheet1.A1",
                "'[folder]/a.ods'#$Sheet1.A1",
            ),
            (
                r#"INDIRECT("'C:\zebra\["&A1&"]Plan'!B2")"#,
                r#"INDIRECT("'[folder]\["&A1&"]Plan'!B2")"#,
            ),
            (
                r#"T1[[#This Row],['[a'']]]&"C:\zebra\a.csv""#,
                r#"T1[[#This Row],['[a'']]]&"[folder]\a.csv""#,
            ),
            (r#""\\server\zebra\"&A1"#, r#""[folder]\"&A1"#),
        ] {
            assert_eq!(formula(from), to, "{from}");
        }
        for s in [
            r#"LET(\\Name,1,\Users\x,2,"a/b")"#,
            r#"IF(A1=0,"",B1/A1)"#,
            r"'Plan A/B'!C1/2",
            r#"TEXT(A1,"yyyy\/mm\/dd")"#,
            r#"HYPERLINK("https://example.com/users/a.pdf")"#,
            r#"HYPERLINK([1]Plan!A1&"\2026\a.pdf")"#,
        ] {
            assert_eq!(formula(s), s);
        }
    }

    #[test]
    fn formulas_of_models_keep_their_comments() {
        let from =
            "-- don't use C:\\zebra\\a.csv\nIF('T'[a] = \"C:\\zebra\\b.csv\", 1) // C:/zebra";
        let to = "-- don't use [folder]\\a.csv\nIF('T'[a] = \"[folder]\\b.csv\", 1) // [folder]";
        assert_eq!(dax(from), to);
    }

    #[test]
    fn queries_name_files_without_their_folders() {
        for (from, to) in [
            (
                r#"let Source = Csv.Document(File.Contents("C:\Users\zebra\a.csv"),[Delimiter=","]) in Source"#,
                r#"let Source = Csv.Document(File.Contents("[folder]\a.csv"),[Delimiter=","]) in Source"#,
            ),
            (
                r#"File.Contents("C:\zebra\prices")"#,
                r#"File.Contents("[folder]\prices")"#,
            ),
            (
                r#"File.Contents("zebra\a.csv")"#,
                r#"File.Contents("[folder]\a.csv")"#,
            ),
            (r#"File.Contents("a.csv")"#, r#"File.Contents("a.csv")"#),
            (
                r#"File.Contents("C:\Users\" & "maria.zebra" & "\a.csv")"#,
                r#"File.Contents("[folder]\" & "[folder]" & "\a.csv")"#,
            ),
            (
                r#"Folder.Files("C:\zebra\a.csv")"#,
                r#"Folder.Files("[folder]")"#,
            ),
            (
                r#"Folder.Contents ("zebra")"#,
                r#"Folder.Contents ("[folder]")"#,
            ),
            (
                r#"Source{[#"Folder Path"="C:\zebra.doc\",Name="a.csv"]}[Content]"#,
                r#"Source{[#"Folder Path"="[folder]",Name="a.csv"]}[Content]"#,
            ),
            (
                r#"Table.SelectRows(Source, each [Folder Path] = "zebra" and [Name] = "a.csv")"#,
                r#"Table.SelectRows(Source, each [Folder Path] = "[folder]" and [Name] = "a.csv")"#,
            ),
            (
                r#"Table.AddColumn(x, "File", each Text.Contains(Text.Lower([Folder Path]), "\zebra\"))"#,
                r#"Table.AddColumn(x, "File", each Text.Contains(Text.Lower([Folder Path]), "[folder]"))"#,
            ),
            (
                r#"Table.AddColumn(Table.SelectRows(x, each [Folder Path] <> "zebra"), "File", each 1)"#,
                r#"Table.AddColumn(Table.SelectRows(x, each [Folder Path] <> "[folder]"), "File", each 1)"#,
            ),
            (
                r#"Table.RenameColumns(#"C:\Users\zebra\_a xlsx", {{"Path", "C:\zebra"}}) // C:\zebra"#,
                r#"Table.RenameColumns(#"[folder]\_a xlsx", {{"Path", "[folder]"}}) // [folder]"#,
            ),
            (
                r#"SharePoint.Files("https://zebra-my.sharepoint.com/personal/maria", [ApiVersion = 15])"#,
                r#"SharePoint.Files("[folder]", [ApiVersion = 15])"#,
            ),
            (
                r#"Odbc.Query("dsn=x", "SELECT * FROM `C:\zebra\a.accdb`.`T` WHERE a = 1")"#,
                r#"Odbc.Query("dsn=x", "SELECT * FROM `[folder]\a.accdb`.`T` WHERE a = 1")"#,
            ),
        ] {
            assert_eq!(query(from, &HashSet::new()), to, "{from}");
        }
        for s in [
            r#"Text.Split([Folder Path], "\")"#,
            r#"Web.Contents("https://a.com/", [RelativePath = "/users/1/x"])"#,
            r#"each [Folder Path] & "a.csv""#,
            r#"Table.SelectRows(x, each [Folder Path] = "https://a.sharepoint.com/sites/Team/Plans/")"#,
            r#"File.Contents(Path & "\Slips\2026\a.csv")"#,
        ] {
            assert_eq!(query(s, &HashSet::new()), s);
        }
    }

    #[test]
    fn a_name_in_a_query_can_stand_for_a_folder() {
        let queries = [
            (
                "Data",
                r#"let p = Base & "\Plans", q = Sheet, r = 1 in File.Contents(p & "\zebra\a.csv")"#,
            ),
            (
                "Base",
                r#"let x = "C:\Users\zebra" meta [IsParameterQuery = true] in x"#,
            ),
            ("Root folder", r#""D:\zebra" meta [Type = "Text"]"#),
            (
                "Sheet",
                r#"Excel.CurrentWorkbook(){[Name = "D:\zebra"]}[Content]"#,
            ),
        ];
        let known = homes(&queries);
        let mut names: Vec<_> = known.iter().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["Base", "Root folder", "p", "x"]);
        for (from, to) in [
            (
                r#"File.Contents(p & "\zebra\a.csv")"#,
                r#"File.Contents(p & "\[folder]\a.csv")"#,
            ),
            (
                r#"File.Contents(#"Root folder" & "\zebra\a.csv")"#,
                r#"File.Contents(#"Root folder" & "\[folder]\a.csv")"#,
            ),
            (
                r#"File.Contents(q & "\zebra\a.csv")"#,
                r#"File.Contents(q & "\zebra\a.csv")"#,
            ),
        ] {
            assert_eq!(query(from, &known), to);
        }
        assert!(homes(&[("a", "1"), ("b", "a")]).is_empty());
    }

    #[test]
    fn commands_name_databases_without_their_folders() {
        let connection = r"DSN=MS Access Database;DBQ=C:\zebra\Shop.mdb;DefaultDir=C:\zebra;";
        for (from, to) in [
            (
                r"SELECT a.b FROM `C:\zebra\Shop.accdb`.a a WHERE a.c = 'x/y'",
                r"SELECT a.b FROM `[folder]\Shop.accdb`.a a WHERE a.c = 'x/y'",
            ),
            (
                r"SELECT * FROM `C:\zebra\Shop`.Orders Orders, `C:\zebra\Other`.b",
                r"SELECT * FROM `[folder]\Shop`.Orders Orders, `[folder]`.b",
            ),
            (
                r"SELECT * FROM [C:\zebra\Shop].[Orders] IN 'C:\zebra\Shop.mdb'",
                r"SELECT * FROM [[folder]\Shop].[Orders] IN '[folder]\Shop.mdb'",
            ),
            (
                r"SELECT * FROM [Excel 12.0;HDR=YES;Database=C:\zebra\a.xlsx].[Plan$]",
                r"SELECT * FROM [Excel 12.0;HDR=YES;Database=[folder]\a.xlsx].[Plan$]",
            ),
        ] {
            assert_eq!(statement(from, connection), to);
        }
    }
}
