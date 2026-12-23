from .base import ConversionError, DocumentFormat, OutputFormat, ProcessingError, UnsupportedFormatError

__all__ = [
    "ConversionError",
    "DocumentFormat",
    "OutputFormat",
    "ProcessingError",
    "UnsupportedFormatError",
    "check_mime_support",
]


def __getattr__(name):
    if name == "check_mime_support":
        # The tables of MIME types take longer to load than all else here, and no reader asks for them.
        from .mime_mapper import check_mime_support

        return check_mime_support
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
