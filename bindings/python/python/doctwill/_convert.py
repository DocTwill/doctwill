"""Read a document with convert() or process a collection with convert_all()."""

from __future__ import annotations

import errno
import operator
import os
import re
import stat
import sys
import warnings
from collections.abc import Iterable, Iterator, Mapping
from contextlib import closing
from dataclasses import dataclass, field
from pathlib import Path
from typing import IO, Any, Literal, TypedDict, Union, overload

from ._native import DocumentError, LimitError, Loader, UnsupportedFormatError

__all__ = [
    "Chunk",
    "Converted",
    "DocumentWarning",
    "IncompleteWarning",
    "convert",
    "convert_all",
]

TextOutput = Literal["markdown", "md", "text", "txt", "html", "xml", "json", "explain"]
Layer = Literal["content", "scope", "detail", "relation"]
Math = Literal["text", "latex"]
Status = Literal["ok", "partial", "needs_ocr", "empty", "unsupported", "limit", "failed"]
Source = Union[str, "os.PathLike[str]", bytes, bytearray, memoryview, IO[bytes]]

OUTPUTS = ("markdown", "text", "html", "xml", "json", "chunks", "explain")
_ALIASES = {"md": "markdown", "txt": "text", "htm": "html", "chunk": "chunks"}
LAYERS = ("content", "scope", "detail", "relation")
DEFAULT_SIZE = 4096
# One UTF-8 character is at most four bytes, and o200k has a token for every byte:
# four tokens hold any character, and a smaller passage cannot hold some.
MIN_SIZE = 4
# The reading limits that a caller can change, by the names that Loader gives them.
LIMITS = (
    "max_input_bytes",
    "max_output_bytes",
    "max_archive_bytes",
    "max_entries",
    "max_blocks",
    "max_cells",
    "max_media_bytes",
    "max_pixels",
)
_URL = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*://")
_ARCHIVE = re.compile(r"(.*) is an? (\S+) archive of other files")

# The reader options each output gains by itself: what it can show is read.
_OPTIONS: dict[str, dict[str, bool]] = {
    "markdown": {},
    "text": {},
    "html": {},
    "xml": {"include_formulas": True},
    "json": {"include_table_cells": True, "include_formulas": True, "include_workflows": True},
}

# Reader notes that report how a file was read, not something left out.
_NOTICE = re.compile(
    r"^(This short passage comes from |Inferred text encoding |Using \w+ from the content signature"
    r"|.+ is .+, not .+: read as .+\.$|Normalized a nonstandard |Model placement recovered "
    r"|(Document|OCR) cache write failed"
    # What a page hides from every visitor is left out by rule, not lost.
    r"|Left out \d+ hidden parts? of the page that nothing on it shows\.$"
    r"|The page hides all its text until a script shows it)"
)
_PICTURE = re.compile(r"\bOCR\b|only pictures|transcription", re.IGNORECASE)


class DocumentWarning(UserWarning):
    """A note on how a document was read, such as the format or encoding its content showed."""


class IncompleteWarning(DocumentWarning):
    """Part of a document was not read. The JSON and XML outputs list the same notes."""


class _Span(TypedDict, total=False):
    # [start, end) of the stretch of the chunk's text that a search unit stands for.
    span: list[int]
    # What a hit on the unit gives a reader: the names that its stretch needs, then the stretch from excerpt[lead:].
    excerpt: str
    lead: int
    # [start, end) of the chunk's text that excerpt[lead:] is: the unit's span, widened with the lines around it.
    excerpt_span: list[int]
    # The IDs of the packet's evidence blocks that the unit's span cites, and those of the stretch of its excerpt,
    # which hold the former.
    source_ids: list[str]
    excerpt_source_ids: list[str]
    # Only where it is true: the stretch is a table of contents, a list of figures or tables or an index.
    contents: bool


class Embedding(_Span):
    layer: Layer
    text: str


def _references(meta: dict) -> dict:
    """Document-level evidence that does not have to be repeated in search text."""
    names = (
        "links",
        "packet_link_refs",
        "bookmarks",
        "form_fields",
        "pictures",
        "links_truncated",
        "references_truncated",
    )
    return {name: meta[name] for name in names if name in meta}


class Chunks(list):
    """The chunks of one document. With ``extract_images=True``, ``images`` holds its pictures, each once, as
    ``images`` of ``ingest()`` gives them. A chunk names those that stand in it in ``packet["images"]``.
    ``metadata`` keeps document references such as PDF bookmarks. The ``links``
    list resolves zero-based ``link_refs`` on dense worksheet packets."""

    def __init__(self, chunks=(), images=(), metadata=None):
        super().__init__(chunks)
        self.images: list[dict[str, Any]] = list(images)
        self.metadata: dict[str, Any] = metadata or {}
        self.links: list[dict[str, Any]] = self.metadata.get("links", [])


