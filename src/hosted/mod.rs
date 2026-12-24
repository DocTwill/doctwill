//! OCR by a model over the network: OpenAI and servers with the same API, Anthropic, Gemini, and both on Vertex AI.
//!
//! One agent for Python, the program and this crate. It sends each picture in a request of its own, many at the same
//! time over connections that stay open, slows down when the server asks for it, and reads the answer into the form of
//! [`Answer`]. Nothing is sent before a caller has named a provider.
mod failure;
mod form;
mod gate;
mod http;
mod proxy;
mod routes;
mod settings;
#[cfg(test)]
mod tests;
mod wire;

use crate::{Answer, Error, PictureRequest, Recognizer, Result};
use failure::{Asked, Next, Refusal};
pub use failure::{Failure, FailureKind};
#[doc(hidden)]
pub use form::Said;
use gate::{Gate, TRIES};
use http::{Address, Client, Request, allowed};
use proxy::{Proxy, is_here};
use routes::Route;
use serde_json::{Map, Value, json};
pub use settings::Provider;
#[doc(hidden)]
pub use settings::instead;
use std::{
    fmt,
    io::ErrorKind,
    sync::{
        Arc, Mutex, TryLockError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{RecvTimeoutError, channel},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};
use wire::Stop;

/// So many requests of an agent are under way at the same time. Measured with one provider on files of 20 and 60
/// pictures: 16 took a third to a half less time than 8, and none was refused.
pub const AT_ONCE: usize = 16;
/// A model can think for minutes before it writes, and sends nothing until then.
const TIME: Duration = Duration::from_secs(600);
/// How often the caller's thread looks whether the read has ended.
const LOOK: Duration = Duration::from_millis(50);
/// A token of Google that runs out within this time is replaced before it is used, as google-auth does it.
const RUNS_OUT: Duration = Duration::from_secs(225);

/// How sentences name a setting: as a keyword of Python, or as an option of the command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Names {
    #[default]
    Python,
    Command,
}

/// What is about to leave: said before the pictures of a file go out.
#[derive(Clone, Debug, PartialEq)]
pub struct Sending {
    /// The path of the file as the reader got it.
    pub file: String,
    pub pictures: usize,
    /// Whether the pages beside a page go along.
    pub beside: bool,
    /// Whether pictures of this file have gone out before.
    pub again: bool,
    pub provider: String,
    pub host: String,
    pub model: String,
}

/// A key that can run out, such as that of Google.
#[derive(Clone)]
pub struct Token {
    pub value: String,
    /// When it runs out. Without a time a new one is asked for before each request.
    pub until: Option<SystemTime>,
    /// The project of the credentials, for a caller who has named none.
    pub project: Option<String>,
    /// The project that pays.
    pub payer: Option<String>,
}

type Hook<T> = Arc<dyn Fn(T) -> Result<()> + Send + Sync>;
/// Fetches a key. It is given a question that it can ask while it waits: whether the read has ended.
type Tokens = Arc<dyn Fn(&dyn Fn() -> bool) -> std::result::Result<Token, Failure> + Send + Sync>;

/// A chat model that the caller has made: it gets the pictures and the instructions, and the form where it is asked for.
#[doc(hidden)]
pub type Chat =
    Arc<dyn Fn(&PictureRequest, bool) -> std::result::Result<Said, Complaint> + Send + Sync>;

/// An error of a caller's chat model, as far as anything can be seen in it.
#[doc(hidden)]
pub struct Complaint {
    pub status: Option<u16>,
    pub text: String,
    pub headers: Vec<(String, String)>,
    pub failure: Failure,
}

/// What cannot be written as a setting.
#[derive(Default)]
pub struct Own {
    /// Gives the key of each request.
    pub tokens: Option<Tokens>,
    /// Whether `tokens` are those of Google.
    pub google: bool,
    #[doc(hidden)]
    pub chat: Option<Chat>,
    /// Called on the thread of the caller while it waits. An error ends the read.
    pub watch: Option<Arc<dyn Fn() -> Result<()> + Send + Sync>>,
    /// Called before the pictures of a file go out. An error ends the read before anything is sent.
    pub before_send: Option<Hook<Sending>>,
    /// The proxy of the system, where the environment names none.
    pub proxy: Option<String>,
    pub names: Names,
}

