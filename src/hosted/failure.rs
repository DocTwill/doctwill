//! Why a picture has no answer: in words for people, and whether to ask again.
//!
//! A server can repeat a part of the key or of the request in its own words. So none of them is shown but the short
//! names that its API has for errors, and those only when no piece of the key is in them.
use super::Names;
use super::gate::LONGEST;
use super::http::Trouble;
use super::settings::Provider;
use regex::Regex;
use serde_json::Value;
use std::{
    error::Error,
    fmt,
    sync::LazyLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// What kind of failure it is. Each has a class of its own in Python.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    /// Nothing answers at the address.
    NoConnection,
    /// The time for an answer is over.
    NoAnswerInTime,
    /// The server says that the request is wrong.
    RequestRejected,
    /// The server has no room now, or the account has none left.
    TooManyRequests,
    /// The server failed.
    ServerError,
    /// The server answered with something else than its API says.
    UnreadableAnswer,
    /// The caller's own chat model has raised an error.
    Model,
    /// The caller has ended the read.
    Ended,
}

/// Why a picture has no answer.
#[derive(Debug)]
pub struct Failure {
    pub kind: FailureKind,
    /// For people. It never holds a key or words of the server.
    pub sentence: String,
    /// The status of the answer, if there was one.
    pub status: Option<u16>,
    /// Every other picture would meet the same, so the read ends.
    pub setting: bool,
    /// What the caller's own code has raised.
    pub cause: Option<Box<dyn Error + Send + Sync>>,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.sentence)
    }
}

impl Error for Failure {}

impl Failure {
    pub(super) fn new(kind: FailureKind, sentence: impl Into<String>) -> Self {
        Self {
            kind,
            sentence: sentence.into(),
            status: None,
            setting: false,
            cause: None,
        }
    }

    /// One that every other picture would meet, too.
    pub(super) fn setting(kind: FailureKind, sentence: impl Into<String>) -> Self {
        Self {
            setting: true,
            ..Self::new(kind, sentence)
        }
    }

    /// The same for another picture. What the caller's own code has raised stays with the first.
    pub(super) fn again(&self) -> Self {
        Self {
            kind: self.kind,
            sentence: self.sentence.clone(),
            status: self.status,
            setting: self.setting,
            cause: None,
        }
    }

    pub(super) fn ended() -> Self {
        Self::new(FailureKind::Ended, "the read has ended")
    }
}

impl From<Trouble> for Failure {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Unreached(why) => Self::new(FailureKind::NoConnection, why),
            Trouble::Late(why) => Self::new(FailureKind::NoAnswerInTime, why),
            Trouble::Broken(why) => Self::new(FailureKind::UnreadableAnswer, why),
            Trouble::Ended => Self::ended(),
        }
    }
}

/// What to do after a failure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Next {
    Never,
    /// The same request again, after the time that the server names, if it names one.
    Again(Option<Duration>),
    /// The server has too many calls: the whole agent slows down.
    Slower(Option<Duration>),
}

/// A refusal as a server or a chat model tells it.
pub(super) struct Refusal<'a> {
    pub status: u16,
    pub text: &'a str,
    pub header: &'a dyn Fn(&str) -> Option<String>,
}

/// Who was asked, for the sentences.
pub(super) struct Asked<'a> {
    pub provider: Provider,
    pub model: &'a str,
    pub host: &'a str,
    pub key: Option<&'a str>,
    pub names: Names,
    /// Whether the caller has given the address.
    pub own_address: bool,
}

/// The words for an account that has nothing left. Waiting does not help there.
const SPENT: [&str; 7] = [
    "insufficient_quota",
    "credit_balance_exhausted",
    "organization_spend_limit_exceeded",
    "project_spend_limit_exceeded",
    "api_key_spend_limit_exceeded",
    "organization_usage_limit_exceeded",
    "enforced_spend_limit_reached",
];

static NO_PICTURES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?is)(image|vision|multimodal|multi-modal|picture).{0,80}(not supported|unsupported|not support|only supported|does not accept|cannot|can't|not available|not enabled)|(not supported|unsupported|does not support|doesn't support|no support for).{0,40}(image|vision)",
    )
    .unwrap()
});
static WRONG_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)API_KEY_INVALID|api key (?:not valid|expired)").unwrap());
static WAIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"retry(?:_delay|Delay| in)\D{0,20}?(\d+(?:\.\d+)?)").unwrap());