class _ModelText(TypedDict, total=False):
    model_text: str


class Chunk(_ModelText):
    """One passage, ready for a model and an encoder.

    Give ``chunk.get("model_text", chunk["text"])`` to the model and each
    ``embed[i]["text"]`` to the encoder. On worksheets, ``model_text`` adds
    external destinations to the cited text if space permits. Without ``layers``,
    ``embed`` holds the passage's search units, the ones that ``packet.units`` of ``ingest()``
    gives, each with the ``span`` of ``text`` that it stands for. ``packet`` is the
    ``doctwill.chunk.v1`` packet that ``ingest()`` gives for the same passage, unchanged and
    with every key it has.
    """

    id: str
    text: str
    embed: list[Embedding]
    kind: str
    source: dict[str, Any]
    cite: str
    packet: dict[str, Any]


@dataclass
class Converted:
    """One convert_all() result, with path, status, warnings and detected format.

    Output is a string or a list of chunks on success. For failed, unsupported
    and over-limit inputs the output is None and warnings explain the problem.
    With extract_images=True the list of chunks has the pictures in `images`.
    Chunks with navigation or form references keep those in `metadata`. Workbook link destinations
    are in `links`. Use JSON or extract_images=True for the names of pictures alone.
    """

    path: str
    status: Status
    output: str | list[Chunk] | None = None
    warnings: list[str] = field(default_factory=list)
    format: str | None = None


# ------------------------------------------------------------------ arguments


def _alike(name: str, names: Iterable[str]) -> list[str]:
    """The one of these names that a wrong one looks most like, if any does."""
    import difflib

    return difflib.get_close_matches(name, names, n=1, cutoff=0.6)


def _output(to: object) -> str:
    if not isinstance(to, str):
        raise TypeError(f"to must be a string such as 'markdown', not {type(to).__name__}.")
    key = to.strip().lower()
    key = _ALIASES.get(key, key)
    if key in OUTPUTS:
        return key
    close = _alike(key, OUTPUTS + tuple(_ALIASES))
    hint = f" Did you mean {_ALIASES.get(close[0], close[0])!r}?" if close else ""
    raise ValueError(f"Unknown output {to!r}.{hint} Choose one of: {', '.join(OUTPUTS)}.")


def _whole(value: object) -> int | None:
    """Any whole number as an int (an int, or a NumPy integer), or None. A bool or a float is none."""
    try:
        return None if isinstance(value, bool) else operator.index(value)  # type: ignore[arg-type]
    except TypeError:
        return None


def _least(
    value: object,
    name: str = "size",
    default: object = DEFAULT_SIZE,
    least: int = MIN_SIZE,
    what: str = "the most tokens in a chunk",
) -> int:
    """A chunk size as an int, refused below the least with one sentence for convert, ingest and the agent's chunks.

    `what` says what the size bounds, in the unit that its caller counts."""
    whole = _whole(value)
    if whole is None or whole < least:
        raise ValueError(
            f"{name} is {what}: a whole number of at least {least} (the default is {default}), not {value!r}."
        )
    return whole


def _limits(limits: object) -> dict[str, int]:
    """The reading limits that a caller gives, as options of Loader. A wrong one is refused with one sentence."""
    if limits is None:
        return {}
    if not isinstance(limits, Mapping):
        raise TypeError(
            f"limits is a dictionary such as {{'max_blocks': 3000000}}, not {type(limits).__name__}."
        )
    chosen = {}
    for name, value in limits.items():
        if name not in LIMITS:
            close = _alike(str(name), LIMITS)
            hint = f" Did you mean {close[0]!r}?" if close else ""
            raise ValueError(f"Unknown limit {name!r}.{hint} Choose from {', '.join(LIMITS)}.")
        whole = _whole(value)
        if whole is None or whole < 0:
            raise ValueError(f"limits[{name!r}] is a whole number of at least 0, not {value!r}.")
        # Nothing is larger than what the machine can count.
        chosen[name] = min(whole, sys.maxsize)
    return chosen