enum Key {
    None,
    Fixed(String),
    Asked(Tokens, Fetched),
}

/// What a function for the key has given last.
#[derive(Default)]
struct Fetched {
    /// How often it has been asked.
    turns: AtomicUsize,
    last: Mutex<Option<std::result::Result<Token, Failure>>>,
}

enum Way {
    Web(Box<Web>),
    Chat(Chat),
}

struct Web {
    route: Route,
    client: Client,
    key: Key,
    own_address: bool,
}

/// An agent that has a model read pictures. It can serve many files and threads at the same time.
pub struct HostedOcr {
    way: Way,
    provider: Option<Provider>,
    model: String,
    gate: Gate,
    /// The instructions for an answer in the form, and the form.
    formed: Option<(String, Value)>,
    plain: String,
    identity: Option<String>,
    time: Duration,
    retries: u32,
    /// Whether any request has had an answer.
    answered: AtomicBool,
    own: Own,
    notes: Vec<String>,
}

impl fmt::Debug for HostedOcr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (name, model) = self.reader();
        write!(
            f,
            "HostedOcr({name:?}, model={model:?}, host={:?})",
            self.host()
        )
    }
}

fn option(sentence: impl Into<String>) -> Error {
    Error::Option(sentence.into())
}

/// A whole number that is not negative.
fn whole(settings: &mut Map<String, Value>, name: &str) -> Result<Option<u64>> {
    match settings.shift_remove(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value.as_u64() {
            Some(number) => Ok(Some(number)),
            None => Err(option(format!(
                "{name} must be a whole number, not {value}."
            ))),
        },
    }
}

fn words(settings: &mut Map<String, Value>, name: &str) -> Option<String> {
    let value = settings.shift_remove(name)?;
    value
        .as_str()
        .map(str::to_owned)
        .filter(|text| !text.is_empty())
}

impl HostedOcr {
    /// An agent for a provider: `openai`, `openai-compatible`, `anthropic`, `gemini`, `vertex-gemini` or
    /// `vertex-anthropic`. Without a model it takes the one that [`Provider::model`] names. The settings have the
    /// names of docs/ocr.md: `api_key`, `base_url`, `timeout`, `max_tokens` and so on. A key that is not among them comes
    /// out of the environment.
    pub fn new(provider: &str, model: Option<&str>, settings: Map<String, Value>) -> Result<Self> {
        Self::with(provider, model, settings, Own::default())
    }

