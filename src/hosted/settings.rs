//! What a caller can set, checked before anything is sent. A setting that the maker would refuse, or that belongs to
//! another maker, is told here with one sentence.
use super::http::Address;
use super::proxy::is_near;
use serde_json::{Map, Value, json};

pub(super) type Settings = Map<String, Value>;
type Checked<T> = std::result::Result<T, String>;

/// The services that an agent can send pictures to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    OpenAi,
    Compatible,
    Anthropic,
    VertexAnthropic,
    Gemini,
    VertexGemini,
}

impl Provider {
    pub const ALL: [Self; 6] = [
        Self::OpenAi,
        Self::Compatible,
        Self::Gemini,
        Self::VertexGemini,
        Self::Anthropic,
        Self::VertexAnthropic,
    ];

    /// A provider by its name. A hyphen and an underscore are the same.
    pub fn find(name: &str) -> Option<Self> {
        let name = name.trim().to_lowercase().replace('_', "-");
        let name = match name.as_str() {
            "openai-official" => "openai",
            "vertex-ai" => "vertex-gemini",
            name => name,
        };
        Self::ALL
            .into_iter()
            .find(|provider| provider.name() == name)
    }

    /// Its name in the documentation, and that of the limits for its pictures.
    pub fn name(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Compatible => "openai-compatible",
            Self::Anthropic => "anthropic",
            Self::VertexAnthropic => "vertex-anthropic",
            Self::Gemini => "gemini",
            Self::VertexGemini => "vertex-gemini",
        }
    }

    pub fn is_openai(self) -> bool {
        matches!(self, Self::OpenAi | Self::Compatible)
    }

    pub fn is_gemini(self) -> bool {
        matches!(self, Self::Gemini | Self::VertexGemini)
    }

    pub fn is_claude(self) -> bool {
        matches!(self, Self::Anthropic | Self::VertexAnthropic)
    }

    pub fn is_vertex(self) -> bool {
        matches!(self, Self::VertexAnthropic | Self::VertexGemini)
    }

    /// One default model for each provider, as its own documentation recommends it on 16 December 2026, and where.
    /// Every reading names the model that answered.
    pub fn model(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::OpenAi => Some((
                "gpt-6.3-astra",
                "https://developers.openai.com/api/docs/models",
            )),
            Self::Compatible => None,
            Self::Anthropic => Some((
                "claude-opus-5-5",
                "https://platform.claude.com/docs/en/models/overview",
            )),
            Self::VertexAnthropic => Some((
                "claude-opus-5-5",
                "https://platform.claude.com/docs/en/build-with-claude/claude-models-on-google-cloud/google-managed",
            )),
            Self::Gemini => Some((
                "gemini-4-hydrogen",
                "https://aistudio.google.com/docs/models",
            )),
            Self::VertexGemini => Some((
                "gemini-3.8-flash",
                "https://docs.cloud.google.com/vertex-ai/generative-ai/docs/multimodal/image-understanding",
            )),
        }
    }

    /// The environment variables that hold its key, in the order in which they are named to people.
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Self::OpenAi => &["OPENAI_API_KEY"],
            Self::Anthropic => &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"],
            Self::Gemini => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            _ => &[],
        }
    }
}

/// Names that the packages of the makers and LangChain have for the same setting.
const SAME: [(&str, &str); 19] = [
    ("openai_api_key", "api_key"),
    ("anthropic_api_key", "api_key"),
    ("google_api_key", "api_key"),
    ("openai_api_base", "base_url"),
    ("anthropic_api_url", "base_url"),
    ("request_timeout", "timeout"),
    ("default_request_timeout", "timeout"),
    ("max_completion_tokens", "max_tokens"),
    ("max_output_tokens", "max_tokens"),
    ("max_tokens_to_sample", "max_tokens"),
    ("openai_organization", "organization"),
    ("effort", "reasoning_effort"),
    ("additional_headers", "default_headers"),
    ("anthropic_beta", "betas"),
    ("stop_sequences", "stop"),
    ("candidate_count", "n"),
    ("retries", "max_retries"),
    ("max_workers", "max_concurrency"),
    ("prompt", "default_prompt"),
];

/// The setting that a name stands for.
pub(super) fn canonical(name: &str) -> &str {
    SAME.iter()
        .find(|(other, _)| *other == name)
        .map_or(name, |(_, own)| own)
}