def _chunking(output: str, size: object, layers: object) -> tuple[int, tuple[str, ...] | None]:
    """The size of a chunk and the layers it embeds; None for the layers means its search units."""
    if output != "chunks":
        if size != DEFAULT_SIZE or layers is not None:
            raise ValueError(
                f"size and layers shape chunks; pass to='chunks' to use them, not to={output!r}."
            )
        return DEFAULT_SIZE, None
    size = _least(size)
    if layers is None:
        return size, None
    chosen = (layers,) if isinstance(layers, str) else tuple(layers) if isinstance(layers, Iterable) else None
    if not chosen or not all(isinstance(name, str) for name in chosen):
        raise ValueError(f"layers is a list of names from {', '.join(LAYERS)}; got {layers!r}.")
    unknown = [name for name in chosen if name.strip().lower() not in LAYERS]
    if unknown:
        raise ValueError(f"Unknown layer {unknown[0]!r}. Choose from {', '.join(LAYERS)}.")
    return size, tuple(dict.fromkeys(name.strip().lower() for name in chosen))


def _structured(output: str, macros: object, images: object) -> None:
    """Some options add data that only chunks and json have a place for."""
    for name, wanted in (("include_macro_source", macros), ("extract_images", images)):
        if wanted and output not in ("chunks", "json"):
            raise ValueError(f"{name} needs to='chunks' or to='json'")


def _source(source: object) -> tuple[str, str | None, bytes | None]:
    """The name, path and bytes of a single source."""
    if isinstance(source, (bytes, bytearray, memoryview)):
        return "document", None, bytes(source)
    if isinstance(source, (str, os.PathLike)):
        text = os.fsdecode(os.fspath(source))
        if _URL.match(text):
            raise ValueError(
                f"{text} is a web address; convert reads local files. Download it first, "
                "for example with urllib.request.urlretrieve, and pass the saved file."
            )
        path = os.path.expanduser(text)
        # One stat tells whether the file is there and what it is. An OSError prints its
        # file name after the sentence: name it only there.
        try:
            mode = os.stat(path).st_mode
        except (FileNotFoundError, NotADirectoryError):
            mode = 0
        if stat.S_ISDIR(mode):
            raise IsADirectoryError(
                errno.EISDIR, "A folder, not a file; doctwill.convert_all converts every file in it", text
            )
        if not stat.S_ISREG(mode):
            raise FileNotFoundError(errno.ENOENT, f"No such file{_where(Path(path))}", text)
        return os.path.basename(path), path, None
    read = getattr(source, "read", None)
    if callable(read):
        data = read()
        if isinstance(data, str):
            raise TypeError('The file is open as text; open it in binary mode, for example open(path, "rb").')
        name = getattr(source, "name", None)
        return (Path(name).name if isinstance(name, str) and name else "document"), None, bytes(data)
    raise TypeError(f"source is a path, bytes or a binary file, not {type(source).__name__}.")


# ------------------------------------------------------------------ messages


def _sentence(text: str) -> str:
    text = text.strip()
    return text if text.endswith((".", "!", "?")) else text + "."


def _where(path: Path) -> str:
    """Where a relative path was looked for."""
    return "" if path.is_absolute() else f" in the current folder {Path.cwd()}"


def _explain(exc: Exception, name: str) -> Exception:
    """The same exception class with one clear sentence."""
    return type(exc)(_message(exc, name))


def _message(exc: Exception, name: str) -> str:
    """One clear sentence for a reader's exception."""
    message = str(exc)
    for prefix in ("unsupported format: ", "invalid document: "):
        message = message.removeprefix(prefix)
    if isinstance(exc, LimitError):
        limit = re.fullmatch(r"exceeded (\w+) \((\d+)\)", message)
        if limit and limit[1] in LIMITS:
            larger = {limit[1]: 2 * int(limit[2]) or 1}
            text = f"{name} is beyond a reading limit ({message}); give a larger one, for example limits={larger}"
        else:
            text = f"{name} is beyond a fixed reading limit ({message})"
    elif isinstance(exc, UnsupportedFormatError) and (archive := _ARCHIVE.match(message)):
        file, kind = archive.groups()
        if kind in ("ZIP", "TAR"):
            text = f"{file} is a {kind} archive; use doctwill.convert_all to convert each file in it"
        elif kind == "gzip":
            text = f"{file} is compressed with gzip; give a .tar.gz to doctwill.convert_all, or unpack one file first"
        else:
            text = (
                f"{file} is a {kind} archive, which DocTwill does not open; extract it and convert its files"
            )
    elif isinstance(exc, UnsupportedFormatError) and " " not in message.strip():
        text = f"{name} is not in a format DocTwill reads"
    elif name in message:
        text = message
    elif isinstance(exc, (DocumentError, OSError)):
        text = f"{name} could not be read: {message}"
    else:
        # Not a sentence of the reader but a failure to see: its class is named.
        from .ingestion import _named

        text = f"{name} could not be read: {_named(exc)}: {message}"
    return _sentence(text)