    pub fn with(
        provider: &str,
        model: Option<&str>,
        settings: Map<String, Value>,
        own: Own,
    ) -> Result<Self> {
        let known = Provider::find(provider);
        if known.is_none() && own.chat.is_none() {
            let names = Provider::ALL.map(|provider| provider.name().replace('-', "_"));
            return Err(option(format!(
                "Unknown OCR provider. Choose from {}",
                names.join(", ")
            )));
        }
        let model = model.map(str::trim).filter(|model| !model.is_empty());
        let model = model.or_else(|| Some(known?.model()?.0));
        let model = model.ok_or_else(|| option("A stable model or model_id is required"))?;
        let mut settings: Map<String, Value> = (settings.into_iter())
            .filter(|(_, value)| !value.is_null())
            .map(|(name, value)| (settings::canonical(&name).to_owned(), value))
            .collect();

        let structured = match settings.shift_remove("structured") {
            None => true,
            Some(Value::Bool(structured)) => structured,
            Some(other) => {
                return Err(option(format!(
                    "structured must be true or false, not {other}."
                )));
            }
        };
        let most = whole(&mut settings, "max_concurrency")?;
        if most == Some(0) {
            return Err(option("max_concurrency must be positive"));
        }
        // A chat model of the caller can keep mutable state, and only its caller can say that it does not.
        let usual = if own.chat.is_some() { 4 } else { AT_ONCE };
        let most = most.map_or(usual, |most| usize::try_from(most).unwrap_or(usize::MAX));
        let language = words(&mut settings, "language");
        let language = language.map_or(String::new(), |l| format!("\nExpected language: {l}."));
        let prompt = words(&mut settings, "default_prompt");
        let namespace = words(&mut settings, "cache_namespace");
        // A prompt of the caller says itself what to write; it gets the short form.
        let form = if prompt.is_some() {
            form::short()
        } else {
            form::full()
        };
        let instructions =
            |usual: &str| format!("{}{language}", prompt.as_deref().unwrap_or(usual));
        let formed = structured.then(|| {
            let shown = form::spaced(&form);
            let text = format!(
                "{}\nReturn only a JSON object matching this schema.\n{shown}",
                instructions(form::FILLED)
            );
            (text, form)
        });
        let plain = instructions(form::PLAIN);

        let mut notes = Vec::new();
        let (mut time, mut retries) = (TIME, 0);
        let (way, about) = if let Some(chat) = &own.chat {
            (Way::Chat(chat.clone()), Value::Object(settings))
        } else {
            let provider = known.expect("looked at above");
            if let Some(seconds) = settings.get("timeout") {
                let seconds = seconds.as_f64().filter(|seconds| *seconds > 0.0);
                let seconds = seconds.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
                time = seconds
                    .ok_or_else(|| option("timeout must be a number of seconds above nought."))?;
                // A clock cannot count further than that, and nobody waits a year.
                time = time.min(Duration::from_secs(365 * 86_400));
            }
            let most_retries = whole(&mut settings, "max_retries")?;
            retries = most_retries.map_or(if provider.is_gemini() { 5 } else { 2 }, |n| {
                n.min(100) as u32
            });
            let web = Web::new(provider, model, settings, structured, most, &own)?;
            notes.clone_from(&web.route.notes);
            if !web.route.address.tls && !is_here(&web.route.address.host) {
                let host = web.route.address.shown();
                let key = if matches!(web.key, Key::None) {
                    "The pictures go"
                } else {
                    "The pictures and the key go"
                };
                notes.push(format!("{key} to http://{host} without encryption."));
            }
            let about = web.route.identity();
            (Way::Web(Box::new(web)), about)
        };
        // Without a name of the caller's own, answers for one account could be given to another.
        let hosted = own.chat.is_none();
        let identity = (namespace.is_some() || !hosted).then(|| {
            let about = json!(["hosted-v1", namespace, model, formed, plain, about]);
            doctwill_core::sha256(about.to_string().as_bytes())
        });
        Ok(Self {
            way,
            provider: known.filter(|_| hosted),
            model: model.to_owned(),
            gate: Gate::new(most),
            formed,
            plain,
            identity,
            time,
            retries,
            answered: AtomicBool::new(false),
            own,
            notes,
        })
    }

