//! What `--ocr` and the options beside it mean: Tesseract on this machine, or a model that gets the pictures sent. The
//! names, the rules and the sentences are those of the command that the Python package brings.
use crate::say;
use doctwill::{
    Error, ReadStatus, Reading, Recognizer, Result, Tesseract,
    hosted::{HostedOcr, Names, Own, Provider, Sending, is_near},
};
use serde_json::{Map, Value};
use std::{ffi::OsString, path::Path, sync::Arc, time::Duration};

const SERVICES: [&str; 7] = [
    "tesseract",
    "openai",
    "openai-compatible",
    "anthropic",
    "vertex-anthropic",
    "gemini",
    "vertex-gemini",
];

/// A line that the program cannot take.
#[derive(Debug)]
pub struct Wrong(pub String);

fn wrong<T>(sentence: impl Into<String>) -> std::result::Result<T, Wrong> {
    Err(Wrong(sentence.into()))
}

fn stop(sentence: impl Into<String>) -> Error {
    Error::Option(sentence.into())
}

#[derive(clap::Args)]
#[command(next_help_heading = "OCR")]
pub struct Options {
    /// Read pictures and scanned pages. Alone or with tesseract on this machine; openai, anthropic, gemini or
    /// openai-compatible get the pictures sent.
    #[arg(long, value_name = "NAME[:MODEL]", num_args = 0..=1, require_equals = true, default_missing_value = "tesseract")]
    pub ocr: Option<String>,
    /// The languages, for Tesseract joined with + (default eng). Install the matching language data. A model is told what
    /// to expect.
    #[arg(long, value_name = "CODES")]
    languages: Option<String>,
    /// Include text-bearing PDF pages and small pictures within the OCR scope.
    #[arg(long, requires = "ocr")]
    pub force_ocr: bool,
    /// Select PDF pages needing OCR and eligible pictures (auto), just those pages,
    /// just pictures, or all pages and pictures.
    #[arg(long, requires = "ocr", value_name = "SCOPE", default_value = "auto", value_parser = ["auto", "pages", "pictures", "all"])]
    pub ocr_scope: String,
    /// The model of the service, as NAME:MODEL does.
    #[arg(long, requires = "ocr", value_name = "MODEL")]
    ocr_model: Option<String>,
    /// The address of a server of your own, normally with /v1 at the end: Ollama, vLLM, LM Studio and others.
    #[arg(long, requires = "ocr", value_name = "URL")]
    ocr_url: Option<String>,
    /// The environment variable that holds the key, or none for a server without one. Otherwise OPENAI_API_KEY,
    /// ANTHROPIC_API_KEY, ANTHROPIC_AUTH_TOKEN, GEMINI_API_KEY or GOOGLE_API_KEY.
    #[arg(long, requires = "ocr", value_name = "VARIABLE")]
    ocr_key_env: Option<String>,
    /// Pictures that are with the service at the same time (default 16).
    #[arg(long, requires = "ocr", value_name = "N")]
    ocr_requests: Option<usize>,
    /// The most time for one picture (default 60 for Tesseract, 600 for a service).
    #[arg(long, requires = "ocr", value_name = "SECONDS")]
    ocr_timeout: Option<f64>,
    /// Any other setting of the service, as often as needed: max_tokens=4000, reasoning_effort=low, temperature=0,
    /// max_retries=5, structured=false.
    #[arg(long, requires = "ocr", value_name = "NAME=VALUE")]
    ocr_set: Vec<String>,
    /// Send up to N pages before and after a page with it, at most 4.
    #[arg(long, value_name = "N", default_value_t = 0)]
    pub context_pages: usize,
    /// Count in the JSON how many pictures of a PDF OCR would read, and read none.
    #[arg(long)]
    pub estimate_ocr: bool,
}

/// A service by its name as the documentation writes it, and the model behind the colon.
fn service(text: &str) -> Option<(&'static str, String)> {
    let (name, model) = text.split_once(':').unwrap_or((text, ""));
    let name = name.trim().to_lowercase().replace('_', "-");
    let name = match Provider::find(&name) {
        Some(provider) => provider.name(),
        None => SERVICES.into_iter().find(|known| *known == name)?,
    };
    Some((name, model.trim().to_owned()))
}

