//! Keeps the folders of local paths out of what is written about code.
//!
//! Macros, queries, the texts of connections and formulas name files with their folders, and on
//! most computers one of those folders is the name of a person: `C:\Users\maria\prices.xlsx`. What
//! is written about such code names the file alone, `[folder]\prices.xlsx`, and a folder alone is
//! `[folder]`. A path is local when it begins with a drive, a server, a home folder, `file:`, a
//! variable of the system for a folder of the person, or the address of a personal store of OneDrive
//! or SharePoint. Folders that the code names below the one of the workbook stay.
mod code;

pub(crate) use code::{dax, formula, homes, query, statement};
use std::{borrow::Cow, ops::Range};

/// Stands for all folders of a path.
pub(crate) const FOLDER: &str = "[folder]";
/// In joined texts these stand for something that the code does not tell, and for a folder of the
/// person who runs the code.
const GAP: char = '\u{E000}';
const HOME: char = '\u{E002}';
/// Hardly a path is longer.
const PATH: usize = 260;

/// What the last name of a path is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Last {
    /// A file, because of what the code does with it.
    File,
    Folder,
    /// A file where it ends like one, otherwise a folder.
    Unknown,
}

/// One of the pieces that code joins to a text.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Piece<'a> {
    Text(&'a str),
    /// Something that only running the code would tell, or the folder of the workbook.
    Gap,
    /// A folder of the person who runs the code, or any other local folder.
    Home,
}

/// Folders whose own folders have the names of people.
const HOMES: [&str; 9] = [
    "users",
    "users$",
    "home",
    "home$",
    "homes",
    "profiles",
    "benutzer",
    "documents and settings",
    "dokumente und einstellungen",
];
/// The first folders of a path on a Mac or on Linux that lead to people or to their disks.
const ROOTS: [&str; 9] = [
    "Users", "home", "Volumes", "mnt", "media", "private", "var", "tmp", "root",
];
/// What a home folder holds.
const KEPT: [&str; 12] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Dropbox",
    "Library",
    "Movies",
    "Music",
    "OneDrive",
    "Pictures",
    "Public",
    "Dokumente",
    "Schreibtisch",
];
/// Variables of the system that name a folder of the person.
const VARIABLES: [&str; 14] = [
    "userprofile",
    "homepath",
    "homedrive",
    "home",
    "username",
    "appdata",
    "localappdata",
    "temp",
    "tmp",
    "tmpdir",
    "onedrive",
    "onedriveconsumer",
    "onedrivecommercial",
    "homeshare",
];
/// How files end, in the order of the alphabet, besides all sorts of workbooks. Another word behind
/// a dot can belong to a folder: `C:\Data\maria.zebra`.
const ENDINGS: &[&str] = &[
    "7z", "accda", "accdb", "accde", "accdr", "accdt", "arrow", "asc", "asp", "aspx", "avi",
    "avro", "bak", "bas", "bat", "bin", "bkp", "bmp", "cab", "cdr", "cer", "cfg", "chm", "cls",
    "cmd", "conf", "cpp", "crt", "cs", "css", "csv", "cur", "dat", "data", "db", "db3", "dbf",
    "dif", "dll", "doc", "docm", "docx", "dot", "dotm", "dotx", "dqy", "drv", "dsn", "dss", "dta",
    "duckdb", "dwf", "dwg", "dxf", "emf", "eml", "env", "eps", "epub", "err", "exe", "feather",
    "frm", "frx", "gdb", "geojson", "gif", "gml", "gpg", "gpx", "gz", "hdf5", "heic", "hlp", "hta",
    "htm", "html", "ico", "ics", "indd", "inf", "ini", "inp", "ipynb", "iqy", "iso", "jar", "java",
    "jl", "jpeg", "jpg", "js", "json", "jsonl", "kml", "kmz", "laccdb", "ldb", "lnk", "lock",
    "log", "lst", "m4a", "mat", "md", "mda", "mdb", "mde", "mdf", "mdw", "mht", "mhtml", "mid",
    "mkv", "mov", "mp3", "mp4", "mpg", "mpp", "msg", "msi", "ocx", "odb", "odbc", "odc", "odg",
    "odp", "ods", "odt", "ogg", "olb", "oqy", "orc", "ost", "otf", "parquet", "pbids", "pbit",
    "pbix", "pdf", "pem", "php", "pkl", "png", "pot", "potx", "pps", "ppsx", "ppt", "pptm", "pptx",
    "prn", "ps1", "psd", "psm1", "pst", "pub", "py", "pyw", "qry", "qvd", "rar", "rdl", "rdp",
    "rds", "reg", "rpt", "rtf", "sas7bdat", "sav", "sh", "shp", "slk", "sql", "sqlite", "sqlite3",
    "stl", "stp", "svg", "swf", "sys", "tar", "tif", "tiff", "tlb", "tmp", "toml", "ts", "tsv",
    "ttf", "txt", "udl", "url", "vba", "vbe", "vbs", "vcf", "vsd", "vsdx", "wav", "webp", "wk1",
    "wk3", "wk4", "wks", "wma", "wmf", "wmv", "wpd", "wps", "wsf", "xml", "xps", "xsd", "xsl",
    "xslt", "yaml", "yml", "zip",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Slashes of both sorts part the names.
    Plain,
    /// `Macintosh HD:Users:maria:prices.xls`
    Mac,
    Web,
}
impl Kind {
    fn parts(self, c: char) -> bool {
        match self {
            Self::Plain => matches!(c, '\\' | '/'),
            Self::Mac => c == ':',
            Self::Web => c == '/',
        }
    }
}