    /// What the caller should know about the settings, such as that pictures go out without encryption.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// The host that the pictures go to.
    pub fn host(&self) -> String {
        match &self.way {
            Way::Web(web) => web.route.address.shown(),
            Way::Chat(_) => String::new(),
        }
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// The instructions for an answer in the form, or in plain Markdown, and the form.
    #[doc(hidden)]
    pub fn instructions(&self, formed: bool) -> (&str, Option<&Value>) {
        match self.formed.as_ref().filter(|_| formed) {
            Some((text, form)) => (text, Some(form)),
            None => (&self.plain, None),
        }
    }

    /// Ends the read when the caller wants it.
    fn look(&self) -> Result<()> {
        doctwill_core::cancel::check()?;
        self.own.watch.as_ref().map_or(Ok(()), |watch| watch())
    }

    /// The answers for pictures, in their order: at most as many requests at the same time as the agent may make, and
    /// the next one as soon as one has its answer. A failure belongs to its picture. Only one that every picture would
    /// meet ends the rest: None for a picture that was not asked for. An error means that the caller has ended it.
    pub fn read(
        &self,
        pictures: &[PictureRequest],
    ) -> Result<Vec<Option<std::result::Result<Answer, Failure>>>> {
        let mut answers: Vec<_> = pictures.iter().map(|_| None).collect();
        if pictures.is_empty() {
            return Ok(answers);
        }
        // In a batch the caller's thread looks for signals first, so that nothing is sent behind a Ctrl-C.
        crate::before_ocr()?;
        crate::start_ocr()?;
        self.look()?;
        let stop = Stop::default();
        let next = AtomicUsize::new(0);
        // A setting is wrong. The requests under way go on, because their answers are paid for.
        let last = AtomicBool::new(false);
        // Why a thread could not be started. Fewer of them do the same work.
        let (mut ended, mut short) = (None, None);
        thread::scope(|scope| {
            let (sender, receiver) = channel();
            for _ in 0..self.gate.most().min(pictures.len()) {
                let (sender, next, last, stop) = (sender.clone(), &next, &last, &stop);
                let work = move || {
                    while !last.load(Ordering::Relaxed) && stop.check().is_ok() {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(shown) = pictures.get(index) else {
                            break;
                        };
                        let answer = self.one(shown, stop, Some(last));
                        if answer.as_ref().is_err_and(|failure| failure.setting) {
                            last.store(true, Ordering::Relaxed);
                        }
                        if answer
                            .as_ref()
                            .is_err_and(|f| f.kind == FailureKind::Ended && f.cause.is_none())
                        {
                            break;
                        }
                        if sender.send((index, answer)).is_err() {
                            break;
                        }
                    }
                };
                let thread = thread::Builder::new().name("doctwill-ocr".into());
                if let Err(error) = thread.spawn_scoped(scope, work) {
                    short = Some(error);
                    break;
                }
            }
            drop(sender);
            let mut looked = Instant::now();
            loop {
                let found = receiver.recv_timeout(LOOK);
                if matches!(found, Err(RecvTimeoutError::Disconnected)) {
                    break;
                }
                if let Ok((index, answer)) = found {
                    answers[index] = Some(answer);
                }
                if ended.is_none() && looked.elapsed() >= LOOK {
                    looked = Instant::now();
                    if let Err(error) = self.look() {
                        stop.end();
                        ended = Some(error);
                    }
                }
            }
        });
        // An error of the caller's own code, such as a key that nobody could fetch because the program was stopped.
        let own = answers
            .iter_mut()
            .flatten()
            .find_map(|answer| match answer {
                Err(failure) if failure.kind == FailureKind::Ended => failure.cause.take(),
                _ => None,
            });
        let own = own.map(|cause| Error::Io(std::io::Error::new(ErrorKind::Interrupted, cause)));
        // Without a single thread there is no answer at all.
        let short = short.filter(|_| answers.iter().all(Option::is_none));
        match own.or(ended).or(short.map(Error::Io)) {
            Some(error) => Err(error),
            None => Ok(answers),
        }
    }

    /// The answer for one picture, on this thread.
    #[doc(hidden)]
    pub fn read_here(&self, picture: &PictureRequest) -> std::result::Result<Answer, Failure> {
        self.one(picture, &Stop::default(), None)
    }

    /// One picture: with the form, and once more without it where that gave nothing.
    fn one(
        &self,
        shown: &PictureRequest,
        stop: &Stop,
        last: Option<&AtomicBool>,
    ) -> std::result::Result<Answer, Failure> {
        let (mut input, mut output, mut cut) = (0, 0, false);
        for formed in [true, false] {
            if formed && self.formed.is_none() {
                continue;
            }
            let said = match self.say(shown, formed, stop, last) {
                Ok(said) => said,
                Err(failure)
                    if failure.setting
                        || failure.kind == FailureKind::Ended
                        || input + output == 0 =>
                {
                    return Err(failure);
                }
                // What the first answer has cost is not lost.
                Err(_) => break,
            };
            input += said.input_tokens;
            output += said.output_tokens;
            let mut answer = said.answer(formed);
            cut |= answer.cut;
            if !answer.text.is_empty() || answer.refused || answer.empty {
                (answer.input_tokens, answer.output_tokens) = (input, output);
                return Ok(answer);
            }
        }
        // An answer that stopped at the limit is named, never used.
        Ok(Answer {
            cut,
            input_tokens: input,
            output_tokens: output,
            ..Answer::default()
        })
    }

    /// One answer of the model. A server with too many calls is asked again when it has room, and one that was not
    /// well after a moment.
    fn say(
        &self,
        shown: &PictureRequest,
        formed: bool,
        stop: &Stop,
        last: Option<&AtomicBool>,
    ) -> std::result::Result<Said, Failure> {
        let (mut refused, mut failed) = (0, 0);
        let look = || match &self.way {
            Way::Web(_) => stop.check().map_err(Failure::from),
            // It is called on the thread of the caller, so nobody else looks.
            Way::Chat(_) => self.look().map_err(|error| Failure {
                cause: match error {
                    Error::Io(error) => error.into_inner(),
                    error => Some(Box::new(error)),
                },
                ..Failure::ended()
            }),
        };
        loop {
            let place = self.gate.enter(&look)?;
            if last.is_some_and(|last| last.load(Ordering::Relaxed)) && refused + failed > 0 {
                // Another picture has met what this one would meet.
                return Err(Failure::ended());
            }
            let (failure, next) = match &self.way {
                Way::Chat(chat) => match chat(shown, formed) {
                    Ok(said) => return Ok(said),
                    Err(complaint) => self.complained(complaint),
                },
                Way::Web(web) => {
                    let mut pictures = vec![shown.picture];
                    pictures.extend(shown.neighbors.iter().map(Vec::as_slice));
                    match web.ask(self, &pictures, formed, stop) {
                        Ok(said) => {
                            self.answered.store(true, Ordering::Relaxed);
                            return Ok(said);
                        }
                        Err(why) => why,
                    }
                }
            };
            match next {
                Next::Slower(wait) if refused + 1 < TRIES => {
                    // A wait that the server does not name grows with each turn.
                    place.slower(wait.unwrap_or(Duration::from_secs(1 << refused.min(4))));
                    refused += 1;
                }
                Next::Again(wait) if failed < self.retries => {
                    let nothing = failure.kind == FailureKind::NoConnection;
                    // Without a network nobody should wait half a minute for that news.
                    if nothing && failed >= 2 {
                        return Err(self.unreached(failure));
                    }
                    let first = if nothing { None } else { self.provider };
                    let first = if first.is_some_and(Provider::is_gemini) {
                        1.0
                    } else {
                        0.5
                    };
                    let usual = f64::min(first * f64::from(1u32 << failed.min(5)), 16.0);
                    failed += 1;
                    // The place is free for another picture while this one waits.
                    drop(place);
                    let wait = wait.filter(|wait| !wait.is_zero());
                    stop.sleep(wait.unwrap_or_else(|| Duration::from_secs_f64(usual * jitter())))?;
                }
                _ => return Err(self.unreached(failure)),
            }
        }
    }

    /// Nothing answers at the address, and nothing ever has: each other picture would only learn the same.
    fn unreached(&self, mut failure: Failure) -> Failure {
        if failure.kind == FailureKind::NoConnection && !self.answered.load(Ordering::Relaxed) {
            failure.setting = true;
        }
        failure
    }

    /// What an error of the caller's chat model means.
    fn complained(&self, complaint: Complaint) -> (Failure, Next) {
        let Complaint {
            status: Some(status),
            text,
            headers,
            failure,
        } = complaint
        else {
            return (complaint.failure, Next::Never);
        };
        let header = |name: &str| {
            let found = headers
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(name));
            found.map(|(_, value)| value.clone())
        };
        let refusal = Refusal {
            status,
            text: &text,
            header: &header,
        };
        let asked = Asked {
            provider: Provider::Compatible,
            model: &self.model,
            host: "The server",
            key: Some(""),
            names: self.own.names,
            own_address: false,
        };
        let (judged, next) = refusal.judged(&asked);
        // Its own client has asked again as often as it was told to.
        let next = if matches!(next, Next::Slower(_)) {
            next
        } else {
            Next::Never
        };
        if judged.setting && !(300..400).contains(&status) && failure.cause.is_some() {
            let sentence = judged
                .sentence
                .replace("The openai-compatible API", "The injected API");
            return (Failure { sentence, ..judged }, Next::Never);
        }
        (failure, next)
    }
}

