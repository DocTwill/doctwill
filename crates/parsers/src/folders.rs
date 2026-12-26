//! Keeps the folders of local paths out of what is written about code.
//!
//! Macros, queries, the texts of connections and formulas name files with their folders, and on
//! most computers one of those folders is the name of a person: `C:\Users\maria\prices.xlsx`. What
//! is written about such code names the file alone, `[folder]\prices.xlsx`, and a folder alone is
//! `[folder]`. A path is local when it begins with a drive, a server, a home folder, `file:`, a
//! variable of the system for a folder, or the address of a personal store of OneDrive
//! or SharePoint. Folders that the code names below the one of the workbook stay.
mod code;
pub(crate) mod known;

pub(crate) use code::{Queries, dax, formula, queries, query, statement};
use known::Stands;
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Piece<'a> {
    Text(&'a str),
    Value(Value),
}
/// A text that only running the code would tell, or the folder of the workbook, and what is known
/// about it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Value {
    /// A folder of the person who runs the code, or any other local folder.
    pub home: bool,
    /// It has folders of its own.
    pub parted: bool,
    /// It ends with a separator.
    pub closed: bool,
    /// It ends like the name of a file.
    pub named: bool,
    /// It begins with the folder of the workbook. What follows is named by the workbook itself.
    pub own: bool,
}
impl Value {
    pub const GAP: Self = Self {
        home: false,
        parted: false,
        closed: false,
        named: false,
        own: false,
    };
    pub const HOME: Self = Self {
        home: true,
        ..Self::GAP
    };
    pub const OWN: Self = Self {
        own: true,
        ..Self::GAP
    };
    /// Whether the last of several names is its own.
    fn ends(self) -> bool {
        self.parted && !self.closed && !self.home
    }
    /// Put a text of the same kind in its place.
    fn put(self, whole: &mut String) {
        whole.push(if self.home { HOME } else { GAP });
        if self.closed || self.ends() {
            whole.push('\\');
        }
        if self.ends() {
            whole.push(GAP);
        }
        if self.named && !self.closed && !self.home {
            whole.push_str(".txt");
        }
    }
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
/// Variables of the system that name a folder, a drive or a server, and the name of the person.
const VARIABLES: [&str; 26] = [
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
    "public",
    "programdata",
    "allusersprofile",
    "systemdrive",
    "systemroot",
    "windir",
    "programfiles",
    "programfiles(x86)",
    "programw6432",
    "commonprogramfiles",
    "commonprogramfiles(x86)",
    "logonserver",
];
/// How files end, in the order of the alphabet, besides all sorts of workbooks. Another word behind
/// a dot can belong to a folder: `C:\Data\maria.zebra`.
const ENDINGS: &[&str] = &[
    "7z",
    "accda",
    "accdb",
    "accde",
    "accdr",
    "accdt",
    "apk",
    "arrow",
    "asc",
    "asp",
    "aspx",
    "avi",
    "avro",
    "bak",
    "bas",
    "bat",
    "bin",
    "bkp",
    "bmp",
    "cab",
    "cdr",
    "cer",
    "cfg",
    "chm",
    "cls",
    "cmd",
    "conf",
    "config",
    "cpp",
    "crdownload",
    "crt",
    "cs",
    "csproj",
    "css",
    "csv",
    "ctl",
    "cur",
    "dat",
    "data",
    "db",
    "db3",
    "dbf",
    "dif",
    "dll",
    "dmg",
    "dmp",
    "doc",
    "docm",
    "docx",
    "dot",
    "dotm",
    "dotx",
    "dqy",
    "drv",
    "dsn",
    "dss",
    "dta",
    "duckdb",
    "dwf",
    "dwg",
    "dxf",
    "emf",
    "eml",
    "env",
    "eps",
    "epub",
    "err",
    "exe",
    "feather",
    "flac",
    "flag",
    "flv",
    "frm",
    "frx",
    "gdb",
    "geojson",
    "gif",
    "gml",
    "gpg",
    "gpx",
    "gz",
    "hdf5",
    "heic",
    "hlp",
    "hta",
    "htm",
    "html",
    "ico",
    "ics",
    "ifc",
    "iges",
    "igs",
    "img",
    "inc",
    "indd",
    "inf",
    "ini",
    "inp",
    "ipynb",
    "iqy",
    "iso",
    "jar",
    "java",
    "jl",
    "jpeg",
    "jpg",
    "js",
    "json",
    "jsonl",
    "key",
    "kml",
    "kmz",
    "laccdb",
    "ldb",
    "lib",
    "lic",
    "lnk",
    "lock",
    "log",
    "lst",
    "lua",
    "m4a",
    "manifest",
    "map",
    "mat",
    "md",
    "mda",
    "mdb",
    "mde",
    "mdf",
    "mdw",
    "mht",
    "mhtml",
    "mid",
    "mkv",
    "mod",
    "mov",
    "mp3",
    "mp4",
    "mpg",
    "mpp",
    "msg",
    "msi",
    "ndjson",
    "nfo",
    "obj",
    "ocx",
    "odb",
    "odbc",
    "odc",
    "odg",
    "odp",
    "ods",
    "odt",
    "ogg",
    "olb",
    "old",
    "oqy",
    "orc",
    "orig",
    "ost",
    "otf",
    "out",
    "p12",
    "pak",
    "parquet",
    "pas",
    "pbids",
    "pbit",
    "pbix",
    "pbm",
    "pcx",
    "pdb",
    "pdf",
    "pem",
    "pfx",
    "pgm",
    "php",
    "pkl",
    "ply",
    "png",
    "pot",
    "potx",
    "ppm",
    "pps",
    "ppsx",
    "ppt",
    "pptm",
    "pptx",
    "prj",
    "prn",
    "properties",
    "ps1",
    "psd",
    "psm1",
    "pst",
    "psv",
    "pub",
    "py",
    "pyw",
    "qry",
    "qvd",
    "rar",
    "raw",
    "rdl",
    "rdp",
    "rds",
    "reg",
    "res",
    "resx",
    "rpt",
    "rtf",
    "sas7bdat",
    "sav",
    "sdf",
    "sh",
    "shp",
    "slk",
    "sql",
    "sqlite",
    "sqlite3",
    "srt",
    "step",
    "stl",
    "stp",
    "svg",
    "swf",
    "sys",
    "tab",
    "tar",
    "tex",
    "tga",
    "tgz",
    "thmx",
    "tif",
    "tiff",
    "tlb",
    "tmp",
    "tmpl",
    "toml",
    "tpl",
    "trc",
    "ts",
    "tsv",
    "ttf",
    "txt",
    "udl",
    "url",
    "vba",
    "vbe",
    "vbproj",
    "vbs",
    "vcf",
    "ver",
    "vhd",
    "vsd",
    "vsdx",
    "wad",
    "wav",
    "webm",
    "webp",
    "whl",
    "wk1",
    "wk3",
    "wk4",
    "wks",
    "wma",
    "wmf",
    "wmv",
    "woff",
    "woff2",
    "wpd",
    "wps",
    "wsf",
    "xaml",
    "xml",
    "xps",
    "xsd",
    "xsl",
    "xslt",
    "yaml",
    "yml",
    "zip",
    "zst",
];

/// Those of files that can stand right below the folders of all people. `maria.old` is a folder.
const DOCUMENTS: [&str; 16] = [
    "accdb", "csv", "doc", "docx", "htm", "html", "jpg", "json", "mdb", "pdf", "png", "pptx",
    "tsv", "txt", "xml", "zip",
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
            // `ThisWorkbook.Path & "\a.xlsx"` can give both.
            Self::Web => matches!(c, '/' | '\\'),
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

/// What is cut out of a text.
struct Cut {
    place: Range<usize>,
    /// What takes its place. It is empty for what follows the path.
    by: &'static str,
    /// Where the path ends, and whether its last name is a folder of people.
    end: usize,
    person: bool,
}
impl Cut {
    /// The same in a text with `n` more bytes before it.
    fn behind(self, n: usize) -> Self {
        Self {
            place: self.place.start + n..self.place.end + n,
            end: self.end + n,
            ..self
        }
    }
}

/// What becomes of a piece of a text that code joins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Text(String),
    /// Something that only running the code would tell stands among folders, is all that follows
    /// them, or a part of that.
    Among,
    Rest,
    Ends,
}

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
/// Whether the path goes on behind a variable that holds its beginning. Such a variable can also
/// hold all of it: `path & " / " & n & " rows"`, `"(" & path & ")"`.
fn named(more: &str) -> bool {
    let Some(first) = more.chars().next().filter(|&c| !ends(c)) else {
        return false;
    };
    let words = || more.chars().take(PATH).take_while(|&c| !ends(c));
    match first {
        '\'' | ')' | ']' | '}' | ',' | ';' | ':' | '!' | '?' | '=' | '<' | '>' => false,
        '.' => more[1..].starts_with(letter),
        _ if first.is_whitespace() => words().any(|c| c == '\\'),
        _ => true,
    }
}
/// Whether a separator stands here, and a name behind it.
fn goes_on(s: &str) -> bool {
    let n = slashes(s);
    n > 0 && s[n..].starts_with(|c| !ends(c) && c != '\'')
}
fn kept(name: &str) -> bool {
    KEPT.iter().any(|known| name.starts_with(known))
}
fn people(name: &str) -> bool {
    HOMES.iter().any(|home| home.eq_ignore_ascii_case(name))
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
        // Something gives the letter of the drive.
        b':' if before.is_some_and(mark) && slashes(&rest[1..]) > 0 && !rest.starts_with("://") => {
            Some(Start::behind(rest, 1))
        }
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
            named(more).then(|| Start::behind(rest, HOME.len_utf8()))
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
    // A name can give the separator.
    let more = rest.get(n..)?.trim_start_matches(GAP);
    (n > 0 && slashes(more) > 0).then(|| Start::behind(rest, n))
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
        let site = site || host.chars().all(mark);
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
    let mut before = s[..at].chars().next_back();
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
        let suffix = &rest[..len];
        if goes_on || !ending(suffix) {
            return None;
        }
        // Backup suffixes often label directories as well. In an
        // untyped path keep them only after an existing file name.
        // A temporary file has an extension of its own.
        let backup = ["old", "bak", "bkp"]
            .iter()
            .any(|kind| suffix.eq_ignore_ascii_case(kind));
        (!backup || ended(&s[..dot])).then_some(dot + 1 + len)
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
/// Whether a text ends like the name of a file.
pub(crate) fn ended(s: &str) -> bool {
    s.rsplit_once('.').is_some_and(|(_, end)| ending(end))
}
/// Whether it is nothing but such an ending: `pdf`, `.xlsx`, and any other one with its point.
pub(crate) fn is_ending(s: &str) -> bool {
    let short = |s: &str| s.len() < 9 && s.chars().all(|c| c.is_ascii_alphanumeric());
    ending(s) || s.strip_prefix('.').is_some_and(short)
}
/// Whether it ends like that of a document. Folders have other endings: `maria.old`.
pub(crate) fn document(name: &str) -> bool {
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    let known = DOCUMENTS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(end));
    known || ending(end) && behind(end, "xl").is_some()
}
/// Whether a name stands for several files: `*.csv`, `report?.xlsx`.
fn several(name: &str) -> bool {
    let goes_on = |at: usize| name[at + 1..].starts_with(|c| letter(c) || matches!(c, '.' | '?'));
    name.contains('*') || name.match_indices('?').any(|(at, _)| goes_on(at))
}

/// The folders of the path from `start` on, where the name behind them ends, where all that belongs
/// to the path does, and whether that name belongs to a person.
fn folders(s: &str, start: &Start, last: Last) -> (Range<usize>, usize, usize, bool) {
    let parts = |c: char| start.kind.parts(c);
    let web = start.kind == Kind::Web;
    let whole = start.from == 0 && last != Last::Unknown;
    let far = reach(s, start, last);
    let query = s[start.body..far].find(['?', '#']).filter(|_| web);
    let end = query.map_or(far, |at| start.body + at);
    let at = s[start.body..end].rfind(parts);
    let at = at.map_or(start.body, |at| start.body + at + 1);
    let name = &s[at..end];
    let above = s[start.body..at].trim_end_matches(parts);
    let depth = above.split(parts).filter(|name| !name.is_empty()).count();
    let above = above.rsplit(parts).next().unwrap_or_default();
    let person = people(above);
    // Below `personal/` stand the names of people, and in other stores their numbers.
    let store = web && (depth < 2 || above.eq_ignore_ascii_case("personal"));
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
    // Only running the code tells all of the name, which can also begin with a variable:
    // `path & "_old"`.
    let open = name.contains(mark) || at == start.body && s[..at].ends_with(HOME);
    let found = if name.is_empty() {
        None
    } else if person {
        let known = known.filter(|_| !name.contains(' ') && document(name));
        let rest = open && whole && last == Last::File;
        (rest || known.is_some()).then_some((at, end))
    } else if whole && !(web && (last == Last::Folder || store || query.is_some())) {
        let keeps = match last {
            Last::File => open || known.is_some() || depth > 1 || !start.host,
            _ => several(name),
        };
        keeps.then_some((at, end))
    } else if let Some(len) = known {
        Some((at, at + len))
    } else if open {
        Some((at, end))
    } else {
        // Words can follow the name, with a slash of their own: `C:\a\b.txt and/or c`.
        let slash = s[start.body..end].rfind('\\').filter(|_| !web);
        slash.and_then(|slash| {
            let at = start.body + slash + 1;
            file(&s[at..end]).map(|len| (at, at + len))
        })
    };
    // An address can name the person again behind its question mark.
    let tail = |name: usize| match query {
        Some(_) => {
            let done = |c: char| c.is_whitespace() || c == ']';
            name + s[name..far].find(done).unwrap_or(far - name)
        }
        None => name,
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
        return (start.from..end, end, tail(end), person);
    };
    let parted = s[start.from..name].ends_with(parts);
    (
        start.from..name - usize::from(parted),
        end,
        tail(end),
        person,
    )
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
        let (place, name, end, person) = folders(s, &start, last);
        let cut = |place, by| Cut {
            place,
            by,
            end: name,
            person,
        };
        found.push(cut(place, FOLDER));
        if end > name {
            found.push(cut(name..end, ""));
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

/// Whether a text is a drive or a variable of the system, and nothing else: `C:`, `%TEMP%`.
pub(crate) fn root(s: &str) -> bool {
    let disk = s.strip_prefix("file:///").unwrap_or(s);
    let drive = matches!(disk.as_bytes(), [disk, b':'] if disk.is_ascii_alphabetic());
    let variable = s.starts_with(['%', '$']) && s.len() < 32 && !s.contains(['\\', '/']);
    drive || variable && local(&format!("{s}\\xy"))
}

/// Whether what follows a text belongs to a local path that begins it: `C:\`, `C:`, `~/`.
pub(crate) fn opens(s: &str) -> bool {
    let slash = s.ends_with(['\\', '/']) && s.len() < 32;
    local(s) || root(s) || slash && local(&format!("{s}xy"))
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
    for cut in found {
        out.push_str(&s[done..cut.place.start]);
        out.push_str(cut.by);
        done = cut.place.end;
    }
    out.push_str(&s[done..]);
    out.into()
}

/// Whether a variable of the system names a folder.
pub(crate) fn of_system(name: &str) -> bool {
    let known = |known: &&str| known.eq_ignore_ascii_case(name) && **known != *"username";
    VARIABLES.iter().any(known)
}

/// Whether a piece holds words that follow a path, and nothing of its name:
/// `folder & " was not found"`. Before it stands `head`, and `rest` begins with it. `told` says that
/// words stand before the path, too, or that people read all of it, and `whole` that the path is
/// complete.
fn words(text: &str, head: &str, rest: &str, told: bool, whole: bool) -> bool {
    let Some(first) = text.chars().next() else {
        return false;
    };
    let free = match first {
        '.' => !text[1..].starts_with(letter),
        _ => first.is_whitespace() || ",;:!?=<>'’)]}".contains(first),
    };
    let words = match text.chars().find(|c| c.is_alphabetic()) {
        Some(c) if free => told || c.is_lowercase(),
        // Some scripts have neither capitals nor blanks between the words.
        Some(c) => told && whole && c == first && !c.is_lowercase() && !c.is_uppercase(),
        None => told && whole && free && !text.trim().is_empty(),
    };
    if !words {
        return false;
    }
    let done = |&(at, c): &(usize, char)| at > PATH || ends(c) || c == HOME;
    let end = rest.char_indices().find(done).map(|(at, _)| at);
    let line = &rest[..end.unwrap_or(rest.len())];
    let parts = line.contains('\\') || line.contains('/') && !head.contains('\\');
    !parts && file(line).is_none()
}

/// The same for the pieces of a text that code joins: what becomes of each one that changes, and
/// where the gaps stand. Without a local path there is nothing.
pub(crate) fn joined(pieces: &[Piece<'_>], stands: Stands, last: Last) -> Vec<(usize, Change)> {
    let mut whole = String::new();
    let mut places = Vec::with_capacity(pieces.len());
    for piece in pieces {
        let from = whole.len();
        match piece {
            Piece::Text(text) => whole.push_str(text),
            Piece::Value(value) => value.put(&mut whole),
        }
        places.push(from..whole.len());
    }
    if !may(&whole) && !whole.contains(HOME) {
        return vec![];
    }
    let told = match stands {
        Stands::Alone => begins(&whole, 0, 0, false, last).is_none_or(|start| start.from > 0),
        _ => stands == Stands::Told,
    };
    let free = last == Last::Unknown && matches!(stands, Stands::Alone | Stands::Told);
    let ends = (1..pieces.len()).filter_map(|i| {
        let Piece::Text(text) = pieces[i] else {
            return None;
        };
        let (head, rest) = whole.split_at(places[i].start);
        // In a message a variable gives all of its path.
        let given = matches!(pieces[i - 1], Piece::Value(value) if value.home);
        let given = given && stands == Stands::Told;
        let words = free && words(text, head, rest, told, given || head.ends_with(letter));
        words.then_some(places[i].start)
    });
    let (mut found, mut from) = (vec![], 0);
    for end in ends.chain([whole.len()]) {
        let cuts = cuts(&whole[from..end], last).into_iter();
        found.extend(cuts.map(|cut| cut.behind(from)));
        from = end;
    }
    let parts = |c: char| matches!(c, '\\' | '/');
    let (mut changed, mut first) = (vec![], 0);
    for (i, (piece, place)) in pieces.iter().zip(places).enumerate() {
        while found
            .get(first)
            .is_some_and(|cut| cut.place.end <= place.start)
        {
            first += 1;
        }
        match piece {
            Piece::Text(text) => {
                let out = without(text, place, &found[first..]);
                changed.extend(out.map(|text| (i, Change::Text(text))));
            }
            Piece::Value(value) if !value.home => {
                let begun = |cut: &&Cut| !cut.by.is_empty() && cut.place.start <= place.start;
                let path = found[..found.len().min(first + 1)].iter().rfind(begun);
                if let Some(cut) = path.filter(|cut| place.start < cut.end) {
                    let name = whole[cut.place.end..cut.end].trim_start_matches(parts);
                    let folder = cut.person || place.start < cut.place.end;
                    let alone = place.start + name.len() <= cut.end && place.end >= cut.end;
                    // A text that ends the path with a separator of its own. The others that the
                    // same variable holds may have none.
                    let above = whole[..place.start].trim_end_matches(parts);
                    let person = people(above.rsplit(parts).next().unwrap_or_default());
                    let last = value.closed && place.end == cut.end && last != Last::Folder;
                    let change = if last && !person {
                        Change::Rest
                    } else if place.end <= cut.place.end || folder && !value.ends() {
                        Change::Among
                    } else if alone || name.chars().all(mark) {
                        Change::Rest
                    } else {
                        Change::Ends
                    };
                    changed.push((i, change));
                }
            }
            Piece::Value(_) => (),
        }
    }
    changed
}

/// One of the pieces, which stands at `place`, without what is cut out of all of them.
fn without(text: &str, place: Range<usize>, found: &[Cut]) -> Option<String> {
    let parts = |c: char| matches!(c, '\\' | '/');
    let (mut out, mut done) = (String::new(), 0);
    let here = found.iter().take_while(|cut| cut.place.start < place.end);
    for Cut { place: cut, by, .. } in here {
        let from = cut.start.max(place.start) - place.start;
        let to = cut.end.min(place.end) - place.start;
        let inside = &text[from..to];
        out.push_str(&text[done..from]);
        done = to;
        // The separators between two pieces stay, and so does all that names nothing.
        if by.is_empty() || !inside.contains(char::is_alphanumeric) {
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
    (out != text).then_some(out)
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
    fn temporary_files_and_backup_folders_have_different_endings() {
        for (from, to) in [
            (r"C:\Work\reports\snapshot.TMP", r"[folder]\snapshot.TMP"),
            (r"Z:\Archive\person.bak\rates.tmp", r"[folder]\rates.tmp"),
            ("/var/tmp/cache.tmp", "[folder]/cache.tmp"),
            (r"C:\Work\costs.xlsx.OLD", r"[folder]\costs.xlsx.OLD"),
        ] {
            assert_eq!(text(from), to, "{from}");
            assert_eq!(text(to), to);
            assert_eq!(path(from, Last::Folder), "[folder]");
        }
        for from in [
            r"C:\Users\person.tmp",
            r"D:\Teams\person.oLd",
            r"D:\Teams\person.BAK",
            r"D:\Teams\person.bkp",
        ] {
            assert_eq!(text(from), "[folder]", "{from}");
        }
        assert_eq!(
            path(r"C:\Data\ledger.bak", Last::File),
            r"[folder]\ledger.bak"
        );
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
            (
                "https://a-my.sharepoint.com/personal/zebra/Documents/prices.",
                Last::File,
                "[folder]/prices.",
            ),
            (
                "https://a-my.sharepoint.com/personal/zebra/Documents",
                Last::Folder,
                "[folder]",
            ),
            (
                "https://a-my.sharepoint.com/personal/maria_zebra",
                Last::File,
                "[folder]",
            ),
            (
                "https://a-my.sharepoint.com/my?id=%2Fpersonal%2Fmaria",
                Last::File,
                "[folder]",
            ),
            (
                "https://d.docs.live.net/7f3a/prices",
                Last::File,
                "[folder]/prices",
            ),
            ("https://d.docs.live.net/7f3a", Last::File, "[folder]"),
        ] {
            assert_eq!(path(from, last), to, "{from}");
        }
    }

    #[test]
    fn some_texts_can_only_begin_a_path() {
        for s in [
            "C:",
            r"C:\",
            "~/",
            "/Users/",
            r"\\",
            r"\\server\",
            "file:///",
            "file:///C:",
            "%USERPROFILE%",
            "%HomeDrive%%HomePath%",
            "$HOME",
            "$env:TEMP",
        ] {
            assert!(opens(s), "{s}");
        }
        for s in [
            "", "C", "~", "%", "100%", "%x%", "$", "$A$1", "/", r"\", r"Data\",
        ] {
            assert!(!opens(s), "{s}");
        }
        for s in ["C:", "file:///C:", "%USERPROFILE%", "$HOME", "$env:TEMP"] {
            assert!(root(s), "{s}");
        }
        for s in [
            r"C:\",
            r"%TEMP%\zebra\",
            "$HOME/zebra",
            "%x%",
            "http:",
            "file:",
            "",
        ] {
            assert!(!root(s), "{s}");
        }
    }

    #[test]
    fn folders_go_from_all_pieces_of_a_path() {
        use Piece::{Text, Value as Known};
        const GAP: Piece = Known(Value::GAP);
        const HOME: Piece = Known(Value::HOME);
        const PARTED: Piece = Known(Value {
            parted: true,
            ..Value::GAP
        });
        const NAMED: Piece = Known(Value {
            named: true,
            ..Value::GAP
        });
        const CLOSED: Piece = Known(Value {
            closed: true,
            ..Value::GAP
        });
        const FOLDERS: Piece = Known(Value {
            closed: true,
            ..Value::HOME
        });
        let show = |pieces: &[Piece], last| {
            let show = |piece: &Piece| match piece {
                Text(text) => text.to_string(),
                Known(value) => (if value.home { "Home" } else { "Gap" }).into(),
            };
            let mut all: Vec<_> = pieces.iter().map(show).collect();
            for (i, change) in joined(pieces, Stands::Alone, last) {
                all[i] = match change {
                    Change::Text(text) => text,
                    other => format!("{other:?}"),
                };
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
                &[Text(r"C:\Users\"), GAP, Text(r"\Zebra\sales.csv")],
                Last::Unknown,
                r"[folder]\ & Among & \[folder]\sales.csv",
            ),
            (
                &[Text(r"C:\zebra\"), GAP],
                Last::Unknown,
                r"[folder]\ & Rest",
            ),
            (
                &[Text(r"C:\zebra\"), GAP],
                Last::Folder,
                r"[folder]\ & Among",
            ),
            // Of the texts that a variable holds some end with a separator, and others do not.
            (
                &[Text(r"C:\zebra\"), CLOSED],
                Last::Unknown,
                r"[folder]\ & Rest",
            ),
            (
                &[Text(r"C:\zebra\"), CLOSED],
                Last::Folder,
                r"[folder]\ & Among",
            ),
            (
                &[Text(r"C:\Users\"), CLOSED],
                Last::Unknown,
                r"[folder]\ & Among",
            ),
            // The folder of a person, and all that follows it.
            (
                &[Text(r"C:\Users\"), GAP],
                Last::Unknown,
                r"[folder]\ & Among",
            ),
            (&[Text(r"C:\Users\"), GAP], Last::File, r"[folder]\ & Among"),
            (
                &[Text(r"C:\zebra\Report "), GAP, Text(".xlsx")],
                Last::Unknown,
                r"[folder]\Report  & Ends & .xlsx",
            ),
            // The name of a file or of a folder.
            (
                &[Text(r"C:\zebra\Report "), GAP],
                Last::Unknown,
                r"[folder]\Report  & Ends",
            ),
            (
                &[Text(r"C:\zebra\Report "), GAP],
                Last::Folder,
                r"[folder] & Among",
            ),
            (
                &[HOME, Text(r"\Zebra\sales.csv")],
                Last::Unknown,
                r"Home & \[folder]\sales.csv",
            ),
            (&[HOME, Text(r"\Zebra")], Last::Unknown, r"Home & \[folder]"),
            (&[HOME, Text(r"\*.wad")], Last::Unknown, r"Home & \*.wad"),
            (&[HOME, Text("_old")], Last::Unknown, "Home & _old"),
            (&[HOME, Text("_old")], Last::Folder, "Home & [folder]"),
            (
                &[HOME, Text(r"\"), Text("Zebra"), Text(r"\"), GAP],
                Last::Unknown,
                r"Home & \ & [folder] & \ & Rest",
            ),
            (
                &[Text("File "), HOME, Text(" / rows: "), GAP],
                Last::Unknown,
                "File  & Home &  / rows:  & Gap",
            ),
            (
                &[Text("("), HOME, Text(")/"), GAP],
                Last::Unknown,
                "( & Home & )/ & Gap",
            ),
            // Words behind a path.
            (
                &[Text("File "), Text(r"C:\zebra"), Text(" was not found")],
                Last::Unknown,
                "File  & [folder] &  was not found",
            ),
            (
                &[Text(r"C:\zebra"), Text(" was not found: "), GAP],
                Last::Unknown,
                "[folder] &  was not found:  & Gap",
            ),
            (
                &[Text("資料夾 "), Text(r"C:\zebra"), Text("不存在")],
                Last::Unknown,
                "資料夾  & [folder] & 不存在",
            ),
            (
                &[Text("See "), Text(r"C:\zebra"), Text(" ("), GAP, Text(")")],
                Last::Unknown,
                "See  & [folder] &  ( & Gap & )",
            ),
            (
                &[Text("In "), FOLDERS, Text(" - please check")],
                Last::Unknown,
                "In  & Home &  - please check",
            ),
            (
                &[Text("In "), HOME, Text(r"\Zebra"), Text(", please check")],
                Last::Unknown,
                r"In  & Home & \[folder] & , please check",
            ),
            (
                &[Text("在 "), HOME, Text("找不到檔案")],
                Last::Unknown,
                "在  & Home & 找不到檔案",
            ),
            (
                &[
                    Text("From "),
                    HOME,
                    Text(" to "),
                    FOLDERS,
                    Text(r"Zebra\a.txt"),
                ],
                Last::Unknown,
                r"From  & Home &  to  & Home & [folder]\a.txt",
            ),
            // Names that go on behind a blank.
            (
                &[Text("In "), Text(r"C:\Users\maria"), Text(r" zebra\a.xlsx")],
                Last::Unknown,
                r"In  & [folder] & [folder]\a.xlsx",
            ),
            (
                &[Text(r"C:\Users\"), GAP, Text(" "), GAP],
                Last::Unknown,
                r"[folder]\ & Among &   & Among",
            ),
            (
                &[Text(r"C:\Users\Maria"), Text(" Zebra")],
                Last::Unknown,
                "[folder] & [folder]",
            ),
            (
                &[Text(r"C:\Users\maria"), Text(" zebra")],
                Last::Folder,
                "[folder] & [folder]",
            ),
            (
                &[Text("In "), Text(r"C:\zebra\Plan"), Text(" (2).xlsx")],
                Last::Unknown,
                r"In  & [folder]\Plan &  (2).xlsx",
            ),
            (
                &[Text("在 "), Text(r"C:\Users\"), Text("瑪麗亞")],
                Last::Unknown,
                r"在  & [folder]\ & [folder]",
            ),
            (
                &[HOME, Text(r" (old)\sales.csv")],
                Last::Unknown,
                r"Home & [folder]\sales.csv",
            ),
            (
                &[GAP, Text(r"\Slips\2026\"), GAP],
                Last::File,
                r"Gap & \Slips\2026\ & Gap",
            ),
            (
                &[GAP, Text(r"\Users\zebra\sales.csv")],
                Last::File,
                r"Gap & \[folder]\sales.csv",
            ),
            (
                &[Text(r"\\"), GAP, Text(r"\zebra\sales.csv")],
                Last::File,
                r"\\ & Among & \[folder]\sales.csv",
            ),
            (
                &[Text(r"Saved in C:\zebra"), Text("\r\n"), Text("Press OK")],
                Last::Unknown,
                "Saved in [folder] & \r\n & Press OK",
            ),
            (&[Text("file:///"), GAP], Last::Unknown, "file:/// & Gap"),
            (
                &[Text(r"'C:\zebra\["), GAP, Text("]Plan'!A1")],
                Last::Unknown,
                r"'[folder]\[ & Ends & ]Plan'!A1",
            ),
            (
                &[HOME, Text("sales.csv")],
                Last::Unknown,
                "Home & sales.csv",
            ),
            (
                &[Text("TEXT;"), HOME, GAP, Text(r"zebra\a.txt")],
                Last::Unknown,
                r"TEXT; & Home & Among & [folder]\a.txt",
            ),
            (
                &[Text(r"D:\Zebra"), PARTED, Text(".txt")],
                Last::Unknown,
                r"[folder] & Ends & .txt",
            ),
            (
                &[Text(r"D:\Zebra"), PARTED],
                Last::Unknown,
                r"[folder] & Rest",
            ),
            // An ending says what stands before it, and nothing about itself.
            (
                &[Text(r"D:\Zebra\"), GAP, NAMED],
                Last::Unknown,
                r"[folder]\ & Ends & Ends",
            ),
            (
                &[Text(r"D:\Zebra\"), NAMED],
                Last::Unknown,
                r"[folder]\ & Rest",
            ),
            (
                &[Text(r"D:\"), GAP, PARTED, Text(r"\a.txt")],
                Last::Unknown,
                r"[folder]\ & Among & Among & \a.txt",
            ),
            (
                &[GAP, Text(r":\Zebra\a.txt")],
                Last::Unknown,
                r"Gap & [folder]\a.txt",
            ),
            (
                &[Text("%TEMP%"), Text(r"\zebra\a.txt")],
                Last::File,
                r"[folder] & \[folder]\a.txt",
            ),
            (
                &[Text("%TEMP%"), CLOSED, Text("Zebra")],
                Last::Folder,
                "[folder] & Among & [folder]",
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
            // On a busy machine one slow reading says nothing.
            let quick = |_| {
                let start = std::time::Instant::now();
                text(&long);
                start.elapsed().as_millis() < 1500
            };
            assert!((0..5).any(quick), "{part}");
        }
    }
}
