"""Build one chat transport per OCR agent. Provider SDKs are optional."""

import os
import re
from urllib.parse import urlsplit

from .base import split_llm_settings

OPENAI = ("openai", "openai_compatible")
GEMINI = ("gemini", "vertex_gemini")
CLAUDE = ("anthropic", "vertex_anthropic")
VERTEX = ("vertex_gemini", "vertex_anthropic")


def canonical(provider: str) -> str:
    value = provider.strip().lower().replace("-", "_")
    value = {"openai_official": "openai", "vertex_ai": "vertex_gemini"}.get(value, value)
    if value not in (*OPENAI, *GEMINI, *CLAUDE):
        raise ValueError(f"Unknown OCR provider. Choose from {', '.join((*OPENAI, *GEMINI, *CLAUDE))}")
    return value


def _gemini(model, settings):
    # GenerateContent uses a token budget on 2.5 and a level on 3+.
    config = settings.get("thinking_config") or {}
    if not isinstance(config, dict):
        config = config.model_dump(exclude_none=True)
    effort = settings.pop("reasoning_effort", None)
    level = settings.get("thinking_level", config.get("thinking_level"))
    budget = settings.get("thinking_budget", config.get("thinking_budget"))
    if effort is not None and "gemini-2.5" in model:
        if budget is not None or level is not None:
            raise ValueError("Choose one Gemini thinking control")
        # DocTwill presets for GenerateContent. An explicit token budget
        # is available to callers who need a different cost ceiling.
        budgets = {"none": 0, "minimal": 512, "low": 1024, "medium": 4096, "high": 8192}
        if effort not in budgets:
            raise ValueError(f"Unknown thinking preset for {model}")
        budget = settings["thinking_budget"] = budgets[effort]
    elif effort is not None:
        if level is not None and level != effort:
            raise ValueError("Set reasoning_effort or thinking_level, not conflicting values")
        level = settings["thinking_level"] = effort
    if level is not None and budget is not None:
        raise ValueError("Choose one of thinking_level and thinking_budget")
    version = re.search(r"gemini-(\d+)", model)
    if not version:
        return
    major = int(version[1])
    if budget is not None:
        if major >= 3:
            raise ValueError("Gemini 3+ takes thinking_level instead of thinking_budget")
        if not isinstance(budget, int) or isinstance(budget, bool):
            raise ValueError("thinking_budget must be an integer")
        minimum = 512 if "flash-lite" in model else 1 if "flash" in model else 128
        maximum = 32768 if "pro" in model else 24576
        if budget == -1 or (budget == 0 and "pro" not in model):
            return
        if not minimum <= budget <= maximum:
            raise ValueError(f"Invalid thinking_budget for {model}")
    if level is not None:
        if major < 3:
            raise ValueError("Use thinking_budget for Gemini 2.5 GenerateContent")
        allowed = {"low", "high"} if "gemini-3-pro" in model else {"low", "medium", "high"}
        if re.search(r"gemini-3(?:\.1-flash-lite|(?:\.5|\.6)?-flash)", model):
            allowed.add("minimal")
        if "3.1-flash-lite-image" in model:
            allowed = {"minimal", "high"}
        if str(level).lower() not in allowed:
            raise ValueError(f"{model} accepts thinking levels {sorted(allowed)}")


