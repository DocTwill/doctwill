"""One bounded, local entry point for pre-indexing single documents and batches."""

from __future__ import annotations

import io
import json
import os
import re
import sys
from collections.abc import Iterable, Iterator, Mapping
from contextlib import closing
from dataclasses import dataclass, field
from functools import lru_cache
from pathlib import Path
from typing import Literal

from ._contents import listed, stretches
from ._convert import Source, _least, _limits, _parsed, _references, _workers
from ._index import passage
from ._native import (
    DocumentError,
    LimitError,
    Loader,
    UnsupportedFormatError,
    _DeckArchive,
    _json_left,
    _TokenCounter,
    _typed_scripts,
    count_tokens,
    route,
    token_ends,
)
from ._pictures import given
from ._row_units import separate_tables
from ._sheet_links import attach as attach_links
from ._slide_blocks import aside
from ._title import lead, title
from ._units import UNIT, place
from ._workflows import add_source, add_workflows
from .agent import AgentDocument, _fits
from .layers import ChunkPacket, LayeredRecord, layered_records
from .layout import DocumentGraph, _native_graph, _pages, _slides

Status = Literal["ok", "partial", "needs_ocr", "empty", "unsupported", "failed", "limit"]


@dataclass
class IngestedDocument:
    """One input’s status, packets, warnings and hidden counts.

    PDF navigation and form fields, visible Office picture names and external links are
    reported in `metadata` where their sources can be identified.
    Workbook links are in `metadata["links"]`, with the visible text, sheet, cell and address.
    A packet carries the matching `links` or, where space is short, zero-based `link_refs` into that list.
    If even the references cannot fit, `metadata["packet_link_refs"]` gives them by packet id.
    Use `packet.model_text` to include external destinations when there is room after the cell values.

    With OCR or recordings, `readings` holds what was read, refused or left out, and `reading` in the evidence of
    a packet counts in it from zero. `metadata` then has the counts of OCR and the tokens, or all that a recording
    adds.

    With `extract_images=True`, `images` holds the pictures as OCR would get them, each once: its `id`, the PNG
    file in base64 (`data`), the `places` that show it and the ids of the `passages` with its sign. Such a packet
    names them in `packet["images"]`.
    """

    path: str
    status: Status
    format: str | None = None
    sha256: str | None = None
    chunks: list[ChunkPacket] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)
    # Counts only. Keep them even for documents with no indexable passages.
    hidden_content: dict[str, int] = field(default_factory=dict)
    metadata: dict = field(default_factory=dict)
    readings: list[dict] = field(default_factory=list)
    images: list[dict] = field(default_factory=list)

    def layered_records(self) -> Iterator[LayeredRecord]:
        """Yield one JSON-ready group of embedding inputs and its unchanged evidence packet."""
        return layered_records(self.path, self.chunks)

    def records(self) -> Iterator[tuple[str, ChunkPacket]]:
        """Yield the index projection and the corresponding complete evidence packet."""
        for packet in self.chunks:
            yield passage(packet), packet


_ordinary = count_tokens

# What OCR says of a whole document.
_OCR = ("ocr", "token_usage", "token_usage_cached")


def _told(meta):
    """Retain reading diagnostics, including the inventory of omitted files."""
    if "video" in meta:
        return meta
    result = {key: meta[key] for key in _OCR if key in meta} if "ocr" in meta else {}
    result.update(_references(meta))
    if meta.get("embedded_packages_omitted"):
        for key in ("embedded_packages_omitted", "embedded_package_count", "embedded_package_types"):
            if key in meta:
                result[key] = meta[key]
    return result


def _incomplete(warnings):
    # A separate embedded file is outside the scope of an ordinary read.
    # Reporting it does not make the visible text of the parent incomplete.
    return any(not note.startswith("Embedded files were not read separately (") for note in warnings)


