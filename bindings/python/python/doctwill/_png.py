"""Local rendering for callers that supply their own image processing."""

from os import PathLike
from typing import IO

from ._native import Loader


def to_png(source: str | PathLike[str] | bytes | IO[bytes], *, dpi: int | None = None) -> list[bytes]:
    """Return a list of PNG byte strings without running OCR.

    Each PDF or TIFF page gives one PNG. An animation gives its first frame when readable.
    Pass a local path, bytes or an open binary file. The reader starts at the file's
    current position and leaves it open. Only PDF pages use dpi, which defaults to their
    OCR resolution.
    """
    return Loader().to_png(source, dpi=dpi)
