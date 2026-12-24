# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
import re
from enum import Enum

_LINE_BREAK = re.compile(r"\r\n|[\r\n\x0b\x0c\x85  ]")
_CONTROL_CHAR = re.compile(r"[\x00-\x08\x0e-\x1f\x7f]")  # C0 controls except \t and \n
_ENTITY_START = re.compile(r"&(?=#[0-9]+;|#[xX][0-9A-Fa-f]+;|[A-Za-z][A-Za-z0-9]*;)")
_TAG_START = re.compile(r"<(?=[A-Za-z/!?])")
_CONSUMED_BACKSLASH = re.compile(r"\\(?=[!-/:-@\[-`{-~]|$)")  # before ASCII punctuation or at the end


def _plain_cell_text(text: str) -> str:
    """Every line-break form (CR/LF, CR, VT, FF, NEL, LS, PS) becomes ``\\n`` and the other
    C0 control characters (except tab) are removed."""
    return _CONTROL_CHAR.sub("", _LINE_BREAK.sub("\n", text))


def markdown_cell(text: str) -> str:
    """Cell text for a pipe table: line breaks as ``<br>`` (GFM; ASCII spaces around them and
    blank lines at the ends dropped, full-width indentation kept), ``|`` escaped as ``\\|``, a
    backslash doubled where a Markdown renderer would consume it (before ASCII punctuation,
    before a line break, at the end of the cell), and ``<`` / ``&`` escaped only where they
    would start an HTML tag or an entity. ``x < 5 & y`` stays as is."""
    lines = [line.strip(" \t") for line in _plain_cell_text(text).split("\n")]
    while lines and not lines[0]:
        lines.pop(0)
    while lines and not lines[-1]:
        lines.pop()
    return "<br>".join(_markdown_cell_line(line) for line in lines)


def _markdown_cell_line(line: str) -> str:
    line = _CONSUMED_BACKSLASH.sub(r"\\\\", line)  # first: it looks at the characters as written
    line = _ENTITY_START.sub("&amp;", line)
    line = _TAG_START.sub("&lt;", line)
    return line.replace("|", "\\|")


def html_cell(text: str, quote: bool = False) -> str:
    """Cell text for an HTML table: ``&``, ``<``, ``>`` (and ``"`` with ``quote``) escaped,
    line breaks as ``<br>``."""
    text = _plain_cell_text(text).strip("\n")
    text = text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    if quote:
        text = text.replace('"', "&quot;")
    return text.replace("\n", "<br>")


class TableStyle(str, Enum):
    """Rendering styles for tables with merged cells. The default is MINIMAL_HTML."""

    MINIMAL_HTML = "minimal_html"
    COMPACT_HTML = "compact_html"
    MARKDOWN_GRID = "markdown_grid"
    STYLED_HTML = "styled_html"