def _broken_zip():
    """The error of a broken ZIP archive. Few files need its module, which takes long to load."""
    from zipfile import BadZipFile

    return BadZipFile


# A list cut short ("and 3 more") names too few slides to tell.
_NOTES_ONLY = re.compile(
    r"No text in slides? (\d+(?:-\d+)?(?:, \d+(?:-\d+)?)*): only speaker notes, which are not included\."
)


def _spoken(warning, noted):
    """True for the reader's warning about slides that show only speaker notes, when the passages give the notes
    of every slide that it names."""
    found = _NOTES_ONLY.fullmatch(warning)
    if found is None:
        return False
    for span in found[1].split(", "):
        first, _, last = span.partition("-")
        if not all(n in noted for n in range(int(first), int(last or first) + 1)):
            return False
    return True


class _Name:
    """The name of a document without its folders, and its ending, as Path gives them."""

    __slots__ = ("name", "suffix")

    def __init__(self, name):
        if os.sep != "/" or "/" in name or name[:1] in ("", "."):
            path = Path(name)
            self.name, self.suffix = path.name, path.suffix
        else:
            # Most names. They need no Path to take them apart.
            dot = name.rfind(".")
            self.name, self.suffix = name, name[dot:] if 0 < dot < len(name) - 1 else ""


def _graph(doc, data, name, ocr, notes=(), meta=None):
    # The passages give the speaker notes of each shown slide: what the speaker says there is part of what the
    # deck tells, as the notes of cells are part of what a workbook tells. The native reader gives them beside
    # its document.
    meta = doc.metadata if meta is None else meta
    fmt = meta["format"]
    graph = DocumentGraph(name.name, meta["sha256"])
    if fmt == "pptx" and ocr is None:
        deck = data if isinstance(data, _DeckArchive) else io.BytesIO(data)
        _slides(graph, deck, None, True, native=doc, notes=notes, meta=meta)
    elif fmt in ("docx", "pdf"):
        _pages(graph, name, ocr, doc, meta)
    else:
        _native_graph(graph, name, ocr, doc, notes, meta)
    return graph


class _Tokens:
    """Tokens of text counted line by line, plus one per line break: never fewer than the exact count, and
    each distinct line is counted once. A text that extends the one measured last by a line break and more
    lines adds only the tokens of those lines, so measuring a passage as it grows line by line stays cheap.

    One measure belongs to one document: it keeps that document's lines while its passages are cut, and goes
    with them, so no text of a document stays in memory after the read. At most 65,536 lines are kept, a bound
    on memory; a line that fell out is counted again."""

    def __init__(self):
        self.last = ("", 0)
        if count_tokens is _ordinary:
            self.count = _TokenCounter()
            self.lines = self.count.lines
            return
        self.count = count_tokens
        line = lru_cache(maxsize=1 << 16)(count_tokens)

        def lines(text):
            parts = text.split("\n")
            return sum(line(part) for part in parts if part) + len(parts) - 1

        self.lines = lines

    def __call__(self, text):
        if "\n" not in text:
            return self.count(text)
        known, value = self.last
        if text == known:
            return value
        at = len(known)
        if known and text[at : at + 1] == "\n" and text.startswith(known):
            value += 1 + self.lines(text[at + 1 :])
        else:
            value = self.lines(text)
        self.last = (text, value)
        return value


def _timed(doc, graph, meta):
    """Each timed statement stays an independent citation, even when rendered across chunks."""
    rows = {item["reading"]: item for item in meta.get("media", ()) if item.get("statements")}
    if not rows:
        return
    positions = {key: iter(item["statements"]) for key, item in rows.items()}
    readings = doc.readings
    for block in graph.blocks:
        key = block.source.get("reading")
        if key not in rows:
            continue
        statement = next(positions[key])
        block.kind = readings[key]["object"]
        block.parent = None
        block.source.update(
            shape=rows[key]["shape"],
            model_generated=True,
            provider=readings[key]["provider"],
            model=readings[key]["model"],
            statement=statement["kind"],
            start_seconds=statement["start_seconds"],
            end_seconds=statement["end_seconds"],
        )