def _program_notice(document, output):
    if note := document._program_notice(output):
        return note + ' In Python, call convert(path, to="explain").'
    return None


def _notes(messages: Iterable[str], hint: bool) -> list[tuple[str, type[DocumentWarning]]]:
    notes = []
    for message in dict.fromkeys(messages):
        if _NOTICE.match(message):
            notes.append((message, DocumentWarning))
            continue
        if hint and _PICTURE.search(message):
            message = f'{_sentence(message)} To read text in pictures, pass ocr="tesseract".'
        notes.append((message, IncompleteWarning))
    return notes


# ------------------------------------------------------------------ chunks


def _span(values: list) -> str:
    low, high = min(values), max(values)
    return str(low) if low == high else f"{low}-{high}"


def _first(names: list) -> str:
    return ", ".join(names[:3]) + ("…" if len(names) > 3 else "")


def _place(name: str, evidence: list[dict], data: dict | None = None) -> tuple[dict[str, Any], str]:
    """Where a passage came from, as data and in words for people."""
    source: dict[str, Any] = {"file": name}
    words = [name]

    def values(key, keep=lambda e: True):
        found = [e[key] for e in evidence if e.get(key) is not None and keep(e)]
        return list(dict.fromkeys(found))

    def rows_of(keep):
        # A passage of several rows names its first and its last.
        ends = [(e["row"], e.get("last_row")) for e in evidence if e.get("row") is not None and keep(e)]
        return [n for pair in ends for n in pair if n is not None]

    def name_rows(rows):
        source["rows"] = _span(rows)
        words.append(f"row {source['rows']}" if "-" not in source["rows"] else f"rows {source['rows']}")

    cad = [e for e in evidence if e.get("type") == "cad" or "layout" in e]
    pages = sorted(values("page"))
    slides = sorted(values("slide"))
    sheets = values("sheet")
    if len(sheets) > 1 and not any(values(key) for key in ("range", "cell", "row")):
        # An overview of a workbook names its sheets and no cells.
        source["sheets"] = sheets
        words.append(f"sheets {_first(sheets)}")
    elif sheets:
        source["sheet"] = sheets[0]
        words.append(sheets[0])

        def on_sheet(e):
            return e.get("sheet") == sheets[0]

        # A formula that stands alone names its cell.
        cells = values("range", on_sheet) or values("cell", on_sheet)
        if cells:
            source["cells"] = ",".join(cells)
            # People are shown the cells of the passage; the titles above them stay in the data.
            own = values("range", lambda e: on_sheet(e) and e.get("role") != "title") or cells
            words.append(",".join(own) if len(own) <= 3 else f"{','.join(own[:3])}…")
        elif rows := rows_of(on_sheet):
            name_rows(rows)
    elif pages:
        source["page"] = pages[0]
        if len(pages) > 1:
            source["page_end"] = pages[-1]
        words.append(f"page {_span(pages)}" if len(pages) == 1 else f"pages {_span(pages)}")
    elif slides:
        source["slide"] = slides[0]
        if len(slides) > 1:
            source["slide_end"] = slides[-1]
        words.append(f"slide {slides[0]}" if len(slides) == 1 else f"slides {_span(slides)}")
    macros = [e for e in evidence if e.get("procedure")]
    if macros:
        # Lines are counted in a module, so a passage of several procedures names no lines.
        names = list(dict.fromkeys(".".join(filter(None, (e.get("module"), e["procedure"]))) for e in macros))
        source["macros"] = names
        words.append(f"macro {names[0]}" if len(names) == 1 else f"macros {_first(names)}")
        if len(names) == 1 and (lines := [n for e in macros for n in e.get("lines") or ()]):
            source["lines"] = _span(lines)
            words.append(
                f"line {source['lines']}" if "-" not in source["lines"] else f"lines {source['lines']}"
            )
    elif cad:
        layouts = values("layout")
        layers = values("layer")
        handles = [str(h) for h in values("handle")]
        if layouts:
            source["layout"] = layouts[0]
            words.append(layouts[0])
        if layers:
            source["layer"] = ", ".join(layers)
            words.append(f"layer {layers[0]}" if len(layers) == 1 else f"layers {', '.join(layers[:3])}")
        if handles:
            source["handles"] = handles
            shown = ", ".join(handles[:3]) + ("…" if len(handles) > 3 else "")
            words.append(f"handle {shown}" if len(handles) == 1 else f"handles {shown}")
    else:
        firsts = values("first")
        lasts = values("last")
        rows = rows_of(lambda e: e.get("type") == "row")
        elements = values("element", lambda e: e.get("type") == "element")
        if firsts and not (sheets or pages or slides):
            source["lines"] = _span(firsts + lasts)
            words.append(
                f"line {source['lines']}" if "-" not in source["lines"] else f"lines {source['lines']}"
            )
        elif rows and not sheets:
            name_rows(rows)
        elif elements and not (sheets or pages or slides):
            source["items"] = _span(elements)
            words.append(
                f"item {source['items']}" if "-" not in source["items"] else f"items {source['items']}"
            )
        # A table that the place names no closer than its page, slide or item names the rows of the
        # passage, counted in the table. On a sheet, rows are those of the sheet.
        # Of several small tables, nobody could tell whose rows these are.
        table = data.get("rows") if data and "further" not in data else None
        if table and not sheets and not source.keys() & {"lines", "rows"}:
            name_rows(table)
    # Text read from pictures names its readings, as the blocks of the JSON do.
    readings = sorted(values("reading"))
    if readings:
        source["readings"] = readings
        if starts := values("start_seconds"):
            for key in (
                "start_seconds",
                "end_seconds",
                "shape",
                "statement",
                "model_generated",
                "provider",
                "model",
            ):
                if supplied := values(key):
                    source[key] = supplied[0]
            words.append(f"model reading at {starts[0]} s")
        else:
            words.append(
                "read from a picture" if len(readings) == 1 else f"read from {len(readings)} pictures"
            )
    return source, ", ".join(words)


