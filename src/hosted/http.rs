//! HTTP/1.1 to one address, as far as an agent for hosted models needs it: a request with pictures goes out,
//! an answer of some thousand bytes comes back, over connections that stay open. Cryptography and the check of
//! certificates are those of rustls and of the system.
//!
//! What it never does: follow a redirect, because the key and the picture would go along; ask for a compressed
//! answer; wait longer than the request may take, however the server spends that time.
use super::proxy::Proxy;
use super::wire::{Socket, Stop, Wire, dial, tls};
use base64::{Engine, prelude::BASE64_STANDARD};
use std::{
    borrow::Cow,
    fmt,
    io::{self, ErrorKind, Read, Write},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// The most time for a connection: name, network, proxy and certificate.
const CONNECT: Duration = Duration::from_secs(10);
/// The head of an answer. Real ones have two or three thousand bytes.
const HEAD: usize = 64 << 10;
/// Ten times the longest answer of a model. It bounds what a wrong address can fill the memory with.
const ANSWER: usize = 8 << 20;
/// An idle connection older than this is not used again: many servers have closed it by then.
const IDLE: Duration = Duration::from_secs(55);
/// Pictures are encoded piece by piece into this much room. A multiple of three gives no padding inside.
const PIECE: usize = 48 << 10;

/// Why a request has no answer. The sentences name the host, never a key, a password or a picture.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Trouble {
    /// No connection was made: the name, the network, a proxy or the certificate.
    Unreached(String),
    /// The time was over.
    Late(String),
    /// There was a connection, and no whole answer came over it.
    Broken(String),
    /// The caller has ended the read.
    Ended,
}

/// The address of a server.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Address {
    pub tls: bool,
    /// Without the brackets of an IPv6 address.
    pub host: String,
    pub port: u16,
    /// The path without a slash at its end.
    pub path: String,
}

impl Address {
    /// `http://` or `https://`, a host, and no name, password, question or fragment.
    pub fn parse(url: &str) -> Option<Self> {
        let url = url.trim();
        let (scheme, rest) = url.split_once("://")?;
        let tls = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        if !rest.bytes().all(|b| b.is_ascii_graphic()) || rest.contains(['?', '#', '\\']) {
            return None;
        }
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (host, port) = split_port(authority)?;
        if host.is_empty() || authority.contains('@') {
            return None;
        }
        Some(Self {
            tls,
            host: host.to_ascii_lowercase(),
            port: port.unwrap_or(if tls { 443 } else { 80 }),
            path: path.trim_end_matches('/').to_owned(),
        })
    }

    /// The host and, where it is not the usual one, the port: what a person knows the server by.
    pub fn shown(&self) -> String {
        let usual = if self.tls { 443 } else { 80 };
        match self.port == usual {
            true => self.bracketed().into_owned(),
            false => format!("{}:{}", self.bracketed(), self.port),
        }
    }

    pub fn bracketed(&self) -> Cow<'_, str> {
        match self.host.contains(':') {
            true => format!("[{}]", self.host).into(),
            false => self.host.as_str().into(),
        }
    }
}

/// A host, which an IPv6 address has in brackets, and the port behind it.
pub(super) fn split_port(authority: &str) -> Option<(&str, Option<u16>)> {
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, port) = rest.split_once(']')?;
        host.parse::<std::net::Ipv6Addr>().ok()?;
        (
            host,
            port.strip_prefix(':').or(port.is_empty().then_some(""))?,
        )
    } else {
        authority.split_once(':').unwrap_or((authority, ""))
    };
    let port = match port {
        "" => None,
        port => Some(port.parse().ok().filter(|port| *port > 0)?),
    };
    Some((host, port))
}

/// The body of a request: text, and pictures that are written as base64 without a copy between.
#[derive(Default)]
pub(super) struct Body<'a> {
    parts: Vec<Part<'a>>,
    length: usize,
}

enum Part<'a> {
    Text(String),
    Picture(&'a [u8]),
}

impl<'a> Body<'a> {
    pub fn text(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.length += text.len();
        self.parts.push(Part::Text(text));
    }

    pub fn picture(&mut self, bytes: &'a [u8]) {
        self.length += bytes.len().div_ceil(3) * 4;
        self.parts.push(Part::Picture(bytes));
    }