def _packets(doc, graph, size, kinds=None, meta=None):
    # Coordinate maps, CAD vertex lists and fully cited formulas can be much
    # larger than their index passage. Keep the serialized evidence bounded
    # independently so metadata cannot force the text to use the whole budget.
    # Each look at the metadata of a document makes new objects of all of it.
    meta = doc.metadata if meta is None else meta
    if "video" in meta:
        _timed(doc, graph, meta)
    source = AgentDocument(doc, graph, meta)
    tokens = _Tokens()

    def cost(s):
        # UTF-8 byte count is an upper bound on byte-pair tokens. Avoid encoding
        # short values when even the smallest prefix allowance can hold them.
        size_bytes = len(s) if s.isascii() else len(s.encode())
        if size_bytes <= size // 4:
            return size_bytes
        return tokens(s)

    cost._byte_bound = True
    cost._line_tokens = tokens.lines
    cost._counter = tokens.count if isinstance(tokens.count, _TokenCounter) else None
    # The names of the columns of a wide table have to fit in the search units that repeat them.
    cost._unit = UNIT
    cost.token_ends = token_ends
    # JSON records are counted line by line with the same measure, so that one keeps the document's lines.
    cost.lines = tokens
    # A document with formulas as LaTeX: no passage ends within one.
    cost.formulas = "math" in meta
    # The title takes the first line of an index text, so each passage leaves room for it.
    # A page heading belongs to one report page. Joining adjacent pages,
    # model entries or expressions would also give them a shared citation.
    powerbi = meta.get("format") in {"pbix", "pbit", "pbip", "pbir", "bim", "tmdl"}
    name = "" if powerbi else title(doc, graph, meta)
    room = tokens(name) + 1 if name else 0
    if room > size // 4:
        name, room = "", 0
    budget = _packet_budget(size)
    links = meta.get("links") if meta["format"] in ("xls", "ods") else None
    columns = {} if links else None
    packets = [
        p
        for p in source.chunks(
            max_size=budget,
            max_text_size=size - room,
            measure=cost,
            graph_aided=True,
            pack_neighbors=not powerbi,
            _kinds=kinds,
            _sheet_columns=columns,
        )
        if p["text"].strip()
    ]
    # Each cited block gets its place in the passage, so that a unit can cite exactly its own blocks.
    texts = {source._ids[b.id]: b.line if "level" in b.attributes else b.text for b in graph.blocks if b.text}
    contents = {source._ids[key] for key in listed(graph.blocks)}
    for packet in packets:
        _finish(packet, name, texts, cost, size, budget, contents)
        # Index the table heading once. The citation and the packet shown
        # to readers still identify the table on every continuation.
        if powerbi and packet.get("kind") == "table" and packet.get("evidence"):
            ref = packet["evidence"][0]
            if ref.get("row", 0) > 2 and (index := packet.get("index_text")):
                packet["index_text"] = index.removeprefix(
                    _typed_scripts(f"Stored data · {ref.get('sheet')}\n")
                )
    separate_tables(packets)
    if overflow := attach_links(packets, links, budget, columns):
        meta["packet_link_refs"] = overflow
    return packets


def _packet_budget(size):
    # A valid chunk size can be close to the platform word limit. A
    # serialized packet cannot have more bytes than a Python bytes object.
    return min(sys.maxsize, max(4096, size * 8))


