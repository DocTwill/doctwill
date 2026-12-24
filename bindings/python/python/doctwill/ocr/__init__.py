"""OCR by a hosted model. The agent is written in Rust: the requests of the six providers, their answers, many pictures
at the same time, and the pace when a server has too many calls. This module gives it to Python, and lets it use a chat
model that the caller has made with LangChain."""

import base64
import json
import os
import sys
import threading
import warnings
from concurrent.futures import ThreadPoolExecutor

from .._native import _HostedOCR
from .base import BaseOCR, OCRConfig, OCRProvider, OCRResult
from .errors import OCRRequestError
from .setting import KEYS, OCR, OCRSettingError, address
from .together import beside, each
from .transports import VERTEX, canonical, normalize
from .transports import settings as _settings

# Settings of the connection, which an agent shows as attributes. All others go into the request.
_CONNECTION = (
    "api_key",
    "base_url",
    "project",
    "location",
    "max_tokens",
    "temperature",
    "timeout",
    "max_retries",
)


def _media_type(data):
    """Pictures come as PNG, or as JPEG where a provider's limit on bytes forces it."""
    return "image/jpeg" if data[:3] == b"\xff\xd8\xff" else "image/png"


def _text(message):
    content = getattr(message, "content", message)
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "".join(
            block if isinstance(block, str) else block.get("text", "")
            for block in content
            if isinstance(block, str)
            or isinstance(block, dict)
            and block.get("type") in ("text", "output_text")
        )
    return ""


def _tokens(usage):
    return tuple(
        int(usage.get(name, usage.get(older, 0)) or 0)
        for name, older in (("input_tokens", "prompt_tokens"), ("output_tokens", "completion_tokens"))
    )


def _system_proxy(url):
    """The proxy that macOS and Windows keep in their settings, where the environment names none."""
    if sys.platform not in ("darwin", "win32"):
        return None
    from urllib.parse import urlsplit
    from urllib.request import getproxies, proxy_bypass

    parts = urlsplit(url)
    if parts.hostname is None or proxy_bypass(parts.hostname):
        return None
    return getproxies().get(parts.scheme)