    /// `head` goes out with the first piece, so that a small request is one packet.
    fn write(&self, head: &str, out: &mut impl Write, room: &mut Vec<u8>) -> io::Result<()> {
        room.clear();
        room.extend_from_slice(head.as_bytes());
        for part in &self.parts {
            match part {
                Part::Text(text) => room.extend_from_slice(text.as_bytes()),
                Part::Picture(bytes) => {
                    for piece in bytes.chunks(PIECE) {
                        let filled = room.len();
                        room.resize(filled + piece.len().div_ceil(3) * 4, 0);
                        BASE64_STANDARD
                            .encode_slice(piece, &mut room[filled..])
                            .map_err(io::Error::other)?;
                        if room.len() >= PIECE {
                            out.write_all(room)?;
                            room.clear();
                        }
                    }
                }
            }
        }
        out.write_all(room)?;
        room.clear();
        out.flush()
    }
}

/// The answer of a server, whatever its status is.
#[derive(Debug)]
pub(super) struct Reply {
    pub status: u16,
    /// The names in small letters.
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        find(&self.headers, name)
    }
}

fn find<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let mut of_name = headers.iter().filter(|(known, _)| known == name);
    of_name.next().map(|(_, value)| value.as_str())
}

/// An open connection and what was read from it beyond the last answer.
struct Connection {
    wire: Wire,
    read: Vec<u8>,
    /// Room for a request, kept so that not each one asks for it again.
    room: Vec<u8>,
    since: Instant,
}

/// Open connections to one server. All requests of an agent share them.
pub(super) struct Client {
    address: Address,
    proxy: Option<Proxy>,
    /// With the process that opened them: after a fork, two processes must not write into one connection.
    idle: Mutex<(u32, Vec<Connection>)>,
    most: usize,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Client({})", self.address.shown())
    }
}

/// One request.
pub(super) struct Request<'a> {
    /// The path and, behind a question mark, what is asked.
    pub path: &'a str,
    /// Names and values without line ends: [`allowed`] has seen them.
    pub headers: &'a [(String, String)],
    pub body: &'a Body<'a>,
    /// The time for all of it, from the first byte to the last.
    pub time: Duration,
}

/// Whether a value can stand in a head.
pub(super) fn allowed(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b == b'\t' || (b >= b' ' && b != 0x7f))
}

impl Client {
    pub fn new(address: Address, proxy: Option<Proxy>, most: usize) -> Self {
        Self {
            address,
            proxy,
            idle: Mutex::new((std::process::id(), Vec::new())),
            most,
        }
    }