/// What to use instead of a setting that only LangChain and its clients had.
pub fn instead(name: &str) -> Option<&'static str> {
    const CLIENT: &str = "DocTwill makes its own connections. A proxy comes from HTTPS_PROXY, a certificate of one's \
        own from SSL_CERT_FILE, and base_url, timeout, max_retries and default_headers are settings here";
    const CHAIN: &str = "it belongs to LangChain, which is not used any more. To keep it, make the chat model yourself and \
        pass it: OCRAgent(chat_model, model_id=...)";
    Some(match name {
        "user_profile_id" => "write the field of the request yourself, with default_headers",
        "client"
        | "async_client"
        | "root_client"
        | "root_async_client"
        | "http_client"
        | "http_async_client"
        | "http_socket_options"
        | "client_options"
        | "client_args"
        | "transport"
        | "auth_token" => CLIENT,
        "openai_proxy" | "anthropic_proxy" | "proxy" => {
            "set HTTPS_PROXY to the address of the proxy"
        }
        "callbacks"
        | "callback_manager"
        | "tags"
        | "metadata"
        | "verbose"
        | "cache"
        | "rate_limiter"
        | "name"
        | "custom_get_token_ids"
        | "profile"
        | "output_version"
        | "disabled_params"
        | "tiktoken_model_name"
        | "require_finish_signal"
        | "use_previous_response_id"
        | "reuse_last_container"
        | "convert_system_message_to_human"
        | "default_metadata"
        | "use_interactions_api"
        | "vertexai" => CHAIN,
        "streaming"
        | "stream"
        | "stream_usage"
        | "disable_streaming"
        | "stream_chunk_timeout"
        | "include_response_headers" => "an answer comes in one piece, so there is nothing to set",
        _ => return None,
    })
}

/// Whether a setting is there and is more than nothing, as Python sees it.
fn on(settings: &Settings, name: &str) -> bool {
    match settings.get(name) {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(fields)) => !fields.is_empty(),
        Some(Value::Bool(true)) => true,
    }
}

fn text<'a>(settings: &'a Settings, name: &str) -> Option<&'a str> {
    settings.get(name).and_then(Value::as_str)
}

/// Checks the settings of a provider and gives those that have two names the one that is sent. `credentials` says
/// whether the caller brings Google's.
pub(super) fn normalize(
    provider: Provider,
    model: &str,
    settings: &mut Settings,
    credentials: bool,
) -> Checked<()> {
    settings.retain(|_, value| !value.is_null());
    let has =
        |settings: &Settings, names: &[&str]| names.iter().any(|name| settings.contains_key(*name));
    let url = text(settings, "base_url")
        .filter(|url| !url.is_empty())
        .map(str::to_owned);
    if provider == Provider::Compatible && url.is_none() {
        return Err("openai-compatible requires a base_url".into());
    }
    let mut official = provider == Provider::OpenAi;
    if let Some(url) = &url {
        let address = Address::parse(url).ok_or(
            "base_url must be an HTTP(S) endpoint without embedded credentials, query or fragment",
        )?;
        official &= address.host == "api.openai.com";
        // An empty key is the word of the caller that there is none.
        let keyless = provider == Provider::Compatible && is_near(&address.host);
        if !settings.contains_key("api_key") && !credentials && !keyless {
            return Err("Supply an explicit api_key or credentials with a custom base_url".into());
        }
    }
    if provider.is_vertex() && on(settings, "api_key") && credentials {
        return Err("Choose either api_key or Google credentials".into());
    }
    if !provider.is_vertex() && (credentials || has(settings, &["project", "location"])) {
        return Err(
            "project, location and Google credentials require a Vertex OCR provider".into(),
        );
    }
    if let Some(Value::Object(more)) = settings.get("model_kwargs")
        && has(
            more,
            &["api_key", "base_url", "credentials", "tools", "web_search"],
        )
    {
        return Err("Keep connection parameters outside model_kwargs and disable tools".into());
    }
    if on(settings, "web_search") || on(settings, "tools") {
        return Err("OCR transcribes the supplied images and does not use search or tools".into());
    }
    settings.shift_remove("web_search");
    settings.shift_remove("tools");
    let lower = model.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or_default();
    if provider.is_gemini() {
        if has(settings, &["thinking", "reasoning"]) {
            return Err("Use a Gemini thinking level or budget".into());
        }
        gemini(name, settings)?;
    } else if has(settings, &["thinking_level", "thinking_config"]) {
        return Err("thinking_level and thinking_config require Gemini".into());
    }
    if provider.is_claude() {
        claude(name, settings)?;
    }
    if provider.is_openai() {
        openai(model, name, official, settings)?;
    } else if settings.contains_key("use_responses_api") {
        return Err("use_responses_api requires an OpenAI transport".into());
    }
    Ok(())
}

