"""Constructor adapter for existing OpenAI-compatible clients."""

from . import OCRAgent


class OpenAIOCR(OCRAgent):
    def __init__(self, *, model="gpt-5.4-mini", config=None, max_workers=None, **options):
        super().__init__(
            provider="openai",
            model=model,
            config=config,
            max_workers=max_workers,
            **{k: v for k, v in options.items() if v is not None},
        )
