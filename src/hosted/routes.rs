//! The six ways to a model: where a request goes, what stands in it, and what its answer says.
use super::form::Said;
use super::http::{Address, Body, allowed};
use super::settings::{Provider, Settings, claude_version, generation};
use serde_json::{Map, Value, json};
use std::fmt::Write;

/// The place of a picture in a body that is not written yet. A control sign stands in no setting.
const HOLE: &str = "\u{1}picture\u{1}";
/// The same in JSON.
const WRITTEN: &str = "\\u0001picture\\u0001";

/// Gemini models that choose their sampling themselves. They ignore what a request says about it.
const FIXED_SAMPLING: [&str; 7] = [
    "gemini-3.5-flash-lite",
    "gemini-3.6-flash",
    "gemini-3.7-flash",
    "gemini-3.8-flash",
    "gemini-4-carbon",
    "gemini-4-hydrogen",
    "gemini-4-neon",
];
const SAMPLING: [&str; 3] = ["temperature", "top_k", "top_p"];

/// Where and how an agent asks. The key is not in it, but a caller can have put another one among the headers.
pub(super) struct Route {
    pub provider: Provider,
    pub model: String,
    pub address: Address,
    path: Path,
    /// All but the one with the key.
    pub headers: Vec<(String, String)>,
    /// The body without the pictures and the instructions.
    body: Settings,
    /// OpenAI's newer API.
    responses: bool,
    /// Whether the form goes along as a schema, too.
    schema: bool,
    /// What a caller should know about the settings.
    pub notes: Vec<String>,
}

enum Path {
    Whole(String),
    /// Around the project, which the credentials of Google name.
    Around(String, String),
}

/// A setting that is taken out of the others because it does not go into the body as it is.
fn take(settings: &mut Settings, name: &str) -> Option<Value> {
    settings.shift_remove(name).filter(|value| !value.is_null())
}

fn take_text(settings: &mut Settings, name: &str) -> Option<String> {
    match take(settings, name)? {
        Value::String(text) => Some(text.trim().to_owned()).filter(|text| !text.is_empty()),
        other => Some(other.to_string()),
    }
}

fn take_fields(settings: &mut Settings, name: &str) -> Result<Settings, String> {
    match take(settings, name) {
        None => Ok(Settings::new()),
        Some(Value::Object(fields)) => Ok(fields),
        Some(_) => Err(format!("{name} must be a dictionary")),
    }
}

/// `thinking_level` is thinkingLevel in the APIs of Google.
fn camel(name: &str) -> String {
    let mut camel = String::with_capacity(name.len());
    for (n, part) in name.split('_').enumerate() {
        let mut letters = part.chars();
        match letters.next() {
            Some(first) if n > 0 => camel.extend(first.to_uppercase()),
            Some(first) => camel.push(first),
            None => {}
        }
        camel.push_str(letters.as_str());
    }
    camel
}

/// A name inside a path. The signs that the makers' own programs leave as they are stay.
fn escaped(text: &str, kept: &[u8]) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char)
            }
            byte if kept.contains(&byte) => out.push(byte as char),
            byte => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The first variable that holds something. A secret out of a file often has a line end behind it.
fn first(env: Env, names: &[&str]) -> Option<String> {
    let texts = names.iter().filter_map(|name| env(name));
    texts
        .map(|text| text.trim().to_owned())
        .find(|text| !text.is_empty())
}

/// The address that the requests of a provider go to, without the settings of a caller.
pub(super) fn usual(provider: Provider, location: &str, env: Env) -> String {
    let (names, default): (&[&str], String) = match provider {
        Provider::OpenAi | Provider::Compatible => (
            &["OPENAI_API_BASE", "OPENAI_BASE_URL"],
            "https://api.openai.com/v1".into(),
        ),
        Provider::Anthropic => (
            &["ANTHROPIC_API_URL", "ANTHROPIC_BASE_URL"],
            "https://api.anthropic.com".into(),
        ),
        Provider::Gemini => (
            &["GOOGLE_GEMINI_BASE_URL"],
            "https://generativelanguage.googleapis.com".into(),
        ),
        Provider::VertexGemini => (&["GOOGLE_VERTEX_BASE_URL"], google(location)),
        Provider::VertexAnthropic => (
            &["ANTHROPIC_VERTEX_BASE_URL"],
            format!("{}/v1", google(location)),
        ),
    };
    first(env, names).unwrap_or(default)
}