impl Refusal<'_> {
    pub fn judged(&self, asked: &Asked) -> (Failure, Next) {
        let status = self.status;
        let (kind, next) = match status {
            429 | 529 => (FailureKind::TooManyRequests, self.slower()),
            408 | 409 => (FailureKind::RequestRejected, self.again()),
            500.. => (FailureKind::ServerError, self.again()),
            _ => (FailureKind::RequestRejected, Next::Never),
        };
        // The server knows best whether it helps to ask again.
        let next = match ((self.header)("x-should-retry").as_deref(), next) {
            (Some("false"), Next::Again(_)) => Next::Never,
            (Some("true"), Next::Never) if status >= 400 => self.again(),
            (_, next) => next,
        };
        let (sentence, setting) = match self.setting(asked) {
            Some(sentence) => (sentence, true),
            None => (self.sentence(asked), false),
        };
        let failure = Failure {
            status: Some(status),
            setting,
            ..Failure::new(kind, sentence)
        };
        (failure, if setting { Next::Never } else { next })
    }

    fn spent(&self) -> bool {
        SPENT.iter().any(|word| self.text.contains(word))
    }

    fn slower(&self) -> Next {
        match self.wait() {
            // So long a wait means that there is no room today.
            Some(wait) if wait > LONGEST => Next::Never,
            wait => Next::Slower(wait),
        }
    }

    fn again(&self) -> Next {
        match self.wait() {
            Some(wait) if wait > LONGEST => Next::Never,
            wait => Next::Again(wait),
        }
    }

    /// The time that the server asks for: in milliseconds, in seconds, as a date, or in its words.
    fn wait(&self) -> Option<Duration> {
        let seconds = |value: f64| Duration::try_from_secs_f64(value.max(0.0)).ok();
        let number = |text: &str| text.trim().parse::<f64>().ok().filter(|n| n.is_finite());
        if let Some(wait) = (self.header)("retry-after-ms").and_then(|text| number(&text)) {
            return seconds(wait / 1000.0);
        }
        if let Some(text) = (self.header)("retry-after") {
            if let Some(wait) = number(&text) {
                return seconds(wait);
            }
            if let Some(then) = date(&text) {
                return Some(then.duration_since(SystemTime::now()).unwrap_or_default());
            }
        }
        let said = WAIT.captures(self.text)?;
        seconds(number(&said[1])?)
    }

    /// A rejection that every picture would meet, as one sentence.
    fn setting(&self, asked: &Asked) -> Option<String> {
        let (status, model, host) = (self.status, asked.model, asked.host);
        let name = asked.provider.name();
        if matches!(status, 400 | 404 | 415 | 422) && NO_PICTURES.is_match(self.text) {
            let such = asked
                .provider
                .model()
                .map_or("a vision model", |(model, _)| model);
            return Some(format!(
                "The model {model} cannot read pictures: choose a model that accepts images, such as {such}."
            ));
        }
        if matches!(status, 401 | 403) || status == 400 && WRONG_KEY.is_match(self.text) {
            if asked.key.is_none() {
                let how = match asked.names {
                    Names::Python => "pass api_key=",
                    Names::Command => "name the variable that holds it with --ocr-key-env",
                };
                return Some(format!(
                    "The server at {host} wants a key ({status}): {how}."
                ));
            }
            return Some(format!(
                "The {name} API refused the credentials ({status}): check the key or the account's access to {model}."
            ));
        }
        if status == 429 && self.spent() {
            return Some(format!(
                "The account at {name} has nothing left to spend or no quota ({status}): waiting does not help."
            ));
        }
        if status == 404 && self.text.to_lowercase().contains("model") {
            return Some(format!(
                "The {name} API does not know the model {model}: check the model name."
            ));
        }
        let url = match asked.names {
            Names::Python => "base_url",
            Names::Command => "--ocr-url",
        };
        if matches!(status, 404 | 405) && asked.own_address {
            return Some(format!(
                "{host} has nothing at this address ({status}): check {url}, which normally ends in /v1."
            ));
        }
        if (300..400).contains(&status) {
            let to = (self.header)("location").and_then(|to| {
                let address = super::http::Address::parse(to.split(['?', '#']).next()?)?;
                let scheme = if address.tls { "https" } else { "http" };
                Some(format!("{scheme}://{}", address.shown()))
            });
            let to = to.filter(|to| harmless(to, asked.key));
            let to = to.unwrap_or_else(|| "another address".into());
            return Some(format!(
                "{host} sends its callers on to {to} ({status}). DocTwill does not go there by itself, because the \
                 pictures and the key would go along: set {url} to the right address."
            ));
        }
        None
    }

    fn sentence(&self, asked: &Asked) -> String {
        let words = self
            .words(asked.key)
            .map_or(String::new(), |words| format!(": {words}"));
        format!(
            "{} answered {} ({}{words})",
            asked.host,
            self.status,
            word(self.status)
        )
    }

    /// The short names that the API has for the error, as far as they can be shown.
    pub fn words(&self, key: Option<&str>) -> Option<String> {
        let body = serde_json::from_str::<Value>(self.text).ok()?;
        let error = body.get("error").unwrap_or(&body);
        let details = error.get("details");
        let named = [
            details.and_then(|details| details.get("error_code")),
            error.get("code").filter(|code| code.is_string()),
            error.get("status"),
            error.get("type"),
        ];
        let named = named.into_iter().flatten().filter_map(Value::as_str);
        let told: Vec<&str> = (named.take(1))
            .chain(error.get("param").and_then(Value::as_str))
            .filter(|word| {
                let plain = |b: u8| b.is_ascii_alphanumeric() || b"_.-[]".contains(&b);
                (2..=60).contains(&word.len()) && word.bytes().all(plain) && harmless(word, key)
            })
            .collect();
        (!told.is_empty()).then(|| told.join(", "))
    }
}

