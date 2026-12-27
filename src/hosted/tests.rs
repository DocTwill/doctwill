//! What a client of our own gets wrong easily, against servers on this machine. No test waits longer than it must, and
//! none of them reaches the network.
use super::http::{Address, Body, Client, Reply, Request, Trouble};
use super::proxy::{Proxy, is_here, is_near};
use super::wire::{Stop, Wire, dial_any, speaking_http, tls_by, unproven};
use super::*;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n a picture";

/// A server on this machine. `serve` gets each connection with its number, on a thread of its own.
struct Server {
    address: SocketAddr,
    connections: Arc<AtomicUsize>,
}

impl Server {
    fn new(serve: impl Fn(TcpStream, usize) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let (count, serve) = (connections.clone(), Arc::new(serve));
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (number, serve) = (count.fetch_add(1, Ordering::SeqCst), serve.clone());
                thread::spawn(move || serve(stream.unwrap(), number));
            }
        });
        Self {
            address,
            connections,
        }
    }

    /// Answers each request of a connection with the same bytes.
    fn saying(answer: impl Into<Vec<u8>>) -> Self {
        let answer = answer.into();
        Self::new(move |mut stream, _| {
            while request(&mut stream).is_some() {
                if stream.write_all(&answer).is_err() {
                    break;
                }
            }
        })
    }

    /// Answers one request with these bytes and ends the connection.
    fn ending(answer: impl Into<Vec<u8>>) -> Self {
        let answer = answer.into();
        Self::new(move |mut stream, _| {
            request(&mut stream);
            let _ = stream.write_all(&answer);
        })
    }

    fn client(&self) -> Client {
        self.through(None)
    }

    fn through(&self, proxy: Option<Proxy>) -> Client {
        Client::new(self.to("http"), proxy, 4)
    }

    fn to(&self, scheme: &str) -> Address {
        Address::parse(&format!("{scheme}://{}", self.address)).unwrap()
    }

    fn count(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

/// The head and the body of the next request.
fn request(stream: &mut impl Read) -> Option<(String, Vec<u8>)> {
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: "));
    let mut body = vec![0; length.map_or(0, |length| length.parse().unwrap())];
    stream.read_exact(&mut body).ok()?;
    Some((head, body))
}

fn send_for(
    client: &Client,
    time: Duration,
    stop: &Stop,
    picture: &[u8],
) -> Result<Reply, Trouble> {
    let mut body = Body::default();
    body.text("{\"picture\": \"");
    body.picture(picture);
    body.text("\"}");
    client.send(
        &Request {
            path: "/v1/ask",
            headers: &[("Authorization".into(), "Bearer secret".into())],
            body: &body,
            time,
        },
        stop,
    )
}

type Result<T, E> = std::result::Result<T, E>;

fn send(client: &Client) -> Result<Reply, Trouble> {
    send_for(client, Duration::from_secs(5), &Stop::default(), PNG)
}

/// What becomes of an answer with these bytes, behind which the server ends the connection.
fn read(answer: impl Into<Vec<u8>>) -> Result<String, Trouble> {
    let server = Server::ending(answer);
    let reply = send(&server.client())?;
    Ok(format!(
        "{} {}",
        reply.status,
        String::from_utf8_lossy(&reply.body)
    ))
}

fn why(answer: impl Into<Vec<u8>>) -> String {
    match read(answer) {
        Err(Trouble::Broken(why)) => {
            let begin = why.find("127.0.0.1").expect("the host");
            let host = why[begin..].split(' ').next().unwrap().to_owned();
            why.replace(&host, "HOST")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_picture_goes_out_as_base64_in_one_body() {
    let picture: Vec<u8> = (0..200_000u32).map(|n| (n * 7 % 251) as u8).collect();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    let server = Server::new(move |mut stream, _| {
        while let Some(request) = request(&mut stream) {
            kept.lock().unwrap().push(request);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK")
                .unwrap();
        }
    });
    let client = server.client();
    for size in [0, 1, 2, 3, 47, 48 << 10, (48 << 10) + 1, 200_000] {
        let time = Duration::from_secs(5);
        let reply = send_for(&client, time, &Stop::default(), &picture[..size]).unwrap();
        assert_eq!((reply.status, reply.body.as_slice()), (200, &b"OK"[..]));
        let (head, body) = seen.lock().unwrap().pop().unwrap();
        assert!(
            head.starts_with("POST /v1/ask HTTP/1.1\r\nHost: 127.0.0.1:"),
            "{head}"
        );
        let body: Value = serde_json::from_slice(&body).unwrap();
        let sent = body["picture"].as_str().unwrap();
        use base64::Engine;
        assert_eq!(
            base64::prelude::BASE64_STANDARD.decode(sent).unwrap(),
            &picture[..size]
        );
    }
    // All of them over one connection.
    assert_eq!(server.count(), 1);
}

#[test]
fn answers_come_in_many_forms() {
    let ok = |rest: &str| format!("HTTP/1.1 200 OK\r\n{rest}");
    let good = |answer: String| {
        assert_eq!(
            read(answer.clone()).as_deref(),
            Ok("200 hello"),
            "{answer:?}"
        )
    };
    good(ok("Content-Length: 5\r\n\r\nhello"));
    good(ok("content-LENGTH:5\r\n\r\nhello and more"));
    good(ok("Content-Length: 5\r\nContent-Length: 5\r\n\r\nhello"));
    // No length at all: until the connection ends.
    good(ok("\r\nhello"));
    good("HTTP/1.0 200\r\n\r\nhello".into());
    good("HTTP/1.1 200 OK\nContent-Length: 5\n\nhello".into());
    // "Go on" and early hints come before the answer.
    good(format!(
        "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: </a>\r\n\r\n{}",
        ok("Content-Length: 5\r\n\r\nhello")
    ));
    // In pieces, with extensions and with fields behind them.
    let pieces = "2;a=\"b\"\r\nhe\r\n003\r\nllo\r\n0;x\r\nTrailer: 1\r\nOther: 2\r\n\r\n";
    good(ok(&format!("Transfer-Encoding: chunked\r\n\r\n{pieces}")));
    // With both a length and pieces, the pieces count.
    good(ok(&format!(
        "Content-Length: 3\r\nTransfer-Encoding: Chunked\r\n\r\n{pieces}"
    )));
    // A long value in the old way.
    good(ok("X: a\r\n  b\r\nContent-Length: 5\r\n\r\nhello"));
    assert_eq!(
        read("HTTP/1.1 204 No Content\r\n\r\n").as_deref(),
        Ok("204 ")
    );
}

#[test]
fn a_broken_answer_is_one_sentence() {
    let ok = |rest: &str| format!("HTTP/1.1 200 OK\r\n{rest}");
    let pieces = |rest: &str| ok(&format!("Transfer-Encoding: chunked\r\n\r\n{rest}"));
    let middle = "HOST ended the connection in the middle of its answer";
    assert_eq!(why(ok("Content-Length: 9\r\n\r\nhello")), middle);
    assert_eq!(why(pieces("5\r\nhel")), middle);
    assert_eq!(why(pieces("5\r\nhello\r\n")), middle);
    assert_eq!(why(pieces("5\r\nhello\r\n0\r\n")), middle);
    assert_eq!(why("HTTP/1.1 200 OK\r\nContent-"), middle);
    let unfit = "HOST sent an answer whose pieces do not fit together";
    for wrong in [
        "x\r\n",
        "-5\r\nhello\r\n",
        "+5\r\nhello\r\n",
        "\r\n",
        "5\r\nhelloo\r\n0\r\n\r\n",
        "5 5\r\n",
    ] {
        assert_eq!(why(pieces(wrong)), unfit, "{wrong:?}");
    }
    let strange = "HOST answered with something that is not HTTP";
    for wrong in [
        "SSH-2.0-OpenSSH_9.6\r\n",
        "HTTP/2 200\r\n\r\n",
        "HTTP/1.1 abc OK\r\n\r\n",
        "HTTP/1.1 999 No\r\n\r\n",
        "HTTP/1.1 101 Switching\r\n\r\n",
        "HTTP/1.1 200 OK\r\nno field\r\n\r\n",
    ] {
        assert_eq!(why(wrong), strange, "{wrong:?}");
    }
    // Interim answers without an end.
    assert_eq!(why("HTTP/1.1 100 Continue\r\n\r\n".repeat(50)), strange);
    let two = "HOST answered with two lengths for the same answer";
    assert_eq!(
        why(ok("Content-Length: 5\r\nContent-Length: 6\r\n\r\nhello")),
        two
    );
    assert_eq!(why(ok("Content-Length: five\r\n\r\nhello")), two);
    assert_eq!(why(ok("Content-Length: -5\r\n\r\nhello")), two);
    assert_eq!(why(""), "HOST ended the connection without an answer");
}

#[test]
fn an_answer_has_a_largest_size() {
    let long = "HOST sent an answer of more than 8 MiB";
    assert_eq!(
        why("HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n"),
        long
    );
    let huge = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        "9".repeat(60)
    );
    assert_eq!(why(huge), long);
    let pieces = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
    assert_eq!(why(format!("{pieces}ffffffffffffffffffff\r\n")), long);
    assert_eq!(
        why(format!(
            "{pieces}{}",
            format!("100000\r\n{}\r\n", "a".repeat(1 << 20)).repeat(9)
        )),
        long
    );
    assert_eq!(
        why(format!("HTTP/1.1 200 OK\r\n\r\n{}", "a".repeat(9 << 20))),
        long
    );
    let head = "HOST sent a head of more than 64 KiB";
    assert_eq!(
        why(format!(
            "HTTP/1.1 200 OK\r\nX: {}\r\n\r\n",
            "a".repeat(99_999)
        )),
        head
    );
    assert_eq!(
        why(format!(
            "HTTP/1.1 200 OK\r\n{}\r\n",
            "X: a\r\n".repeat(20_000)
        )),
        head
    );
    assert_eq!(why("H".repeat(99_999)), head);
    let line = format!("{pieces}1;{}\r\n", "a".repeat(9999));
    assert_eq!(
        why(line),
        "HOST sent the length of a piece of more than 4 KiB"
    );
    let behind = format!("{pieces}0\r\n{}\r\n", "X: a\r\n".repeat(20_000));
    assert_eq!(
        why(behind),
        "HOST sent fields behind an answer of more than 64 KiB"
    );
}

#[test]
fn a_compressed_answer_that_nobody_asked_for() {
    let packed = |coding: &str, field: &str, body: &[u8]| {
        let head = format!(
            "HTTP/1.1 200 OK\r\n{field}: {coding}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        [head.as_bytes(), body].concat()
    };
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(b"hello").unwrap();
    let gzip = gzip.finish().unwrap();
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    zlib.write_all(b"hello").unwrap();
    let field = "Content-Encoding";
    assert_eq!(
        read(packed("gzip", field, &gzip)).as_deref(),
        Ok("200 hello")
    );
    assert_eq!(
        read(packed("identity", field, b"hello")).as_deref(),
        Ok("200 hello")
    );
    assert_eq!(
        read(packed("deflate", field, &zlib.finish().unwrap())).as_deref(),
        Ok("200 hello")
    );
    let told = |name| {
        format!(
            "HOST sent a compressed answer{name} that nobody asked for and that cannot be unpacked"
        )
    };
    assert_eq!(why(packed("br", field, b"hello")), told(" (br)"));
    assert_eq!(why(packed("gzip", field, &gzip[..12])), told(" (gzip)"));
    assert_eq!(why(packed("a\"b", field, b"hello")), told(""));
    // Packed a thousand times smaller than it is.
    let mut bomb = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    bomb.write_all(&vec![0; 40 << 20]).unwrap();
    let bomb = packed("gzip", field, &bomb.finish().unwrap());
    assert_eq!(
        why(bomb),
        "HOST sent a compressed answer of more than 8 MiB"
    );
}

#[test]
fn a_slow_server_has_the_time_of_one_answer_and_no_more() {
    let begun = Instant::now();
    let late = |server: &Server| {
        let time = Duration::from_millis(400);
        match send_for(&server.client(), time, &Stop::default(), PNG) {
            Err(Trouble::Late(why)) => {
                assert!(why.ends_with("gave no answer within 0.4 seconds"), "{why}")
            }
            other => panic!("{other:?}"),
        }
    };
    // It says nothing.
    late(&Server::new(|mut stream, _| {
        request(&mut stream);
        thread::sleep(Duration::from_secs(3));
    }));
    // It says one letter after the other, each soon enough for a limit that counts only one read.
    late(&Server::new(|mut stream, _| {
        request(&mut stream);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n");
        while stream.write_all(b"a").is_ok() {
            thread::sleep(Duration::from_millis(50));
        }
    }));
    // It does not take what is sent.
    let server = Server::new(|_stream, _| thread::sleep(Duration::from_secs(3)));
    let time = Duration::from_millis(400);
    let picture = vec![7; 64 << 20];
    let answer = send_for(&server.client(), time, &Stop::default(), &picture);
    assert!(matches!(answer, Err(Trouble::Late(_))), "{answer:?}");
    assert!(
        begun.elapsed() < Duration::from_millis(2500),
        "{:?}",
        begun.elapsed()
    );
}

#[test]
fn a_connection_that_ended_while_nobody_used_it_is_no_failure() {
    let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK";
    // The server ends each connection after an answer without a word about it.
    let server = Server::new(move |mut stream, _| {
        request(&mut stream);
        stream.write_all(ok).unwrap();
    });
    let client = server.client();
    for n in 1..=3 {
        assert_eq!(send(&client).unwrap().status, 200);
        assert_eq!(server.count(), n);
        thread::sleep(Duration::from_millis(20));
    }
    // It ends the second connection only when the next request comes, and never hears it.
    let server = Server::new(move |mut stream, number| {
        request(&mut stream);
        stream.write_all(ok).unwrap();
        if number == 0 {
            let _ = stream.read(&mut [0; 10]);
            return;
        }
        request(&mut stream);
        stream.write_all(ok).unwrap();
    });
    let client = server.client();
    for _ in 0..3 {
        assert_eq!(send(&client).unwrap().status, 200);
    }
    assert_eq!(server.count(), 2);
    // A new connection that ends without an answer is a failure, and nobody asks for ever.
    let server = Server::new(|mut stream, _| {
        request(&mut stream);
    });
    assert!(matches!(send(&server.client()), Err(Trouble::Broken(_))));
    assert_eq!(server.count(), 1);
    // One that the server wants to end is not used again, nor one with words behind the answer.
    for answer in [
        "Connection: close\r\nContent-Length: 2\r\n\r\nOK",
        "Content-Length: 2\r\n\r\nOK and more",
    ] {
        let server = Server::saying(format!("HTTP/1.1 200 OK\r\n{answer}"));
        let client = server.client();
        send(&client).unwrap();
        send(&client).unwrap();
        assert_eq!(server.count(), 2, "{answer}");
    }
}

#[test]
fn an_answer_that_comes_before_the_picture_is_through_is_read() {
    let server = Server::new(|mut stream, _| {
        let mut some = [0; 1000];
        stream.read_exact(&mut some).unwrap();
        stream
            .write_all(b"HTTP/1.1 401 No\r\nContent-Length: 3\r\n\r\nkey")
            .unwrap();
        // A close with unread input can reset the connection on Windows.
        // Send the refusal immediately, then drain until the client closes.
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let _ = io::copy(&mut stream, &mut io::sink());
    });
    let client = server.client();
    let reply = send_for(
        &client,
        Duration::from_secs(5),
        &Stop::default(),
        &vec![7; 30 << 20],
    );
    assert_eq!(reply.unwrap().status, 401);
}

#[test]
fn a_redirect_is_not_followed() {
    let other = Server::saying("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
    let to = format!("http://{}/v1", other.address);
    let answer = format!("HTTP/1.1 307 Go\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n");
    let server = Server::saying(answer);
    let settings =
        json!({"base_url": format!("http://{}/v1", server.address), "api_key": "a-secret-key"});
    let agent = agent(settings);
    let error = agent.recognize(PNG, &[]).unwrap_err().to_string();
    assert!(
        error.contains(&format!("http://{} (307)", other.address)),
        "{error}"
    );
    assert_eq!((server.count(), other.count()), (1, 0));
}

#[test]
fn the_end_of_a_read_ends_every_wait() {
    // While the server thinks.
    let server = Server::new(|mut stream, _| {
        request(&mut stream);
        thread::sleep(Duration::from_secs(9));
    });
    let client = server.client();
    let stop = Stop::default();
    let begun = Instant::now();
    thread::scope(|scope| {
        let waits: Vec<_> = (0..3)
            .map(|_| scope.spawn(|| send_for(&client, Duration::from_secs(9), &stop, PNG)))
            .collect();
        thread::sleep(Duration::from_millis(100));
        stop.end();
        for wait in waits {
            assert_eq!(wait.join().unwrap().unwrap_err(), Trouble::Ended);
        }
    });
    assert!(
        begun.elapsed() < Duration::from_secs(1),
        "{:?}",
        begun.elapsed()
    );
    // An ended read begins nothing.
    assert_eq!(
        send_for(&client, Duration::from_secs(9), &stop, PNG).unwrap_err(),
        Trouble::Ended
    );
}

/// On Windows a wait does not notice that its socket is shut down in another thread, so each one looks for itself.
#[test]
fn every_wait_looks_whether_the_read_has_ended() {
    // One server says nothing. The other one takes nothing either, so that a large request cannot leave.
    for size in [10, 40 << 20] {
        let server = Server::new(|stream, _| {
            thread::sleep(Duration::from_secs(9));
            drop(stream);
        });
        let (client, stop) = (server.client(), Stop::default());
        let picture = vec![7; size];
        thread::scope(|scope| {
            let wait = scope.spawn(|| send_for(&client, Duration::from_secs(9), &stop, &picture));
            thread::sleep(Duration::from_millis(300));
            let begun = Instant::now();
            stop.only_say_so();
            assert_eq!(wait.join().unwrap().unwrap_err(), Trouble::Ended, "{size}");
            assert!(
                begun.elapsed() < Duration::from_millis(400),
                "{size} {:?}",
                begun.elapsed()
            );
        });
    }
}

/// The way of writing for Windows, on every system.
#[test]
fn what_the_system_does_not_take_at_once_is_offered_again() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let bytes: Vec<u8> = (0..12_000_000u32).map(|n| (n % 251) as u8).collect();
    let until = Instant::now() + Duration::from_secs(9);
    let stop = Stop::default();
    thread::scope(|scope| {
        let read = scope.spawn(|| {
            let (mut stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(100));
            let mut read = vec![0; bytes.len()];
            stream.read_exact(&mut read).unwrap();
            // From here on it takes nothing more.
            thread::sleep(Duration::from_millis(600));
            read
        });
        let mut socket = dial_any(vec![address], until, &stop).unwrap();
        let _watched = stop.watch(&mut socket).unwrap();
        let mut sent = 0;
        while sent < bytes.len() {
            sent += socket.offer(&bytes[sent..]).unwrap();
        }
        // Nobody reads: the end of the read ends the write.
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(200));
            stop.only_say_so();
        });
        let begun = Instant::now();
        let error = loop {
            if let Err(error) = socket.offer(&bytes) {
                break error;
            }
        };
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
        assert!(
            begun.elapsed() < Duration::from_millis(500),
            "{:?}",
            begun.elapsed()
        );
        assert!(read.join().unwrap() == bytes);
    });
}

#[test]
fn what_macos_says_of_a_certificate_is_a_sentence_too() {
    let other = |why: &str| {
        let why = Box::<dyn std::error::Error + Send + Sync>::from(why);
        unproven(&rustls::CertificateError::Other(rustls::OtherError(
            Arc::from(why),
        )))
    };
    assert_eq!(
        other("“*.badssl.com” certificate is expired: -67818"),
        "its certificate has expired"
    );
    assert!(other("„x“-Zertifikat ist nicht vertrauenswürdig: -67843").contains("SSL_CERT_FILE"));
    assert_eq!(
        other("“x” certificate is not standards compliant: -67901"),
        "its certificate cannot be verified (“x” certificate is not standards compliant: -67901)"
    );
}

#[test]
fn an_address_that_leads_nowhere_does_not_hold_up_the_next_one() {
    let server = Server::saying("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
    let until = || Instant::now() + Duration::from_secs(5);
    let stop = Stop::default();
    // One that refuses: the next one at once.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let begun = Instant::now();
    assert!(dial_any(vec![closed, server.address], until(), &stop).is_ok());
    // Windows may still be retrying the first address when the next
    // connection starts after the 250 ms fallback delay.
    let bound = if cfg!(windows) { 1000 } else { 200 };
    assert!(begun.elapsed() < Duration::from_millis(bound));
    assert!(
        matches!(dial_any(vec![closed], until(), &stop), Err(Trouble::Unreached(why)) if why == "the connection was refused")
    );
    // One that says nothing, as an IPv6 address behind a router that throws everything away: a listener whose
    // queue is full does the same on Linux.
    if cfg!(target_os = "linux") {
        let full =
            socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
        full.bind(&SocketAddr::from(([127, 0, 0, 1], 0)).into())
            .unwrap();
        full.listen(0).unwrap();
        let silent = full.local_addr().unwrap().as_socket().unwrap();
        let _held: Vec<_> = (0..4)
            .map(|_| TcpStream::connect_timeout(&silent, Duration::from_millis(50)))
            .collect();
        let begun = Instant::now();
        assert!(dial_any(vec![silent, server.address], until(), &stop).is_ok());
        let took = begun.elapsed();
        assert!((200..900).contains(&took.as_millis()), "{took:?}");
        let soon = Instant::now() + Duration::from_millis(300);
        let answer = dial_any(vec![silent], soon, &stop);
        assert!(
            matches!(answer, Err(Trouble::Unreached(why)) if why.starts_with("no connection within"))
        );
    }
}

fn environment(set: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let set: Vec<(String, String)> = set
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    move |name| {
        set.iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.clone())
    }
}

#[test]
fn a_proxy_is_the_one_that_the_user_has_set() {
    let far = Address::parse("https://api.example.com/v1").unwrap();
    let of = |url: &str, set: &[(&str, &str)]| {
        let found = Proxy::of(&Address::parse(url).unwrap(), &environment(set));
        found.map(|proxy| proxy.map(|proxy| format!("{proxy:?}")))
    };
    let some = |name: &str| Ok(Some(format!("Proxy({name})")));
    let url = "https://api.example.com/v1";
    assert_eq!(of(url, &[]), Ok(None));
    assert_eq!(of(url, &[("HTTPS_PROXY", "http://p:1")]), some("p:1"));
    assert_eq!(
        of(
            url,
            &[("HTTPS_PROXY", "http://p:1"), ("https_proxy", "q:2")]
        ),
        some("q:2")
    );
    assert_eq!(of(url, &[("HTTP_PROXY", "http://p:1")]), Ok(None));
    assert_eq!(of(url, &[("ALL_PROXY", "http://p:1")]), some("p:1"));
    assert_eq!(
        of(
            url,
            &[("ALL_PROXY", "socks5://p:1"), ("HTTPS_PROXY", "q:2")]
        ),
        some("q:2")
    );
    assert_eq!(
        of("http://a.example.com", &[("HTTP_PROXY", "http://p:1")]),
        some("p:1")
    );
    assert_eq!(
        of(
            "http://a.example.com",
            &[("HTTP_PROXY", "http://p:1"), ("REQUEST_METHOD", "GET")]
        ),
        Ok(None)
    );
    // A password is in no text about a proxy, also when it cannot be used.
    assert_eq!(
        of(url, &[("HTTPS_PROXY", "http://me:pass%40word@p:1")]),
        some("p:1")
    );
    for wrong in [
        "socks5://me:password@p:1",
        "http://me:password@",
        "ftp://me:password@p",
        "http://me:password@p:x",
    ] {
        let told = of(url, &[("HTTPS_PROXY", wrong)]).unwrap_err();
        assert!(
            told.starts_with("The proxy in HTTPS_PROXY cannot be used")
                && !told.contains("password"),
            "{told}"
        );
    }
    let word = Proxy::of(
        &far,
        &environment(&[("HTTPS_PROXY", "http://me:pass%40word@p:1")]),
    );
    // me:pass@word
    assert_eq!(
        word.unwrap().unwrap().word(),
        Some("Basic bWU6cGFzc0B3b3Jk")
    );
    // Hosts that are reached without one.
    let without = |url: &str, list: &str| {
        let set = [("ALL_PROXY", "http://p:1"), ("NO_PROXY", list)];
        of(url, &set) == Ok(None)
    };
    for list in [
        "*",
        "example.com",
        ".example.com",
        "*.example.com",
        "other, api.example.com",
        "API.EXAMPLE.COM:443",
    ] {
        assert!(without(url, list), "{list}");
    }
    for list in [
        "",
        "ample.com",
        "api.example.com:80",
        "example.co",
        "10.0.0.0/8",
    ] {
        assert!(!without(url, list), "{list}");
    }
    assert!(
        without("https://10.1.2.3/v1", "10.0.0.0/8")
            && !without("https://11.1.2.3/v1", "10.0.0.0/8")
    );
    assert!(without("https://[fd00::1]/v1", "fd00::/8") && without("https://1.2.3.4", "1.2.3.4"));
    // This machine never has one.
    for here in [
        "http://localhost:1",
        "https://127.0.0.1",
        "http://[::1]:8000/v1",
        "http://a.localhost",
    ] {
        assert_eq!(
            of(here, &[("ALL_PROXY", "http://p:1"), ("HTTP_PROXY", "p:1")]),
            Ok(None),
            "{here}"
        );
    }
}

#[test]
fn near_and_here_are_told_apart() {
    for here in [
        "localhost",
        "127.0.0.1",
        "127.9.9.9",
        "::1",
        "0.0.0.0",
        "a.localhost",
        "::ffff:127.0.0.1",
    ] {
        assert!(is_here(here) && is_near(here), "{here}");
    }
    for near in [
        "10.1.1.1",
        "192.168.0.7",
        "172.16.0.1",
        "169.254.1.1",
        "100.64.0.1",
        "fd12::1",
        "fe80::1",
        "box",
        "nas.local",
        "ai.internal",
    ] {
        assert!(!is_here(near) && is_near(near), "{near}");
    }
    for far in [
        "api.openai.com",
        "8.8.8.8",
        "172.32.0.1",
        "100.128.0.1",
        "2001:db8::1",
        "localhost.example.com",
        "notlocalhost.com",
    ] {
        assert!(!is_near(far) && !is_here(far), "{far}");
    }
}

#[test]
fn a_proxy_for_a_server_without_tls_gets_the_whole_address() {
    let seen = Arc::new(Mutex::new(String::new()));
    let kept = seen.clone();
    let server = Server::new(move |mut stream, _| {
        *kept.lock().unwrap() = request(&mut stream).unwrap().0;
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK")
            .unwrap();
    });
    let to = Address::parse("http://far.example.com/v1").unwrap();
    let set = [(
        "HTTP_PROXY".to_owned(),
        format!("http://me:word@{}", server.address),
    )];
    let set: Vec<(&str, &str)> = set.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let proxy = Proxy::of(&to, &environment(&set)).unwrap();
    assert_eq!(send(&Client::new(to, proxy, 1)).unwrap().status, 200);
    let head = seen.lock().unwrap().clone();
    assert!(
        head.starts_with(
            "POST http://far.example.com/v1/ask HTTP/1.1\r\nHost: far.example.com\r\n"
        ),
        "{head}"
    );
    assert!(
        head.contains("\r\nProxy-Authorization: Basic bWU6d29yZA==\r\n"),
        "{head}"
    );
}

const AUTHORITY: &[u8] = include_bytes!("testdata/authority.pem");
const LOCALHOST: (&[u8], &[u8]) = (
    include_bytes!("testdata/localhost.pem"),
    include_bytes!("testdata/localhost.key"),
);
const OTHER: (&[u8], &[u8]) = (
    include_bytes!("testdata/other.pem"),
    include_bytes!("testdata/other.key"),
);
const EXPIRED: (&[u8], &[u8]) = (
    include_bytes!("testdata/expired.pem"),
    include_bytes!("testdata/expired.key"),
);

#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// A server with TLS and one of our own certificates, which answers each request with "secure".
fn secure((certificate, key): (&'static [u8], &'static [u8])) -> Server {
    let certificate = CertificateDer::from_pem_slice(certificate).unwrap();
    let key = PrivateKeyDer::from_pem_slice(key).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .unwrap();
    let config = Arc::new(config);
    Server::new(move |stream, _| {
        let connection = rustls::ServerConnection::new(config.clone()).unwrap();
        let mut stream = rustls::StreamOwned::new(connection, stream);
        while request(&mut stream).is_some() {
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nsecure")
                .unwrap();
        }
    })
}

fn trusting(authority: Option<&[u8]>) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    if let Some(certificate) = authority {
        roots
            .add(CertificateDer::from_pem_slice(certificate).unwrap())
            .unwrap();
    }
    let config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(speaking_http(config))
}