fn google(location: &str) -> String {
    match location {
        "global" => "https://aiplatform.googleapis.com".into(),
        "us" | "eu" => format!("https://aiplatform.{location}.rep.googleapis.com"),
        location => format!("https://{location}-aiplatform.googleapis.com"),
    }
}

impl Route {
    /// `settings` have passed [`super::settings::normalize`] and hold only what belongs to the request.
    pub fn new(
        provider: Provider,
        model: &str,
        mut settings: Settings,
        structured: bool,
        env: Env,
    ) -> Result<Self, String> {
        let mut notes = Vec::new();
        let project = take_text(&mut settings, "project").or_else(|| {
            let names: &[&str] = match provider {
                Provider::VertexAnthropic => {
                    &["ANTHROPIC_VERTEX_PROJECT_ID", "GOOGLE_CLOUD_PROJECT"]
                }
                _ => &["GOOGLE_CLOUD_PROJECT"],
            };
            first(env, names).filter(|_| provider.is_vertex())
        });
        let location = take_text(&mut settings, "location").or_else(|| match provider {
            Provider::VertexAnthropic => first(env, &["CLOUD_ML_REGION"]),
            Provider::VertexGemini => first(env, &["GOOGLE_CLOUD_LOCATION"]),
            _ => None,
        });
        let location = location.unwrap_or_else(|| "global".into());
        // It becomes a part of the address that gets the token of Google.
        if !location
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(
                "location must be the name of a place of Google Cloud, such as global or us-east5"
                    .into(),
            );
        }
        let base =
            take_text(&mut settings, "base_url").unwrap_or_else(|| usual(provider, &location, env));
        let address = Address::parse(&base).ok_or(
            "base_url must be an HTTP(S) endpoint without embedded credentials, query or fragment",
        )?;
        let mut headers = vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("Accept".into(), "application/json".into()),
            ("Accept-Encoding".into(), "identity".into()),
            (
                "User-Agent".into(),
                concat!("doctwill/", env!("CARGO_PKG_VERSION")).into(),
            ),
        ];
        let mut set = |name: &str, value: String| {
            headers.retain(|(known, _)| !known.eq_ignore_ascii_case(name));
            headers.push((name.to_owned(), value));
        };
        let organization = take_text(&mut settings, "organization");
        if provider.is_openai() {
            let official = provider == Provider::OpenAi;
            let of_env = |name: &str| first(env, &[name]).filter(|_| official);
            if let Some(name) = organization.or_else(|| of_env("OPENAI_ORG_ID")) {
                set("OpenAI-Organization", name);
            }
            if let Some(name) = of_env("OPENAI_PROJECT_ID") {
                set("OpenAI-Project", name);
            }
        }
        if provider == Provider::Anthropic {
            // The version of October 2026 refuses temperature, top_p and top_k.
            set("anthropic-version", "2023-06-01".into());
        }
        if provider.is_claude()
            && let Some(names) = take(&mut settings, "betas")
        {
            let names: Vec<&str> = match &names {
                Value::Array(names) => names.iter().filter_map(Value::as_str).collect(),
                Value::String(name) => vec![name],
                _ => return Err("betas must be a list of names".into()),
            };
            set("anthropic-beta", names.join(","));
        }
        if provider.is_gemini()
            && let Some(seconds) = settings.get("timeout").and_then(Value::as_f64)
        {
            set("X-Server-Timeout", format!("{:.0}", seconds.ceil()));
        }
        settings.shift_remove("timeout");
        for (name, value) in take_fields(&mut settings, "default_headers")? {
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            let plain = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?={}".contains(&b));
            if !plain {
                return Err(format!(
                    "default_headers has a field that HTTP does not allow: {name:?}"
                ));
            }
            let ours = [
                "content-length",
                "transfer-encoding",
                "connection",
                "expect",
            ];
            if ours.contains(&name.to_ascii_lowercase().as_str()) {
                return Err(format!(
                    "default_headers cannot hold {name}: DocTwill writes it itself"
                ));
            }
            set(&name, value);
        }
        // One place for all of them: a line end in a value would begin a field of its own.
        if let Some((name, _)) = headers.iter().find(|(_, value)| !allowed(value)) {
            return Err(format!(
                "The value for the field {name} has a sign that HTTP does not allow"
            ));
        }
        let mut query = String::new();
        for (name, value) in take_fields(&mut settings, "default_query")? {
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            query.push(if query.is_empty() { '?' } else { '&' });
            let _ = write!(query, "{}={}", escaped(&name, b""), escaped(&value, b""));
        }
        let version = take_text(&mut settings, "api_version");
        if version.is_some() && !provider.is_gemini() {
            return Err(
                "api_version is for Gemini. A server that wants one in its address gets it with \
                 default_query={\"api-version\": ...}"
                    .into(),
            );
        }
        let of_env = || first(env, &["GOOGLE_GENAI_API_VERSION"]).filter(|_| provider.is_gemini());
        let version = version.or_else(of_env).filter(|version| version != "beta");
        if version
            .as_ref()
            .is_some_and(|v| !v.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err("api_version must be a name such as v1beta".into());
        }
        let sampled = SAMPLING.iter().any(|name| settings.contains_key(*name));
        let asked = settings.get("use_responses_api").and_then(Value::as_bool);
        settings.shift_remove("use_responses_api");
        let mut responses = false;
        let body = match provider {
            Provider::OpenAi | Provider::Compatible => {
                responses = asked.unwrap_or_else(|| wants_responses(model, &settings));
                openai(model, settings, responses)?
            }
            Provider::Anthropic | Provider::VertexAnthropic => claude(model, settings, &mut notes)?,
            Provider::Gemini | Provider::VertexGemini => {
                gemini(provider, model, settings, &mut notes)?
            }
        };
        let mut route = Self {
            provider,
            model: model.to_owned(),
            path: Path::Whole(String::new()),
            headers,
            body,
            responses,
            // A schema only where the caller has chosen this API, as ever.
            schema: responses && asked == Some(true) && structured,
            notes,
            address,
        };
        if provider == Provider::VertexAnthropic {
            route.body.shift_remove("model");
            let version = if sampled {
                "vertex-2023-10-16"
            } else {
                "2026-10-21"
            };
            route
                .body
                .insert("anthropic_version".into(), version.into());
        }
        route.path = route.find(model, project, &location, version.as_deref(), &query);
        Ok(route)
    }

    fn find(
        &self,
        model: &str,
        project: Option<String>,
        location: &str,
        version: Option<&str>,
        query: &str,
    ) -> Path {
        let base = &self.address.path;
        let beta = if self.provider.is_vertex() {
            "v1beta1"
        } else {
            "v1beta"
        };
        let version = version.unwrap_or(beta);
        let name = |model: &str| escaped(model, b"/:@");
        let (before, after) = match self.provider {
            Provider::OpenAi | Provider::Compatible => {
                let last = if self.responses {
                    "responses"
                } else {
                    "chat/completions"
                };
                return Path::Whole(format!("{base}/{last}{query}"));
            }
            Provider::Anthropic => return Path::Whole(format!("{base}/v1/messages{query}")),
            Provider::Gemini => {
                let whole = ["models/", "tunedModels/"]
                    .iter()
                    .any(|start| model.starts_with(start));
                let folder = if whole { "" } else { "models/" };
                let model = name(model);
                return Path::Whole(format!(
                    "{base}/{version}/{folder}{model}:generateContent{query}"
                ));
            }
            Provider::VertexGemini if model.starts_with("projects/") => {
                let model = name(model);
                return Path::Whole(format!("{base}/{version}/{model}:generateContent{query}"));
            }
            Provider::VertexGemini => {
                let model = match model.split_once('/') {
                    Some(("publishers" | "models", _)) => name(model),
                    Some((maker, model)) => {
                        format!("publishers/{}/models/{}", name(maker), name(model))
                    }
                    None => format!("publishers/google/models/{}", name(model)),
                };
                (
                    format!("{base}/{version}/projects/"),
                    format!(
                        "/locations/{}/{model}:generateContent{query}",
                        escaped(location, b"")
                    ),
                )
            }
            Provider::VertexAnthropic => (
                format!("{base}/projects/"),
                format!(
                    "/locations/{}/publishers/anthropic/models/{}:rawPredict{query}",
                    escaped(location, b""),
                    name(model)
                ),
            ),
        };
        match project {
            Some(project) => Path::Whole(format!("{before}{}{after}", escaped(&project, b":"))),
            None => Path::Around(before, after),
        }
    }

    /// The path of a request. `project` is that of the credentials, for a caller who has named none.
    pub fn path(&self, project: Option<&str>) -> Option<String> {
        match &self.path {
            Path::Whole(path) => Some(path.clone()),
            Path::Around(before, after) => {
                Some(format!("{before}{}{after}", escaped(project?, b":")))
            }
        }
    }

    /// Whether the project has to come with the credentials.
    pub fn lacks_project(&self) -> bool {
        matches!(self.path, Path::Around(..))
    }

    /// The part of the body that decides about an answer, for the name under which answers are kept.
    pub fn identity(&self) -> Value {
        json!([
            self.provider.name(),
            self.model,
            self.address.shown(),
            self.address.path,
            self.responses,
            self.schema,
            self.body,
        ])
    }

    /// The body of a request. The first picture is the one to read. `form` goes along where the API takes a schema.
    pub fn body<'a>(
        &self,
        pictures: &[&'a [u8]],
        instructions: &str,
        form: Option<&Value>,
    ) -> Body<'a> {
        let shown = pictures.iter().map(|picture| {
            let kind = media_type(picture);
            match self.provider {
                Provider::OpenAi | Provider::Compatible => {
                    let url = format!("data:{kind};base64,{HOLE}");
                    match self.responses {
                        true => json!({"type": "input_image", "image_url": url}),
                        false => json!({"type": "image_url", "image_url": {"url": url}}),
                    }
                }
                Provider::Anthropic | Provider::VertexAnthropic => json!({
                    "type": "image",
                    "source": {"type": "base64", "media_type": kind, "data": HOLE},
                }),
                Provider::Gemini | Provider::VertexGemini => {
                    json!({"inlineData": {"data": HOLE, "mime_type": kind}})
                }
            }
        });
        let said = match self.provider {
            Provider::Gemini | Provider::VertexGemini => json!({"text": instructions}),
            _ if self.responses => json!({"type": "input_text", "text": instructions}),
            _ => json!({"type": "text", "text": instructions}),
        };
        let content: Vec<Value> = shown.chain([said]).collect();
        let (name, message) = match self.provider {
            Provider::Gemini | Provider::VertexGemini => {
                ("contents", json!([{"parts": content, "role": "user"}]))
            }
            _ if self.responses => (
                "input",
                json!([{"type": "message", "role": "user", "content": content}]),
            ),
            _ => ("messages", json!([{"role": "user", "content": content}])),
        };
        let mut whole = Map::with_capacity(self.body.len() + 2);
        // The pictures come first, as in the order of the makers' examples.
        whole.insert(name.into(), message);
        whole.extend(self.body.clone());
        if let Some(form) = form.filter(|_| self.schema) {
            let mut form = form.clone();
            let title = form
                .as_object_mut()
                .and_then(|fields| fields.shift_remove("title"));
            let format =
                json!({"type": "json_schema", "name": title, "strict": false, "schema": form});
            let text = whole.entry("text").or_insert_with(|| json!({}));
            if let Some(text) = text.as_object_mut() {
                text.insert("format".into(), format);
            }
        }
        let written = Value::Object(whole).to_string();
        let mut body = Body::default();
        let mut pieces = written.splitn(pictures.len() + 1, WRITTEN);
        body.text(pieces.next().unwrap_or_default());
        for (picture, behind) in pictures.iter().zip(pieces) {
            body.picture(picture);
            body.text(behind);
        }
        body
    }

    /// What an answer says. None for one that is not of this API.
    pub fn said(&self, reply: &Value) -> Option<Said> {
        if reply.get("error").is_some_and(|error| !error.is_null()) {
            return None;
        }
        match self.provider {
            Provider::OpenAi | Provider::Compatible if self.responses => said_responses(reply),
            Provider::OpenAi | Provider::Compatible => said_openai(reply),
            Provider::Anthropic | Provider::VertexAnthropic => said_claude(reply),
            Provider::Gemini | Provider::VertexGemini => said_gemini(reply),
        }
    }
}

