"""The OCR setting: what ``ocr=`` means wherever a document is read.

OCR is off unless a call asks for it, and a key in the environment selects
nothing: a hosted provider is used only when ``ocr=`` names it. ``ocr=True``
and ``ocr="tesseract"`` read on this machine with Tesseract.
"""

import importlib.util
import os
import re
import shutil

from .._native import _ocr_address, _ocr_is_near, _ocr_providers
from .base import OCRConfig
from .transports import VERTEX, canonical

PROVIDERS = (
    "tesseract",
    "openai",
    "openai-compatible",
    "anthropic",
    "vertex-anthropic",
    "gemini",
    "vertex-gemini",
)

_KNOWN = {name.replace("-", "_"): (model, keys) for name, model, keys in _ocr_providers()}
# One default model for each provider, as its own documentation recommends it, and the page that does. Every reading
# names the model that answered.
DEFAULT_MODELS = {name: model for name, (model, _) in _KNOWN.items() if model}
# The environment variables that hold the key of each provider.
KEYS = {name: tuple(keys) for name, (_, keys) in _KNOWN.items() if keys}

SCOPES = ("auto", "pages", "pictures", "all")

# Tesseract names its languages by ISO 639-2 codes. Common names and tags
# are accepted for the languages it ships; anything else is passed as given.
_TESSERACT = {
    "en": "eng",
    "english": "eng",
    "zh-tw": "chi_tra",
    "zh-hk": "chi_tra",
    "zh-hant": "chi_tra",
    "traditional chinese": "chi_tra",
    "zh": "chi_sim",
    "zh-cn": "chi_sim",
    "zh-hans": "chi_sim",
    "simplified chinese": "chi_sim",
    "chinese": "chi_sim",
    "fr": "fra",
    "french": "fra",
    "nl": "nld",
    "dutch": "nld",
    "de": "deu",
    "german": "deu",
    "es": "spa",
    "spanish": "spa",
    "it": "ita",
    "italian": "ita",
    "pt": "por",
    "portuguese": "por",
    "ja": "jpn",
    "japanese": "jpn",
    "ko": "kor",
    "korean": "kor",
}


class OCRSettingError(ValueError):
    """A setting that would fail for every picture: the read stops with one sentence."""

    setting = True


def tesseract_languages(language):
    """Tesseract's language list for a list of names, tags or codes joined by +."""
    parts = re.split(r"\s*[+,]\s*", language.strip())
    return "+".join(_TESSERACT.get(part.lower(), part) for part in parts if part)


def _installed(modules):
    for name in modules:
        try:
            if importlib.util.find_spec(name) is None:
                return False
        except (ImportError, ValueError):
            return False
    return True