    fn idle(&self) -> std::sync::MutexGuard<'_, (u32, Vec<Connection>)> {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        let here = std::process::id();
        if idle.0 != here {
            *idle = (here, Vec::new());
        }
        idle
    }

    /// The connection that was used last and is still open.
    fn open(&self) -> Option<Connection> {
        loop {
            let mut connection = self.idle().1.pop()?;
            if connection.since.elapsed() < IDLE && connection.wire.is_open() {
                return Some(connection);
            }
        }
    }

    fn keep(&self, mut connection: Connection) {
        connection.since = Instant::now();
        // The room for a large picture is not held while nothing goes out.
        connection.room.shrink_to(2 * PIECE);
        let mut idle = self.idle();
        idle.1.retain(|other| other.since.elapsed() < IDLE);
        if idle.1.len() < self.most {
            idle.1.push(connection);
        }
    }

    /// One request and its answer. A connection that the server has closed while nobody used it is no failure:
    /// the same request goes out once more over a new one.
    pub fn send(&self, request: &Request, stop: &Stop) -> Result<Reply, Trouble> {
        let until = Instant::now() + request.time;
        if let Some(connection) = self.open() {
            match self.exchange(connection, request, until, stop) {
                Err(Lost::Unheard) => {}
                Err(Lost::Trouble(trouble)) => return Err(trouble),
                Ok(reply) => return Ok(reply),
            }
        }
        let connection = self.connect(until, stop)?;
        match self.exchange(connection, request, until, stop) {
            Ok(reply) => Ok(reply),
            Err(Lost::Trouble(trouble)) => Err(trouble),
            Err(Lost::Unheard) => Err(Trouble::Broken(format!(
                "{} ended the connection without an answer",
                self.address.shown()
            ))),
        }
    }

    fn connect(&self, until: Instant, stop: &Stop) -> Result<Connection, Trouble> {
        let limit = until.min(Instant::now() + CONNECT);
        let shown = self.address.shown();
        let mut wire = match &self.proxy {
            None => Wire::Plain(
                dial(&self.address.host, self.address.port, limit, stop).map_err(|trouble| {
                    trouble.map(|why| format!("{shown} cannot be reached: {why}"))
                })?,
            ),
            Some(proxy) => proxy.wire(&self.address, limit, stop)?,
        };
        if self.address.tls {
            wire = tls(wire, &self.address.host, limit, stop).map_err(|trouble| {
                trouble.map(|why| format!("{shown} cannot be reached: {why}"))
            })?;
        }
        Ok(Connection {
            wire,
            read: Vec::new(),
            room: Vec::new(),
            since: Instant::now(),
        })
    }

    fn exchange(
        &self,
        mut connection: Connection,
        request: &Request,
        until: Instant,
        stop: &Stop,
    ) -> Result<Reply, Lost> {
        let _watched = stop.watch(connection.wire.socket().stream())?;
        connection.wire.socket().until = until;
        let head = self.head(request);
        let sent = (request.body).write(&head, &mut connection.wire, &mut connection.room);
        if let Err(error) = &sent {
            stop.check()?;
            if error.kind() == ErrorKind::TimedOut {
                return Err(self.late(request).into());
            }
            // A server can refuse a request before it has all of it, and close. Its answer says why.
            connection.wire.socket().until = until.min(Instant::now() + Duration::from_secs(5));
        }
        let mut reader = Reader {
            wire: &mut connection.wire,
            read: &mut connection.read,
            taken: 0,
            heard: false,
            only: sent.is_err(),
        };
        let answer = reader.reply();
        let clean = reader.taken == reader.read.len();
        let heard = reader.heard;
        stop.check()?;
        match answer {
            Ok((mut reply, again)) => {
                let between = self.proxy.as_ref().filter(|_| !self.address.tls);
                if let Some(proxy) = between.filter(|_| reply.status == 407) {
                    return Err(Trouble::Unreached(proxy.refusal(407, "")).into());
                }
                self.unpack(&mut reply)?;
                connection.read.clear();
                if again && clean && sent.is_ok() {
                    self.keep(connection);
                }
                Ok(reply)
            }
            // Not a byte came back. If the connection had been idle, the server had given it up.
            Err(Fault::Gone) if !heard => Err(Lost::Unheard),
            Err(Fault::Late) if sent.is_err() => Err(Lost::Unheard),
            Err(fault) => Err(self.told(fault, request).into()),
        }
    }

    fn head(&self, request: &Request) -> String {
        let address = &self.address;
        let mut head = String::with_capacity(512);
        head.push_str("POST ");
        // A proxy that is asked without a tunnel gets the whole address.
        let whole = self.proxy.as_ref().filter(|_| !address.tls);
        if whole.is_some() {
            head.push_str("http://");
            head.push_str(&address.shown());
        }
        head.push_str(request.path);
        head.push_str(" HTTP/1.1\r\nHost: ");
        // A caller can name another one, for a gateway that serves several.
        let is_host = |field: &&(String, String)| field.0.eq_ignore_ascii_case("host");
        let own = request.headers.iter().find(is_host);
        head.push_str(&own.map_or_else(|| address.shown(), |(_, value)| value.clone()));
        head.push_str("\r\n");
        if let Some(word) = whole.and_then(Proxy::word) {
            head.push_str(&format!("Proxy-Authorization: {word}\r\n"));
        }
        for (name, value) in request.headers.iter().filter(|field| !is_host(field)) {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str(&format!("Content-Length: {}\r\n\r\n", request.body.length));
        head
    }

    fn late(&self, request: &Request) -> Trouble {
        let seconds = request.time.as_secs_f64();
        let seconds = match seconds < 10.0 && seconds.fract() != 0.0 {
            true => format!("{seconds:.1}"),
            false => format!("{seconds:.0}"),
        };
        let shown = self.address.shown();
        let s = if seconds == "1" { "" } else { "s" };
        Trouble::Late(format!("{shown} gave no answer within {seconds} second{s}"))
    }

    fn told(&self, fault: Fault, request: &Request) -> Trouble {
        let shown = self.address.shown();
        Trouble::Broken(match fault {
            Fault::Late => return self.late(request),
            Fault::Gone => format!("{shown} ended the connection in the middle of its answer"),
            Fault::Head => format!("{shown} answered with something that is not HTTP"),
            Fault::Long(what, most) => {
                format!("{shown} sent {what} of more than {}", size(most))
            }
            Fault::Length => format!("{shown} answered with two lengths for the same answer"),
            Fault::Chunk => format!("{shown} sent an answer whose pieces do not fit together"),
            Fault::Io(error) => format!("The connection to {shown} broke off ({error})"),
        })
    }

    /// Nobody asked for a compressed answer. One that comes all the same is unpacked where that is easy.
    fn unpack(&self, reply: &mut Reply) -> Result<(), Lost> {
        let packed = ["transfer-encoding", "content-encoding"].map(|name| {
            let coding = reply.header(name).unwrap_or_default().to_ascii_lowercase();
            let mut names = coding.split(',').map(str::trim);
            names
                .find(|name| !matches!(*name, "" | "identity" | "chunked"))
                .map(str::to_owned)
        });
        for name in packed.into_iter().flatten() {
            let mut plain = Vec::new();
            let bytes = std::mem::take(&mut reply.body);
            let most = ANSWER as u64 + 1;
            let read = match name.as_str() {
                "gzip" | "x-gzip" => flate2::read::MultiGzDecoder::new(&*bytes)
                    .take(most)
                    .read_to_end(&mut plain),
                "deflate" => flate2::read::ZlibDecoder::new(&*bytes)
                    .take(most)
                    .read_to_end(&mut plain),
                _ => Err(ErrorKind::Unsupported.into()),
            };
            let shown = self.address.shown();
            reply.body = match read {
                Ok(_) if plain.len() <= ANSWER => plain,
                Ok(_) => {
                    let most = size(ANSWER);
                    let told = format!("{shown} sent a compressed answer of more than {most}");
                    return Err(Trouble::Broken(told).into());
                }
                // A refusal says enough with its status.
                Err(_) if reply.status >= 300 => Vec::new(),
                Err(_) => {
                    // The name is the server's own word: only one that is known is repeated.
                    let names = ["br", "zstd", "compress", "deflate", "gzip"];
                    let known = names.contains(&name.as_str());
                    let name = if known {
                        format!(" ({name})")
                    } else {
                        String::new()
                    };
                    let told = format!(
                        "{shown} sent a compressed answer{name} that nobody asked for and that cannot be unpacked"
                    );
                    return Err(Trouble::Broken(told).into());
                }
            };
        }
        Ok(())
    }
}