def _finish(packet, name, texts, measure, size, budget, contents=()):
    """Add the title, the places of the cited blocks and those of `contents`. Where the packet would exceed its
    budget, give up what is worth least first: the places, then the title in the index text, then the title itself."""
    before = packet.get("index_text")
    placed = place(packet, texts)
    lists = stretches(packet, contents, texts) if contents else []
    if lists:
        packet["contents"] = lists
    index = lead(packet, name, measure, size) if name else None
    if name:
        packet["document"]["title"] = name
    if index:
        packet["index_text"] = index
    left, packet._left = packet._left, None
    if not (placed or name or lists) or (left is not None and _roomy(packet, left, name, index)):
        return
    if _fits(packet, budget, measure):
        return
    if placed:
        for entry in packet["evidence"]:
            entry.pop("span", None)
        if _fits(packet, budget, measure):
            return
    if lists:
        del packet["contents"]
        if _fits(packet, budget, measure):
            return
    if index:
        if before is None:
            del packet["index_text"]
        else:
            packet["index_text"] = before
        if _fits(packet, budget, measure):
            return
    if name:
        del packet["document"]["title"]


def _roomy(packet, left, name, index):
    """Whether what a packet gets at the end certainly fits into what it left of its budget: the title, the index text
    that shows it, and the places."""
    # `,"span":[12345,12345]`, and `,"contents":[[12345,12345]]`
    left -= (12 + 2 * len(str(len(packet["text"])))) * (
        len(packet["evidence"]) + len(packet.get("contents", ())) + 1
    )
    return left > 0 and _json_left({"title": name, "index_text": index or ""}, left) is not None


def _renamed(value, key=None):
    """The identifiers of the layout graph, apart from those that the native reader gives."""
    if isinstance(value, dict):
        return {k: _renamed(v, k) for k, v in value.items()}
    if isinstance(value, list):
        return [_renamed(v, key) for v in value]
    # A procedure names itself by its id and those that it calls by a list of targets.
    if key in ("id", "targets") and isinstance(value, str) and value.startswith("g"):
        return "p" + value[1:]
    return value