/// Pictures come as PNG, or as JPEG where a provider's limit on bytes forces it.
fn media_type(picture: &[u8]) -> &'static str {
    match picture.starts_with(b"\xff\xd8\xff") {
        true => "image/jpeg",
        false => "image/png",
    }
}

/// What belongs to the body under names that the caller has chosen.
fn more(settings: &mut Settings) -> Result<Settings, String> {
    let mut fields = take_fields(settings, "model_kwargs")?;
    fields.extend(take_fields(settings, "extra_body")?);
    Ok(fields)
}

/// Whether settings or a model exist only in OpenAI's newer API.
fn wants_responses(model: &str, settings: &Settings) -> bool {
    const ONLY: [&str; 5] = [
        "gpt-5-pro",
        "gpt-5.2-pro",
        "gpt-5.4-pro",
        "gpt-5.5-pro",
        "gpt-5.6-sol",
    ];
    const NAMES: [&str; 6] = [
        "context_management",
        "include",
        "previous_response_id",
        "reasoning",
        "text",
        "truncation",
    ];
    NAMES.iter().any(|name| settings.contains_key(*name))
        || ONLY.iter().any(|start| model.starts_with(start))
        || model.contains("codex")
}

fn openai(model: &str, mut settings: Settings, responses: bool) -> Result<Settings, String> {
    let more = more(&mut settings)?;
    let mut body = Settings::new();
    body.insert("model".into(), model.into());
    body.insert("stream".into(), false.into());
    if let Some(most) = take(&mut settings, "max_tokens") {
        // The older name is refused by models that think.
        let name = if responses {
            "max_output_tokens"
        } else {
            "max_completion_tokens"
        };
        body.insert(name.into(), most);
    }
    body.extend(settings);
    if responses {
        // That API has no signs to stop at.
        body.shift_remove("stop");
        if let Some(effort) = body.shift_remove("reasoning_effort")
            && !body.contains_key("reasoning")
        {
            body.insert("reasoning".into(), json!({"effort": effort}));
        }
        let effort = body
            .get("reasoning")
            .and_then(|reasoning| reasoning.get("effort"));
        let thinks = effort.and_then(Value::as_str) != Some("none");
        if model.starts_with("gpt-5") && !model.contains("chat") && thinks {
            body.shift_remove("temperature");
        }
        if let Some(verbosity) = body.shift_remove("verbosity") {
            let text = body.entry("text").or_insert_with(|| json!({}));
            if let Some(text) = text.as_object_mut() {
                text.insert("verbosity".into(), verbosity);
            }
        }
    }
    body.extend(more);
    Ok(body)
}