/// Between three quarters and one, so that many agents do not all come back at the same moment.
fn jitter() -> f64 {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    1.0 - 0.25 * f64::from(now.subsec_nanos() % 1000) / 1000.0
}

impl Stop {
    /// Waits, unless the read ends before.
    fn sleep(&self, time: Duration) -> std::result::Result<(), Failure> {
        let until = Instant::now() + time;
        loop {
            self.check()?;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            thread::sleep(left.min(LOOK));
        }
    }
}

impl Web {
    fn new(
        provider: Provider,
        model: &str,
        mut settings: Map<String, Value>,
        structured: bool,
        most: usize,
        own: &Own,
    ) -> Result<Self> {
        let name = provider.name();
        for setting in settings.keys() {
            if let Some(instead) = settings::instead(setting) {
                return Err(option(format!(
                    "OCR with {name} has no setting {setting}: {instead}."
                )));
            }
        }
        let google = own.google && own.tokens.is_some();
        settings::normalize(provider, model, &mut settings, google).map_err(option)?;
        let env = |name: &str| std::env::var(name).ok();
        let own_address = settings.contains_key("base_url");
        let given = settings.shift_remove("api_key").map(|key| match key {
            Value::String(key) => key,
            other => other.to_string(),
        });
        let key = match (given, &own.tokens) {
            (Some(key), _) => Some(key),
            (None, Some(_)) => None,
            // The variable that Google's own program looks at first comes first.
            (None, None) if own_address => None,
            (None, None) => {
                let mut names = provider.keys().to_vec();
                if provider == Provider::Gemini {
                    names.reverse();
                }
                names
                    .into_iter()
                    .filter_map(env)
                    .find(|key| !key.trim().is_empty())
            }
        };
        let key = match (key, &own.tokens) {
            (Some(key), _) => match key.trim() {
                "" => Key::None,
                key if key.is_ascii() && allowed(key) => Key::Fixed(key.to_owned()),
                _ => {
                    return Err(option(format!(
                        "The key for {name} has a sign that no key has."
                    )));
                }
            },
            (None, Some(tokens)) => Key::Asked(tokens.clone(), Fetched::default()),
            (None, None) if own_address => Key::None,
            (None, None) if provider.is_vertex() => {
                return Err(option(format!(
                    "OCR with {name} needs a token of Google: pass it as api_key, or use the Python package, which \
                     signs in with the credentials of this machine."
                )));
            }
            (None, None) => {
                let names = provider.keys().join(" or ");
                return Err(option(format!(
                    "OCR with {name} needs an API key: set {names}, or pass api_key=."
                )));
            }
        };
        let route = Route::new(provider, model, settings, structured, &env).map_err(option)?;
        if route.lacks_project() && !google {
            return Err(option(format!(
                "OCR with {name} needs a Google Cloud project: set GOOGLE_CLOUD_PROJECT or pass project=."
            )));
        }
        let proxies = ["https_proxy", "http_proxy", "all_proxy"];
        let none = !proxies
            .iter()
            .any(|name| env(name).or_else(|| env(&name.to_uppercase())).is_some());
        let get = |name: &str| match env(name) {
            None if none && proxies.contains(&name) => own.proxy.clone(),
            found => found,
        };
        let proxy = Proxy::of(&route.address, &get).map_err(option)?;
        Ok(Self {
            client: Client::new(route.address.clone(), proxy, most),
            route,
            key,
            own_address,
        })
    }