fn size(bytes: usize) -> String {
    match bytes >> 20 {
        0 => format!("{} KiB", bytes >> 10),
        mib => format!("{mib} MiB"),
    }
}

impl Trouble {
    /// The same trouble with its sentence put into another one.
    pub fn map(self, sentence: impl FnOnce(String) -> String) -> Self {
        match self {
            Trouble::Unreached(why) => Trouble::Unreached(sentence(why)),
            Trouble::Late(why) => Trouble::Late(sentence(why)),
            Trouble::Broken(why) => Trouble::Broken(sentence(why)),
            Trouble::Ended => Trouble::Ended,
        }
    }
}

enum Lost {
    /// The connection had ended before the server heard the request.
    Unheard,
    Trouble(Trouble),
}

impl From<Trouble> for Lost {
    fn from(trouble: Trouble) -> Self {
        Lost::Trouble(trouble)
    }
}

/// What is wrong with an answer.
#[derive(Debug)]
pub(super) enum Fault {
    Late,
    /// The connection ended before the answer was through.
    Gone,
    Head,
    Long(&'static str, usize),
    Length,
    Chunk,
    Io(ErrorKind),
}

/// Reads one answer after the other from a connection.
pub(super) struct Reader<'a> {
    pub wire: &'a mut Wire,
    pub read: &'a mut Vec<u8>,
    /// How much of `read` belongs to what was taken already.
    pub taken: usize,
    /// Whether any byte has come.
    pub heard: bool,
    /// The server takes nothing more. What it has said can still be read.
    pub only: bool,
}

/// A head: the version (0 or 1), the status and the fields.
pub(super) type Head = (u8, u16, Vec<(String, String)>);