fn claude(
    model: &str,
    mut settings: Settings,
    notes: &mut Vec<String>,
) -> Result<Settings, String> {
    let more = more(&mut settings)?;
    let name = model.to_lowercase();
    let (version, family) = claude_version(name.rsplit('/').next().unwrap_or_default());
    let mut body = Settings::new();
    body.insert("model".into(), model.into());
    // A limit is demanded: the largest that the model has, and a small one for a name that is not known.
    let most = match version {
        version if version >= (4, 6) => 128_000,
        (4, 5) => 64_000,
        _ => 4096,
    };
    let given = take(&mut settings, "max_tokens");
    body.insert("max_tokens".into(), given.unwrap_or_else(|| most.into()));
    let effort = take(&mut settings, "reasoning_effort");
    let mut output = take_fields(&mut settings, "output_config")?;
    if let Some(effort) = effort {
        output.insert("effort".into(), effort);
        let adapts =
            version >= (5, 0) && family != "haiku" || family == "opus" && version >= (4, 7);
        if adapts && !settings.contains_key("thinking") {
            settings.insert(
                "thinking".into(),
                json!({"type": "adaptive", "display": "summarized"}),
            );
        }
    }
    if !output.is_empty() {
        body.insert("output_config".into(), output.into());
    }
    if let Some(stop) = take(&mut settings, "stop") {
        body.insert("stop_sequences".into(), stop);
    }
    if matches!(family, "fable" | "mythos") {
        ignore(model, &mut settings, notes);
    }
    body.extend(settings);
    body.extend(more);
    Ok(body)
}