def _linked(doc, name, size, count, meta):
    """Passages of macros and controls. The native reader writes those of all that stands on the sheets."""
    flows = meta.get("workflows")
    if not flows or not (flows["procedures"] or flows["controls"] or flows.get("declarations")):
        return []
    graph = DocumentGraph(name.name, meta["sha256"])
    sheet_names = list(meta.get("sheet_names") or ())
    if not sheet_names:
        sheet_names = list(
            dict.fromkeys(
                s for b in doc.blocks if isinstance(b.get("source"), dict) and (s := b["source"].get("sheet"))
            )
        )
    sheets = {sheet: graph.add("sheet", sheet, {"sheet": sheet}) for sheet in sheet_names}
    add_workflows(graph, flows)
    add_source(graph, flows, size, count_tokens)
    for block in graph.blocks:
        if block.kind != "procedure":
            continue
        # The cells that a macro works on, each place once. Their values stand in the passages of rows.
        places = (
            (
                ref["access"] if ref["access"] in ("read", "write") else "reference",
                ref["sheet"],
                ref["address"],
            )
            for ref in block.attributes["references"]
        )
        for kind, sheet, cells in dict.fromkeys(places):
            if sheet in sheets:
                graph.link(
                    block.id,
                    kind,
                    sheets[sheet],
                    cell=None,
                    reference=f"{sheet}!{cells}",
                    sheet=sheet,
                    range=cells,
                )
    packets = _packets(doc, graph, size, frozenset({"procedure", "control", "code"}), meta)
    # The graph budgets compact JSON. Standard serializers add spaces.
    # Keep the full procedure and citations before optional linked context.
    budget = _packet_budget(size)
    counter = _TokenCounter() if count_tokens is _ordinary else None
    for packet in packets:
        linked = packet.get("context_nodes", [])
        if not linked:
            continue
        # Each comma or colon in compact JSON adds at most one space in the
        # standard form. If even twice the compact bytes fit, skip encoding.
        if _json_left(packet, budget // 2) is not None:
            continue
        text = json.dumps(packet, ensure_ascii=False)
        fits = len(text.encode()) <= budget
        if not fits:
            fits = counter.fits(text, budget) if counter else count_tokens(text) <= budget
        if not fits:
            packet["limitations"].append("Some linked context is omitted to fit the packet.")
            packet["context_omitted"] = packet.get("context_omitted", 0) + len(linked)
            packet["context_nodes"] = []
    return [
        ChunkPacket({**_renamed(packet), "id": f"c{i}"}, size) for i, packet in enumerate(packets, count + 1)
    ]


def _named(exc):
    """The class of an exception, with its module unless it is built in: zlib.error, OverflowError."""
    kind = type(exc)
    return kind.__qualname__ if kind.__module__ == "builtins" else f"{kind.__module__}.{kind.__qualname__}"


def _workbook(name, reader_name, size, notices, doc, packets, lost):
    """Passages of a workbook. The native reader writes those of the sheets and says what is missing."""
    meta = doc.metadata
    chunks = [ChunkPacket(packet, size, units) for packet, units in packets]
    try:
        chunks += _linked(doc, reader_name, size, len(chunks), meta)
    except Exception as exc:  # noqa: BLE001 - a damaged part costs its own passages, not the file
        lost.append("Macros are missing from the passages: " + _named(exc))
    title = _Name(name).name
    for chunk in chunks:
        chunk["document"]["name"] = title
    if overflow := attach_links(chunks, meta.get("links"), _packet_budget(size)):
        meta["packet_link_refs"] = overflow
    return IngestedDocument(
        name,
        "partial"
        if _incomplete(lost) or "video" in meta and meta.get("incomplete")
        else "ok"
        if chunks
        else "empty",
        meta["format"],
        meta["sha256"],
        chunks,
        list(dict.fromkeys([*notices, *lost, *doc.warnings])),
        hidden_content=meta.get("hidden_content", {}),
        metadata=_told(meta),
        readings=doc.readings,
        images=given(doc, chunks),
    )


def _one(
    name,
    data,
    size,
    ocr,
    video=None,
    max_video_seconds=None,
    max_video_calls=32,
    include_macro_source=False,
    limits=None,
    extract_images=False,
    readings=None,
    math="text",
):
    path = Path(name)
    # The content decides the format, the name only helps: the same routing as load().
    fmt, notice = route(path.name, data)
    keep = notice is None and path.suffix
    reader_name = path if keep else Path(path.parent, f"{path.stem or 'document'}.{fmt}")
    notices = [notice] if notice else []
    options = {
        "math": math,
        "include_table_cells": fmt != "pbix",
        "include_formulas": True,
        "image_references": fmt == "pdf" and not extract_images,
        "extract_images": extract_images,
        "readings": readings,
        "ocr": ocr,
        "video": video,
        "max_video_seconds": max_video_seconds,
        "max_video_calls": max_video_calls,
        **(limits or {}),
    }
    # The native reader finds the text encoding the way load() does and says what it inferred.
    if fmt in ("xlsx", "xlsm", "slk", "dif", "gnumeric"):
        loader = Loader(
            include_formulas=True,
            include_workflows=True,
            ocr=ocr,
            video=video,
            max_video_seconds=max_video_seconds,
            max_video_calls=max_video_calls,
            include_macro_source=include_macro_source,
            extract_images=extract_images,
            readings=readings,
            **(limits or {}),
        )
        doc, packets, lost = loader._workbook(reader_name.name, data, size)
        return _workbook(name, reader_name, size, notices, doc, packets, lost)
    if fmt == "xls":
        options["include_workflows"] = True
        options["include_macro_source"] = include_macro_source
    if fmt in ("pptx", "ppt", "pps", "xls", "ods"):
        # Read so, the links on the cells of a worksheet give their words alone.
        doc, notes = Loader(**options)._noted(reader_name.name, data, passages=True)
    else:
        doc, notes = Loader(**options).load_bytes(reader_name.name, data), []
    return _ingested(name, reader_name, doc, data, None, size, ocr, notices, notes)


def _ingested(name, reader_name, doc, data, book, size, ocr, notices, notes=()):
    if book is not None:
        return _workbook(name, reader_name, size, notices, doc, *book)
    path = _Name(name)
    meta = doc.metadata
    result = IngestedDocument(
        name,
        "ok",
        meta["format"],
        meta["sha256"],
        warnings=notices + list(doc.warnings),
        hidden_content=meta.get("hidden_content", {}),
        metadata=_told(meta),
        readings=doc.readings,
    )
    if doc._is_picture() and not any(b.get("reading") is not None for b in doc.blocks):
        result.status = "needs_ocr"
        result.warnings.append("No usable image transcription.")
        result.images = given(doc, ())
        return result
    linked = []
    try:
        graph = _graph(doc, data, reader_name, ocr, notes, meta)
        graph.filename = path.name
        result.chunks = _packets(doc, graph, size, meta=meta)
        if meta.get("format") == "xls":
            try:
                # Like XLSX, a formula can abbreviate an input whose complete value is
                # in the rows. Its packet records that limit. Missing expressions or
                # calculation groups still make the whole document partial.
                packets, lost = doc._xls_formulas(size, len(graph.blocks))
                for i, (packet, units) in enumerate(packets, len(result.chunks) + 1):
                    packet["id"] = f"c{i}"
                    packet["document"]["name"] = path.name
                    linked.append(ChunkPacket(packet, size, units))
                result.warnings.extend(lost)
            except Exception as exc:  # noqa: BLE001 - the visible rows and macros are still useful
                result.warnings.append("XLS formula passages are missing: " + _named(exc))
        if meta.get("format") == "xls" and "workflows" in meta:
            macros = _linked(doc, reader_name, size, len(result.chunks) + len(linked), meta)
            linked.extend(macros)
            for chunk in macros:
                chunk["document"]["name"] = path.name
        result.warnings.extend(graph.warnings)
        if noted := {b.source["slide"] for b in graph.blocks if b.kind == "notes"}:
            # A slide that shows only its speaker notes has text in the passages. hidden_content still counts the
            # notes, which the text of the document leaves out.
            result.warnings = [w for w in result.warnings if not _spoken(w, noted)]
    except Exception as exc:  # noqa: BLE001 - any failure of the layout step keeps the native evidence
        # Retry the already parsed native blocks without another OCR call.
        result.status = "partial"
        result.warnings.append("Layout unavailable, using native evidence: " + _named(exc))
        try:
            graph = DocumentGraph(path.name, meta["sha256"])
            _native_graph(graph, reader_name, None, doc, notes)
            result.chunks = _packets(doc, graph, size)
        except Exception:  # noqa: BLE001 - what one part of a file upsets does not cost the words of the others
            graph, away = DocumentGraph(path.name, meta["sha256"]), aside(meta)
            for index, _, _, source, text in doc._compat_blocks(plain=True):
                if index not in away:
                    graph.add("text", text, source)
            result.chunks = _packets(doc, graph, size)
    if overflow := meta.get("packet_link_refs"):
        result.metadata["packet_link_refs"] = overflow
    if not result.chunks and not linked and not meta.get("incomplete_svg"):
        result.status = "needs_ocr" if any("OCR" in w for w in result.warnings) else "empty"
    elif (
        meta.get("incomplete")
        or meta.get("unread_pages")
        or _incomplete(result.warnings)
        or any(
            p.get("limitations") or p.get("context_omitted") or "context_nodes" not in p
            for p in result.chunks
        )
    ):
        result.status = "partial"
        if not result.warnings:
            result.warnings.append("Review incomplete context or packet limitations.")
    result.images = given(doc, result.chunks, graph)
    if linked:
        result.chunks.extend(linked)
    if result.chunks and (unread := doc._unread_pictures()):
        # The text of `load()` has a sign at the place of each. It is no word to search for, and a file with
        # pictures is read as far as it goes: the status stays.
        result.warnings.append(unread)
    result.warnings = list(dict.fromkeys(result.warnings))
    return result


def ingest(
    source: Source | Iterable[Source],
    *,
    chunk_size: int = 4096,
    ocr=None,
    video=None,
    max_video_seconds: float | None = None,
    max_video_calls: int = 32,
    workers: int | None = None,
    max_batch_bytes: int | None = None,
    include_macro_source: bool = False,
    extract_images: bool = False,
    readings: dict[str, str | dict] | None = None,
    math: Literal["text", "latex"] = "text",
    limits: Mapping[str, int] | None = None,
) -> Iterator[IngestedDocument]:
    """Yield one IngestedDocument per input, in order.

    Supply a local path, bytes, binary stream, directory, ZIP, TAR, compressed
    TAR or iterable of individual inputs. chunk_size bounds passage text in
    ordinary o200k tokens (minimum 4, default 4096). Metadata is separate.
    Use packet.units for search or records() for one index text per packet.

    include_macro_source adds the VBA source of macro workbooks with its line
    numbers, behind the description of each macro. Source code can hold
    passwords, server names and paths, so it is off by default.

    math="latex" writes the formulas of a PDF as LaTeX between dollar signs
    where the reader is sure of them. By default they are the text of the page.

    OCR and video readings are off by default. The optional recording limits
    are per document (600 seconds, 32 calls). Collections use 1 to 64 workers,
    normally four or one for a supplied recognizer object or video callback.
    max_batch_bytes controls read-ahead (default 256 MiB). Check each
    result’s status and warnings.

    limits changes reading limits by the names that Loader gives them, for
    example limits={"max_blocks": 3_000_000}. Larger ones take more memory.

    extract_images gives the pictures of each document in `images`, as OCR
    would get them, for a reader of your own. The passages then have a sign
    such as ![a pump](img-3f9c2a81b04d.png) where a picture stands.

    readings gives back what you have read in these pictures, as a string or a
    dictionary with `text` for each id. The text stands where its picture does,
    like that of OCR. One dictionary can serve many documents.
    """
    chunk_size = _least(chunk_size, "chunk_size")
    workers = _workers(ocr, workers, video)
    limits = _limits(limits)
    try:
        stream = _parsed(
            source,
            Loader(
                ocr=ocr,
                video=video,
                max_video_seconds=max_video_seconds,
                max_video_calls=max_video_calls,
                include_macro_source=include_macro_source,
                extract_images=extract_images,
                readings=readings,
                math=math,
                **limits,
            ),
            workers,
            max_batch_bytes,
            chunk_size,
            False,
        )
    except (DocumentError, OSError) as exc:
        yield IngestedDocument(
            str(source), "limit" if isinstance(exc, LimitError) else "failed", warnings=[str(exc)]
        )
        return
    try:
        with closing(stream):
            for name, parsed, error in stream:
                try:
                    if error is not None:
                        raise error
                    reader, notice, doc, data, book, notes = parsed
                    notices = [notice] if notice else []
                    result = _ingested(name, _Name(reader), doc, data, book, chunk_size, ocr, notices, notes)
                except UnsupportedFormatError as exc:
                    result = IngestedDocument(name, "unsupported", warnings=[str(exc)])
                except LimitError as exc:
                    result = IngestedDocument(name, "limit", warnings=[str(exc)])
                except (DocumentError, OSError, ValueError, KeyError, IndexError, _broken_zip()) as exc:
                    result = IngestedDocument(name, "failed", warnings=[str(exc)])
                except Exception as exc:  # noqa: BLE001 - one file never ends the run
                    result = IngestedDocument(name, "failed", warnings=[f"{_named(exc)}: {exc}"])
                yield result
    except (DocumentError, OSError, ValueError) as exc:
        yield IngestedDocument(
            str(source), "limit" if isinstance(exc, LimitError) else "failed", warnings=[str(exc)]
        )
