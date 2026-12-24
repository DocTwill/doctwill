//! The bytes of a connection: a socket whose every wait has an end, TLS over it, and a way to end all waits from
//! outside.
use super::http::Trouble;
use rustls::{
    CertificateError, ClientConfig, ClientConnection, StreamOwned,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// How long a step that cannot be ended from outside goes unlooked at.
const LOOK: Duration = Duration::from_millis(40);
/// No wait on a socket goes on longer without a look whether the read has ended. On Windows a wait that has begun does
/// not notice that another thread shuts the socket down.
const PIECE: Duration = Duration::from_millis(100);
/// After so long without a connection the next address of a name is tried beside the first one.
const NEXT_ADDRESS: Duration = Duration::from_millis(250);

/// Ends the waiting of the requests of one read, wherever they stand.
#[derive(Default)]
pub(super) struct Stop {
    ended: Arc<AtomicBool>,
    sockets: Mutex<Vec<Arc<TcpStream>>>,
}

/// As long as it lives, the end of a read ends the waits on this socket.
pub(super) struct Watched<'a> {
    stop: &'a Stop,
    stream: Arc<TcpStream>,
}

impl Stop {
    pub fn check(&self) -> Result<(), Trouble> {
        match self.ended.load(Ordering::SeqCst) {
            true => Err(Trouble::Ended),
            false => Ok(()),
        }
    }

    pub fn end(&self) {
        self.ended.store(true, Ordering::SeqCst);
        for stream in self.sockets().iter() {
            // One that is closed already has nothing to end.
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// The end as a wait on Windows meets it.
    #[cfg(test)]
    pub fn only_say_so(&self) {
        self.ended.store(true, Ordering::SeqCst);
    }

    fn sockets(&self) -> std::sync::MutexGuard<'_, Vec<Arc<TcpStream>>> {
        self.sockets.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn watch(&self, socket: &mut Socket) -> Result<Watched<'_>, Trouble> {
        socket.ended = self.ended.clone();
        let stream = socket.stream.clone();
        self.sockets().push(stream.clone());
        let watched = Watched { stop: self, stream };
        // An end that came before the socket was on the list has not seen it.
        self.check().map(|()| watched)
    }
}

impl Drop for Watched<'_> {
    fn drop(&mut self) {
        let mut sockets = self.stop.sockets();
        if let Some(place) = sockets.iter().position(|s| Arc::ptr_eq(s, &self.stream)) {
            sockets.swap_remove(place);
        }
    }
}

/// A socket whose reads and writes end at `until`, or when the read that it belongs to has ended.
pub(super) struct Socket {
    stream: Arc<TcpStream>,
    pub until: Instant,
    ended: Arc<AtomicBool>,
    /// Whether it waits for bytes at all.
    patient: bool,
}

impl Socket {
    fn new(stream: TcpStream, until: Instant) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        // A model can think for minutes, and a router forgets a connection on which nothing moves.
        let signs = socket2::TcpKeepalive::new()
            .with_time(Duration::from_secs(60))
            .with_interval(Duration::from_secs(60));
        socket2::SockRef::from(&stream).set_tcp_keepalive(&signs)?;
        Ok(Self {
            stream: Arc::new(stream),
            until,
            ended: Arc::default(),
            patient: true,
        })
    }

    /// How long the next piece of a wait may be.
    fn piece(&self) -> io::Result<Duration> {
        if self.ended.load(Ordering::SeqCst) {
            return Err(ErrorKind::ConnectionAborted.into());
        }
        match self.until.saturating_duration_since(Instant::now()) {
            left if left.is_zero() => Err(ErrorKind::TimedOut.into()),
            left => Ok(left.min(PIECE)),
        }
    }
}

impl Socket {
    /// Windows does not say how much of a write is done when its time is over. So nothing waits in a write there: what
    /// the system does not take at once is offered again.
    pub fn offer(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream.set_nonblocking(true)?;
        let mut pause = Duration::from_millis(1);
        let written = loop {
            match (&*self.stream).write(bytes) {
                Err(error) if on(&error) => {}
                written => break written,
            }
            match self.piece() {
                Ok(piece) => thread::sleep(pause.min(piece)),
                Err(error) => break Err(error),
            }
            pause = (2 * pause).min(Duration::from_millis(10));
        };
        self.stream.set_nonblocking(false)?;
        written
    }
}