/// Leaves out the settings for sampling, and says so.
fn ignore(model: &str, settings: &mut Settings, notes: &mut Vec<String>) {
    let ignored: Vec<&str> = SAMPLING
        .into_iter()
        .filter(|name| settings.shift_remove(*name).is_some())
        .collect();
    if !ignored.is_empty() {
        let names = ignored.join(", ");
        notes.push(format!(
            "The model {model} chooses its sampling itself: {names} is not sent."
        ));
    }
}

fn gemini(
    provider: Provider,
    model: &str,
    mut settings: Settings,
    notes: &mut Vec<String>,
) -> Result<Settings, String> {
    let own = take_fields(&mut settings, "model_kwargs")?;
    let extra = take_fields(&mut settings, "extra_body")?;
    let lower = model.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or_default();
    // Since December 2026 the Gemini API answers for these two with newer models.
    let serving = match name {
        "gemini-2.5-flash" if provider == Provider::Gemini => "gemini-3.5-flash-lite",
        "gemini-2.5-pro" if provider == Provider::Gemini => "gemini-3.8-flash",
        name => name,
    };
    // A number of a release behind the name: gemini-3.8-flash-002.
    let release = serving
        .rsplit_once('-')
        .filter(|(_, end)| end.len() == 3 && end.bytes().all(|b| b.is_ascii_digit()));
    let serving = release.map_or(serving, |(name, _)| name);
    if FIXED_SAMPLING.contains(&serving) {
        ignore(model, &mut settings, notes);
    } else if generation(serving).is_none_or(|major| major < 3) {
        // What 0.4.0 has sent for these models, so that their answers stay as steady as they were.
        settings.entry("temperature").or_insert_with(|| json!(0.7));
    }
    let mut thinking = take_fields(&mut settings, "thinking_config")?;
    for name in ["thinking_level", "thinking_budget", "include_thoughts"] {
        if let Some(value) = take(&mut settings, name) {
            thinking.insert(name.into(), value);
        }
    }
    if let Some(Value::String(level)) = thinking.get_mut("thinking_level") {
        *level = level.to_uppercase();
    }
    // The model that answers for this name refuses a budget of nought, and thinks least by itself.
    if provider == Provider::Gemini
        && name == "gemini-2.5-flash"
        && thinking.get("thinking_budget") == Some(&json!(0))
    {
        thinking.shift_remove("thinking_budget");
    }
    let safety = match take(&mut settings, "safety_settings") {
        None => json!([]),
        Some(Value::Object(rules)) => {
            let rule =
                |(category, threshold)| json!({"category": category, "threshold": threshold});
            rules.into_iter().map(rule).collect()
        }
        Some(rules) => rules,
    };
    let mut body = Settings::new();
    body.insert("safetySettings".into(), safety);
    for name in [
        "labels",
        "cached_content",
        "system_instruction",
        "service_tier",
    ] {
        if let Some(value) = take(&mut settings, name) {
            body.insert(camel(name), value);
        }
    }
    let mut config = Settings::new();
    config.insert(
        "candidateCount".into(),
        take(&mut settings, "n").unwrap_or_else(|| 1.into()),
    );
    if let Some(most) = take(&mut settings, "max_tokens") {
        config.insert("maxOutputTokens".into(), most);
    }
    if let Some(stop) = take(&mut settings, "stop") {
        config.insert("stopSequences".into(), stop);
    }
    if !thinking.is_empty() {
        config.insert("thinkingConfig".into(), thinking.into());
    }
    config.extend(
        settings
            .into_iter()
            .chain(own)
            .map(|(name, value)| (camel(&name), value)),
    );
    body.insert("generationConfig".into(), config.into());
    for (name, value) in extra {
        match (body.get_mut(&name), value) {
            (Some(Value::Object(known)), Value::Object(value)) => known.extend(value),
            (_, value) => {
                body.insert(name, value);
            }
        }
    }
    Ok(body)
}