impl Reader<'_> {
    /// Waits for more bytes. False at the end of the connection.
    fn more(&mut self) -> Result<bool, Fault> {
        let filled = self.read.len();
        self.read.resize(filled + (16 << 10), 0);
        let room = &mut self.read[filled..];
        let read = match self.only {
            true => self.wire.read_only(room),
            false => self.wire.read(room),
        };
        self.read.truncate(filled + *read.as_ref().unwrap_or(&0));
        match read {
            Ok(count) => {
                self.heard |= count > 0;
                Ok(count > 0)
            }
            Err(error) => match error.kind() {
                ErrorKind::TimedOut | ErrorKind::WouldBlock => Err(Fault::Late),
                // Some servers end TLS without a word, and some systems call an end a reset.
                ErrorKind::UnexpectedEof
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::BrokenPipe
                | ErrorKind::NotConnected => Ok(false),
                kind => Err(Fault::Io(kind)),
            },
        }
    }

    fn left(&self) -> &[u8] {
        &self.read[self.taken..]
    }

    /// The next line without its end.
    fn line(&mut self, what: &'static str, most: usize) -> Result<String, Fault> {
        let mut seen = 0;
        loop {
            let left = self.left();
            if let Some(end) = left[seen..].iter().position(|b| *b == b'\n') {
                let end = seen + end;
                if end > most {
                    return Err(Fault::Long(what, most));
                }
                let line = left[..end].strip_suffix(b"\r").unwrap_or(&left[..end]);
                let line = String::from_utf8_lossy(line).into_owned();
                self.taken += end + 1;
                return Ok(line);
            }
            seen = left.len();
            if seen > most {
                return Err(Fault::Long(what, most));
            }
            if !self.more()? {
                return Err(Fault::Gone);
            }
        }
    }

    pub fn head(&mut self) -> Result<Head, Fault> {
        const WHAT: &str = "a head";
        let begun = self.taken;
        let first = self.line(WHAT, HEAD)?;
        let status = first.strip_prefix("HTTP/1.").ok_or(Fault::Head)?;
        let (version, status) = status.split_once(' ').ok_or(Fault::Head)?;
        let version = version
            .parse()
            .ok()
            .filter(|v| *v < 10)
            .ok_or(Fault::Head)?;
        let status = status.trim_start();
        let code = status.split(' ').next().unwrap_or_default();
        let code = code
            .parse::<u16>()
            .ok()
            .filter(|code| (100..600).contains(code));
        let code = code.ok_or(Fault::Head)?;
        let mut fields: Vec<(String, String)> = Vec::new();
        loop {
            let line = self.line(WHAT, HEAD)?;
            if self.taken - begun > HEAD {
                return Err(Fault::Long(WHAT, HEAD));
            }
            if line.is_empty() {
                return Ok((version, code, fields));
            }
            if line.starts_with([' ', '\t']) {
                // An old way to write a long value.
                if let Some((_, value)) = fields.last_mut() {
                    value.push(' ');
                    value.push_str(line.trim());
                }
                continue;
            }
            let (name, value) = line.split_once(':').ok_or(Fault::Head)?;
            fields.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }

    /// The answer, and whether the connection can be used again.
    fn reply(&mut self) -> Result<(Reply, bool), Fault> {
        // "Go on" and early hints come before the answer. So many of them are no server's.
        for _ in 0..20 {
            let (version, status, headers) = self.head()?;
            if status == 101 {
                return Err(Fault::Head);
            }
            if status < 200 {
                continue;
            }
            let word = find(&headers, "connection")
                .unwrap_or_default()
                .to_ascii_lowercase();
            let mut again = match version {
                0 => word.contains("keep-alive"),
                _ => !word.contains("close"),
            };
            let coded = find(&headers, "transfer-encoding").map(str::to_ascii_lowercase);
            let body = if matches!(status, 204 | 304) {
                Vec::new()
            } else if let Some(coding) = coded {
                // A length beside the pieces does not count, and such a connection ends here.
                again &= find(&headers, "content-length").is_none();
                match coding.split(',').next_back().map(str::trim) {
                    Some("chunked") => self.pieces()?,
                    _ => {
                        again = false;
                        self.rest()?
                    }
                }
            } else if let Some(length) = length(&headers)? {
                self.exactly(length)?
            } else {
                again = false;
                self.rest()?
            };
            let reply = Reply {
                status,
                headers,
                body,
            };
            return Ok((reply, again));
        }
        Err(Fault::Head)
    }

    fn exactly(&mut self, length: usize) -> Result<Vec<u8>, Fault> {
        if length > ANSWER {
            return Err(Fault::Long("an answer", ANSWER));
        }
        while self.left().len() < length {
            if !self.more()? {
                return Err(Fault::Gone);
            }
        }
        let body = self.left()[..length].to_vec();
        self.taken += length;
        Ok(body)
    }

    /// Everything until the server ends the connection.
    fn rest(&mut self) -> Result<Vec<u8>, Fault> {
        while self.more()? {
            if self.left().len() > ANSWER {
                return Err(Fault::Long("an answer", ANSWER));
            }
        }
        let body = self.left().to_vec();
        self.taken = self.read.len();
        Ok(body)
    }

    fn pieces(&mut self) -> Result<Vec<u8>, Fault> {
        let mut body = Vec::new();
        loop {
            let line = self.line("the length of a piece", 4 << 10)?;
            let digits = line.split(';').next().unwrap_or_default().trim();
            // from_str_radix takes a sign as well.
            let hex = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit());
            let length = hex.then(|| usize::from_str_radix(digits, 16).unwrap_or(usize::MAX));
            let length = length.ok_or(Fault::Chunk)?;
            if length == 0 {
                break;
            }
            if length > ANSWER - body.len() {
                return Err(Fault::Long("an answer", ANSWER));
            }
            body.extend(self.exactly(length)?);
            if !self
                .line("the end of a piece", 2)
                .map_err(|fault| match fault {
                    Fault::Long(..) => Fault::Chunk,
                    fault => fault,
                })?
                .is_empty()
            {
                return Err(Fault::Chunk);
            }
            // What was taken need not be held until the last piece.
            self.read.drain(..self.taken);
            self.taken = 0;
        }
        // Fields can follow, and nobody needs them.
        let begun = self.taken;
        while !self.line("fields behind an answer", HEAD)?.is_empty() {
            if self.taken - begun > HEAD {
                return Err(Fault::Long("fields behind an answer", HEAD));
            }
        }
        Ok(body)
    }
}

