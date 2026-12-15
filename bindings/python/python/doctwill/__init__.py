"""Local document parsing. File reads and conversions run in Rust."""

from importlib import import_module
from importlib.metadata import version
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


# Optional utilities stay out of the import and dependency path of the Rust loader.
__version__ = version("doctwill")

_exports = {
    "core.base": ("DocumentMetadata",),
    "core.table": ("TableStyle",),
    "ocr.base": ("OCRProvider",),
    "compat": ("UnifiedDocumentLoader", "ProcessedDocument"),
    "core": ("DocumentFormat", "OutputFormat", "ConversionError", "ProcessingError", "check_mime_support"),
    "ocr": ("OCRConfig", "OCRAgent", "ChatModelOCR"),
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
    for module, names in _exports.items():
        if name in names:
            obj = getattr(import_module(f".{module}", __name__), name)
            globals()[name] = obj
            return obj
    raise AttributeError(name)