fn count(usage: &Value, name: &str) -> u64 {
    let number = usage.get(name);
    number
        .and_then(|n| n.as_u64().or_else(|| n.as_f64().map(|n| n as u64)))
        .unwrap_or(0)
}

/// The texts of a list of blocks, one after the other.
fn texts(blocks: &Value, wanted: impl Fn(&Value) -> bool) -> String {
    let blocks = blocks
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| wanted(block));
    blocks
        .filter_map(|block| block.get("text")?.as_str())
        .collect()
}

fn of_type(block: &Value, name: &str) -> bool {
    block.get("type").and_then(Value::as_str) == Some(name)
}

fn said_openai(reply: &Value) -> Option<Said> {
    let choice = reply.get("choices")?.get(0)?;
    let message = choice.get("message")?;
    let reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let content = message.get("content").unwrap_or(&Value::Null);
    let text = match content {
        Value::String(text) => text.clone(),
        // Some servers write a list of parts.
        blocks => texts(blocks, |block| {
            of_type(block, "text") || of_type(block, "output_text")
        }),
    };
    let refusal = message.get("refusal").and_then(Value::as_str);
    let usage = reply.get("usage").unwrap_or(&Value::Null);
    Some(Said {
        text,
        refused: refusal.is_some_and(|words| !words.is_empty()) || reason == "content_filter",
        cut: reason == "length",
        input_tokens: count(usage, "prompt_tokens"),
        output_tokens: count(usage, "completion_tokens"),
    })
}