    /// The key of a request. `fresh` says that the last one was refused.
    fn token(
        &self,
        fresh: bool,
        ended: &dyn Fn() -> bool,
    ) -> std::result::Result<Option<Token>, Failure> {
        let (ask, fetched) = match &self.key {
            Key::None => return Ok(None),
            Key::Fixed(key) => {
                return Ok(Some(Token {
                    value: key.clone(),
                    until: None,
                    project: None,
                    payer: None,
                }));
            }
            Key::Asked(ask, fetched) => (ask, fetched),
        };
        let turn = fetched.turns.load(Ordering::SeqCst);
        // Another one may be asking just now, which can take long.
        let mut last = loop {
            match fetched.last.try_lock() {
                Ok(last) => break last,
                Err(TryLockError::Poisoned(last)) => break last.into_inner(),
                Err(TryLockError::WouldBlock) if ended() => return Err(Failure::ended()),
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(2)),
            }
        };
        // What it has learned while this one waited counts for both.
        let news = fetched.turns.load(Ordering::SeqCst) != turn;
        match last.as_ref() {
            Some(Err(failure)) if news => return Err(failure.again()),
            Some(Ok(token)) => {
                let good = |until| until > SystemTime::now() + RUNS_OUT;
                if news || !fresh && token.until.is_some_and(good) {
                    return Ok(Some(token.clone()));
                }
            }
            _ => {}
        }
        if ended() {
            return Err(Failure::ended());
        }
        let found = ask(ended).and_then(|mut token| {
            token.value = token.value.trim().to_owned();
            let plain = token.value.is_ascii() && allowed(&token.value);
            if !plain || !token.payer.as_deref().is_none_or(allowed) {
                let sentence = "The key that was fetched has a sign that no key has.";
                return Err(Failure::setting(FailureKind::RequestRejected, sentence));
            }
            Ok(token)
        });
        fetched.turns.fetch_add(1, Ordering::SeqCst);
        *last = Some(match &found {
            Ok(token) => Ok(token.clone()),
            Err(failure) => Err(failure.again()),
        });
        found.map(Some)
    }

    fn ask(
        &self,
        agent: &HostedOcr,
        pictures: &[&[u8]],
        formed: bool,
        stop: &Stop,
    ) -> std::result::Result<Said, (Failure, Next)> {
        let never = |failure: Failure| (failure, Next::Never);
        let (instructions, form) = agent.instructions(formed);
        let body = self.route.body(pictures, instructions, form);
        let mut fresh = false;
        loop {
            let ended = || stop.check().is_err();
            let token = self.token(fresh, &ended).map_err(never)?;
            let mut headers = self.route.headers.clone();
            if let Some(token) = token.as_ref().filter(|token| !token.value.is_empty()) {
                let own = |name: &str| {
                    headers
                        .iter()
                        .any(|(known, _)| known.eq_ignore_ascii_case(name))
                };
                // A caller who sets the header knows a way of his own to sign in.
                if self.route.provider == Provider::Gemini {
                    if !own("x-goog-api-key") {
                        headers.push(("x-goog-api-key".into(), token.value.clone()));
                    }
                } else if !own("authorization") {
                    headers.push(("Authorization".into(), format!("Bearer {}", token.value)));
                }
                if let Some(payer) = &token.payer {
                    headers.push(("x-goog-user-project".into(), payer.clone()));
                }
            }
            let project = token.as_ref().and_then(|token| token.project.as_deref());
            let path = self.route.path(project).ok_or_else(|| {
                let sentence = "The credentials of Google name no project: set GOOGLE_CLOUD_PROJECT or pass project=.";
                never(Failure::setting(FailureKind::RequestRejected, sentence))
            })?;
            let request = Request {
                path: &path,
                headers: &headers,
                body: &body,
                time: agent.time,
            };
            let reply = self.client.send(&request, stop).map_err(|trouble| {
                let failure = Failure::from(trouble);
                let next = match failure.kind {
                    FailureKind::Ended => Next::Never,
                    _ => Next::Again(None),
                };
                (failure, next)
            })?;
            let key = token
                .as_ref()
                .map(|token| token.value.as_str())
                .filter(|key| !key.is_empty());
            let host = self.route.address.shown();
            let asked = Asked {
                provider: self.route.provider,
                model: &self.route.model,
                host: &host,
                key,
                names: agent.own.names,
                own_address: self.own_address,
            };
            let header = |name: &str| reply.header(name).map(str::to_owned);
            let (mut status, mut inside) = (reply.status, false);
            if (200..300).contains(&status) {
                let answer = form::json_of(&reply.body);
                if let Some(said) = answer.as_ref().and_then(|answer| self.route.said(answer)) {
                    return Ok(said);
                }
                let error = answer.as_ref().and_then(|answer| answer.get("error"));
                let Some(error) = error.filter(|error| !error.is_null()) else {
                    return Err(never(self.unreadable(answer.is_none(), &host, agent)));
                };
                // Some servers put an error, often that of another one behind them, into an answer that calls itself
                // good.
                let code = error.get("code").and_then(Value::as_u64);
                let code = code.and_then(|code| u16::try_from(code).ok());
                let words = ["code", "type"].map(|name| error.get(name).and_then(Value::as_str));
                let busy = words
                    .into_iter()
                    .flatten()
                    .any(|word| word.contains("overloaded") || word.contains("rate_limit"));
                inside = true;
                status = match code.filter(|code| (400..600).contains(code)) {
                    Some(code) => code,
                    None if busy => 429,
                    None => 500,
                };
            }
            if status == 401 && !fresh && matches!(self.key, Key::Asked(..)) {
                // The token can have been withdrawn before its time.
                fresh = true;
                continue;
            }
            let text = String::from_utf8_lossy(&reply.body[..reply.body.len().min(64 << 10)]);
            let refusal = Refusal {
                status,
                text: &text,
                header: &header,
            };
            let (mut failure, next) = refusal.judged(&asked);
            if inside {
                failure.status = Some(reply.status);
                if !failure.setting {
                    let words = refusal
                        .words(key)
                        .map_or(String::new(), |words| format!(" ({words})"));
                    failure.sentence = format!("{host} reports an error in its answer{words}");
                }
            }
            return Err((failure, next));
        }
    }

    /// An answer that is not of this API. If it is no JSON either and no other has come, the address is wrong.
    fn unreadable(&self, strange: bool, host: &str, agent: &HostedOcr) -> Failure {
        let kind = FailureKind::UnreadableAnswer;
        if strange && self.own_address && !agent.answered.load(Ordering::Relaxed) {
            let url = match agent.own.names {
                Names::Python => "base_url",
                Names::Command => "--ocr-url",
            };
            let sentence = format!(
                "{host} answered with something that is not its API: check {url}, which normally ends in /v1."
            );
            return Failure::setting(kind, sentence);
        }
        Failure::new(
            kind,
            format!("{host} answered with something that is not its API"),
        )
    }
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure {
                kind: FailureKind::Ended,
                cause,
                ..
            } => Error::Io(match cause {
                Some(cause) => std::io::Error::new(ErrorKind::Interrupted, cause),
                None => ErrorKind::Interrupted.into(),
            }),
            Failure {
                setting: true,
                sentence,
                ..
            } => Error::Option(sentence),
            Failure { sentence, .. } => Error::Invalid(sentence),
        }
    }
}

