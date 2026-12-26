"""Read local documents, render them and prepare text for indexing.

Start with ``convert`` for one file and ``convert_all`` for many."""

from importlib import import_module
from os import PathLike
from typing import TYPE_CHECKING

from ._convert import (
    Chunk,
    Converted,
    DocumentWarning,
    IncompleteWarning,
    _program_notice,
    convert,
    convert_all,
)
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
    index_text,
)

if TYPE_CHECKING:
    # These public names are resolved lazily by __getattr__ at runtime.
    from ._png import to_png as to_png
    from .ingestion import IngestedDocument as IngestedDocument
    from .ingestion import ingest as ingest

    __version__: str

__all__ = [
    "Batch",
    "BatchItem",
    "Chunk",
    "Converted",
    "Document",
    "DocumentError",
    "DocumentWarning",
    "IncompleteWarning",
    "LimitError",
    "Loader",
    "Records",
    "Rows",
    "UnsupportedFormatError",
    "convert",
    "convert_all",
    "index_text",
    "load",
    "load_bytes",
]


def _advised(document: Document) -> Document:
    # Output choices are not extraction failures. In particular keep these
    # notices out of serialized documents and their list of reader warnings.
    if message := _program_notice(document, "load"):
        import warnings

        warnings.warn(message, DocumentWarning, stacklevel=3)
    return document


def load(path: str | PathLike[str], *, retain_input: bool = False, **options) -> Document:
    """Read one local file and return a Document. Keywords configure Loader.

    The document contains Markdown, blocks, tables, metadata and reader warnings.
    Set retain_input=True to keep the input in memory for Document.search_chunks().
    OCR, video reading, disk caching and picture export are off by default.
    """
    return _advised(Loader(**options).load(path, retain_input=retain_input))


def load_bytes(name: str, data: bytes, *, retain_input: bool = False, **options) -> Document:
    """Read bytes with the same options and result as load().

    The name identifies the document and helps choose its reader. A recognized
    signature takes precedence. For text without a signature, the extension
    can select the reader. Set retain_input=True for Document.search_chunks().
    """
    return _advised(Loader(**options).load_bytes(name, data, retain_input=retain_input))


# Optional utilities stay out of the import and dependency path of the Rust loader.
_exports = {
    "_png": ("to_png",),
    "core.base": ("DocumentMetadata",),
    "core.table": ("TableStyle",),
    "ocr.base": ("OCRProvider",),
    "video": ("Video", "VideoSettingError"),
    "compat": ("UnifiedDocumentLoader", "ProcessedDocument"),
    "core": ("DocumentFormat", "OutputFormat", "ConversionError", "ProcessingError", "check_mime_support"),
    "ocr": ("OCR", "OCRConfig", "OCRAgent", "ChatModelOCR", "OCRSettingError"),
    "agent": ("AgentDocument", "read_agent"),
    "layers": ("embedding_layers", "EmbeddingLayer", "LayeredRecord", "ChunkPacket"),
    "ingestion": ("ingest", "IngestedDocument"),
    "layout": ("LayoutChunk", "GraphChunk", "DocumentGraph", "read_layout"),
    "workbook": (
        "WORKBOOK_SCHEMA_VERSION",
        "Workbook",
        "WorkbookLimits",
        "WorkbookLimitError",
        "WorkbookError",
        "InvalidWorkbookError",
        "CellError",
        "read_workbook",
        "render_for_model",
    ),
    "contextual": (
        "ContextualRecord",
        "iter_native_sections",
        "iter_contextual_records",
        "iter_spreadsheet_chunks",
        "render_fields",
        "build_context_requests",
        "split_table_text",
    ),
    "utils.libreoffice": ("convert_office_to",),
    "utils.number_format": ("format_cell_value",),
}
__all__ += [name for names in _exports.values() for name in names]


def __getattr__(name):
    if name == "__version__":
        # Reading the metadata of a package takes longer than all else that this import does.
        from importlib.metadata import version

        globals()[name] = version("doctwill")
        return globals()[name]
    for module, names in _exports.items():
        if name in names:
            obj = getattr(import_module(f".{module}", __name__), name)
            globals()[name] = obj
            return obj
    raise AttributeError(name)
