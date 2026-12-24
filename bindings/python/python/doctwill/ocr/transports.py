"""The names of the hosted providers, and what their settings have to be. The requests themselves are made in Rust."""

from collections.abc import Mapping
from enum import Enum

from .._native import _ocr_instead, _ocr_settings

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


def plain(provider, name, value):
    """A setting as JSON has it. Objects of the makers' packages give their values, and secrets their text."""
    if value is None or isinstance(value, (bool, int, float)) and not isinstance(value, Enum):
        return value
    if isinstance(value, Enum):
        return plain(provider, name, value.value)
    if isinstance(value, str):
        return str(value)
    if callable(secret := getattr(value, "get_secret_value", None)):
        return secret()
    if callable(dump := getattr(value, "model_dump", None)):
        return dump(mode="json", exclude_none=True)
    if isinstance(value, Mapping):
        return {str(plain(provider, name, k)): plain(provider, name, v) for k, v in value.items()}
    if isinstance(value, (list, tuple, set, frozenset)):
        return [plain(provider, name, v) for v in value]
    raise _refused(
        provider, name, f"only plain values can be sent, and this is one of {type(value).__name__}"
    )


def _refused(provider, name, instead):
    from .setting import OCRSettingError

    return OCRSettingError(f"OCR with {provider.replace('_', '-')} has no setting {name}: {instead}.")


def settings(provider, options):
    """The settings that go to Rust: all but a key that is fetched and the credentials of Google."""
    for name, value in options.items():
        if value is not None and (instead := _ocr_instead(name)):
            raise _refused(provider, name, instead)
    return {
        name: plain(provider, name, value)
        for name, value in options.items()
        if value is not None and name != "credentials" and not (name == "api_key" and callable(value))
    }


def normalize(provider, model, options):
    """Check the settings before anything is sent. Names of models that nobody knows are left to their server."""
    credentials = options.get("credentials")
    given = settings(provider, options)
    if callable(options.get("api_key")):
        given["api_key"] = "fetched"
    checked = _ocr_settings(provider, model, given, credentials is not None)
    if callable(options.get("api_key")):
        checked["api_key"] = options["api_key"]
    return checked if credentials is None else {**checked, "credentials": credentials}