/// Where a local path begins, and where the first of its names does.
struct Start {
    from: usize,
    body: usize,
    kind: Kind,
    /// The first name is the one of a server.
    host: bool,
}
impl Start {
    /// A path whose names begin behind `lead` bytes and the slashes there.
    fn behind(rest: &str, lead: usize) -> Self {
        Self {
            from: 0,
            body: lead + slashes(&rest[lead..]),
            kind: Kind::Plain,
            host: false,
        }
    }
}

/// What is cut out of a text, and what takes its place.
type Cut = (Range<usize>, &'static str);

/// The rest of a text behind a word at its beginning.
fn behind<'a>(s: &'a str, word: &str) -> Option<&'a str> {
    let (first, rest) = s.split_at_checked(word.len())?;
    first.eq_ignore_ascii_case(word).then_some(rest)
}
fn slashes(s: &str) -> usize {
    s.bytes().take_while(|b| matches!(b, b'\\' | b'/')).count()
}
fn letter(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
fn mark(c: char) -> bool {
    matches!(c, GAP | HOME)
}
/// What ends every path.
fn ends(c: char) -> bool {
    matches!(c, '"' | '“' | '”' | '„' | '«' | '»' | '`' | '|') || c.is_control()
}
/// Whether a separator stands here, and a name behind it.
fn goes_on(s: &str) -> bool {
    let n = slashes(s);
    n > 0 && s[n..].starts_with(|c| !ends(c) && c != '\'')
}
fn kept(name: &str) -> bool {
    KEPT.iter().any(|known| name.starts_with(known))
}

/// Whether a text can hold a local path at all.
fn may(s: &str) -> bool {
    memchr::memchr2(b'\\', b'/', s.as_bytes()).is_some() || s.contains(":Users:")
}

/// Whether a local path begins at `at`. What stands before `floor` is settled. In a key of the
/// registry the names of folders mean something else.
fn begins(s: &str, at: usize, floor: usize, key: bool, last: Last) -> Option<Start> {
    let (head, rest) = s.split_at(at);
    let before = head.chars().next_back();
    let whole = at == 0 && last != Last::Unknown;
    let start = match *rest.as_bytes().first()? {
        // `/:x:/s/` stands in the addresses of SharePoint.
        b'a'..=b'z' | b'A'..=b'Z' if before.is_none_or(|c| !letter(c)) => {
            worded(rest, before).filter(|_| !head.ends_with("/:"))
        }
        b'\\' if before != Some('\\') => slashed(rest, before, key, whole),
        b'/' => rooted(rest, before, whole),
        b'%' | b'$' => variable(rest),
        b'~' => tilde(rest, before),
        b':' if rest.starts_with(":Users:") => {
            // The disk can have the name of a person, too.
            let part = |c| ends(c) || "\\/:;,='‘(".contains(c);
            let disk = head[floor..].rsplit(part).next().unwrap_or_default();
            return Some(Start {
                from: at - disk.trim_start().len(),
                body: at + 1,
                kind: Kind::Mac,
                host: false,
            });
        }
        _ => {
            let more = rest.strip_prefix(HOME)?;
            let named = more.starts_with(|c| !ends(c) && c != '\'');
            named.then(|| Start::behind(rest, HOME.len_utf8()))
        }
    }?;
    Some(Start {
        from: at + start.from,
        body: at + start.body,
        ..start
    })
}

/// `C:\`, `file:///`, `https://firm-my.sharepoint.com/`, `Macintosh HD:` and, where a text begins,
/// `Users\`.
fn worded(rest: &str, before: Option<char>) -> Option<Start> {
    if rest.as_bytes().get(1) == Some(&b':') {
        let more = &rest[2..];
        let more = more.strip_prefix(GAP).unwrap_or(more);
        return (before != Some('\\') && slashes(more) > 0).then(|| Start::behind(rest, 2));
    }
    if let Some(more) = behind(rest, "file:") {
        let n = slashes(more);
        let drive = matches!(
            &more.as_bytes()[n..],
            [disk, b':' | b'|', b'\\' | b'/', ..] if disk.is_ascii_alphabetic()
        );
        let named = goes_on(more) && !more[n..].starts_with(mark);
        return named.then(|| Start::behind(rest, 5 + n + if drive { 2 } else { 0 }));
    }
    if let Some(body) = personal(rest) {
        return Some(Start {
            from: 0,
            body,
            kind: Kind::Web,
            host: true,
        });
    }
    if let Some(more) = behind(rest, "Macintosh HD:") {
        return more.starts_with(letter).then(|| Start {
            from: 0,
            body: rest.len() - more.len(),
            kind: Kind::Mac,
            host: false,
        });
    }
    (before.is_none_or(mark) && below(rest)).then(|| Start::behind(rest, 0))
}

/// `\\server\share`, and folders of people without their disk: `\Users\maria`.
fn slashed(rest: &str, before: Option<char>, key: bool, whole: bool) -> Option<Start> {
    let run = rest.bytes().take_while(|&b| b == b'\\').count();
    let more = &rest[run..];
    if run > 1 && before.is_none_or(|c| !letter(c) && !":/.)]}*+?^".contains(c)) {
        // `\\?\C:\Users` and `\\?\UNC\server\share`
        if let Some(long) = more.strip_prefix("?\\") {
            let drive = matches!(long.as_bytes(), [_, b':', b'\\', ..]);
            if drive || behind(long, "UNC\\").is_some() {
                return Some(Start::behind(rest, run + if drive { 4 } else { 6 }));
            }
        }
        let name = |c: char| c.is_alphanumeric() || "._-$<>%@".contains(c) || c == GAP;
        let (host, share) = more.split_at(more.find(|c| !name(c)).unwrap_or(more.len()));
        // `\\uE023` is a letter, and `\\.\root` belongs to this computer.
        let sign = matches!(
            host.as_bytes(),
            [b'u', hex @ ..] if hex.len() == 4 && hex.iter().all(u8::is_ascii_hexdigit)
        );
        let named = host.chars().nth(1).is_some() || host.starts_with(GAP);
        let alone = before.is_none() && (whole || share.is_empty() && !sign);
        if named && (share.starts_with('\\') || alone) {
            return Some(Start {
                from: 0,
                body: run,
                kind: Kind::Plain,
                host: true,
            });
        }
    }
    (!key && below(more)).then_some(Start {
        from: run,
        body: run,
        kind: Kind::Plain,
        host: false,
    })
}

/// `/Users/maria` and `/home/maria`. A text that is a path as a whole can begin with any name.
fn rooted(rest: &str, before: Option<char>, whole: bool) -> Option<Start> {
    if whole {
        let start = Start::behind(rest, 0);
        let host = start.body == 2;
        return Some(Start { host, ..start });
    }
    if before.is_some_and(|c| letter(c) || ".:/\\-~%$)]}<*?&#@".contains(c)) {
        return None;
    }
    let mut names = rest[1..].splitn(4, '/');
    let (root, person) = (names.next()?, names.next()?);
    if person.starts_with(|c| ends(c) || c == '\'') {
        return None;
    }
    // `/users/12/orders` is an address below the one of a service.
    let sure = ROOTS.contains(&root) && before != Some(GAP);
    let home = matches!(root, "Users" | "users" | "home") && names.next().is_some_and(kept);
    (sure || home).then(|| Start::behind(rest, 0))
}

/// `%USERPROFILE%\`, `$HOME/`, `${HOME}/` and `$env:USERPROFILE\`.
fn variable(rest: &str) -> Option<Start> {
    let known = |name: &str| VARIABLES.iter().any(|v| v.eq_ignore_ascii_case(name));
    let mut n = 0;
    while let Some(more) = rest[n..].strip_prefix('%')
        && let Some((name, _)) = more.split_once('%')
        && known(name)
    {
        n += name.len() + 2;
    }
    if let Some(more) = rest.strip_prefix('$') {
        let name = more.strip_prefix('{').unwrap_or(more);
        let brace = more.len() - name.len();
        let name = behind(name, "env:").unwrap_or(name);
        let len = name.bytes().take_while(u8::is_ascii_alphabetic).count();
        if known(&name[..len]) {
            n = rest.len() - name.len() + len + brace;
        }
    }
    let sure = n > 0 && rest.get(n..).is_some_and(|more| slashes(more) > 0);
    sure.then(|| Start::behind(rest, n))
}

/// `~/Documents`, `~\Documents` and `~maria/Documents`.
fn tilde(rest: &str, before: Option<char>) -> Option<Start> {
    let free = |c: char| c.is_whitespace() || mark(c) || ends(c) || "'‘([{=,;>".contains(c);
    let name = |b: &u8| b.is_ascii_alphanumeric() || b"._-".contains(b);
    let lead = 1 + rest.bytes().skip(1).take_while(name).count();
    let more = rest[lead..].strip_prefix(['\\', '/'])?;
    let named = match lead {
        1 => more.is_empty() || more.starts_with(|c| letter(c) || mark(c) || ".*".contains(c)),
        _ => kept(more),
    };
    (named && before.is_none_or(free)).then(|| Start::behind(rest, lead))
}

/// Whether a text begins with folders of people: `Users\maria\`, `OneDrive - Company\`.
fn below(s: &str) -> bool {
    let homes = [
        "Users",
        "Documents and Settings",
        "Dokumente und Einstellungen",
    ];
    let person = |more: &str| {
        let third = || more[1..].split('/').nth(1).is_some_and(kept);
        goes_on(more) && (more.starts_with('\\') || third())
    };
    if (homes.iter()).any(|home| behind(s, home).is_some_and(person)) {
        return true;
    }
    // A company stands behind the name: `OneDrive - Company`.
    behind(s, "OneDrive").is_some_and(|more| {
        let end = more.find(|c| "\\/:'".contains(c) || ends(c));
        let (firm, more) = more.split_at(end.unwrap_or(more.len()));
        firm.len() < 80
            && goes_on(more)
            && (more.starts_with('\\') || firm.starts_with(" - ") || kept(&more[1..]))
    })
}

/// Where the name of the server stands in an address that leads to the store of a person.
fn personal(s: &str) -> Option<usize> {
    let more = behind(s, "https://").or_else(|| behind(s, "http://"))?;
    let done = |c: char| ends(c) || c.is_whitespace() || matches!(c, '\'' | '<' | '>');
    let end = more.char_indices().find(|&(at, c)| at > PATH || done(c));
    let address = more[..end.map_or(more.len(), |(at, _)| at)].to_ascii_lowercase();
    let (host, path) = address.split_once('/').unwrap_or((&address, ""));
    let person = path
        .split_once("personal/")
        .filter(|(above, _)| above.is_empty() || above.ends_with('/'))
        .map(|(_, person)| person.split('/').next().unwrap_or_default());
    let own = person.is_some_and(|person| {
        let site = ["sharepoint", "mysite"].iter().any(|s| host.contains(s));
        !person.is_empty() && (site || host.starts_with("my.") || person.contains(['_', GAP]))
    });
    let store = host.contains("-my.sharepoint.") || host == "d.docs.live.net" && !path.is_empty();
    (own || store).then_some(s.len() - more.len())
}

/// Where the path from `start` on ends at the latest.
fn reach(s: &str, start: &Start, last: Last) -> usize {
    // What opened right before the path closes behind it.
    let (open, close) = match s[..start.from].chars().next_back() {
        Some('\'') => ('\0', '\''),
        Some('‘') => ('\0', '’'),
        Some('(') => ('(', ')'),
        Some('[') => ('[', ']'),
        Some('{') => ('{', '}'),
        _ => ('\0', '\0'),
    };
    let parts = |c: char| start.kind.parts(c);
    let mut depth = 0;
    let mut at = start.body;
    let mut before = None;
    while let Some(c) = s[at..].chars().next() {
        let next = at + c.len_utf8();
        let more = &s[next..];
        // Whether words follow in which no further folder is named.
        let words = || last == Last::Unknown && !more.chars().take(PATH).any(|c| c == '\\');
        if ends(c) {
            return at;
        }
        match c {
            '<' => {
                // `C:\Users\<name>\Documents` leaves a name to the reader.
                let len = more.find(|c| c == '>' || ends(c) || parts(c));
                let len = len.filter(|&len| more[len..].starts_with('>'));
                let Some(len) = len.filter(|_| before.is_none_or(parts)) else {
                    return at;
                };
                before = Some('>');
                at = next + len + 1;
                continue;
            }
            '>' => return at,
            ':' if start.kind != Kind::Mac => {
                // The drive or the scheme of the next path.
                let scheme = slashes(more) > usize::from(start.kind == Kind::Web);
                let word = s[start.body..at].bytes().rev();
                let word = at - word.take_while(u8::is_ascii_alphanumeric).count();
                if scheme && s[start.body..word].ends_with(|c| !letter(c)) {
                    return word;
                }
                if start.kind == Kind::Plain {
                    return at;
                }
            }
            // The names of a connection: `DBQ=C:\Data\a.mdb;DefaultDir=C:\Data;DriverId=25`
            ';' => {
                let name = more.find(|c: char| !letter(c) && c != ' ').unwrap_or(0);
                if name > 0 && more[name..].starts_with('=') {
                    return at;
                }
            }
            '#' if ["(lf", "(cr", "(tab"]
                .iter()
                .any(|sign| more.starts_with(sign)) =>
            {
                return at;
            }
            '\'' if close == '\'' => {
                if more.starts_with('\'') {
                    before = Some('\'');
                    at = next + 1;
                    continue;
                }
                // `'C:\Users\O'Neill\a.txt'`
                if !(more.starts_with(letter) && more.contains('\'')) {
                    return at;
                }
            }
            _ if c == open => depth += 1,
            _ if c == close && depth == 0 => return at,
            _ if c == close => depth -= 1,
            '.' | '!' | '?' if more.starts_with(char::is_whitespace) => {
                // Another sentence, and no name such as `Dr. Zebra`.
                let word = s[start.body..at].chars().rev();
                let word = word.take_while(|c| c.is_alphabetic());
                let upper = more.trim_start().starts_with(char::is_uppercase);
                if (c != '.' || upper && word.count() > 4) && words() {
                    return at;
                }
            }
            _ if c.is_whitespace() && before.is_some_and(parts) && words() => return at,
            '\\' | '/' | '%' | '$' | '~' | HOME
                if before.is_some_and(|c| c.is_whitespace() || ",;=(".contains(c))
                    && begins(s, at, at, false, Last::Unknown).is_some() =>
            {
                return at;
            }
            _ => {}
        }
        before = Some(c);
        at = next;
    }
    s.len()
}

/// Where the name of a file ends, when a text begins with one.
fn file(s: &str) -> Option<usize> {
    s.match_indices('.').find_map(|(dot, _)| {
        let rest = &s[dot + 1..];
        let len = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
        let more = &rest[len..];
        let goes_on = match more.chars().next() {
            None => false,
            Some('.') => more[1..].starts_with(char::is_alphanumeric),
            Some(c) => letter(c) || matches!(c, '-' | '~'),
        };
        (!goes_on && ending(&rest[..len])).then_some(dot + 1 + len)
    })
}
fn ending(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    // `xls`, `xlsx`, `xlam`, `xlt` and all the others.
    let book = s.strip_prefix("xl").is_some_and(|kind| {
        matches!(kind.len(), 1 | 2) && kind.starts_with(['a', 'l', 's', 't', 'w'])
    });
    book || ENDINGS.binary_search(&s.as_str()).is_ok()
}
/// Whether a name stands for several files: `*.csv`, `report?.xlsx`.
fn several(name: &str) -> bool {
    let goes_on = |at: usize| name[at + 1..].starts_with(|c| letter(c) || matches!(c, '.' | '?'));
    name.contains('*') || name.match_indices('?').any(|(at, _)| goes_on(at))
}

/// The folders of the path from `start` on, where the name behind them ends, and where the path.
fn folders(s: &str, start: &Start, last: Last) -> (Range<usize>, usize, usize) {
    let parts = |c: char| start.kind.parts(c);
    let web = start.kind == Kind::Web;
    let whole = start.from == 0 && last != Last::Unknown && !web;
    let far = reach(s, start, last);
    let query = s[start.body..far].find(['?', '#']).filter(|_| web);
    let end = query.map_or(far, |at| start.body + at);
    let at = s[start.body..end].rfind(parts);
    let at = at.map_or(start.body, |at| start.body + at + 1);
    let name = &s[at..end];
    let above = s[start.body..at].trim_end_matches(parts);
    let depth = above.split(parts).filter(|name| !name.is_empty()).count();
    let above = above.rsplit(parts).next().unwrap_or_default();
    let person = HOMES.iter().any(|home| home.eq_ignore_ascii_case(above));
    // `[prices.xlsx]Plan` is a sheet, also where only running the code tells the workbook.
    let sheet = || {
        name.strip_prefix('[')?
            .split_once(']')
            .filter(|(_, sheet)| !sheet.is_empty())
    };
    let known = file(name);
    let known =
        known.or_else(|| (!web && several(name) || sheet().is_some()).then_some(name.len()));
    let known = known.filter(|_| depth > 0 || !start.host);
    let found = if name.is_empty() || person && (known.is_none() || name.contains(' ')) {
        name.starts_with(mark).then_some((at, end))
    } else if name.chars().all(mark) {
        Some((at, end))
    } else if whole {
        let keeps = match last {
            Last::File => known.is_some() || depth > 1 || !start.host,
            _ => several(name),
        };
        keeps.then_some((at, end))
    } else if let Some(len) = known {
        Some((at, at + len))
    } else {
        // Words can follow the name, with a slash of their own: `C:\a\b.txt and/or c`.
        let slash = s[start.body..end].rfind('\\').filter(|_| !web);
        slash.and_then(|slash| {
            let at = start.body + slash + 1;
            file(&s[at..end]).map(|len| (at, at + len))
        })
    };
    // An address can name the person again behind its question mark.
    let tail = |name: usize| match web {
        true => name + s[name..far].find(char::is_whitespace).unwrap_or(far - name),
        false => name,
    };
    let Some((name, end)) = found else {
        let loose = |c: char| c.is_whitespace() || ".,;!?".contains(c);
        let path = &s[start.body..end];
        let path = if whole {
            path
        } else {
            path.trim_end_matches(loose)
        };
        let end = start.body + path.len();
        return (start.from..end, end, tail(end));
    };
    let parted = s[start.from..name].ends_with(parts);
    (start.from..name - usize::from(parted), end, tail(end))
}

/// What to cut out of a text, in its order.
fn cuts(s: &str, last: Last) -> Vec<Cut> {
    let mut found = vec![];
    let (mut at, mut floor, mut key) = (0, 0, false);
    while let Some(c) = s[at..].chars().next() {
        if ends(c) {
            key = false;
        } else if matches!(c, 'H' | 'h' | 'S' | 's') {
            let roots = [
                "HKEY_",
                "HKCU\\",
                "HKLM\\",
                "HKU\\",
                "Software\\Microsoft\\",
            ];
            key |= roots.iter().any(|root| behind(&s[at..], root).is_some());
        }
        let Some(start) = begins(s, at, floor, key, last) else {
            at += c.len_utf8();
            continue;
        };
        let (folders, name, end) = folders(s, &start, last);
        found.push((folders, FOLDER));
        if end > name {
            found.push((name..end, ""));
        }
        at = end.max(at + c.len_utf8());
        floor = at;
    }
    found
}

/// Whether a text begins with a local path.
pub(crate) fn local(s: &str) -> bool {
    may(s) && begins(s, 0, 0, false, Last::Unknown).is_some_and(|start| start.from == 0)
}

/// A text without the folders of the local paths in it.
pub(crate) fn text(s: &str) -> Cow<'_, str> {
    path(s, Last::Unknown)
}