/// Whether a piece of a wait is over, for which systems have different names, or was disturbed.
fn on(error: &io::Error) -> bool {
    use ErrorKind::{Interrupted, TimedOut, WouldBlock};
    matches!(error.kind(), Interrupted | TimedOut | WouldBlock)
}

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            // macOS refuses a new time limit for a connection that the server has closed. Its last bytes can
            // still be read.
            let _ = self.stream.set_read_timeout(Some(self.piece()?));
            // Windows does not say what becomes of bytes that come when a wait for them ends. A look takes none, and
            // what it has seen can be read without a wait.
            match self.stream.peek(&mut [0]) {
                Err(error) if on(&error) && self.patient => {}
                Err(error) if on(&error) => return Err(ErrorKind::TimedOut.into()),
                Err(error) => return Err(error),
                Ok(_) => return (&*self.stream).read(buffer),
            }
        }
    }
}

impl Write for Socket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if cfg!(windows) {
            return self.offer(bytes);
        }
        loop {
            let _ = self.stream.set_write_timeout(Some(self.piece()?));
            match (&*self.stream).write(bytes) {
                Err(error) if on(&error) => {}
                written => return written,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A connection, plain or with TLS. A proxy that is itself reached by TLS gives TLS inside of TLS.
pub(super) enum Wire {
    Plain(Socket),
    Tls(Box<StreamOwned<ClientConnection, Wire>>),
}

impl Wire {
    pub fn socket(&mut self) -> &mut Socket {
        match self {
            Wire::Plain(socket) => socket,
            Wire::Tls(tls) => tls.sock.socket(),
        }
    }

    /// Reads without writing first. TLS wants to send what is left of a request before it reads, and a server that
    /// has closed takes nothing more.
    pub fn read_only(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Wire::Tls(tls) = self else {
            return self.read(buffer);
        };
        loop {
            match tls.conn.reader().read(buffer) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                read => return read,
            }
            if tls.conn.read_tls(&mut tls.sock)? == 0 {
                return Ok(0);
            }
            tls.conn.process_new_packets().map_err(io::Error::other)?;
        }
    }

    /// Whether an idle connection can still be used: the server has neither closed it nor said anything.
    pub fn is_open(&mut self) -> bool {
        let socket = self.socket();
        socket.until = Instant::now() + Duration::from_secs(1);
        // The read that it served before has gone.
        socket.ended = Arc::default();
        socket.patient = false;
        let stream = socket.stream.clone();
        if stream.set_nonblocking(true).is_err() {
            return false;
        }
        // Tickets for later connections can lie there. rustls takes them, and they are no answer.
        let quiet = match self.read(&mut [0]) {
            Err(error) => error.kind() == ErrorKind::TimedOut,
            Ok(_) => false,
        };
        self.socket().patient = true;
        stream.set_nonblocking(false).is_ok() && quiet
    }
}

impl Read for Wire {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Wire::Plain(socket) => socket.read(buffer),
            Wire::Tls(tls) => tls.read(buffer),
        }
    }
}

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Wire::Plain(socket) => socket.write(bytes),
            Wire::Tls(tls) => tls.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Wire::Plain(socket) => socket.flush(),
            Wire::Tls(tls) => tls.flush(),
        }
    }
}

/// What a thread beside this one has found, unless the time is over (None) or the read has ended.
fn wait<T>(found: &Receiver<T>, until: Instant, stop: &Stop) -> Result<Option<T>, Trouble> {
    loop {
        stop.check()?;
        let left = until.saturating_duration_since(Instant::now());
        match found.recv_timeout(left.min(LOOK)) {
            Ok(value) => return Ok(Some(value)),
            Err(RecvTimeoutError::Timeout) if left > LOOK => {}
            Err(_) => return Ok(None),
        }
    }
}

/// Work that no other thread can end. Nobody waits for it when it is not needed any more.
fn beside(work: impl FnOnce() + Send + 'static) -> Result<(), Trouble> {
    let thread = thread::Builder::new().name("doctwill-connect".into());
    let started = thread.stack_size(512 << 10).spawn(work);
    started
        .map(|_| ())
        .map_err(|_| Trouble::Unreached("this process can start no more threads".into()))
}

