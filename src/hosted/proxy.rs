//! The way to a server: which proxy the user has set, and for which hosts none.
use super::http::{Address, Fault, Trouble, split_port, tunnel};
use super::wire::{Stop, Wire, dial, tls};
use base64::{Engine, prelude::BASE64_STANDARD};
use std::{fmt, net::IpAddr, time::Instant};

/// A proxy that takes HTTP. Its password is in no text that this program writes.
#[derive(Clone, PartialEq)]
pub(super) struct Proxy {
    address: Address,
    /// What it wants to know before it lets anybody through.
    word: Option<String>,
}

impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Proxy({})", self.address.shown())
    }
}

/// The variable that is set, in small letters before capitals. An empty one says that there is none.
fn set(get: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    get(name).or_else(|| get(&name.to_ascii_uppercase()))
}

impl Proxy {
    /// The proxy for an address, out of HTTPS_PROXY or HTTP_PROXY, ALL_PROXY and NO_PROXY. A host on this machine
    /// has none.
    pub fn of(
        address: &Address,
        get: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Option<Self>, String> {
        if is_here(&address.host) {
            return Ok(None);
        }
        let name = if address.tls {
            "https_proxy"
        } else {
            "http_proxy"
        };
        // In a web server HTTP_PROXY can be what a visitor has sent in a field called Proxy.
        let web = !address.tls && get("REQUEST_METHOD").is_some();
        let own = if web { get(name) } else { set(get, name) };
        let filled = |text: &String| !text.trim().is_empty();
        let found = own.filter(filled).map(|text| (name, text));
        let found = found.or_else(|| Some(("all_proxy", set(get, "all_proxy").filter(filled)?)));
        let Some((name, text)) = found else {
            return Ok(None);
        };
        if set(get, "no_proxy").is_some_and(|list| spared(&list, &address.host, address.port)) {
            return Ok(None);
        }
        Self::parse(&text).map(Some).map_err(|why| {
            let name = name.to_ascii_uppercase();
            format!("The proxy in {name} cannot be used: {why}.")
        })
    }

    fn parse(text: &str) -> Result<Self, &'static str> {
        const NOT: &str = "write it as http://host:port";
        let text = text.trim();
        let (scheme, rest) = text.split_once("://").unwrap_or(("http", text));
        let scheme = scheme.to_ascii_lowercase();
        if scheme.starts_with("socks") {
            return Err("it is a SOCKS proxy, and only HTTP proxies are known here");
        }
        let rest = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let (user, host) = match rest.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, rest),
        };
        let address = Address::parse(&format!("{scheme}://{host}")).ok_or(NOT)?;
        let word = user.map(|user| {
            let (name, password) = user.split_once(':').unwrap_or((user, ""));
            let mut both = unescaped(name);
            both.push(b':');
            both.extend(unescaped(password));
            format!("Basic {}", BASE64_STANDARD.encode(both))
        });
        Ok(Self { address, word })
    }

    pub fn word(&self) -> Option<&str> {
        self.word.as_deref()
    }

    /// A connection through the proxy: to the server itself where it speaks TLS, else to the proxy, which gets the
    /// whole address with the request.
    pub fn wire(&self, target: &Address, until: Instant, stop: &Stop) -> Result<Wire, Trouble> {
        let shown = self.address.shown();
        let ours = |trouble: Trouble| {
            trouble.map(|why| format!("The proxy {shown} cannot be reached: {why}"))
        };
        let (host, port) = (&self.address.host, self.address.port);
        let mut wire = Wire::Plain(dial(host, port, until, stop).map_err(ours)?);
        if self.address.tls {
            wire = tls(wire, host, until, stop).map_err(ours)?;
        }
        if !target.tls {
            return Ok(wire);
        }
        let watched = stop.watch(wire.socket().stream())?;
        wire.until(until);
        let answer = tunnel(&mut wire, target, self.word());
        stop.check()?;
        drop(watched);
        let to = target.shown();
        let shown = self.address.shown();
        Err(Trouble::Unreached(match answer {
            Ok(200..300) => return Ok(wire),
            Ok(status) => self.refusal(status, &to),
            Err(Fault::Late) => format!("The proxy {shown} gave no answer about {to} in time"),
            Err(_) => format!("The proxy {shown} does not lead to {to}"),
        }))
    }

    /// What it says instead of leading to a server.
    pub fn refusal(&self, status: u16, to: &str) -> String {
        let why = match status {
            407 if self.word.is_some() => "refuses its name and password (407)".into(),
            407 => "wants a name and a password: http://name:password@host:port".into(),
            status => format!("does not lead to {to} (it answered {status})"),
        };
        format!("The proxy {} {why}", self.address.shown())
    }
}