/// GenerateContent takes a budget of tokens for 2.5 and a level from 3 on.
fn gemini(model: &str, settings: &mut Settings) -> Checked<()> {
    let config = settings
        .get("thinking_config")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let either = |settings: &Settings, name: &str| {
        let value = settings.get(name).or_else(|| config.get(name));
        value.filter(|value| !value.is_null()).cloned()
    };
    let effort = settings.shift_remove("reasoning_effort");
    let mut level = either(settings, "thinking_level");
    let mut budget = either(settings, "thinking_budget");
    if let Some(effort) = effort {
        if model.contains("gemini-2.5") {
            if budget.is_some() || level.is_some() {
                return Err("Choose one Gemini thinking control".into());
            }
            // Presets of DocTwill. Who needs another ceiling for the cost gives the number.
            let tokens = match effort.as_str() {
                Some("none") => 0,
                Some("minimal") => 512,
                Some("low") => 1024,
                Some("medium") => 4096,
                Some("high") => 8192,
                _ => return Err(format!("Unknown thinking preset for {model}")),
            };
            budget = Some(json!(tokens));
            settings.insert("thinking_budget".into(), json!(tokens));
        } else {
            if level.as_ref().is_some_and(|level| *level != effort) {
                return Err(
                    "Set reasoning_effort or thinking_level, not conflicting values".into(),
                );
            }
            settings.insert("thinking_level".into(), effort.clone());
            level = Some(effort);
        }
    }
    if level.is_some() && budget.is_some() {
        return Err("Choose one of thinking_level and thinking_budget".into());
    }
    let Some(major) = generation(model) else {
        return Ok(());
    };
    if let Some(budget) = budget {
        if major >= 3 {
            return Err("Gemini 3+ takes thinking_level instead of thinking_budget".into());
        }
        let budget = budget
            .as_i64()
            .ok_or("thinking_budget must be an integer")?;
        let least = match () {
            () if model.contains("flash-lite") => 512,
            () if model.contains("flash") => 1,
            () => 128,
        };
        let most = if model.contains("pro") {
            32_768
        } else {
            24_576
        };
        let free = budget == -1 || (budget == 0 && !model.contains("pro"));
        if !free && !(least..=most).contains(&budget) {
            return Err(format!("Invalid thinking_budget for {model}"));
        }
    }
    if let Some(level) = level {
        if major < 3 {
            return Err("Use thinking_budget for Gemini 2.5 GenerateContent".into());
        }
        let allowed: &[&str] = match () {
            () if model.contains("3.1-flash-lite-image") => &["high", "minimal"],
            () if model.contains("gemini-3-pro") => &["high", "low"],
            () if [
                "gemini-3-flash",
                "gemini-3.5-flash",
                "gemini-3.6-flash",
                "gemini-3.1-flash-lite",
            ]
            .iter()
            .any(|name| model.contains(name)) =>
            {
                &["high", "low", "medium", "minimal"]
            }
            () => &["high", "low", "medium"],
        };
        let level = level.as_str().unwrap_or_default().to_lowercase();
        if !allowed.contains(&level.as_str()) {
            return Err(format!(
                "{model} accepts thinking levels ['{}']",
                allowed.join("', '")
            ));
        }
    }
    Ok(())
}

/// The first number of a Gemini model: 3 for gemini-3.8-flash.
pub(super) fn generation(model: &str) -> Option<u32> {
    let behind = &model[model.find("gemini-")? + "gemini-".len()..];
    let digits = behind.bytes().take_while(u8::is_ascii_digit).count();
    behind[..digits].parse().ok()
}

