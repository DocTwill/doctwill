"""One bounded, local entry point for pre-indexing single documents and batches."""

from __future__ import annotations

import io
import re
import zipfile
from collections.abc import Iterator
from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal

from ._native import DocumentError, LimitError, Loader, UnsupportedFormatError, count_tokens
from .agent import AgentDocument
from .layers import ChunkPacket, LayeredRecord, layered_records
from .layout import DocumentGraph, _native_graph, _pages, _sheets, _slides

Status = Literal["ok", "partial", "needs_ocr", "empty", "unsupported", "failed", "limit"]


@dataclass
class IngestedDocument:
    """One outcome per source. A caller controls persistence, retrieval and access."""

    path: str
    status: Status
    format: str | None = None
    sha256: str | None = None
    chunks: list[ChunkPacket] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)

    def layered_records(self) -> Iterator[LayeredRecord]:
        """Yield one JSON-ready group of embedding inputs and its unchanged evidence packet."""
        return layered_records(self.path, self.chunks)

    def records(self) -> Iterator[tuple[str, ChunkPacket]]:
        """Yield the index projection and the corresponding complete evidence packet."""
        for packet in self.chunks:
            yield packet.get("index_text", packet["text"]), packet


_IMAGES = {"png", "jpeg", "bmp", "gif", "webp", "tiff", "heic", "avif"}
_TEXT = {
    "txt",
    "text",
    "log",
    "md",
    "markdown",
    "csv",
    "tsv",
    "json",
    "jsonl",
    "ndjson",
    "html",
    "htm",
    "xhtml",
    "xml",
    "eml",
}
_COMPOUND = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"


def _format(data, ext):
    # Only strong signatures override an existing extension. Never extract an
    # archive member to a user-supplied path or use a filename as executable input.
    head = data[:1024]
    for signature, fmt in (
        (b"%PDF-", "pdf"),
        (b"{\\rtf", "rtf"),
        (b"AutoCAD Binary DXF", "dxf"),
        (b"\x89PNG\r\n\x1a\n", "png"),
        (b"\xff\xd8\xff", "jpeg"),
        (b"II*\0", "tiff"),
        (b"MM\0*", "tiff"),
        (b"GIF87a", "gif"),
        (b"GIF89a", "gif"),
    ):
        if head.startswith(signature):
            return fmt
    if head[:4] == b"RIFF" and head[8:12] == b"WEBP":
        return "webp"
    if head[4:8] == b"ftyp":
        if head[8:12] in (b"avif", b"avis"):
            return "avif"
        if head[8:12] in (b"heic", b"heix"):
            return "heic"
    if re.match(rb"AC(?:10[0-9]{2}|[12]\.\d\d)\0", head):
        return "dwg"
    if head.startswith(_COMPOUND) and ext not in ("xls", "doc", "ppt", "pps"):
        found = {
            fmt
            for fmt, stream in (("xls", "Workbook"), ("doc", "WordDocument"), ("ppt", "PowerPoint Document"))
            if (stream + "\0").encode("utf-16le") in data
        }
        if len(found) == 1:
            return next(iter(found))
    if head.startswith(b"PK\x03\x04"):
        # Bound central-directory inspection before opening a possible Office package.
        end = data.rfind(b"PK\x05\x06", max(0, len(data) - 65557))
        if (
            end < 0
            or int.from_bytes(data[end + 10 : end + 12], "little") > 4096
            or int.from_bytes(data[end + 12 : end + 16], "little") > 4 << 20
        ):
            return ext
        try:
            with zipfile.ZipFile(io.BytesIO(data)) as z:
                names = set(z.namelist())
                if "word/document.xml" in names:
                    return "docx"
                if "ppt/presentation.xml" in names:
                    return "pptx"
                if "xl/workbook.xml" in names:
                    return "xlsm" if ext == "xlsm" or "xl/vbaProject.bin" in names else "xlsx"
                if "mimetype" in names and z.getinfo("mimetype").file_size <= 128:
                    with z.open("mimetype") as stream:
                        mime = stream.read(129)
                    return {
                        b"application/vnd.oasis.opendocument.text": "odt",
                        b"application/vnd.oasis.opendocument.presentation": "odp",
                        b"application/vnd.oasis.opendocument.spreadsheet": "ods",
                    }.get(mime, ext)
        except (OSError, zipfile.BadZipFile, RuntimeError):
            return ext
    if not ext and data and b"\0" not in head:
        try:
            data.decode("utf-8-sig")
        except UnicodeDecodeError:
            return ext
        if head.lstrip().startswith(b"<?xml"):
            return "xml"
        if head.lstrip().lower().startswith((b"<!doctype html", b"<html")):
            return "html"
        if head.lstrip().startswith((b"{", b"[")):
            return "json"
        if all(v >= 32 or v in (9, 10, 13) for v in head):
            return "txt"
    return ext


def _graph(doc, data, name, ocr):
    meta = doc.metadata
    fmt = meta["format"]
    graph = DocumentGraph(name.name, meta["sha256"])
    if fmt in ("xlsx", "xlsm"):
        _sheets(graph, io.BytesIO(data), True, "tables", native=doc)
        if not any(b.kind == "row" for b in graph.blocks) and doc.tables:
            graph = DocumentGraph(name.name, meta["sha256"])
            _sheets(graph, io.BytesIO(data), True, "physical", native=doc)
    elif fmt == "pptx" and ocr is None:
        _slides(graph, io.BytesIO(data), None, False)
    elif fmt in ("docx", "pdf"):
        _pages(graph, name, ocr, doc)
    else:
        _native_graph(graph, name, ocr, doc)
    return graph