class OCRAgent(BaseOCR):
    """Transcribe images with a provider or an injected chat model.

    Supply a model name or a stable model_id. An injected model must implement
    invoke. Its ID must distinguish deployments and settings that affect results.
    Use a separate cache_namespace per authorization scope for hosted providers.
    api_key can be a function that returns the key: it is called before each request.
    before_send is called with a dictionary before the pictures of a file are sent.
    """

    def __init__(
        self,
        chat_model=None,
        *,
        model_id=None,
        provider=None,
        model=None,
        config=None,
        cache_namespace=None,
        max_workers=None,
        prompt_template=None,
        default_prompt=None,
        before_send=None,
        _names="python",
        **settings,
    ):
        self.config = config or OCRConfig()
        self.model = model or model_id or self.config.model
        if not isinstance(self.model, str) or not self.model.strip():
            raise ValueError("A stable model or model_id is required")
        if chat_model is None and not provider:
            raise ValueError("Select a provider or pass a LangChain chat model")
        if provider:
            provider = canonical(provider)
        for name in ("reasoning_effort", "thinking_budget", "temperature", "top_p", "top_k"):
            value = getattr(self.config, name, None)
            if value is not None and settings.get(name) is None:
                settings[name] = value
        if chat_model is not None and not callable(getattr(chat_model, "invoke", None)):
            raise TypeError("chat_model must implement invoke")
        self.provider = provider or "injected"
        self._connection = {k: settings.pop(k) for k in _CONNECTION if k in settings}
        if self.config.max_tokens:
            self._connection.setdefault("max_tokens", self.config.max_tokens)
        for key in _CONNECTION:
            setattr(self, key, self._connection.get(key))
        self.model_kwargs = dict(settings)
        if chat_model is None:
            # A wrong setting is told here. A key that is missing is told when the first picture needs it.
            normalize(self.provider, self.model, {**self._connection, **self.model_kwargs})
        self._chat_model = chat_model
        self.max_workers = max_workers
        self.prompt_template = prompt_template
        self.default_prompt = default_prompt
        self._before_send, self._names = before_send, _names
        self._namespace = cache_namespace
        self._lock, self._made = threading.Lock(), None
        most = max_workers or self.config.max_concurrency
        # A chat model of the caller can keep mutable state: only its caller can say that it may be
        # called again while a call is under way.
        self.max_concurrency = most or (1 if chat_model is not None else self._AT_ONCE)

    # So many requests are under way at the same time. The reason stands beside the same number in Rust.
    _AT_ONCE = 16

    @classmethod
    def from_provider(cls, provider, model, **settings):
        """Build an agent for a named provider and an explicit model."""
        return cls(provider=provider, model=model, **settings)

    # Answers are Markdown; pictures keep the limits of the provider.
    markdown = True

    @property
    def picture_profile(self):
        return "default" if self.provider == "injected" else self.provider.replace("_", "-")

    def _native(self):
        """The agent in Rust. It is made when it is needed first and keeps the open connections."""
        with self._lock:
            if self._made is None:
                self._made = self._make()
            return self._made

    def _make(self):
        options = {**self._connection, **self.model_kwargs}
        own = {
            "structured": self.config.structured,
            "language": self.config.language,
            "default_prompt": self.default_prompt,
            "cache_namespace": self._namespace,
            "max_concurrency": self.max_workers or self.config.max_concurrency,
        }
        if self._chat_model is not None:
            try:
                given = _settings(self.provider, options)
            except OCRSettingError:
                given = {}
            return _HostedOCR(self.provider, self.model, {**given, **own}, chat=self._asked)
        ask, google = None, False
        if callable(self.api_key):
            fetch = getattr(self.api_key, "get_secret_value", None) or self.api_key
            ask = lambda: (fetch(), None, None, None)
        elif self.provider in VERTEX and not self.api_key:
            from .google import fetcher

            ask, google = fetcher(self.provider, options.get("credentials")), True
        given = {**_settings(self.provider, options), **own}
        try:
            made = _HostedOCR(
                self.provider,
                self.model,
                given,
                tokens=ask and beside(ask),
                google=google,
                before_send=self._before_send,
                proxy=_system_proxy(address(self.provider, self.base_url)),
                names=self._names,
            )
        except ValueError as error:
            raise OCRSettingError(str(error)) from None
        for note in made.notes:
            warnings.warn(note, UserWarning, stacklevel=2)
        return made

    @property
    def _engine(self):
        """What the loader asks without a way through Python. None where a subclass or the caller has put a method of
        its own in the place of one of these."""
        own = any(getattr(type(self), name, None) is not kept for name, kept in _KEPT.items())
        if own or self._chat_model is not None or not self.__dict__.keys().isdisjoint(_KEPT):
            return None
        return self._native()

    @property
    def requires_api_key(self):
        return self.provider != "injected" and self.provider not in VERTEX

    def validate_api_key(self):
        """Check local credential settings without contacting the provider."""
        if not self.requires_api_key or self.api_key:
            return True
        return not self.base_url and any(os.getenv(k) for k in KEYS.get(self.provider, ()))

    @property
    def cache_key(self):
        """The name under which answers are kept. Without a cache_namespace a hosted provider has none."""
        if self.provider != "injected" and not self._namespace:
            return None
        return self._native().identity

    def _request(self, png, neighbors, structured):
        """One call of the caller's chat model, with a message of LangChain."""
        from langchain_core.messages import HumanMessage
        from langchain_core.prompt_values import ChatPromptValue

        content = [
            {"type": "image", "mime_type": _media_type(img), "base64": base64.b64encode(img).decode("ascii")}
            for img in (png, *neighbors)
        ]
        content.append({"type": "text", "text": self._native().instructions(structured)})
        return self._chat_model.invoke(ChatPromptValue(messages=[HumanMessage(content=content)]))

    def _asked(self, png, neighbors, structured):
        """The answer of the caller's chat model: its text, whether it refuses or was cut short, and its tokens."""
        try:
            response = self._request(png, neighbors, structured)
        except Exception as exc:
            # Model SDKs can fail to decode a successful HTTP response.
            http = getattr(exc, "response", None)
            if http is None or not getattr(http, "is_success", False):
                raise
            return ("", False, False, *_tokens(http.json().get("usage") or {}))
        parsed = None
        if isinstance(response, dict) and "raw" in response:
            parsed, response = response.get("parsed"), response.get("raw")
        meta = getattr(response, "response_metadata", None) or {}
        reason = str(meta.get("stop_reason") or meta.get("finish_reason", "")).lower()
        blocks = getattr(response, "content", None)
        refused = bool((getattr(response, "additional_kwargs", None) or {}).get("refusal"))
        refused |= reason in ("refusal", "safety", "content_filter", "blocked", "blocklist")
        refused |= isinstance(blocks, list) and any(
            isinstance(block, dict) and block.get("type") == "refusal" for block in blocks
        )
        cut = reason in ("max_tokens", "length", "model_context_window_exceeded")
        cut |= meta.get("status") == "incomplete"
        text = json.dumps(parsed) if isinstance(parsed, dict) else _text(response)
        return (
            text,
            refused,
            cut,
            *_tokens(getattr(response, "usage_metadata", None) or meta.get("token_usage") or {}),
        )

    def recognize_many(self, pictures, neighbors=None):
        """Transcribe the pictures of a file, max_concurrency at the same time.

        Return one entry for each picture, in their order: what recognize()
        returns, or the exception that it raised. A failure belongs to its
        picture. Only a wrong setting ends the rest: None for a picture that
        was not asked for.
        """
        neighbors = neighbors or [()] * len(pictures)
        if self._engine is None:
            return each(self.recognize, pictures, neighbors, self.max_concurrency)
        return self._native().recognize_many(list(pictures), [list(beside or ()) for beside in neighbors])

    def recognize(self, png, neighbors=()):
        """Transcribe the first image using any supplied neighboring pages as context.

        Return a dictionary with text, refusal status and token usage across
        answered attempts. A truncated reply can set cut instead of returning text.
        kind, legibility, unsure, values, links and boxes say what the model
        says beside the text. empty is set when it finds no text in the image.
        """
        return self._native().recognize(png, list(neighbors or ()))

    def process_image(self, image, **kwargs):
        """Return an OCRResult with the transcription and usage metadata."""
        return self._result(self.recognize(image))

    @staticmethod
    def _result(result):
        usage = {k: result[k] for k in ("input_tokens", "output_tokens")}
        usage["total_tokens"] = sum(usage.values())
        return OCRResult(result["text"], {"token_usage": usage, "provider_refused": result["refused"]})

    def batch_process_images(self, images, **kwargs):
        """Return OCRResult objects in input order, subject to max_concurrency."""
        with ThreadPoolExecutor(max_workers=self.max_concurrency) as executor:
            return list(executor.map(self.process_image, images))


# The methods as they are written above. A test that patches the class puts others in their place, and those count.
_KEPT = {
    name: OCRAgent.__dict__[name]
    for name in ("recognize", "recognize_many", "markdown", "picture_profile", "cache_key")
}

ChatModelOCR = OCRAgent
__all__ = [
    "OCR",
    "ChatModelOCR",
    "OCRAgent",
    "OCRConfig",
    "OCRProvider",
    "OCRRequestError",
    "OCRResult",
    "OCRSettingError",
]
