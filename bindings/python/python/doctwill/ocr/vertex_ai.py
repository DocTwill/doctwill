"""Constructor adapter selecting the Vertex transport for Gemini."""

from . import OCRAgent


class VertexAIOCR(OCRAgent):
    def __init__(self, *, model="gemini-2.5-flash", config=None, max_workers=None, **options):
        super().__init__(
            provider="vertex_ai",
            model=model,
            config=config,
            max_workers=max_workers,
            **{k: v for k, v in options.items() if v is not None},
        )