fn said_responses(reply: &Value) -> Option<Said> {
    let output = reply.get("output")?.as_array()?;
    let blocks = output.iter().filter(|item| of_type(item, "message"));
    let blocks: Value = blocks
        .filter_map(|item| item.get("content")?.as_array())
        .flatten()
        .cloned()
        .collect();
    let why = reply
        .get("incomplete_details")
        .and_then(|details| details.get("reason"));
    let withheld = why.and_then(Value::as_str) == Some("content_filter");
    let refusal = blocks
        .as_array()
        .is_some_and(|all| all.iter().any(|b| of_type(b, "refusal")));
    let usage = reply.get("usage").unwrap_or(&Value::Null);
    Some(Said {
        text: texts(&blocks, |block| of_type(block, "output_text")),
        refused: refusal || withheld,
        cut: reply.get("status").and_then(Value::as_str) == Some("incomplete") && !withheld,
        input_tokens: count(usage, "input_tokens"),
        output_tokens: count(usage, "output_tokens"),
    })
}

fn said_claude(reply: &Value) -> Option<Said> {
    let content = reply.get("content").filter(|content| content.is_array())?;
    let reason = reply
        .get("stop_reason")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let usage = reply.get("usage").unwrap_or(&Value::Null);
    let read = [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ];
    Some(Said {
        text: texts(content, |block| of_type(block, "text")),
        refused: reason == "refusal",
        cut: matches!(reason, "max_tokens" | "model_context_window_exceeded"),
        input_tokens: read.iter().map(|name| count(usage, name)).sum(),
        output_tokens: count(usage, "output_tokens"),
    })
}

/// Why Gemini gives no answer or no more of it, when its rules are the reason.
const WITHHELD: [&str; 7] = [
    "SAFETY",
    "RECITATION",
    "BLOCKLIST",
    "PROHIBITED_CONTENT",
    "SPII",
    "IMAGE_SAFETY",
    "ESCALATION",
];

fn said_gemini(reply: &Value) -> Option<Said> {
    let candidate = reply.get("candidates").and_then(|all| all.get(0));
    let usage = reply.get("usageMetadata");
    let blocked = reply
        .get("promptFeedback")
        .and_then(|feedback| feedback.get("blockReason"));
    candidate.or(usage).or(blocked)?;
    let candidate = candidate.unwrap_or(&Value::Null);
    let reason = candidate
        .get("finishReason")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let parts = candidate
        .get("content")
        .and_then(|content| content.get("parts"));
    let thought = |part: &Value| part.get("thought").and_then(Value::as_bool) == Some(true);
    let usage = usage.unwrap_or(&Value::Null);
    Some(Said {
        text: texts(parts.unwrap_or(&Value::Null), |part| !thought(part)),
        refused: blocked.is_some_and(|why| !why.is_null()) || WITHHELD.contains(&reason),
        cut: matches!(reason, "MAX_TOKENS" | "CONTINUATION"),
        input_tokens: count(usage, "promptTokenCount"),
        output_tokens: count(usage, "candidatesTokenCount") + count(usage, "thoughtsTokenCount"),
    })
}