def _contents_mark(layer: Any) -> Any:
    """What says that a layer is a table of contents or an index."""
    return {"contents": True} if layer.get("contents") else {}


def _chunk(packet: dict, name: str, layers: tuple[str, ...] | None) -> Chunk:
    from .layers import ChunkPacket, embedding_layers

    embed: list[Embedding]
    if layers is None:
        # The search units, as ingest() gives them: ChunkPacket.units decides for both.
        found = packet if isinstance(packet, ChunkPacket) else ChunkPacket(packet)
        embed = [
            {
                "layer": u["kind"],
                "text": u["text"],
                "span": list(u["span"]),
                "excerpt": u["excerpt"],
                "lead": u["lead"],
                "excerpt_span": list(u["excerpt_span"]),
                "source_ids": list(u["source_ids"]),
                "excerpt_source_ids": list(u["excerpt_source_ids"]),
                **_contents_mark(u),
            }
            for u in found.units
        ]
    elif layers == ("content",):
        from ._index import passage

        embed = [{"layer": "content", "text": passage(packet)}]
    else:
        embed = [
            {"layer": e["kind"], "text": e["text"], **_contents_mark(e)}
            for e in embedding_layers(packet)
            if e["kind"] in layers
        ]
    # The data of a record are its own fields, of any names.
    data = packet.get("data") if packet.get("kind") in {"table", "grid"} else None
    source, cite = _place(name, packet.get("evidence") or [], data)
    sha = (packet.get("document") or {}).get("sha256") or ""
    chunk: Chunk = {
        "id": f"{sha[:12]}.{packet['id']}" if sha else str(packet["id"]),
        "text": packet["text"],
        "embed": embed,
        "kind": packet.get("category") or "prose",
        "source": source,
        "cite": cite,
        "packet": dict(packet),
    }
    if packet.get("links") and isinstance(packet, ChunkPacket):
        shown = packet.model_text
        if shown != packet["text"]:
            chunk["model_text"] = shown
    return chunk


# ------------------------------------------------------------------ reading