def normalize(provider, model, options):
    """Validate before network I/O. Leave unknown deployment IDs to their server."""
    opts = {k: v for k, v in options.items() if v is not None}
    url = opts.get("base_url")
    if provider == "openai_compatible" and not url:
        raise ValueError("openai-compatible requires a base_url")
    if url:
        parsed = urlsplit(url)
        if (
            parsed.scheme not in ("http", "https")
            or not parsed.hostname
            or parsed.username is not None
            or parsed.fragment
            or parsed.query
        ):
            raise ValueError(
                "base_url must be an HTTP(S) endpoint without embedded credentials, query or fragment"
            )
        if not opts.get("api_key") and not any(
            opts.get(k) is not None for k in ("credentials", "client", "auth_token")
        ):
            raise ValueError("Supply an explicit api_key or credentials with a custom base_url")
    if provider in VERTEX and opts.get("api_key") and opts.get("credentials") is not None:
        raise ValueError("Choose either api_key or Google credentials")
    if provider not in VERTEX and any(k in opts for k in ("project", "location", "credentials")):
        raise ValueError("project, location and Google credentials require a Vertex OCR provider")
    if any(
        k in (opts.get("model_kwargs") or {})
        for k in ("api_key", "base_url", "credentials", "tools", "web_search")
    ):
        raise ValueError("Keep connection parameters outside model_kwargs and disable tools")
    if any(opts.get(k) for k in ("web_search", "tools")):
        raise ValueError("OCR transcribes the supplied images and does not use search or tools")
    opts.pop("web_search", None)
    opts.pop("tools", None)
    name = model.lower().split("/")[-1]
    effort = opts.get("reasoning_effort")
    if provider in GEMINI:
        if "thinking" in opts or "reasoning" in opts:
            raise ValueError("Use a Gemini thinking level or budget")
        _gemini(name, opts)
    elif "thinking_level" in opts or "thinking_config" in opts:
        raise ValueError("thinking_level and thinking_config require Gemini")
    if provider in CLAUDE:
        if "reasoning" in opts:
            raise ValueError("Use reasoning_effort or thinking for Claude")
        budget = opts.pop("thinking_budget", None)
        if budget is not None:
            if "thinking" in opts:
                raise ValueError("Choose thinking or thinking_budget")
            if type(budget) is not int or budget < 0 or 0 < budget < 1024:
                raise ValueError("Claude thinking_budget must be 0 or at least 1024")
            opts["thinking"] = (
                {"type": "enabled", "budget_tokens": budget} if budget else {"type": "disabled"}
            )
        thinking = opts.get("thinking") or {}
        if not isinstance(thinking, dict):
            raise ValueError("Claude thinking must be a dictionary")
        if thinking.get("type") == "enabled" and re.match(
            r"claude-(?:opus-4-[789]|(?:opus|sonnet|haiku)-5)", name
        ):
            raise ValueError("Use adaptive thinking on this Claude model")
        if (
            name.startswith("claude-")
            and effort is not None
            and effort not in ("low", "medium", "high", "xhigh", "max")
        ):
            raise ValueError("Unsupported Claude effort")
        if (
            opts.get("output_config")
            and effort is not None
            and opts["output_config"].get("effort", effort) != effort
        ):
            raise ValueError("Conflicting Claude effort settings")
        if thinking.get("type") == "enabled" and thinking.get("budget_tokens", 0) >= opts.get(
            "max_tokens", 4096
        ):
            raise ValueError("Claude thinking budget must be below max_tokens")
        if (
            thinking.get("type") in ("enabled", "adaptive")
            and "temperature" in opts
            and opts["temperature"] != 1
        ):
            raise ValueError("Omit temperature when using Claude thinking")
        if effort is not None and name.startswith("claude-3"):
            raise ValueError("Claude 3 models do not support output_config.effort")
    if provider in OPENAI:
        # The legacy constructor also serves private OpenAI-compatible
        # deployments. Their sampling knobs can differ from OpenAI's.
        official = provider == "openai" and (not url or parsed.hostname == "api.openai.com")
        if official and "top_k" in opts:
            raise ValueError("top_k is not an OpenAI sampling parameter")
        if (
            official
            and name.startswith(("o1", "o3", "o4", "gpt-5"))
            and effort in ("minimal", "low", "medium", "high", "xhigh", "max")
            and any(k in opts for k in ("temperature", "top_p"))
        ):
            raise ValueError("Omit temperature and top_p when specifying OpenAI reasoning effort")
        if "thinking_budget" in opts or "thinking" in opts:
            raise ValueError("Use reasoning_effort on OpenAI APIs")
        if official and effort is not None and name.startswith(("gpt-4o", "gpt-4.1")):
            raise ValueError(f"{model} does not accept reasoning_effort")
        if opts.get("use_responses_api") and effort is not None:
            reasoning = dict(opts.get("reasoning") or {})
            if reasoning.get("effort", effort) != effort:
                raise ValueError("Conflicting reasoning effort settings")
            opts["reasoning"] = {**reasoning, "effort": opts.pop("reasoning_effort")}
    elif "use_responses_api" in opts:
        raise ValueError("use_responses_api requires an OpenAI transport")
    return opts


def transport(provider, model, options):
    opts = normalize(provider, model, options)
    if provider in OPENAI:
        from langchain_openai import ChatOpenAI

        declared, extra = split_llm_settings(ChatOpenAI, opts)
        forwarded = {**declared.pop("model_kwargs", {}), **extra}
        return ChatOpenAI(model=model, model_kwargs=forwarded, **declared)
    if provider in GEMINI:
        from langchain_google_genai import ChatGoogleGenerativeAI

        vertex = provider == "vertex_gemini"
        opts["vertexai"] = vertex
        if vertex and opts.get("api_key"):
            # Project-scoped Vertex requests authenticate with an access token.
            # Do not mutate process-global GOOGLE_API_KEY in a multi-tenant worker.
            from google.oauth2.credentials import Credentials

            opts["credentials"] = Credentials(token=opts.pop("api_key"))
        return ChatGoogleGenerativeAI(model=model, **opts)
    from langchain_anthropic import ChatAnthropic

    if provider == "vertex_anthropic":
        from anthropic import AnthropicVertex

        project = (
            opts.pop("project", None)
            or os.getenv("ANTHROPIC_VERTEX_PROJECT_ID")
            or os.getenv("GOOGLE_CLOUD_PROJECT")
        )
        location = opts.pop("location", None) or os.getenv("CLOUD_ML_REGION", "global")
        if not project:
            raise ValueError("Vertex Anthropic requires project or GOOGLE_CLOUD_PROJECT")
        params = {
            k: opts.pop(k)
            for k in ("credentials", "base_url", "http_client", "default_headers", "max_retries", "timeout")
            if k in opts
        }
        if "api_key" in opts:
            params["access_token"] = opts.pop("api_key")
        client = AnthropicVertex(project_id=project, region=location, **params)
        if "client" not in ChatAnthropic.model_fields:
            # langchain-anthropic 1.7 (used by the consumer) doesn't have
            # a client field. Keep its normal LangChain message formatting,
            # callback stack and parser, but bind the SDK per agent.
            class VertexChat(ChatAnthropic):
                @property
                def _client(self):
                    return client

                @property
                def _async_client(self):
                    raise NotImplementedError("This OCR transport uses the synchronous Vertex SDK")

            return VertexChat(model=model, **opts)
        opts["client"] = client
    return ChatAnthropic(model=model, **opts)
