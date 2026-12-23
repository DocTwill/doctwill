"""Settings for a single document-transcription task."""

from abc import ABC, abstractmethod
from dataclasses import dataclass, field
from enum import Enum


@dataclass(frozen=True)
class OCRConfig:
    """Settings for OCRAgent and UnifiedDocumentLoader.

    Structured replies are on by default. max_concurrency is the number of
    requests under way at the same time, over all pictures and files of an
    agent: 16 for a provider that you name, one for a chat model of your own.
    With 1, pictures are read one after the other. context_pages defaults to
    zero (maximum four on either side). For a native Loader, pass
    context_pages directly. Passing only OCRConfig as ocr selects local
    Tesseract and uses its language setting.
    """

    structured: bool = True
    context_pages: int = 0
    max_concurrency: int | None = None
    language: str | None = None
    model: str | None = None
    max_tokens: int | None = None
    reasoning_effort: str | None = None
    thinking_budget: int | None = None
    temperature: float | None = None
    top_p: float | None = None
    top_k: int | None = None

    def __post_init__(self):
        if not 0 <= self.context_pages <= 4:
            raise ValueError("context_pages must be 0 through 4")
        if self.max_concurrency is not None and self.max_concurrency < 1:
            raise ValueError("max_concurrency must be positive")


@dataclass
class OCRResult:
    text: str
    metadata: dict = field(default_factory=dict)


def split_llm_settings(llm_class, settings):
    fields = getattr(llm_class, "model_fields", {})
    names = set(fields) | {f.alias for f in fields.values() if getattr(f, "alias", None)}
    return (
        {k: v for k, v in settings.items() if k in names},
        {k: v for k, v in settings.items() if k not in names},
    )


class BaseOCR(ABC):
    """Adapt an existing batch provider to DocTwill's native hook."""

    def __init__(self, api_key=None, config=None):
        self.api_key = api_key
        self.config = config or OCRConfig()

    @abstractmethod
    def batch_process_images(self, images, **kwargs):
        raise NotImplementedError

    def process_image(self, image, **kwargs):
        return self.batch_process_images([image], **kwargs)[0]

    def recognize(self, png, neighbors=()):
        result = self.process_image(png, context_images=neighbors)
        meta = result.metadata or {}
        if meta.get("failed"):
            raise RuntimeError("Image transcription failed")
        return {
            "text": result.text,
            "refused": bool(meta.get("provider_refused")),
            **(meta.get("token_usage") or {}),
        }


class OCRProvider(str, Enum):
    """Provider names accepted by the compatibility OCR adapters."""

    TESSERACT = "tesseract"
    OPENAI = "openai"
    OPENAI_COMPATIBLE = "openai_compatible"
    VERTEX_GEMINI = "vertex_gemini"
    VERTEX_ANTHROPIC = "vertex_anthropic"
    GEMINI = "gemini"
    VERTEX_AI = "vertex_ai"
    ANTHROPIC = "anthropic"