def _read(
    name: str,
    path: str | None,
    data: bytes | None,
    output: str,
    size: int,
    layers,
    loader,
    ocr,
    parsed=None,
    limits=None,
    video=None,
    max_video_seconds=None,
    max_video_calls=32,
    include_macro_source=False,
    extract_images=False,
    readings=None,
    math="text",
):
    """Read one file. Returns (status, output, notes, format) or raises the reader's exception."""
    # Without OCR, a note on a picture says how to read its text.
    hint = ocr is None or ocr is False
    if output == "explain":
        text, doc = loader._explain(path if path is not None else name, data)
        notes = _notes(doc.warnings, hint)
        return "ok", text, notes, doc.metadata["format"]
    if output == "chunks":
        from .ingestion import _ingested, _one

        if parsed is None and path is not None and Path(path).suffix.lower() in {".pbip", ".pbir"}:
            # The entry file alone cannot identify the contents of its
            # report and model. Keep the real path in the native loader.
            result = _ingested(name, Path(name), loader.load(path), None, None, size, ocr, [])
            notice = None
        elif parsed is None:
            if data is None:
                loader._admit(os.path.getsize(path))  # type: ignore[arg-type]
                data = Path(path).read_bytes()  # type: ignore[arg-type]
            result = _one(
                name,
                data,
                size,
                ocr,
                video,
                max_video_seconds,
                max_video_calls,
                include_macro_source,
                limits,
                extract_images,
                readings,
                math,
            )
            notice = None
        else:
            reader, notice, doc, package, book, notes = parsed
            result = _ingested(name, Path(reader), doc, package, book, size, ocr, [], notes)
        if result.status in ("unsupported", "failed", "limit"):
            kind = {"unsupported": UnsupportedFormatError, "limit": LimitError}.get(
                result.status, DocumentError
            )
            raise kind("; ".join(result.warnings) or f"{name} could not be read")
        chunks = [_chunk(packet, name, layers) for packet in result.chunks]
        references = _references(result.metadata)
        # A document with only pictures still gives a plain list without picture export.
        if extract_images or any(name != "pictures" for name in references):
            chunks = Chunks(chunks, result.images, references)
        notes = ([notice] if notice else []) + result.warnings
        return result.status, chunks, _notes(notes, hint), result.format
    if parsed is None:
        doc = loader.load(path) if path is not None else loader.load_bytes(name, data)
    else:
        doc = parsed[2]
    # Each read of doc.content copies the whole text into Python: only Markdown needs it.
    most = (limits or {}).get("max_output_bytes")
    text = doc.content if output == "markdown" else doc.render(output, max_output_bytes=most)
    notes = _notes(doc.warnings, hint)
    if message := _program_notice(doc, output):
        notes.append((message, DocumentWarning))
    incomplete = [m for m, kind in notes if kind is IncompleteWarning]
    status: Status = "ok"
    if any(_PICTURE.search(m) for m in incomplete) and doc._only_pictures():
        status = "needs_ocr"
    elif doc._blank():
        status = "empty"
    elif incomplete:
        status = "partial"
    return status, text, notes, doc.metadata["format"]


def _search_chunks(name, parsed, size, layers, images):
    """Finish the same parsed input as convert_all(..., to="chunks")."""
    _, chunks, notes, _ = _read(
        name, None, None, "chunks", size, layers, None, None, parsed=parsed, extract_images=images
    )
    for message, category in notes:
        text = message if message.startswith(name) else f"{name}: {message}"
        warnings.warn(text, category, stacklevel=2)
    return chunks


def _math(math, output):
    """The reader's setting for formulas. Only Markdown and passages have LaTeX."""
    if math != "text" and output not in ("markdown", "chunks"):
        raise ValueError(f"math={math!r} needs to='markdown' or to='chunks'")
    return math