/// `%41` is A. What is no such sign stays as it is.
fn unescaped(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut plain = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let sign = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten();
        match sign.and_then(|sign| u8::from_str_radix(sign, 16).ok()) {
            Some(byte) => {
                plain.push(byte);
                at += 3;
            }
            None => {
                plain.push(bytes[at]);
                at += 1;
            }
        }
    }
    plain
}

/// Whether a host is on the list of those that are reached without a proxy: names with all that ends in them,
/// addresses, networks such as 10.0.0.0/8, each with a port if need be, and * for every host.
fn spared(list: &str, host: &str, port: u16) -> bool {
    let address = host.parse::<IpAddr>().ok();
    list.split([',', ' '])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .any(|entry| {
            if entry == "*" {
                return true;
            }
            if let (Some((network, bits)), Some(address)) = (entry.split_once('/'), address) {
                return within(address, network, bits).unwrap_or(false);
            }
            if let (Ok(entry), Some(address)) = (entry.parse::<IpAddr>(), address) {
                return entry == address;
            }
            let entry = entry.split_once("://").map_or(entry, |(_, rest)| rest);
            let Some((name, its_port)) = split_port(entry) else {
                return false;
            };
            let name = name
                .trim_start_matches('*')
                .trim_matches('.')
                .to_ascii_lowercase();
            let host = host.trim_end_matches('.');
            its_port.is_none_or(|its_port| its_port == port)
                && !name.is_empty()
                && (host == name
                    || host
                        .strip_suffix(&name)
                        .is_some_and(|rest| rest.ends_with('.')))
        })
}

fn within(address: IpAddr, network: &str, bits: &str) -> Option<bool> {
    let bits = bits.parse::<u32>().ok()?;
    Some(match (address, network.parse().ok()?) {
        (IpAddr::V4(a), IpAddr::V4(n)) if bits <= 32 => {
            let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) if bits <= 128 => {
            let mask = u128::MAX.checked_shl(128 - bits).unwrap_or(0);
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    })
}

/// Whether a host is this machine.
pub(super) fn is_here(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V6(address)) => match address.to_ipv4_mapped() {
            Some(address) => address.is_loopback(),
            None => address.is_loopback() || address.is_unspecified(),
        },
        Ok(IpAddr::V4(address)) => address.is_loopback() || address.is_unspecified(),
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}

/// Whether a host is on this machine or in a network of one's own, where a server often has no key.
pub(super) fn is_near(host: &str) -> bool {
    if is_here(host) {
        return true;
    }
    let host = host.trim_end_matches('.');
    let own = |address: std::net::Ipv4Addr| {
        // 100.64.0.0/10 is what private networks over the internet hand out.
        let shared = address.octets()[0] == 100 && address.octets()[1] & 0xc0 == 64;
        address.is_private() || address.is_link_local() || shared
    };
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(address)) => own(address),
        Ok(IpAddr::V6(address)) => match address.to_ipv4_mapped() {
            Some(address) => own(address),
            None => matches!(address.segments()[0], 0xfc00..=0xfdff | 0xfe80..=0xfebf),
        },
        Err(_) => {
            !host.contains('.')
                || [".local", ".internal"]
                    .iter()
                    .any(|end| host.ends_with(end))
        }
    }
}