/// The length that a head names. The same one twice is one length, two different ones are none.
fn length(headers: &[(String, String)]) -> Result<Option<usize>, Fault> {
    let named = headers.iter().filter(|(name, _)| name == "content-length");
    let mut found = None;
    for value in named.flat_map(|(_, value)| value.split(',')) {
        let value = value.trim();
        if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Fault::Length);
        }
        let length = value.parse().unwrap_or(usize::MAX);
        if found.is_some_and(|other| other != length) {
            return Err(Fault::Length);
        }
        found = Some(length);
    }
    Ok(found)
}

/// Asks a proxy for a way to a server. `wire` leads to the proxy.
pub(super) fn tunnel(wire: &mut Wire, address: &Address, word: Option<&str>) -> Result<u16, Fault> {
    let place = format!("{}:{}", address.bracketed(), address.port);
    let mut head = format!("CONNECT {place} HTTP/1.1\r\nHost: {place}\r\n");
    if let Some(word) = word {
        head.push_str(&format!("Proxy-Authorization: {word}\r\n"));
    }
    head.push_str("\r\n");
    let written = wire.write_all(head.as_bytes()).and_then(|()| wire.flush());
    if let Err(error) = written {
        return Err(match error.kind() {
            ErrorKind::TimedOut => Fault::Late,
            _ => Fault::Gone,
        });
    }
    let mut read = Vec::new();
    let mut reader = Reader {
        wire,
        read: &mut read,
        taken: 0,
        heard: false,
        only: false,
    };
    loop {
        let (_, status, _) = reader.head()?;
        if status >= 200 {
            // The server behind the proxy speaks only after it was spoken to.
            let quiet = reader.taken == reader.read.len();
            return if quiet || status >= 300 {
                Ok(status)
            } else {
                Err(Fault::Head)
            };
        }
    }
}

/// The socket of a wire, for the deadline of what comes next.
impl Wire {
    pub fn until(&mut self, until: Instant) -> &mut Socket {
        let socket = self.socket();
        socket.until = until;
        socket
    }
}