fn claude(name: &str, settings: &mut Settings) -> Checked<()> {
    if settings.contains_key("reasoning") {
        return Err("Use reasoning_effort or thinking for Claude".into());
    }
    if let Some(budget) = settings.shift_remove("thinking_budget") {
        if settings.contains_key("thinking") {
            return Err("Choose thinking or thinking_budget".into());
        }
        let budget = budget
            .as_u64()
            .filter(|budget| *budget == 0 || *budget >= 1024);
        let budget = budget.ok_or("Claude thinking_budget must be 0 or at least 1024")?;
        let thinking = match budget {
            0 => json!({"type": "disabled"}),
            tokens => json!({"type": "enabled", "budget_tokens": tokens}),
        };
        settings.insert("thinking".into(), thinking);
    }
    let thinking = match settings.get("thinking") {
        None => Settings::new(),
        Some(Value::Object(thinking)) => thinking.clone(),
        Some(_) => return Err("Claude thinking must be a dictionary".into()),
    };
    let kind = text(&thinking, "type").unwrap_or_default();
    let (version, _) = claude_version(name);
    if kind == "enabled" && version >= (4, 7) {
        return Err("Use adaptive thinking on this Claude model".into());
    }
    let effort = settings.get("reasoning_effort");
    if let Some(effort) = effort {
        let known = ["low", "medium", "high", "xhigh", "max"];
        if name.starts_with("claude-")
            && !effort
                .as_str()
                .is_some_and(|effort| known.contains(&effort))
        {
            return Err("Unsupported Claude effort".into());
        }
        let other = settings
            .get("output_config")
            .and_then(|config| config.get("effort"));
        if other.is_some_and(|other| other != effort) {
            return Err("Conflicting Claude effort settings".into());
        }
    }
    if kind == "enabled" {
        let budget = thinking
            .get("budget_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let most = settings
            .get("max_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(4096);
        if budget >= most {
            return Err("Claude thinking budget must be below max_tokens".into());
        }
    }
    let temperature = settings
        .get("temperature")
        .map(|value| value.as_f64() == Some(1.0));
    if matches!(kind, "enabled" | "adaptive") && temperature == Some(false) {
        return Err("Omit temperature when using Claude thinking".into());
    }
    if effort.is_some() && name.starts_with("claude-3") {
        return Err("Claude 3 models do not support output_config.effort".into());
    }
    Ok(())
}

/// The version of a Claude model, such as (4, 6), and its family. (0, 0) for a name that says none.
pub(super) fn claude_version(model: &str) -> ((u32, u32), &str) {
    let none = ((0, 0), "");
    let Some(rest) = model.strip_prefix("claude-") else {
        return none;
    };
    let mut parts = rest.split(['-', '@']);
    let family = parts.next().unwrap_or_default();
    if !["opus", "sonnet", "haiku", "fable", "mythos"].contains(&family) {
        return none;
    }
    // Behind the version a date can stand, which is longer.
    let mut number = || {
        parts
            .next()
            .filter(|part| part.len() <= 2)?
            .parse::<u32>()
            .ok()
    };
    let Some(major) = number() else {
        return none;
    };
    ((major, number().unwrap_or(0)), family)
}

fn openai(model: &str, name: &str, official: bool, settings: &mut Settings) -> Checked<()> {
    let has = |name: &str| settings.contains_key(name);
    // Servers with the same API can take other settings than OpenAI itself.
    if official && has("top_k") {
        return Err("top_k is not an OpenAI sampling parameter".into());
    }
    let effort = settings.get("reasoning_effort").cloned();
    let thinks = ["minimal", "low", "medium", "high", "xhigh", "max"];
    let starts = |starts: &[&str]| starts.iter().any(|start| name.starts_with(start));
    if official
        && starts(&["o1", "o3", "o4", "gpt-5"])
        && effort
            .as_ref()
            .and_then(Value::as_str)
            .is_some_and(|effort| thinks.contains(&effort))
        && (has("temperature") || has("top_p"))
    {
        return Err("Omit temperature and top_p when specifying OpenAI reasoning effort".into());
    }
    if has("thinking_budget") || has("thinking") {
        return Err("Use reasoning_effort on OpenAI APIs".into());
    }
    if official && effort.is_some() && starts(&["gpt-4o", "gpt-4.1"]) {
        return Err(format!("{model} does not accept reasoning_effort"));
    }
    if on(settings, "use_responses_api")
        && let Some(effort) = effort
    {
        let mut reasoning = match settings.shift_remove("reasoning") {
            Some(Value::Object(reasoning)) => reasoning,
            _ => Settings::new(),
        };
        if reasoning
            .get("effort")
            .is_some_and(|other| *other != effort)
        {
            return Err("Conflicting reasoning effort settings".into());
        }
        settings.shift_remove("reasoning_effort");
        reasoning.insert("effort".into(), effort);
        settings.insert("reasoning".into(), Value::Object(reasoning));
    }
    Ok(())
}