fn unknown() -> Wrong {
    Wrong(format!(
        "unknown service for '--ocr': choose one of {}",
        SERVICES.join(", ")
    ))
}

/// Only the name of a service belongs to `--ocr`. Any other word behind it is the file, so `--ocr scan.pdf` goes on
/// meaning what it has always meant. Gives the words as the parser takes them, and the word behind `--ocr` that is no
/// service.
pub fn joined(
    words: impl IntoIterator<Item = OsString>,
) -> std::result::Result<(Vec<OsString>, Option<OsString>), Wrong> {
    let mut words = words.into_iter().peekable();
    let (mut joined, mut doubt) = (Vec::new(), None);
    while let Some(word) = words.next() {
        if word == "--" {
            joined.push(word);
            joined.extend(words);
            break;
        }
        if let Some(name) = word.to_str().and_then(|word| word.strip_prefix("--ocr=")) {
            service(name).ok_or_else(unknown)?;
        }
        if word != "--ocr" {
            joined.push(word);
            continue;
        }
        match words
            .peek()
            .and_then(|next| next.to_str())
            .and_then(|next| service(next).map(|_| next))
        {
            Some(next) => {
                joined.push(format!("--ocr={next}").into());
                words.next();
            }
            None => {
                doubt = words.peek().cloned();
                joined.push(word);
            }
        }
    }
    Ok((joined, doubt))
}

/// A line that the parser refuses because the word behind `--ocr` was taken for a file, which it is not.
pub fn doubted(doubt: Option<OsString>) -> Option<Wrong> {
    let doubt = doubt.filter(|word| !word.to_string_lossy().starts_with('-'))?;
    (!Path::new(&doubt).exists()).then(unknown)
}

/// Settings that carry a secret, or an object that no command line can write.
fn is_secret(name: &str) -> bool {
    let name = name.to_lowercase();
    let words = [
        "key",
        "secret",
        "password",
        "credential",
        "auth",
        "headers",
        "client",
    ];
    words.iter().any(|word| name.contains(word)) || name == "token" || name.ends_with("_token")
}

impl Options {
    /// What is wrong with the options whatever the environment holds.
    pub fn check(&self) -> std::result::Result<(), Wrong> {
        if self.context_pages > 4 {
            return wrong("invalid value for '--context-pages <CONTEXT_PAGES>': at most 4 pages");
        }
        if self.ocr_requests == Some(0) {
            return wrong(
                "invalid value '0' for '--ocr-requests <OCR_REQUESTS>': give a number above it",
            );
        }
        if let Some(seconds) = self.ocr_timeout {
            if seconds == 0.0 {
                return wrong(
                    "invalid value '0' for '--ocr-timeout <OCR_TIMEOUT>': give a number above it",
                );
            }
            if Duration::try_from_secs_f64(seconds).is_err() {
                return wrong(format!(
                    "invalid value '{seconds}' for '--ocr-timeout <OCR_TIMEOUT>': a number of seconds is wanted"
                ));
            }
        }
        for pair in &self.ocr_set {
            let name = pair.split_once('=').map(|(name, _)| name.trim());
            // The value is never repeated: it can be the key itself.
            let why = match name {
                None | Some("") => "write NAME=VALUE",
                Some(name) if is_secret(name) => {
                    "a key is not given here, where other users of the machine can see it; name the variable that \
                     holds it with --ocr-key-env"
                }
                Some(_) => continue,
            };
            return wrong(format!("invalid value for '--ocr-set <OCR_SET>': {why}"));
        }
        if let Some(name) = self.ocr_key_env.as_deref() {
            let begins = |c: char| c.is_ascii_alphabetic() || c == '_';
            let fits =
                name.starts_with(begins) && name.chars().all(|c| begins(c) || c.is_ascii_digit());
            if !fits {
                return wrong(
                    "invalid value for '--ocr-key-env <OCR_KEY_ENV>': write the name of a variable, not the key itself",
                );
            }
        }
        let Some((name, model)) = self.ocr.as_deref().and_then(service) else {
            return Ok(());
        };
        if name == "tesseract" {
            let hosted = [
                (self.ocr_model.is_some(), "'--ocr-model <OCR_MODEL>'"),
                (self.ocr_url.is_some(), "'--ocr-url <OCR_URL>'"),
                (self.ocr_key_env.is_some(), "'--ocr-key-env <OCR_KEY_ENV>'"),
                (
                    self.ocr_requests.is_some(),
                    "'--ocr-requests <OCR_REQUESTS>'",
                ),
                (!self.ocr_set.is_empty(), "'--ocr-set <OCR_SET>'"),
                (!model.is_empty(), "a model"),
            ];
            if let Some((_, option)) = hosted.into_iter().find(|(given, _)| *given) {
                return wrong(format!(
                    "the argument {option} needs a service, for example '--ocr openai'"
                ));
            }
        }
        Ok(())
    }