def _packets(doc, graph, size):
    # Coordinate maps, CAD vertex lists and fully cited formulas can be much
    # larger than their index passage. Keep the serialized evidence bounded
    # independently so metadata cannot force the text to use the whole budget.
    source = AgentDocument(doc, graph)

    def cost(s):
        # UTF-8 byte count is an upper bound on byte-pair tokens. Avoid encoding
        # short values when even the smallest prefix allowance can hold them.
        size_bytes = len(s) if s.isascii() else len(s.encode())
        if size_bytes <= size // 4:
            return size_bytes
        return count_tokens(s)

    cost._byte_bound = True
    return [
        p
        for p in source.chunks(
            max_size=max(4096, size * 8), max_text_size=size, measure=cost, graph_aided=True
        )
        if p["text"].strip()
    ]


def _one(name, data, size, ocr):
    path = Path(name)
    ext = path.suffix[1:].lower()
    fmt = _format(data, ext)
    if not fmt:
        return IngestedDocument(name, "unsupported", warnings=["Unrecognized file type"])
    corrected = fmt != ext and (ext, fmt) not in {
        ("jpg", "jpeg"),
        ("dxfb", "dxf"),
        ("tif", "tiff"),
        ("heif", "heic"),
    }
    reader_name = path if not corrected else path.with_suffix("." + fmt)
    notices = [f"Using {fmt} from the content signature"] if corrected else []
    options = {
        "include_table_cells": True,
        "include_formulas": True,
        "include_workflows": fmt in ("xlsx", "xlsm"),
        "image_references": fmt == "pdf",
        "ocr": ocr,
    }
    # The native reader handles UTF-8 and BOMs directly. Do not silently substitute
    # invalid Unicode or send failed inputs to a remote detector.
    if fmt in _TEXT and not data.startswith((b"\xff\xfe", b"\xfe\xff")):
        try:
            data.decode("utf8")
        except UnicodeDecodeError:
            try:
                import chardet
            except ImportError:
                pass
            else:
                guess = chardet.detect(data[:131072])
                if guess.get("encoding") and (guess.get("confidence") or 0) >= 0.8:
                    options["encoding"] = guess["encoding"]
                    notices.append("Inferred text encoding " + guess["encoding"])
    doc = Loader(**options).load_bytes(reader_name.name, data)
    meta = doc.metadata
    result = IngestedDocument(
        name, "ok", meta["format"], meta["sha256"], warnings=notices + list(doc.warnings)
    )
    if meta["format"] in _IMAGES and not any(b["kind"] == "ocr" for b in doc.blocks):
        result.status = "needs_ocr"
        result.warnings.append("No usable image transcription.")
        return result
    try:
        graph = _graph(doc, data, reader_name, ocr)
        graph.filename = path.name
        result.chunks = _packets(doc, graph, size)
        result.warnings.extend(graph.warnings)
    except (
        ValueError,
        KeyError,
        IndexError,
        AttributeError,
        OSError,
        ImportError,
        NotImplementedError,
        zipfile.BadZipFile,
    ) as exc:
        # Retry the already parsed native blocks without another OCR call.
        result.status = "partial"
        result.warnings.append("Layout unavailable, using native evidence: " + type(exc).__name__)
        graph = DocumentGraph(path.name, meta["sha256"])
        _native_graph(graph, reader_name, None, doc)
        result.chunks = _packets(doc, graph, size)
    if not result.chunks:
        result.status = (
            "needs_ocr"
            if meta["format"] == "pdf" and any("text layer" in w or "OCR" in w for w in result.warnings)
            else "empty"
        )
    elif (
        meta.get("incomplete")
        or meta.get("unread_pages")
        or result.warnings
        or any(
            p.get("limitations") or p.get("context_omitted") or "context_nodes" not in p
            for p in result.chunks
        )
    ):
        result.status = "partial"
        if not result.warnings:
            result.warnings.append("Review incomplete context or packet limitations.")
    result.warnings = list(dict.fromkeys(result.warnings))
    return result


def ingest(source: str | Path, *, chunk_size: int = 4096, ocr=None) -> Iterator[IngestedDocument]:
    """Yield a file outcome for one path, a directory, ZIP or TAR archive.

    chunk_size bounds the passage in ordinary o200k tokens. Metadata is separate.
    OCR is opt-in and attached to the same input for the whole run.
    """
    if type(chunk_size) is not int or chunk_size < 1:
        raise ValueError("chunk_size must be a positive integer")
    stream = None
    try:
        stream = Loader()._inputs(source)
        for name, data, error in stream:
            if error is not None:
                yield IngestedDocument(name, "failed", warnings=[error])
                continue
            try:
                result = _one(name, data, chunk_size, ocr)
            except UnsupportedFormatError as exc:
                result = IngestedDocument(name, "unsupported", warnings=[str(exc)])
            except LimitError as exc:
                result = IngestedDocument(name, "limit", warnings=[str(exc)])
            except (DocumentError, OSError, ValueError, KeyError, IndexError, zipfile.BadZipFile) as exc:
                result = IngestedDocument(name, "failed", warnings=[str(exc)])
            yield result
    except (DocumentError, OSError, ValueError) as exc:
        yield IngestedDocument(
            str(source), "limit" if isinstance(exc, LimitError) else "failed", warnings=[str(exc)]
        )
    finally:
        if stream is not None:
            stream.close()