/// Whether no piece of the key is in a word of the server.
pub(super) fn harmless(word: &str, key: Option<&str>) -> bool {
    let Some(key) = key.map(str::as_bytes).filter(|key| !key.is_empty()) else {
        return true;
    };
    let size = key.len().min(6);
    // A host comes back in small letters, whatever the server has written.
    let mut pieces = key.windows(size);
    !pieces.any(|piece| {
        let mut others = word.as_bytes().windows(size);
        others.any(|other| other.eq_ignore_ascii_case(piece))
    })
}

/// What a status is called.
fn word(status: u16) -> &'static str {
    match status {
        400 => "bad request",
        401 => "unauthorized",
        402 => "payment required",
        403 => "forbidden",
        404 => "not found",
        405 => "method not allowed",
        407 => "a proxy wants a name and a password",
        408 => "request timeout",
        409 => "conflict",
        413 => "the request is too large",
        415 => "unsupported media type",
        422 => "the request cannot be processed",
        429 | 529 => "too many requests",
        500 => "internal server error",
        502 => "bad gateway",
        503 => "service unavailable",
        504 => "gateway timeout",
        501 | 505.. => "an error of the server",
        _ => "an error",
    }
}

/// `Wed, 21 Oct 2026 07:28:00 GMT`
fn date(text: &str) -> Option<SystemTime> {
    let mut parts = text.split_once(", ")?.1.split_ascii_whitespace();
    let day: i64 = parts.next()?.parse().ok()?;
    let months = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let month = parts.next().filter(|month| month.len() == 3)?;
    let month = months.find(month).filter(|at| at % 3 == 0)? as i64 / 3 + 1;
    let year: i64 = parts.next()?.parse().ok()?;
    let mut time = parts
        .next()?
        .split(':')
        .map(|part| part.parse::<i64>().ok());
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    let fits = (1..=31).contains(&day) && (1970..3000).contains(&year);
    if !fits
        || hour > 23
        || minute > 59
        || second > 60
        || !matches!(parts.next(), Some("GMT" | "UTC" | "+0000"))
    {
        return None;
    }
    // The days since 1970, with years that begin in March so that a leap day is the last one.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    let seconds = u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judged(
        status: u16,
        text: &str,
        headers: &[(&str, &str)],
        key: Option<&str>,
    ) -> (Failure, Next) {
        let header = |name: &str| {
            let found = headers.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| (*value).to_owned())
        };
        let refusal = Refusal {
            status,
            text,
            header: &header,
        };
        refusal.judged(&Asked {
            provider: Provider::OpenAi,
            model: "m",
            host: "api.openai.com",
            key,
            names: Names::Python,
            own_address: false,
        })
    }

    #[test]
    fn a_wait_comes_in_four_forms() {
        let later = SystemTime::now() + Duration::from_secs(50);
        let seconds = later.duration_since(UNIX_EPOCH).unwrap().as_secs();
        let (days, rest) = (seconds as i64 / 86_400, seconds % 86_400);
        // The day of a date out of the days since 1970, to write what `date` reads.
        let z = days + 719_468;
        let era = z / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (day, month) = (
            doy - (153 * mp + 2) / 5 + 1,
            if mp < 10 { mp + 3 } else { mp - 9 },
        );
        let year = yoe + era * 400 + i64::from(month <= 2);
        let name = &"JanFebMarAprMayJunJulAugSepOctNovDec"[(month as usize - 1) * 3..][..3];
        let (h, m, s) = (rest / 3600, rest / 60 % 60, rest % 60);
        let text = format!("Thu, {day:02} {name} {year} {h:02}:{m:02}:{s:02} GMT");
        assert_eq!(date(&text), Some(UNIX_EPOCH + Duration::from_secs(seconds)));
        assert_eq!(
            date("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(UNIX_EPOCH + Duration::from_secs(1_445_412_480))
        );
        for wrong in [
            "",
            "soon",
            "Wed, 41 Oct 2015 07:28:00 GMT",
            "Wed, 21 Okt 2015 07:28:00 GMT",
            "Wed, 21 Oct 2015 07:28 GMT",
        ] {
            assert_eq!(date(wrong), None, "{wrong}");
        }
        let wait = |headers: &[(&str, &str)], text: &str| match judged(429, text, headers, None).1 {
            Next::Slower(wait) => wait.map(|wait| wait.as_secs_f64().round() as i64),
            other => panic!("{other:?}"),
        };
        assert_eq!(wait(&[("retry-after", "7")], ""), Some(7));
        assert_eq!(
            wait(&[("retry-after-ms", "2000"), ("retry-after", "7")], ""),
            Some(2)
        );
        assert!((48..=50).contains(&wait(&[("retry-after", &text)], "").unwrap()));
        assert_eq!(
            wait(&[("retry-after", "Wed, 21 Oct 2015 07:28:00 GMT")], ""),
            Some(0)
        );
        assert_eq!(
            wait(&[], r#"{"error": {"details": [{"retryDelay": "12s"}]}}"#),
            Some(12)
        );
        assert_eq!(wait(&[], "Please retry in 12.3s."), Some(12));
        assert_eq!(wait(&[("retry-after", "soon")], ""), None);
        assert_eq!(
            judged(429, "", &[("retry-after", "3600")], None).1,
            Next::Never
        );
    }

    #[test]
    fn a_key_never_comes_back() {
        let key = "sk-proj-abcdefghijklmnop";
        for word in ["sk-proj-abcdef", "xx_abcdefgh", "klmnop"] {
            let text = format!(r#"{{"error": {{"code": "{word}", "message": "{key}"}}}}"#);
            let told = judged(500, &text, &[], Some(key)).0.sentence;
            assert_eq!(told, "api.openai.com answered 500 (internal server error)");
        }
        let text = r#"{"error": {"code": "unsupported_parameter", "param": "temperature"}}"#;
        let told = judged(400, text, &[], Some(key)).0;
        assert_eq!(
            told.sentence,
            "api.openai.com answered 400 (bad request: unsupported_parameter, temperature)"
        );
        assert!(!told.setting);
        let to = format!("https://{key}.example.com/v1");
        let told = judged(301, "", &[("location", &to)], Some(key)).0;
        assert!(
            told.setting && told.sentence.contains("another address"),
            "{told}"
        );
        let told = judged(
            308,
            "",
            &[("location", "https://b.example.com/v1?key=1")],
            Some(key),
        )
        .0;
        assert!(
            told.sentence.contains("https://b.example.com (308)"),
            "{told}"
        );
    }

    #[test]
    fn what_every_picture_would_meet_ends_the_read() {
        let is = |status, text| judged(status, text, &[], Some("a-key-of-mine")).0.setting;
        assert!(is(401, "") && is(403, "") && is(404, "The model `x` does not exist"));
        assert!(is(400, "API key not valid. Please pass a valid API key."));
        assert!(is(400, "image_url is only supported by certain models."));
        assert!(!is(400, "temperature is wrong") && !is(500, "") && !is(413, ""));
        for word in SPENT {
            let (told, next) = judged(
                429,
                &format!(r#"{{"error": {{"code": "{word}"}}}}"#),
                &[],
                None,
            );
            assert!(told.setting && next == Next::Never, "{word}");
        }
        assert_eq!(judged(503, "", &[], None).1, Next::Again(None));
        assert_eq!(
            judged(503, "", &[("x-should-retry", "false")], None).1,
            Next::Never
        );
        assert_eq!(
            judged(400, "", &[("x-should-retry", "true")], None).1,
            Next::Again(None)
        );
    }
}