    /// Who reads the pictures, and whether they leave this machine.
    pub fn recognizer(
        &self,
        cached: bool,
        quiet: bool,
    ) -> Result<Option<(Arc<dyn Recognizer>, bool)>> {
        let Some((name, model)) = self.ocr.as_deref().and_then(service) else {
            return Ok(None);
        };
        let Some(provider) = Provider::find(name) else {
            let usual = Tesseract::default();
            return Ok(Some((
                Arc::new(Tesseract {
                    languages: self.languages.clone().unwrap_or(usual.languages),
                    timeout: self
                        .ocr_timeout
                        .map_or(usual.timeout, Duration::from_secs_f64),
                }),
                false,
            )));
        };
        let own = Own {
            names: Names::Command,
            before_send: (!quiet).then(|| Arc::new(note) as _),
            ..Own::default()
        };
        let (model, settings) = self.settings(provider, model, cached)?;
        let agent = HostedOcr::with(name, Some(&model), settings, own);
        let agent = agent.map_err(|error| self.hushed(error))?;
        if !quiet {
            for note in agent.notes() {
                say(&format!("warning: {note}"));
            }
        }
        Ok(Some((Arc::new(agent), true)))
    }

    /// The model and the settings of a service. A key of the environment goes only to the service that it belongs to.
    fn settings(
        &self,
        provider: Provider,
        model: String,
        cached: bool,
    ) -> Result<(String, Map<String, Value>)> {
        let label = provider.name();
        let variable = |name: &str| {
            std::env::var(name)
                .ok()
                .filter(|key| !key.trim().is_empty())
        };
        let key = match self.ocr_key_env.as_deref() {
            None => None,
            Some("none") => Some(String::new()),
            Some(name) => Some(variable(name).ok_or_else(|| {
                stop("The variable that --ocr-key-env names is empty or not set.")
            })?),
        };
        let given = self
            .ocr_model
            .clone()
            .filter(|model| !model.trim().is_empty());
        let given = given.or(Some(model).filter(|model| !model.is_empty()));
        let model = given.or_else(|| provider.model().map(|(model, _)| model.to_owned()));
        let model = model.ok_or_else(|| {
            stop(format!(
                "OCR with {label} needs --ocr-model, a model that the server has."
            ))
        })?;
        let url = self.ocr_url.as_deref();
        if provider == Provider::Compatible && url.is_none() {
            return Err(stop(
                "OCR with openai-compatible needs --ocr-url, normally with /v1 at the end.",
            ));
        }
        let names = provider.keys();
        if provider.is_vertex() && key.is_none() {
            return Err(stop(format!(
                "OCR with {label} signs in at Google, which only the Python package does: pip install \
                 'doctwill[{label}]'. Or name the variable that holds a token with --ocr-key-env."
            )));
        }
        // A server on this machine mostly has no key. Then none is sent.
        if let Some(url) = url.filter(|url| key.is_none() && (!names.is_empty() || !is_near(url))) {
            let _ = url;
            let first = names.first();
            let not = first.map(|name| format!(": the one in {name} is not sent there"));
            return Err(stop(format!(
                "OCR at the address of --ocr-url needs --ocr-key-env, the variable with the key of that server{}.",
                not.unwrap_or_default()
            )));
        }
        if !names.is_empty() && key.is_none() && !names.iter().any(|name| variable(name).is_some())
        {
            return Err(stop(format!(
                "OCR with {label} needs a key: set {}, or name another variable with --ocr-key-env.",
                names.join(" or ")
            )));
        }
        let mut settings = Map::new();
        for pair in &self.ocr_set {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let name = name.trim().replace('-', "_");
            let option = match name.as_str() {
                "model" => Some("ocr-model"),
                "base_url" => Some("ocr-url"),
                "language" => Some("languages"),
                "scope" => Some("ocr-scope"),
                "context_pages" => Some("context-pages"),
                "provider" => Some("ocr"),
                _ => None,
            };
            if let Some(option) = option {
                return Err(stop(format!(
                    "--ocr-set does not take {name}: use --{option}."
                )));
            }
            let value = serde_json::from_str(value).unwrap_or_else(|_| value.into());
            settings.insert(name, value);
        }
        if cached {
            // The folder belongs to who runs this. Without a name of their own the answers would not be kept.
            settings
                .entry("cache_namespace")
                .or_insert_with(|| "command line".into());
        }
        let own = [
            ("api_key", key.map(Value::from)),
            ("base_url", url.map(Value::from)),
            ("language", self.languages.clone().map(Value::from)),
            ("max_concurrency", self.ocr_requests.map(Value::from)),
            ("timeout", self.ocr_timeout.map(Value::from)),
        ];
        for (name, value) in own {
            if let Some(value) = value {
                settings.insert(name.into(), value);
            }
        }
        Ok((model, settings))
    }