@overload
def convert(
    source: Source,
    to: TextOutput = "markdown",
    *,
    size: int = DEFAULT_SIZE,
    layers: None = None,
    ocr: Any = None,
    video: Any = None,
    max_video_seconds: float | None = None,
    max_video_calls: int = 32,
    include_slide_notes: bool = False,
    include_macro_source: bool = False,
    location_markers: bool = False,
    extract_images: bool = False,
    readings: dict[str, str | dict[str, Any]] | None = None,
    math: Math = "text",
    table_style: str = "minimal_html",
    limits: Mapping[str, int] | None = None,
) -> str: ...
@overload
def convert(
    source: Source,
    to: Literal["chunks"],
    *,
    size: int = DEFAULT_SIZE,
    layers: Layer | Iterable[Layer] | None = None,
    ocr: Any = None,
    video: Any = None,
    max_video_seconds: float | None = None,
    max_video_calls: int = 32,
    include_slide_notes: bool = False,
    include_macro_source: bool = False,
    location_markers: bool = False,
    extract_images: bool = False,
    readings: dict[str, str | dict[str, Any]] | None = None,
    math: Math = "text",
    limits: Mapping[str, int] | None = None,
) -> list[Chunk]: ...
def convert(
    source,
    to="markdown",
    *,
    size=DEFAULT_SIZE,
    layers=None,
    ocr=None,
    video=None,
    max_video_seconds=None,
    max_video_calls=32,
    include_slide_notes=False,
    include_macro_source=False,
    location_markers=False,
    extract_images=False,
    readings=None,
    math="text",
    table_style="minimal_html",
    limits=None,
):
    """Convert one local path, byte string or binary stream.

    Return a string for markdown (md), text (txt), html (htm), xml, json or explain.
    The explain output gives each passage with a citation, including workbook
    calculations and macro descriptions. No macros are run.
    A recognized signature takes precedence over the filename. Text without a
    signature can depend on its extension. Binary streams are read from the
    current position.

    For chunks (chunk), return a list of dictionaries. Only this output accepts
    a custom size in ordinary o200k tokens (minimum 4, default 4096) or layers.
    By default embed contains search units with excerpts and source IDs. Pass a
    name or a nonempty iterable of content, scope, detail and relation to get
    just the selected layer names and texts.

    OCR is off by default. Pass True for local Tesseract or use a Loader OCR
    setting. Reader notices issue DocumentWarning. IncompleteWarning is its
    subclass for potential omissions. Use convert_all() for directories and
    archives. To request a separate reading of embedded sound or video,
    set video to a provider, Video configuration or callback. The defaults
    allow 600 seconds and 32 calls per document.

    include_slide_notes adds speaker notes and PowerPoint comments after visible slides.
    These may contain private information. The default leaves them out of the slide text.

    include_macro_source adds the VBA source of macro workbooks to chunks and
    json. Source code can hold passwords, server names and paths.

    math says how markdown and chunks have the formulas of a PDF. "latex"
    writes LaTeX between dollar signs where the reader is sure of a formula.
    The default is the text of the page, as in every other output.

    location_markers adds source markers including parent cells for nested tables.

    table_style selects how Markdown (including the content in JSON) shows
    merged cells. "compact_html" omits closing cell tags. The default
    "minimal_html" writes both tags. Row and column spans stay the same.

    limits changes reading limits by the names that Loader gives them, for
    example limits={"max_blocks": 3_000_000}. Larger ones take more memory.

    extract_images adds the pictures of the document to json, as `images`, and
    to the list of chunks, as its attribute `images`. The text has a sign such
    as ![a pump](img-3f9c2a81b04d.png) where a picture stands. For another
    output, use Loader(extract_images=True) and the render() of its document.

    readings gives back what you have read in these pictures, for any output:
    a string or a dictionary with `text` for each id.
    """
    output = _output(to)
    size, chosen = _chunking(output, size, layers)
    _structured(output, include_macro_source, extract_images)
    if output in ("chunks", "explain"):
        if include_slide_notes:
            raise ValueError(
                "include_slide_notes needs a document output. Chunks already include speaker notes."
            )
        if location_markers:
            raise ValueError("location_markers needs a document output. Chunks already carry sources.")
    if table_style != "minimal_html" and output not in ("markdown", "json"):
        raise ValueError("table_style needs to='markdown' or to='json'")
    limits = _limits(limits)
    # The OCR setting means what it means for Loader; a wrong one stops here, before any reading.
    loader = Loader(
        **_OPTIONS.get(output, {}),
        ocr=ocr,
        video=video,
        max_video_seconds=max_video_seconds,
        max_video_calls=max_video_calls,
        include_slide_notes=include_slide_notes,
        include_macro_source=include_macro_source,
        location_markers=location_markers,
        extract_images=extract_images,
        readings=readings,
        math=_math(math, output),
        table_style=table_style,
        **limits,
    )
    name, path, data = _source(source)
    try:
        _, result, notes, _ = _read(
            name,
            path,
            data,
            output,
            size,
            chosen,
            loader,
            ocr,
            limits=limits,
            video=video,
            max_video_seconds=max_video_seconds,
            max_video_calls=max_video_calls,
            include_macro_source=include_macro_source,
            extract_images=extract_images,
            readings=readings,
            math=math,
        )
    except (DocumentError, LimitError, UnsupportedFormatError) as exc:
        raise _explain(exc, name) from None
    for message, category in notes:
        text = message if message.startswith(name) else f"{name}: {message}"
        warnings.warn(text, category, stacklevel=2)
    return result


def _failed(name: str, exc: Exception) -> Converted:
    """The item of a file that could not be read, with one sentence."""
    label = Path(name).name or name
    if isinstance(exc, UnsupportedFormatError):
        status = "unsupported"
    elif isinstance(exc, LimitError):
        status = "limit"
    else:
        status = "failed"
    return Converted(name, status, warnings=[_message(exc, label)])


def _listed(source):
    """One lazy descriptor per input. Only the producer touches caller-owned streams."""
    for i, item in enumerate(source, 1):
        label = f"document-{i}"
        if isinstance(item, (bytes, bytearray, memoryview)):
            yield label, None, bytes(item), None
            continue
        try:
            if isinstance(item, (str, os.PathLike)):
                label = os.fsdecode(os.fspath(item))
            name, path, data = _source(item)
        except Exception as exc:  # noqa: BLE001 - a broken stream is one failed file
            yield label, None, None, _message(exc, Path(label).name or label)
            continue
        yield label if path is not None else name, path, data, None


def _workers(ocr, workers, video=None):
    # A caller's recognizer can keep mutable state. Only an explicit worker
    # count opts it into concurrent calls.
    if workers is not None:
        return workers
    return 1 if callable(video) or any(callable(getattr(v, "recognize", None)) for v in (ocr, video)) else 4