/// The addresses of both kinds in turn, beginning with the one that the system prefers.
fn in_turn(found: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let first = found.first().is_some_and(SocketAddr::is_ipv6);
    let (one, other): (Vec<_>, Vec<_>) = found.into_iter().partition(|a| a.is_ipv6() == first);
    let (mut one, mut other) = (one.into_iter(), other.into_iter());
    let mut all = Vec::new();
    loop {
        let two = [one.next(), other.next()];
        if two == [None, None] {
            return all;
        }
        all.extend(two.into_iter().flatten());
    }
}

/// A sentence about a wait that is over.
fn late(what: &str, begun: Instant, until: Instant) -> Trouble {
    let seconds = until.saturating_duration_since(begun).as_secs_f64().ceil();
    Trouble::Unreached(format!("{what} within {seconds} seconds"))
}

/// A connection to a host, over the first of its addresses that answers.
pub(super) fn dial(host: &str, port: u16, until: Instant, stop: &Stop) -> Result<Socket, Trouble> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return dial_any(vec![SocketAddr::new(address, port)], until, stop);
    }
    let begun = Instant::now();
    let (sender, found) = channel();
    let name = host.to_owned();
    beside(move || {
        let found = (name.as_str(), port).to_socket_addrs();
        let _ = sender.send(found.map(Iterator::collect::<Vec<_>>));
    })?;
    match wait(&found, until, stop)? {
        Some(Ok(found)) if !found.is_empty() => dial_any(in_turn(found), until, stop),
        Some(_) => Err(Trouble::Unreached("its name is not known here".into())),
        None => Err(late("its name was not found", begun, until)),
    }
}

/// Tries one address after the other, and the next one beside the last where that takes long.
pub(super) fn dial_any(
    addresses: Vec<SocketAddr>,
    until: Instant,
    stop: &Stop,
) -> Result<Socket, Trouble> {
    let begun = Instant::now();
    let (sender, tried) = channel();
    let (mut under_way, mut next_at, mut why) = (0, begun, None);
    let mut left = addresses.into_iter().peekable();
    loop {
        if (under_way == 0 || Instant::now() >= next_at)
            && let Some(address) = left.next()
        {
            let sender = sender.clone();
            let time = until.saturating_duration_since(Instant::now());
            beside(move || {
                let time = time.max(Duration::from_millis(1));
                let _ = sender.send(TcpStream::connect_timeout(&address, time));
            })?;
            under_way += 1;
            next_at = Instant::now() + NEXT_ADDRESS;
        }
        if under_way == 0 {
            return Err(Trouble::Unreached(refusal(why)));
        }
        let limit = if left.peek().is_some() {
            next_at.min(until)
        } else {
            until
        };
        match wait(&tried, limit, stop)? {
            Some(Ok(stream)) => {
                return Socket::new(stream, until)
                    .map_err(|e| Trouble::Unreached(refusal(Some(e))));
            }
            Some(Err(error)) => {
                under_way -= 1;
                why = Some(error);
            }
            None if Instant::now() >= until => return Err(late("no connection", begun, until)),
            None => {}
        }
    }
}

/// Why no address of a host answered, in words.
fn refusal(error: Option<io::Error>) -> String {
    let Some(error) = error else {
        return "it has no address".into();
    };
    match error.kind() {
        ErrorKind::ConnectionRefused => "the connection was refused".into(),
        ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable | ErrorKind::NetworkDown => {
            "no network leads there".into()
        }
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "it does not answer".into(),
        _ => error.to_string(),
    }
}

/// The settings of TLS, made once when the first connection needs them. A failure is not kept: the user can put it
/// right while the program runs.
fn settings() -> Result<Arc<ClientConfig>, String> {
    static MADE: Mutex<Option<Arc<ClientConfig>>> = Mutex::new(None);
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(config) = made.as_ref() {
        return Ok(config.clone());
    }
    // rustls calls ring outdated since 0.23.48, because it has no key exchange that a quantum computer
    // could not break. No service asks for one, and the other choice is several times as large.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = verifier(provider.clone())?;
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| error.to_string())?
        // The name warns of verifiers that let everything pass. This one is that of the system.
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(made.insert(Arc::new(speaking_http(config))).clone())
}

pub(super) fn speaking_http(mut config: ClientConfig) -> ClientConfig {
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    config
}