impl Recognizer for HostedOcr {
    fn identity(&self) -> Option<String> {
        self.identity.clone()
    }

    fn recognize(&self, picture: &[u8], neighbors: &[Vec<u8>]) -> Result<Answer> {
        let shown = [PictureRequest { picture, neighbors }];
        if matches!(self.way, Way::Chat(_)) {
            return Ok(self.read_here(&shown[0])?);
        }
        let answer = self.read(&shown)?.pop().flatten();
        Ok(answer.unwrap_or_else(|| Err(Failure::ended()))?)
    }

    fn profile(&self) -> &str {
        self.provider.map_or("default", Provider::name)
    }

    fn reader(&self) -> (String, String) {
        let name = self.provider.map_or("injected", Provider::name);
        (name.to_owned(), self.model.clone())
    }

    fn at_once(&self) -> usize {
        self.gate.most()
    }

    fn before_sending(&self, file: &str, pictures: &[PictureRequest], again: bool) -> Result<()> {
        let Some(hook) = &self.own.before_send else {
            return Ok(());
        };
        let (provider, model) = self.reader();
        hook(Sending {
            file: file.to_owned(),
            pictures: pictures.len(),
            beside: pictures.iter().any(|shown| !shown.neighbors.is_empty()),
            again,
            provider,
            host: self.host(),
            model,
        })
    }