def _direct(text):
    """A path as it is, unless Path would write it in another way: without empty steps and those to the same folder."""
    odd = os.sep != "/" or not text or text[0] == "." or text[-1] == "/" or "//" in text or "/." in text
    return Path(text) if odd else text


def _parsed(source, loader, workers, max_batch_bytes, size, convert):
    if isinstance(source, (str, os.PathLike)):
        text = os.fsdecode(os.fspath(source))
        path = Path(text) if convert else _direct(text)
        if convert:
            if _URL.match(text):
                raise ValueError(
                    f"{text} is a web address; convert_all reads a local folder, ZIP or TAR file, or a list of files."
                )
            path = path.expanduser()
            if not path.exists():
                raise FileNotFoundError(errno.ENOENT, f"No such file or folder{_where(path)}", text)
        source = path
    elif isinstance(source, (bytes, bytearray, memoryview)) or callable(getattr(source, "read", None)):
        name, _, data = _source(source)
        source = (name, data)
    elif not isinstance(source, Iterable):
        who = "convert_all" if convert else "ingest"
        raise TypeError(f"{who} takes a folder, a ZIP or TAR file, or a list of files.")
    else:
        source = _listed(source)
    return loader._parsed(source, workers, max_batch_bytes, size, convert)


def convert_all(
    source,
    to="markdown",
    *,
    size=DEFAULT_SIZE,
    layers=None,
    ocr=None,
    video=None,
    max_video_seconds=None,
    max_video_calls=32,
    workers=None,
    max_batch_bytes=None,
    include_slide_notes=False,
    include_macro_source=False,
    location_markers=False,
    extract_images=False,
    readings=None,
    math="text",
    table_style="minimal_html",
    limits=None,
) -> Iterator[Converted]:
    """Yield one Converted result per input in order, with options as for convert().

    Supply a local path, bytes, binary stream, directory, ZIP, TAR, compressed
    TAR or iterable of individual inputs. Collections use 1 to 64 workers,
    defaulting to four or one for a supplied recognizer object or video callback.
    The default read-ahead budget is 256 MiB. Work in progress can exceed it.

    Check status and warnings for each file. Status is ok, partial, needs_ocr,
    empty, unsupported, limit or failed. A file error leaves other inputs
    available. Invalid options and source iteration errors can stop the batch.
    """
    output = _output(to)
    if output == "explain":
        raise ValueError("explain reads one file. Use convert(source, to='explain').")
    size, chosen = _chunking(output, size, layers)
    _structured(output, include_macro_source, extract_images)
    if output in ("chunks", "explain"):
        if include_slide_notes:
            raise ValueError(
                "include_slide_notes needs a document output. Chunks already include speaker notes."
            )
        if location_markers:
            raise ValueError("location_markers needs a document output. Chunks already carry sources.")
    if table_style != "minimal_html" and output not in ("markdown", "json"):
        raise ValueError("table_style needs to='markdown' or to='json'")
    limits = _limits(limits)
    loader = Loader(
        **_OPTIONS.get(output, {}),
        ocr=ocr,
        video=video,
        max_video_seconds=max_video_seconds,
        max_video_calls=max_video_calls,
        include_slide_notes=include_slide_notes,
        include_macro_source=include_macro_source,
        location_markers=location_markers,
        extract_images=extract_images,
        readings=readings,
        math=_math(math, output),
        table_style=table_style,
        **limits,
    )
    workers = _workers(ocr, workers, video)
    pictures = {"extract_images": True} if extract_images else {}
    chunk_size = size if output == "chunks" else None
    try:
        stream = _parsed(source, loader, workers, max_batch_bytes, chunk_size, True)
    except DocumentError as exc:
        yield _failed(os.fsdecode(os.fspath(source)), exc)
        return
    with closing(stream):
        try:
            for name, parsed, error in stream:
                if error is not None:
                    yield _failed(name, error)
                    continue
                label = Path(name).name or name
                try:
                    status, result, notes, fmt = _read(
                        label,
                        None,
                        None,
                        output,
                        size,
                        chosen,
                        loader,
                        ocr,
                        parsed,
                        limits,
                        **pictures,
                    )
                except Exception as exc:  # noqa: BLE001 - one file never ends the run
                    yield _failed(name, exc)
                    continue
                yield Converted(name, status, result, [message for message, _ in notes], fmt)
        except DocumentError as exc:
            # The folder or archive itself could not be read on.
            if not isinstance(source, (str, os.PathLike)):
                raise
            yield _failed(os.fsdecode(os.fspath(source)), exc)