    /// An error without the values of `--ocr-set`: one of them can be a key in the wrong place.
    fn hushed(&self, error: Error) -> Error {
        let text = error.to_string();
        let mut values: Vec<&str> = self
            .ocr_set
            .iter()
            .filter_map(|pair| Some(pair.split_once('=')?.1))
            .collect();
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        let hushed = (values.into_iter().filter(|value| value.len() > 3))
            .fold(text, |text, value| text.replace(value, "..."));
        stop(format!("{}.", hushed.trim_end_matches('.')))
    }
}

/// Says what is about to leave, before it does.
fn note(sending: Sending) -> Result<()> {
    let count = sending.pictures;
    let (s, go) = if count == 1 {
        ("", "goes")
    } else {
        ("s", "go")
    };
    let more = if sending.again { "more " } else { "" };
    let beside = if sending.beside {
        " with the pages beside"
    } else {
        ""
    };
    say(&format!(
        "note: {count} {more}picture{s} of {}{beside} {go} to {} ({}), model {}.",
        sending.file, sending.provider, sending.host, sending.model
    ));
    Ok(())
}

/// What came back for the pictures that were sent in a run.
#[derive(Default)]
pub struct Tally {
    sent: usize,
    read: usize,
    /// Why the last one failed.
    last: Option<String>,
    service: Option<String>,
}

impl Tally {
    pub fn look(&mut self, readings: &[Reading]) {
        for reading in readings.iter().filter(|reading| !reading.sent.is_empty()) {
            self.sent += 1;
            self.read += usize::from(matches!(
                reading.status,
                ReadStatus::Read | ReadStatus::Empty
            ));
            if reading.status == ReadStatus::Failed {
                self.last.clone_from(&reading.reason);
                self.service = Some(reading.provider.clone());
            }
        }
    }

    /// Whether pictures were sent and none came back read. Says why.
    pub fn nothing(&self) -> bool {
        if self.sent == 0 || self.read > 0 {
            return false;
        }
        if let (Some(why), Some(service)) = (&self.last, &self.service) {
            let many = match self.sent {
                1 => "the picture".to_owned(),
                sent => format!("any of the {sent} pictures"),
            };
            let why = why.trim_end_matches('.');
            say(&format!(
                "doctwill: {service} did not read {many}: {why}. Try again later."
            ));
        }
        true
    }
}
