"""Local document parsing. File reads and conversions run in Rust."""

from os import PathLike

from ._native import (
    Batch,
    BatchItem,
    Document,
    DocumentError,
    LimitError,
    Loader,
    Records,
    Rows,
    UnsupportedFormatError,
)

__all__ = [
    "Batch",
    "BatchItem",
    "Document",
    "DocumentError",
    "LimitError",
    "Loader",
    "Records",
    "Rows",
    "UnsupportedFormatError",
    "load",
    "load_bytes",
]


def load(path: str | PathLike[str], **options) -> Document:
    """Read one document. Keyword options configure the native loader."""
    return Loader(**options).load(path)


def load_bytes(name: str, data: bytes, **options) -> Document:
    """Parse in memory. The extension of name selects the parser."""
    return Loader(**options).load_bytes(name, data)