    fn recognize_many(&self, pictures: &[PictureRequest]) -> Vec<Option<Result<Answer>>> {
        match self.read(pictures) {
            Ok(answers) => (answers.into_iter())
                .map(|answer| answer.map(|a| a.map_err(Error::from)))
                .collect(),
            // An error that belongs to no picture belongs to the first: its reader ends there.
            Err(error) => vec![Some(Err(error))],
        }
    }
}

/// The settings of a provider as they are checked, for the Python package.
#[doc(hidden)]
pub fn normalized(
    provider: &str,
    model: &str,
    mut settings: Map<String, Value>,
    credentials: bool,
) -> Result<Map<String, Value>> {
    let provider = Provider::find(provider).ok_or_else(|| option("Unknown OCR provider"))?;
    settings::normalize(provider, model, &mut settings, credentials).map_err(option)?;
    Ok(settings)
}

/// The address that the requests of a provider go to when the caller gives none.
pub fn usual_address(provider: Provider, location: Option<&str>) -> String {
    let env = |name: &str| std::env::var(name).ok();
    let address = routes::usual(provider, location.unwrap_or("global"), &env);
    address.trim_end_matches('/').to_owned()
}

/// Whether a server at this address can be asked without a key: on this machine, or in a network of one's own.
pub fn is_near(url: &str) -> bool {
    Address::parse(url).is_some_and(|address| proxy::is_near(&address.host))
}