#[test]
fn a_certificate_has_to_be_right() {
    let stop = Stop::default();
    let until = Instant::now() + Duration::from_secs(5);
    let shake = |server: &Server, host: &str, authority| {
        let wire = Wire::Plain(dial_any(vec![server.address], until, &stop).unwrap());
        tls_by(trusting(authority), wire, host, until, &stop)
    };
    let refused = |server: &Server, host: &str, authority| match shake(server, host, authority) {
        Err(Trouble::Unreached(why)) => why,
        Ok(_) => panic!("{host} was trusted"),
        Err(other) => panic!("{other:?}"),
    };
    let right = secure(LOCALHOST);
    let mut wire = shake(&right, "localhost", Some(AUTHORITY)).unwrap();
    wire.write_all(b"POST / HTTP/1.1\r\n\r\n").unwrap();
    let mut answer = [0; 200];
    let read = wire.read(&mut answer).unwrap();
    assert!(answer[..read].ends_with(b"secure"));
    assert!(wire.is_open());
    assert!(shake(&right, "127.0.0.1", Some(AUTHORITY)).is_ok());
    assert_eq!(
        refused(&right, "elsewhere.example", Some(AUTHORITY)),
        "its certificate is for another name"
    );
    assert_eq!(
        refused(&secure(OTHER), "localhost", Some(AUTHORITY)),
        "its certificate is for another name"
    );
    assert_eq!(
        refused(&secure(EXPIRED), "localhost", Some(AUTHORITY)),
        "its certificate has expired"
    );
    let unknown = refused(&right, "localhost", None);
    assert!(
        unknown
            .starts_with("its certificate comes from an authority that this machine does not know")
    );
    // The certificates of the system do not know it either, and the whole way says so.
    let client = Client::new(right.to("https"), None, 1);
    let Err(Trouble::Unreached(why)) = send(&client) else {
        panic!("trusted");
    };
    assert!(
        why.starts_with("127.0.0.1:") && why.contains("cannot be reached: "),
        "{why}"
    );
    // A server that does not speak TLS.
    let plain = Server::saying("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
    let why = refused(&plain, "localhost", Some(AUTHORITY));
    assert!(why.contains("TLS"), "{why}");
}

#[test]
fn a_tunnel_through_a_proxy() {
    let stop = Stop::default();
    let until = || Instant::now() + Duration::from_secs(5);
    let target = secure(LOCALHOST);
    let to = target.address;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = asked.clone();
    // A proxy that lets one name and password through.
    let proxy = Server::new(move |mut stream, _| {
        let head = request(&mut stream).unwrap().0;
        kept.lock().unwrap().push(head.clone());
        let known = head.contains("Proxy-Authorization: Basic bWU6d29yZA==\r\n");
        if !known {
            stream
                .write_all(b"HTTP/1.1 407 No\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
            return;
        }
        stream
            .write_all(b"HTTP/1.1 200 Connection established\r\nVia: me\r\n\r\n")
            .unwrap();
        let there = TcpStream::connect(to).unwrap();
        let (mut a, mut b) = (stream.try_clone().unwrap(), there.try_clone().unwrap());
        thread::spawn(move || std::io::copy(&mut a, &mut b));
        let _ = std::io::copy(&mut { there }, &mut stream);
    });
    let way = |user: &str, proxy: &Server| {
        let text = format!("http://{user}{}", proxy.address);
        let set = [("HTTPS_PROXY", text.as_str())];
        let far = Address::parse("https://far.example.com/v1").unwrap();
        Proxy::of(&far, &environment(&set))
            .unwrap()
            .unwrap()
            .wire(&far, until(), &stop)
    };
    let wire = way("me:word@", &proxy).unwrap();
    let head = asked.lock().unwrap().pop().unwrap();
    assert!(
        head.starts_with("CONNECT far.example.com:443 HTTP/1.1\r\nHost: far.example.com:443\r\n"),
        "{head}"
    );
    // TLS goes through it to the server itself.
    let mut wire = tls_by(trusting(Some(AUTHORITY)), wire, "localhost", until(), &stop).unwrap();
    wire.write_all(b"POST / HTTP/1.1\r\n\r\n").unwrap();
    let mut answer = [0; 200];
    let read = wire.read(&mut answer).unwrap();
    assert!(answer[..read].ends_with(b"secure"));
    let why = |answer: Result<Wire, Trouble>| match answer {
        Err(Trouble::Unreached(why)) => why.replace(&proxy.address.to_string(), "PROXY"),
        _ => panic!("let through"),
    };
    assert_eq!(
        why(way("me:wrong@", &proxy)),
        "The proxy PROXY refuses its name and password (407)"
    );
    let nameless = "The proxy PROXY wants a name and a password: http://name:password@host:port";
    assert_eq!(why(way("", &proxy)), nameless);
    let closed = Server::saying("HTTP/1.1 403 No\r\nContent-Length: 0\r\n\r\n");
    let told = why(way("me:word@", &closed));
    assert!(
        told.ends_with("does not lead to far.example.com (it answered 403)"),
        "{told}"
    );
    let mute = Server::new(|_, _| {});
    assert!(why(way("", &mute)).ends_with("does not lead to far.example.com"));
}

/// An agent for a server on this machine.
fn agent(settings: Value) -> HostedOcr {
    let Value::Object(settings) = settings else {
        panic!("settings");
    };
    HostedOcr::new("openai-compatible", Some("m"), settings).unwrap()
}

fn words(text: &str) -> Vec<u8> {
    let form =
        json!({"kind": "page", "legibility": "clear", "text": text, "status": "ok"}).to_string();
    let body = json!({
        "choices": [{"message": {"role": "assistant", "content": form}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 7, "completion_tokens": 3},
    });
    answer(200, "", &body.to_string())
}

fn answer(status: u16, fields: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status} X\r\n{fields}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// The picture of a request, whose bytes are a number in these tests.
fn picture(body: &[u8]) -> String {
    use base64::Engine;
    let body: Value = serde_json::from_slice(body).unwrap();
    let url = body["messages"][0]["content"][0]["image_url"]["url"]
        .as_str()
        .unwrap();
    let data = url.strip_prefix("data:image/png;base64,").unwrap();
    String::from_utf8(base64::prelude::BASE64_STANDARD.decode(data).unwrap()).unwrap()
}

/// Answers by the number of a request, which counts all connections together.
fn model(
    answer: impl Fn(&str, usize) -> Vec<u8> + Send + Sync + 'static,
) -> (Server, Arc<AtomicUsize>, String) {
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    let server = Server::new(move |mut stream, _| {
        while let Some((_, body)) = request(&mut stream) {
            let number = counted.fetch_add(1, Ordering::SeqCst);
            let answer = answer(&picture(&body), number);
            if stream.write_all(&answer).is_err() {
                break;
            }
        }
    });
    let url = format!("http://{}/v1", server.address);
    (server, count, url)
}

fn numbers(count: usize) -> Vec<Vec<u8>> {
    (0..count).map(|n| n.to_string().into_bytes()).collect()
}

fn shown(pictures: &[Vec<u8>]) -> Vec<PictureRequest<'_>> {
    pictures
        .iter()
        .map(|picture| PictureRequest {
            picture,
            neighbors: &[],
        })
        .collect()
}

#[test]
fn every_answer_stands_at_its_picture_whatever_the_order() {
    let (server, count, url) = model(|picture, number| {
        // The later a request comes, the sooner its answer is there.
        thread::sleep(Duration::from_millis(20_u64.saturating_sub(number as u64)));
        words(&format!("picture {picture}"))
    });
    for at_once in [1, 16] {
        let agent = agent(json!({"base_url": url, "max_concurrency": at_once}));
        let before = server.count();
        let pictures = numbers(40);
        let answers = agent.read(&shown(&pictures)).unwrap();
        for (n, answer) in answers.into_iter().enumerate() {
            let answer = answer.unwrap().unwrap();
            assert_eq!(answer.text, format!("picture {n}"));
            assert_eq!((answer.input_tokens, answer.output_tokens), (7, 3));
        }
        // As many connections as requests at the same time, and no more.
        assert!(server.count() - before <= at_once);
    }
    assert_eq!(count.load(Ordering::SeqCst), 80);
}

#[test]
fn too_many_requests_slow_the_agent_down_and_lose_no_picture() {
    let (_server, count, url) = model(|picture, number| match number {
        2..6 => answer(
            if number % 2 == 0 { 429 } else { 529 },
            "Retry-After: 0.05\r\n",
            "{}",
        ),
        _ => words(picture),
    });
    let agent = agent(json!({"base_url": url, "max_concurrency": 8, "max_retries": 0}));
    let pictures = numbers(20);
    let answers = agent.read(&shown(&pictures)).unwrap();
    assert!(
        answers
            .into_iter()
            .enumerate()
            .all(|(n, answer)| answer.unwrap().unwrap().text == n.to_string())
    );
    assert_eq!(count.load(Ordering::SeqCst), 24);
    // A wait of an hour, and an account without money, are not waited for.
    for (fields, body, sentence) in [
        (
            "Retry-After: 3600\r\n",
            "{}",
            "answered 429 (too many requests)",
        ),
        (
            "",
            r#"{"error": {"code": "insufficient_quota"}}"#,
            "nothing left to spend",
        ),
    ] {
        let refusal = answer(429, fields, body);
        let (_server, count, url) = model(move |_, _| refusal.clone());
        let begun = Instant::now();
        let error = self::agent(json!({"base_url": url}))
            .recognize(PNG_NUMBER, &[])
            .unwrap_err();
        assert!(error.to_string().contains(sentence), "{error}");
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(begun.elapsed() < Duration::from_millis(500));
    }
}

const PNG_NUMBER: &[u8] = b"0";

#[test]
fn a_server_that_is_not_well_is_asked_again() {
    let (_server, count, url) = model(|picture, number| match number {
        0 => answer(503, "", "{}"),
        1 => answer(500, "Retry-After: 0.1\r\n", "{}"),
        _ => words(picture),
    });
    let agent = agent(json!({"base_url": url}));
    assert_eq!(agent.recognize(PNG_NUMBER, &[]).unwrap().text, "0");
    assert_eq!(count.load(Ordering::SeqCst), 3);
    let (_server, count, url) = model(|_, _| answer(500, "", r#"{"error": {"code": "a_code"}}"#));
    let agent = self::agent(json!({"base_url": url, "max_retries": 1}));
    let error = agent.recognize(PNG_NUMBER, &[]).unwrap_err();
    assert!(
        matches!(&error, Error::Invalid(why) if why.ends_with("answered 500 (internal server error: a_code)")),
        "{error}"
    );
    assert_eq!(count.load(Ordering::SeqCst), 2);
    // An error inside of an answer that calls itself good.
    let (_server, count, url) = model(|picture, number| match number {
        0 => answer(200, "", r#"{"error": {"code": 502, "message": "no"}}"#),
        1 => answer(
            200,
            "",
            r#"{"status": "failed", "output": [], "error": {"code": "server_error"}}"#,
        ),
        2 => answer(
            200,
            "Retry-After: 0.01\r\n",
            r#"{"type": "error", "error": {"type": "overloaded_error"}}"#,
        ),
        _ => words(picture),
    });
    assert_eq!(
        self::agent(json!({"base_url": url}))
            .recognize(PNG_NUMBER, &[])
            .unwrap()
            .text,
        "0"
    );
    assert_eq!(count.load(Ordering::SeqCst), 4);
    let (_server, _, url) = model(|_, _| answer(200, "", r#"{"error": {"code": "server_error"}}"#));
    let error = self::agent(json!({"base_url": url, "max_retries": 0}))
        .recognize(PNG_NUMBER, &[])
        .unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("reports an error in its answer (server_error)"),
        "{error}"
    );
}

#[test]
fn what_every_picture_would_meet_is_asked_once() {
    for (status, body, sentence) in [
        (401, "{}", "wants a key (401): pass api_key="),
        (
            404,
            r#"{"error": {"message": "The model `m` does not exist"}}"#,
            "does not know the model m",
        ),
        (
            404,
            "nothing here",
            "check base_url, which normally ends in /v1",
        ),
        (
            200,
            "<html>",
            "something that is not its API: check base_url",
        ),
        (
            400,
            r#"{"error": {"message": "image_url is not supported"}}"#,
            "cannot read pictures",
        ),
    ] {
        let refusal = answer(status, "", body);
        let (_server, count, url) = model(move |_, _| {
            thread::sleep(Duration::from_millis(20));
            refusal.clone()
        });
        let agent = agent(json!({"base_url": url, "max_concurrency": 4}));
        let pictures = numbers(60);
        let answers = agent.read(&shown(&pictures)).unwrap();
        let asked: Vec<_> = answers
            .into_iter()
            .flatten()
            .map(|answer| answer.unwrap_err())
            .collect();
        assert!(
            asked
                .iter()
                .all(|failure| failure.setting && failure.sentence.contains(sentence)),
            "{asked:?}"
        );
        assert!(
            (1..=8).contains(&asked.len()) && asked.len() == count.load(Ordering::SeqCst),
            "{asked:?}"
        );
    }
    // Nothing answers there, and nothing ever has.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let agent = agent(json!({"base_url": format!("http://{closed}/v1"), "max_retries": 0}));
    let error = agent.recognize(PNG_NUMBER, &[]).unwrap_err();
    let sentence = format!("{closed} cannot be reached: the connection was refused");
    assert!(
        matches!(&error, Error::Option(why) if *why == sentence),
        "{error}"
    );
}

#[test]
fn an_answer_without_text_is_asked_for_once_more_without_the_form() {
    let empty = json!({"choices": [{"message": {"content": "{\"text\": \"INV"}, "finish_reason": "length"}],
        "usage": {"prompt_tokens": 5, "completion_tokens": 1}});
    let (_server, count, url) = model(move |_, number| match number % 2 {
        0 => answer(200, "", &empty.to_string()),
        _ => answer(
            200,
            "",
            r#"{"choices": [{"message": {"content": "INVOICE"}, "finish_reason": "stop"}]}"#,
        ),
    });
    let agent = agent(json!({"base_url": url}));
    let read = agent.recognize(PNG_NUMBER, &[]).unwrap();
    assert_eq!(
        (read.text.as_str(), read.cut, read.input_tokens),
        ("INVOICE", false, 5)
    );
    assert_eq!(count.load(Ordering::SeqCst), 2);
}

#[test]
fn a_caller_can_end_a_read_and_hear_before_it_begins() {
    let (_server, count, url) = model(|_, _| {
        thread::sleep(Duration::from_secs(5));
        words("late")
    });
    let looks = Arc::new(AtomicUsize::new(0));
    let told = Arc::new(Mutex::new(Vec::new()));
    let (looked, heard) = (looks.clone(), told.clone());
    let own = Own {
        watch: Some(Arc::new(move || {
            match looked.fetch_add(1, Ordering::SeqCst) {
                0..2 => Ok(()),
                _ => Err(Error::Io(std::io::Error::new(
                    ErrorKind::Interrupted,
                    "stop",
                ))),
            }
        })),
        before_send: Some(Arc::new(move |sending: Sending| {
            heard.lock().unwrap().push(sending.clone());
            if sending.again {
                Err(option("no more"))
            } else {
                Ok(())
            }
        })),
        ..Own::default()
    };
    let Value::Object(settings) = json!({"base_url": url}) else {
        panic!()
    };
    let agent = HostedOcr::with("openai-compatible", Some("m"), settings, own).unwrap();
    let begun = Instant::now();
    let pictures = numbers(3);
    let mut answers = agent.recognize_many(&shown(&pictures));
    assert!(
        begun.elapsed() < Duration::from_secs(1),
        "{:?}",
        begun.elapsed()
    );
    let error = answers.pop().unwrap().unwrap().unwrap_err();
    assert!(
        matches!(&error, Error::Io(e) if e.kind() == ErrorKind::Interrupted && e.to_string() == "stop")
    );
    assert!(count.load(Ordering::SeqCst) <= 3);
    agent
        .before_sending("a/b.pdf", &shown(&pictures), false)
        .unwrap();
    assert!(
        agent
            .before_sending("a/b.pdf", &shown(&pictures), true)
            .is_err()
    );
    let first = told.lock().unwrap()[0].clone();
    assert_eq!(
        (first.file.as_str(), first.pictures, first.beside),
        ("a/b.pdf", 3, false)
    );
    assert_eq!(
        (first.provider.as_str(), first.model.as_str()),
        ("openai-compatible", "m")
    );
    assert_eq!(first.host, agent.host());
}

#[test]
fn the_key_is_in_nothing_that_is_shown() {
    let key = "sk-very-secret-0123456789";
    let body = json!({"error": {"code": key, "type": "xx-secret-0123", "message": format!("Incorrect key {key}")}});
    for status in [400, 401, 403, 404, 429, 500] {
        let refusal = answer(
            status,
            &format!("X-Key: {key}\r\nRetry-After: 999\r\n"),
            &body.to_string(),
        );
        let server = Server::saying(refusal);
        let agent = agent(json!({
            "base_url": format!("http://{}/v1", server.address), "api_key": key, "max_retries": 0, "cache_namespace": "x",
        }));
        let error = agent.recognize(PNG, &[]).unwrap_err();
        let seen = format!(
            "{error} {error:?} {agent:?} {:?} {:?} {:?}",
            agent.notes(),
            agent.reader(),
            agent.identity()
        );
        assert!(!seen.contains("secret") && !seen.contains("0123"), "{seen}");
    }
    let settings = json!({"base_url": "https://api.example.com", "api_key": "sk\u{7f}-secret"});
    let Value::Object(settings) = settings else {
        panic!()
    };
    let error = HostedOcr::new("openai-compatible", Some("m"), settings)
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "The key for openai-compatible has a sign that no key has."
    );
}

#[test]
fn a_key_that_runs_out_is_fetched_again() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    let server = Server::new(move |mut stream, _| {
        while let Some((head, _)) = request(&mut stream) {
            let key = head
                .lines()
                .find_map(|line| line.strip_prefix("Authorization: Bearer "))
                .unwrap();
            let first = kept.lock().unwrap().is_empty();
            kept.lock()
                .unwrap()
                .push(format!("{key} {}", head.split(' ').nth(1).unwrap()));
            let answer = if first {
                answer(401, "", "{}")
            } else {
                words("read")
            };
            stream.write_all(&answer).unwrap();
        }
    });
    let fetched = Arc::new(AtomicUsize::new(0));
    let count = fetched.clone();
    let own = Own {
        google: true,
        tokens: Some(Arc::new(move |_| {
            let number = count.fetch_add(1, Ordering::SeqCst);
            // The third one runs out at once.
            let good = if number == 1 { 60 } else { 3600 };
            Ok(Token {
                value: format!("token-{number}"),
                until: Some(SystemTime::now() + Duration::from_secs(good)),
                project: Some("of-adc".into()),
                payer: None,
            })
        })),
        ..Own::default()
    };
    let settings = json!({"base_url": format!("http://{}", server.address), "location": "global"});
    let Value::Object(settings) = settings else {
        panic!()
    };
    let agent = HostedOcr::with("vertex-anthropic", None, settings, own).unwrap();
    let to =
        "/projects/of-adc/locations/global/publishers/anthropic/models/claude-opus-5-5:rawPredict";
    // The server answers like OpenAI, which is no answer of this API.
    let error = agent.recognize(PNG, &[]).unwrap_err().to_string();
    assert!(error.contains("something that is not its API"), "{error}");
    for _ in 0..2 {
        let _ = agent.recognize(PNG, &[]);
    }
    let seen = seen.lock().unwrap().clone();
    let expected = ["token-0", "token-1", "token-2", "token-2"].map(|key| format!("{key} {to}"));
    assert_eq!(seen, expected);
    assert_eq!(fetched.load(Ordering::SeqCst), 3);
}

#[test]
fn settings_that_cannot_be_used_are_told_before_anything_is_sent() {
    let wrong = |provider: &str, model: Option<&str>, settings: Value| {
        let Value::Object(settings) = settings else {
            panic!()
        };
        HostedOcr::new(provider, model, settings)
            .unwrap_err()
            .to_string()
    };
    let far = "https://api.example.com/v1";
    assert!(
        wrong("azure", None, json!({})).starts_with("Unknown OCR provider. Choose from openai, ")
    );
    assert_eq!(
        wrong(
            "openai-compatible",
            None,
            json!({"base_url": far, "api_key": "k"})
        ),
        "A stable model or model_id is required"
    );
    assert_eq!(
        wrong("openai-compatible", Some("m"), json!({})),
        "openai-compatible requires a base_url"
    );
    assert!(
        wrong("openai-compatible", Some("m"), json!({"base_url": far}))
            .starts_with("Supply an explicit api_key")
    );
    assert!(
        wrong("openai", None, json!({"api_key": "k", "timeout": 0})).starts_with("timeout must be")
    );
    assert!(
        wrong("openai", None, json!({"api_key": "k", "max_retries": -1}))
            .starts_with("max_retries must be")
    );
    assert!(
        wrong(
            "openai",
            None,
            json!({"api_key": "k", "max_concurrency": 0})
        )
        .contains("must be positive")
    );
    let told = wrong("openai", None, json!({"api_key": "k", "http_client": "x"}));
    assert!(
        told.starts_with("OCR with openai has no setting http_client: ")
            && told.contains("HTTPS_PROXY"),
        "{told}"
    );
    assert!(
        wrong("openai", None, json!({"api_key": "k", "callbacks": []}))
            .contains("OCRAgent(chat_model, model_id=...)")
    );
    let field = json!({"api_key": "k", "default_headers": {"X": "a\r\nY: b"}});
    assert!(wrong("openai", None, field).contains("has a sign that HTTP does not allow"));
    // A server near by needs no key, and one far away only the word that there is none.
    for (url, key) in [
        ("http://localhost:11434/v1", None),
        ("http://192.168.0.2/v1", None),
        (far, Some("")),
    ] {
        let mut settings = json!({"base_url": url});
        if let Some(key) = key {
            settings["api_key"] = key.into();
        }
        let agent = agent(settings);
        let plain = agent
            .notes()
            .iter()
            .any(|note| note.contains("without encryption"));
        assert_eq!(plain, url.contains("192.168"), "{:?}", agent.notes());
    }
}