/// The same in place.
pub(crate) fn clear(s: &mut String) {
    if let Cow::Owned(short) = text(s) {
        *s = short;
    }
}

/// The same for a text that is one path as a whole.
pub(crate) fn path(s: &str, last: Last) -> Cow<'_, str> {
    if !may(s) {
        return s.into();
    }
    let found = cuts(s, last);
    if found.is_empty() {
        return s.into();
    }
    let (mut out, mut done) = (String::with_capacity(s.len()), 0);
    for (range, by) in found {
        out.push_str(&s[done..range.start]);
        out.push_str(by);
        done = range.end;
    }
    out.push_str(&s[done..]);
    out.into()
}

/// Whether a variable of the system names a folder of the person.
pub(crate) fn of_person(name: &str) -> bool {
    let known = |known: &&str| known.eq_ignore_ascii_case(name) && **known != *"username";
    VARIABLES.iter().any(known)
}

/// The same for the pieces of a text that code joins: what becomes of each one that changes. A gap
/// that stands among the folders is `[folder]`. Without a local path there is nothing.
pub(crate) fn joined(pieces: &[Piece<'_>], last: Last) -> Vec<(usize, String)> {
    let mut whole = String::new();
    let mut places = Vec::with_capacity(pieces.len());
    for piece in pieces {
        let from = whole.len();
        match piece {
            Piece::Text(text) => whole.push_str(text),
            Piece::Gap => whole.push(GAP),
            Piece::Home => whole.push(HOME),
        }
        places.push(from..whole.len());
    }
    if !may(&whole) {
        return vec![];
    }
    let found = cuts(&whole, last);
    let parts = |c: char| matches!(c, '\\' | '/');
    let (mut changed, mut first) = (vec![], 0);
    for (i, (piece, place)) in pieces.iter().zip(&places).enumerate() {
        while found
            .get(first)
            .is_some_and(|(cut, _)| cut.end <= place.start)
        {
            first += 1;
        }
        let Piece::Text(text) = piece else {
            let among = |(cut, by): &Cut| cut.start <= place.start && !by.is_empty();
            if matches!(piece, Piece::Gap) && found.get(first).is_some_and(among) {
                changed.push((i, FOLDER.to_owned()));
            }
            continue;
        };
        let (mut out, mut done) = (String::new(), 0);
        let here = found[first..].iter();
        for (cut, by) in here.take_while(|(cut, _)| cut.start < place.end) {
            let from = cut.start.max(place.start) - place.start;
            let to = cut.end.min(place.end) - place.start;
            let inside = &text[from..to];
            out.push_str(&text[done..from]);
            done = to;
            // The separators between two pieces stay.
            if by.is_empty() || inside.trim_matches(parts).is_empty() {
                out.push_str(if by.is_empty() { "" } else { inside });
                continue;
            }
            if cut.start < place.start && inside.starts_with(parts) {
                out.push_str(&inside[..1]);
            }
            out.push_str(by);
            if cut.end > place.end && inside.ends_with(parts) {
                out.push_str(&inside[inside.len() - 1..]);
            }
        }
        out.push_str(&text[done..]);
        if out != *text {
            changed.push((i, out));
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endings_are_in_order() {
        assert!(ENDINGS.is_sorted());
    }

    #[test]
    fn the_name_of_a_local_file_stays_and_its_folders_go() {
        for (from, to) in [
            (
                r"C:\Users\maria.zebra\Documents\prices.xlsx",
                r"[folder]\prices.xlsx",
            ),
            (r"C:\\Users\\maria\\prices.xlsx", r"[folder]\prices.xlsx"),
            (
                "C:/Users/maria zebra/prices 2026.xlsx",
                "[folder]/prices 2026.xlsx",
            ),
            ("C://Users/maria/prices.xlsx", "[folder]/prices.xlsx"),
            (
                r"z:\Zebra, Maria\Größe & Köln.CSV",
                r"[folder]\Größe & Köln.CSV",
            ),
            (r"C:\Пользователи\Мария\отчёт.xlsx", r"[folder]\отчёт.xlsx"),
            (r"C:\使用者\斑馬\報表.xlsx", r"[folder]\報表.xlsx"),
            (r"C:\prices.xlsx", r"[folder]\prices.xlsx"),
            (r"C:\Users\maria\a.b.tar.gz", r"[folder]\a.b.tar.gz"),
            (
                r"C:\Users\MARIA~1\AppData\Local\Temp\a.tmp",
                r"[folder]\a.tmp",
            ),
            (r"\\server\share\zebra\prices.xlsx", r"[folder]\prices.xlsx"),
            (r"\\server\prices.xlsx", r"[folder]\prices.xlsx"),
            (
                r"\\192.168.0.1\d$\zebra\prices.xlsx",
                r"[folder]\prices.xlsx",
            ),
            (
                r"\\\\server\\share\\zebra\\prices.xlsx",
                r"[folder]\prices.xlsx",
            ),
            (r"\\?\C:\Users\maria\prices.xlsx", r"[folder]\prices.xlsx"),
            (r"\\?\UNC\server\zebra\prices.xlsx", r"[folder]\prices.xlsx"),
            (
                r"\\server.firm.com@SSL\DavWWWRoot\zebra\a.xlsx",
                r"[folder]\a.xlsx",
            ),
            ("/Users/maria/prices.csv", "[folder]/prices.csv"),
            ("/home/maria/prices.csv", "[folder]/prices.csv"),
            ("/Volumes/Maria Zebra/prices.csv", "[folder]/prices.csv"),
            ("~/Documents/zebra/prices.csv", "[folder]/prices.csv"),
            ("~maria/Documents/prices.csv", "[folder]/prices.csv"),
            (
                "file:///C:/Users/maria%20zebra/prices.xlsx",
                "[folder]/prices.xlsx",
            ),
            ("file:///Users/maria/prices.xlsx", "[folder]/prices.xlsx"),
            ("file://server/zebra/prices.xlsx", "[folder]/prices.xlsx"),
            (
                r"file:\\C:\Users\maria\prices.xlsx",
                r"[folder]\prices.xlsx",
            ),
            (r"%USERPROFILE%\Zebra\prices.xlsx", r"[folder]\prices.xlsx"),
            (
                r"%HomeDrive%%HomePath%\Zebra\prices.xlsx",
                r"[folder]\prices.xlsx",
            ),
            (
                r"$env:USERPROFILE\Zebra\prices.xlsx",
                r"[folder]\prices.xlsx",
            ),
            ("${HOME}/zebra/prices.csv", "[folder]/prices.csv"),
            ("$HOME/zebra/prices.csv", "[folder]/prices.csv"),
            ("Macintosh HD:Users:maria:prices.xls", "[folder]:prices.xls"),
            ("Maria Zebra:Users:maria:prices.xls", "[folder]:prices.xls"),
            (r"\Users\maria\prices.xlsx", r"\[folder]\prices.xlsx"),
            (r"Users\maria\prices.xlsx", r"[folder]\prices.xlsx"),
            (
                r"\OneDrive - Zebra GmbH\Maria\prices.xlsx",
                r"\[folder]\prices.xlsx",
            ),
            (r"C:\Users\maria\*.csv", r"[folder]\*.csv"),
            (r"C:\Users\maria\report?.xlsx", r"[folder]\report?.xlsx"),
            (
                r"C:\Users\<YourName>\Documents\prices.xlsx",
                r"[folder]\prices.xlsx",
            ),
            (
                r"C:\Users\maria\[prices.xlsx]Plan",
                r"[folder]\[prices.xlsx]Plan",
            ),
            (
                "https://zebra-my.sharepoint.com/personal/maria_zebra_com/Documents/prices.xlsx",
                "[folder]/prices.xlsx",
            ),
            (
                "https://zebra-my.sharepoint.com/personal/maria/_layouts/15/a.aspx?id=%2Fmaria",
                "[folder]/a.aspx",
            ),
            (
                "https://d.docs.live.net/7f3a/Zebra/prices.xlsx",
                "[folder]/prices.xlsx",
            ),
            (
                "http://mysite.firm.com/personal/mzebra/prices.xlsx",
                "[folder]/prices.xlsx",
            ),
        ] {
            assert_eq!(text(from), to, "{from}");
            assert_eq!(text(to), to, "twice: {from}");
            assert_eq!(
                local(from),
                !to.starts_with('\\') && !from.starts_with("Maria"),
                "{from}"
            );
        }
    }

    #[test]
    fn a_folder_alone_leaves_nothing() {
        for from in [
            r"C:\",
            r"C:\Users\maria.zebra\Documents",
            r"C:\Users\maria.zebra\",
            r"C:\Users\j.doe",
            r"C:\Kunden\Dr. Zebra",
            "C:/Users/maria",
            r"\\server\zebra$",
            r"\\maria-pc",
            "/Users/maria/Documents/",
            "~/zebra",
            r"%OneDrive%\Zebra",
            "file:///C:/Users/maria",
            "https://zebra-my.sharepoint.com/personal/maria_zebra_com",
            "https://zebra.sharepoint.com/:x:/g/personal/maria_zebra_com/EaBcD?e=k5",
            "https://zebra-my.sharepoint.com/my?id=%2Fpersonal%2Fmaria%2Fprices.xlsx",
        ] {
            assert_eq!(text(from), "[folder]", "{from}");
            assert_eq!(path(from, Last::Folder), "[folder]", "{from}");
        }
    }

    #[test]
    fn other_texts_stay() {
        for s in [
            "",
            "and/or",
            "1/2",
            "~5/10",
            "~km/h",
            "24/7: Users/Groups",
            "Users/Groups",
            "OneDrive/SharePoint",
            "/users/12/orders",
            "/session/$id/home/x",
            "https://api.example.com/users/12/home/x.json",
            "https://zebra.sharepoint.com/sites/Team/Shared%20Documents/prices.xlsx",
            "https://zebra.sharepoint.com/:x:/s/Team/EaBcD",
            "https://example.com/personal/loans",
            r"(\$\D:\$\D)",
            r"\d+\\\d+",
            r"\\uE023",
            r"\\.\root\cimv2",
            r"winmgmts:{impersonationLevel=impersonate}!\\.\root\cimv2",
            r"HKEY_CURRENT_USER\Software\Microsoft\OneDrive\Accounts\Business1\UserFolder",
            r"Software\Microsoft\OneDrive\Accounts",
            r"Data\2026\prices.xlsx",
            r"\Slips\2026\",
            r"[workbook folder]\Slips\2026\prices.xlsx",
            "%TEMP%",
            "file: prices",
            "a:b",
            "12:30",
            r"\begin{Users}",
            r"Line\nLine",
            "“OneDrive”/“x”",
        ] {
            assert_eq!(text(s), s);
        }
    }

    #[test]
    fn a_path_ends_where_the_words_go_on() {
        for (from, to) in [
            (
                r"Saved in C:\Users\maria\prices.xlsx and/or on paper",
                r"Saved in [folder]\prices.xlsx and/or on paper",
            ),
            (
                r"Copy it to C:\Users\maria\Reports. Then press OK",
                "Copy it to [folder]. Then press OK",
            ),
            (r"C:\Users\maria\ is missing", "[folder] is missing"),
            (r"Delete C:\Users\maria? Really", "Delete [folder]? Really"),
            (r"“C:\Users\maria” is missing", "“[folder]” is missing"),
            (
                r"'C:\Users\O'Neill\a.txt' and 'C:\Users\O''Neill\b'",
                r"'[folder]\a.txt' and '[folder]'",
            ),
            (r"(C:\Users\maria\a (1).txt)", r"([folder]\a (1).txt)"),
            (
                r"cmd /c copy C:\zebra\a.txt D:\zebra\b.txt",
                r"cmd /c copy [folder]\a.txt [folder]\b.txt",
            ),
            (
                r"robocopy C:\zebra \\server\zebra",
                "robocopy [folder] [folder]",
            ),
            (
                r"C:\Program Files\zebra\a.exe /S /D=C:\zebra",
                r"[folder]\a.exe /S /D=[folder]",
            ),
            (
                r"ODBC;DBQ=C:\Users\maria\a.xlsx;DefaultDir=C:\Users\maria;DriverId=790;",
                r"ODBC;DBQ=[folder]\a.xlsx;DefaultDir=[folder];DriverId=790;",
            ),
            (
                r"C:\zebra\a.csv, C:\zebra\b.csv",
                r"[folder]\a.csv, [folder]\b.csv",
            ),
            (r"C:\zebra;D:\zebra", "[folder];[folder]"),
            (r"Path:C:\zebra\a.csv", r"Path:[folder]\a.csv"),
            ("C:\\zebra\nor D:\\zebra", "[folder]\nor [folder]"),
            (
                r"FROM `C:\zebra\a.accdb`.orders",
                r"FROM `[folder]\a.accdb`.orders",
            ),
            (
                r"'C:\zebra\[a.xlsx]Plan 1'!$A$1",
                r"'[folder]\[a.xlsx]Plan 1'!$A$1",
            ),
            (
                "https://a-my.sharepoint.com/personal/zebra/a.xlsx?web=1 or https://a.com/b",
                "[folder]/a.xlsx or https://a.com/b",
            ),
        ] {
            assert_eq!(text(from), to, "{from}");
        }
    }

    #[test]
    fn the_use_of_a_path_tells_what_its_last_name_is() {
        for (from, last, to) in [
            (r"C:\zebra\prices", Last::File, r"[folder]\prices"),
            (r"C:\zebra\prices", Last::Folder, "[folder]"),
            (r"C:\zebra\prices.xlsx", Last::Folder, "[folder]"),
            (r"C:\zebra\*.xlsx", Last::Folder, r"[folder]\*.xlsx"),
            (r"C:\zebra\", Last::File, "[folder]"),
            (r"C:\Users\zebra", Last::File, "[folder]"),
            (r"\\server\zebra", Last::File, "[folder]"),
            (r"\\server\zebra\prices", Last::File, r"[folder]\prices"),
            ("//server/zebra/prices", Last::File, "[folder]/prices"),
            ("/data/zebra/prices", Last::File, "[folder]/prices"),
            (r"Data\prices", Last::File, r"Data\prices"),
        ] {
            assert_eq!(path(from, last), to, "{from}");
        }
    }

    #[test]
    fn folders_go_from_all_pieces_of_a_path() {
        use Piece::*;
        let show = |pieces: &[Piece], last| {
            let show = |piece: &Piece| match piece {
                Text(text) => text.to_string(),
                other => format!("{other:?}"),
            };
            let mut all: Vec<_> = pieces.iter().map(show).collect();
            for (i, text) in joined(pieces, last) {
                all[i] = text;
            }
            all.join(" & ")
        };
        for (pieces, last, to) in [
            (
                &[Text(r"C:\Users\"), Text("maria.zebra"), Text(r"\sales.csv")][..],
                Last::File,
                r"[folder]\ & [folder] & \sales.csv",
            ),
            (
                &[Text(r"C:\Users\"), Gap, Text(r"\Zebra\sales.csv")],
                Last::Unknown,
                r"[folder]\ & [folder] & \[folder]\sales.csv",
            ),
            (
                &[Text(r"C:\zebra\"), Gap],
                Last::Unknown,
                r"[folder]\ & Gap",
            ),
            (&[Text(r"C:\Users\"), Gap], Last::File, r"[folder]\ & Gap"),
            (
                &[Text(r"C:\zebra\Report "), Gap, Text(".xlsx")],
                Last::Unknown,
                r"[folder]\Report  & Gap & .xlsx",
            ),
            (
                &[Text(r"C:\zebra\Report "), Gap],
                Last::File,
                r"[folder]\Report  & Gap",
            ),
            (
                &[Home, Text(r"\Zebra\sales.csv")],
                Last::Unknown,
                r"Home & \[folder]\sales.csv",
            ),
            (
                &[Home, Text(r"\"), Text("Zebra"), Text(r"\"), Gap],
                Last::Unknown,
                r"Home & \ & [folder] & \ & Gap",
            ),
            (
                &[Gap, Text(r"\Slips\2026\"), Gap],
                Last::File,
                r"Gap & \Slips\2026\ & Gap",
            ),
            (
                &[Gap, Text(r"\Users\zebra\sales.csv")],
                Last::File,
                r"Gap & \[folder]\sales.csv",
            ),
            (
                &[Text(r"\\"), Gap, Text(r"\zebra\sales.csv")],
                Last::File,
                r"\\ & [folder] & \[folder]\sales.csv",
            ),
            (
                &[Text(r"Saved in C:\zebra"), Text("\r\n"), Text("Press OK")],
                Last::Unknown,
                "Saved in [folder] & \r\n & Press OK",
            ),
            (&[Text("file:///"), Gap], Last::Unknown, "file:/// & Gap"),
            (
                &[Text(r"'C:\zebra\["), Gap, Text("]Plan'!A1")],
                Last::Unknown,
                r"'[folder]\[ & Gap & ]Plan'!A1",
            ),
            (
                &[Home, Text("sales.csv")],
                Last::Unknown,
                "Home & sales.csv",
            ),
            (
                &[Text("%TEMP%"), Text(r"\zebra\a.txt")],
                Last::File,
                r"[folder] & \[folder]\a.txt",
            ),
        ] {
            assert_eq!(show(pieces, last), to, "{pieces:?}");
        }
    }

    #[test]
    fn long_texts_take_no_longer_than_their_length() {
        for part in [
            r"C:\a.txt x/",
            r"\Users\a",
            r"HKLM\Users\a",
            "https://a/",
            "a:Users:b",
            "%TEMP%",
            "~/a ",
            r"\\ab\c ",
            r"C:\a ",
            "/home/a/",
            r"OneDrive\",
            r"C:\a. B",
            r"C:\longer. B",
            r"\",
            "/",
            "'C:/a'b",
        ] {
            let long = part.repeat(400_000 / part.len());
            let start = std::time::Instant::now();
            text(&long);
            assert!(start.elapsed().as_millis() < 1500, "{part}");
        }
    }
}