class OCR:
    """Choose a picture recognizer and scope. The default is local Tesseract.

    Set language for Tesseract, for example OCR("tesseract", language="chi_tra").
    Use scope="auto" for eligible PDF pages and pictures, "pages" for those
    pages alone, "pictures" for pictures alone, or "all" for both without
    the usual text selection. Standalone picture files are read in every scope.

    Hosted providers need a key or, on Vertex AI, their extra and Google credentials.
    Model, language and config select the OCRAgent settings. Provider-specific
    keywords can include api_key, base_url, project, location, timeout and
    max_tokens. before_send is called with a dictionary before the pictures of a
    file leave this machine. An exception that it raises ends the read.
    """

    def __init__(
        self,
        provider="tesseract",
        *,
        model=None,
        language=None,
        scope="auto",
        config=None,
        before_send=None,
        _names="python",
        **settings,
    ):
        if not isinstance(provider, str) or not provider.strip():
            raise OCRSettingError(f"OCR needs a provider: one of {', '.join(PROVIDERS)}.")
        name = provider.strip().lower().replace("-", "_")
        if name != "tesseract":
            try:
                name = canonical(name)
            except ValueError:
                raise OCRSettingError(
                    f"Unknown OCR provider {provider!r}: choose one of {', '.join(PROVIDERS)}."
                ) from None
        if scope not in SCOPES:
            raise OCRSettingError(f"scope must be one of {', '.join(SCOPES)}, not {scope!r}.")
        if config is not None and not isinstance(config, OCRConfig):
            raise OCRSettingError("config must be an OCRConfig.")
        self.provider = name
        self.language = language or (config.language if config else None)
        self.scope = scope
        self.config = config
        self._settings = dict(settings)
        self._before_send, self._names = before_send, _names
        if name == "tesseract":
            if model is not None:
                raise OCRSettingError(
                    "Tesseract has no model: set language= instead, for example language='eng+chi_tra'."
                )
            if settings:
                raise OCRSettingError(
                    f"Tesseract takes no {', '.join(sorted(settings))}: only language and scope."
                )
            self.model = tesseract_languages(self.language) if self.language else None
            return
        model = model or (config.model if config else None)
        if not model:
            if name not in DEFAULT_MODELS:
                raise OCRSettingError(
                    f"OCR with {self.label} needs a model: pass model= with a model the endpoint serves."
                )
            model = DEFAULT_MODELS[name][0]
        self.model = model
        self._check()

    @property
    def label(self):
        return self.provider.replace("_", "-")

    def _check(self):
        settings = self._settings
        if self.provider in VERTEX and not settings.get("api_key") and not _installed(("google.auth",)):
            raise OCRSettingError(
                f"OCR with {self.label} signs in at Google and needs its extra: "
                f"pip install 'doctwill[{self.label}]'."
            )
        url = settings.get("base_url")
        if self.provider == "openai_compatible" and not url:
            raise OCRSettingError(
                "OCR with openai-compatible needs base_url=, the API prefix of the endpoint (normally ending in /v1)."
            )
        names = KEYS.get(self.provider, ())
        if url:
            # An empty key says that the server has none. One on this machine or in a network of one's own mostly has none.
            keyless = self.provider == "openai_compatible" and _ocr_is_near(url)
            if settings.get("api_key") is None and settings.get("credentials") is None and not keyless:
                raise OCRSettingError(
                    f"OCR with {self.label} at base_url needs api_key=, the key of that endpoint."
                )
        elif names and not settings.get("api_key") and not any(os.getenv(k) for k in names):
            raise OCRSettingError(
                f"OCR with {self.label} needs an API key: set {' or '.join(names)}, or pass api_key=."
            )
        if self.provider == "vertex_anthropic" and not (
            settings.get("project")
            or os.getenv("ANTHROPIC_VERTEX_PROJECT_ID")
            or os.getenv("GOOGLE_CLOUD_PROJECT")
        ):
            raise OCRSettingError(
                "OCR with vertex-anthropic needs a Google Cloud project: set GOOGLE_CLOUD_PROJECT or pass project=."
            )

    def agent(self):
        """Build the hosted recognizer. Local Tesseract has no agent and raises OCRSettingError."""
        from . import OCRAgent

        if self.provider == "tesseract":
            raise OCRSettingError("Tesseract reads inside the loader; it has no agent.")
        config = self.config or OCRConfig()
        if self.language and config.language != self.language:
            config = OCRConfig(**{**config.__dict__, "language": self.language})
        return OCRAgent(
            provider=self.provider,
            model=self.model,
            config=config,
            before_send=self._before_send,
            _names=self._names,
            **self._settings,
        )

    def __repr__(self):
        # A dictionary can hold a key as well, in a header or a field of the request.
        secret = ("api_key", "credentials")
        shown = {
            k: "***"
            if k in secret or not isinstance(v, (str, int, float, bool, list, tuple, type(None)))
            else v
            for k, v in self._settings.items()
        }
        if isinstance(url := shown.get("base_url"), str) and "@" in url:
            shown["base_url"] = re.sub(r"//[^/]*@", "//***@", url)
        extra = "".join(f", {k}={v!r}" for k, v in sorted(shown.items()))
        model = f", model={self.model!r}" if self.provider != "tesseract" else ""
        language = f", language={self.language!r}" if self.language else ""
        return f"OCR({self.label!r}{model}{language}, scope={self.scope!r}{extra})"


def address(provider, base_url=None):
    """The address that the requests of a provider go to: base_url, that of the environment, or the maker's own."""
    return base_url.rstrip("/") if base_url else _ocr_address(canonical(provider), None)


def _tesseract(languages):
    if shutil.which("tesseract") is None:
        raise OCRSettingError(
            "Tesseract is not installed: install it (apt install tesseract-ocr, brew install tesseract) "
            "or put the tesseract program on the PATH."
        )
    return "tesseract", languages


def resolve(ocr, languages="eng"):
    """What the loader reads with: ``(recognizer, languages, scope)``.

    The recognizer is None when OCR is off, ``"tesseract"`` for the local
    reader with ``languages``, or an object with ``recognize``.
    """
    if ocr is None or ocr is False:
        return None, languages, "auto"
    if ocr is True:
        return (*_tesseract(languages), "auto")
    if isinstance(ocr, str):
        text = ocr.strip()
        provider, _, model = text.partition(":")
        if provider.strip().lower() == "tesseract":
            return (*_tesseract(tesseract_languages(model) if model.strip() else languages), "auto")
        ocr = OCR(provider, model=model.strip() or None)
    if isinstance(ocr, OCRConfig):
        # Settings without a provider read locally, as ocr=True does.
        language = tesseract_languages(ocr.language) if ocr.language else languages
        return (*_tesseract(language), "auto")
    if isinstance(ocr, OCR):
        if ocr.provider == "tesseract":
            found = ocr.model or languages
            # The command tells of a missing Tesseract when a picture needs it, as the program does.
            chosen = ("tesseract", found) if ocr._names == "command" else _tesseract(found)
            return (*chosen, ocr.scope)
        return ocr.agent(), languages, ocr.scope
    if callable(getattr(ocr, "recognize", None)):
        return ocr, languages, "auto"
    raise OCRSettingError(
        "ocr must be True, a provider such as 'tesseract', 'gemini' or 'openai:<model>', "
        "doctwill.OCR(...), an OCRAgent or an object with recognize()."
    )


__all__ = ["DEFAULT_MODELS", "OCR", "PROVIDERS", "SCOPES", "OCRSettingError", "address", "resolve"]