/// The check of certificates by the system. A file in SSL_CERT_FILE counts on every system: on Linux in the place of
/// the certificates of the system, as for other programs, elsewhere beside them.
fn verifier(
    provider: Arc<rustls::crypto::CryptoProvider>,
) -> Result<rustls_platform_verifier::Verifier, String> {
    use rustls_platform_verifier::Verifier;
    const FILE: &str = "the file named in SSL_CERT_FILE has no certificates that can be read";
    let Some(file) = std::env::var_os("SSL_CERT_FILE").filter(|name| !name.is_empty()) else {
        return Verifier::new(provider).map_err(|_| {
            "this machine has no certificates of authorities; install them (the package is often called \
             ca-certificates) or name a file in SSL_CERT_FILE"
                .into()
        });
    };
    let read = CertificateDer::pem_file_iter(&file);
    let read = read.and_then(|found| found.collect::<Result<Vec<_>, _>>());
    let found = read.ok().filter(|found| !found.is_empty()).ok_or(FILE)?;
    more(found, provider).map_err(|_| FILE.into())
}

#[cfg(any(windows, target_vendor = "apple"))]
fn more(
    found: Vec<CertificateDer<'static>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
) -> Result<rustls_platform_verifier::Verifier, rustls::Error> {
    rustls_platform_verifier::Verifier::new_with_extra_roots(found, provider)
}

#[cfg(not(any(windows, target_vendor = "apple")))]
fn more(
    _: Vec<CertificateDer<'static>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
) -> Result<rustls_platform_verifier::Verifier, rustls::Error> {
    rustls_platform_verifier::Verifier::new(provider)
}

/// TLS over a connection, with a certificate that is checked.
pub(super) fn tls(wire: Wire, host: &str, until: Instant, stop: &Stop) -> Result<Wire, Trouble> {
    tls_by(
        settings().map_err(Trouble::Unreached)?,
        wire,
        host,
        until,
        stop,
    )
}

pub(super) fn tls_by(
    config: Arc<ClientConfig>,
    mut wire: Wire,
    host: &str,
    until: Instant,
    stop: &Stop,
) -> Result<Wire, Trouble> {
    let name = ServerName::try_from(host.to_owned())
        .map_err(|_| Trouble::Unreached("no certificate can be for such a name".into()))?;
    let mut client = ClientConnection::new(config, name)
        .map_err(|error| Trouble::Unreached(format!("TLS cannot begin ({error})")))?;
    wire.until(until);
    let watched = stop.watch(wire.socket())?;
    while client.is_handshaking() {
        if let Err(error) = client.complete_io(&mut wire) {
            stop.check()?;
            return Err(Trouble::Unreached(distrust(&error)));
        }
    }
    drop(watched);
    Ok(Wire::Tls(Box::new(StreamOwned::new(client, wire))))
}

/// Why TLS did not begin, in words.
fn distrust(error: &io::Error) -> String {
    let inner = error.get_ref().and_then(|inner| inner.downcast_ref());
    let Some(rustls::Error::InvalidCertificate(why)) = inner else {
        return match (error.kind(), inner) {
            (ErrorKind::TimedOut, _) => "it did not begin with TLS in time".into(),
            (_, Some(error)) => format!("it does not speak TLS as expected ({error})"),
            _ => "it ended the connection when TLS began".into(),
        };
    };
    unproven(why)
}

/// What is wrong with a certificate, in words.
pub(super) fn unproven(why: &CertificateError) -> String {
    const UNKNOWN: &str = "its certificate comes from an authority that this machine does not know; if it is one of \
                           your own, name its file in SSL_CERT_FILE";
    const EXPIRED: &str = "its certificate has expired";
    const EARLY: &str = "its certificate is not valid yet; look at the clock of this machine";
    match why {
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            "its certificate is for another name".into()
        }
        CertificateError::UnknownIssuer => UNKNOWN.into(),
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => EXPIRED.into(),
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => EARLY.into(),
        CertificateError::Revoked => "its certificate was withdrawn".into(),
        // macOS says it in the language of the user, with a number of its own at the end.
        CertificateError::Other(why) => {
            let why = why.to_string();
            match why.rsplit(' ').next() {
                Some("-67818") => EXPIRED.into(),
                Some("-67819") => EARLY.into(),
                Some("-67843") => UNKNOWN.into(),
                _ => format!("its certificate cannot be verified ({why})"),
            }
        }
        why => format!("its certificate cannot be verified ({why})"),
    }
}
