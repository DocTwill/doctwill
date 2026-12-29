"""Source-backed text projections for indexing. No model, storage or query policy."""

from __future__ import annotations

import re
from bisect import bisect_left, bisect_right
from collections.abc import Iterator
from itertools import accumulate
from typing import Literal, TypedDict

from ._index import passage, pictured, projections, shared, signs, table, unlinked
from ._native import _typed_scripts, _typed_signs, count_tokens
from ._units import UNIT, counter, heads, told, units, widen

LayerKind = Literal["content", "scope", "detail", "relation"]


class _Place(TypedDict, total=False):
    # [start, end) of the stretch of packet["text"] that a content or detail layer stands for.
    span: list[int]
    # Only in ChunkPacket.units: what a hit gives a reader, the names that its stretch needs and lacks, then the
    # stretch, which starts at excerpt[lead:]: the unit's own, widened with the lines around it in the packet.
    excerpt: str
    lead: int
    # [start, end) of packet["text"] that excerpt[lead:] is. It holds `span`.
    excerpt_span: list[int]
    # The blocks that excerpt_span touches, in passage order: they hold every line of the stretch that `source_ids`
    # do not. All blocks of the packet where their places are not known. It holds `source_ids`.
    excerpt_source_ids: list[str]
    # Only where it is true: the stretch is a table of contents, a list of figures or tables or an index.
    contents: bool


class EmbeddingLayer(_Place):
    """An index view with an ID, kind, text and citations local to its packet."""

    id: str
    kind: LayerKind
    text: str
    source_ids: list[str]


class LayeredRecord(TypedDict):
    """The path, document digest, chunk ID, layers and corresponding evidence packet."""

    schema: str
    path: str
    document_sha256: str
    chunk_id: str
    layers: list[EmbeddingLayer]
    packet: dict


class ChunkPacket(dict):
    """A doctwill.chunk.v1 dictionary. Its layers and search units are computed on demand."""

    __slots__ = ("_headings", "_left", "_lettering", "_limit", "_tall", "_titled", "_units")

    def __init__(
        self,
        packet: dict,
        limit: int = 4096,
        units: list[tuple] | None = None,
        titled: bool = False,
        headings: set[str] | None = None,
        tall: bool = False,
    ):
        super().__init__(packet)
        self._limit = limit
        # Whether its table has titles: cells as wide as the table.
        self._titled = titled
        # Whether cells of its table reach down over several rows.
        self._tall = tall
        # The heading lines of its document that start with the signs of their level.
        self._headings = signs(packet) if headings is None else headings
        # Text, start, end and citations of the search units, where the native reader has cut them.
        self._units = units
        # Each line of a drawing's lettering and its index form, where the drawing writes in capitals.
        self._lettering = None
        # While the packet is made: how many bytes of its budget its JSON leaves at least, where that is known.
        self._left = None

    @property
    def model_text(self) -> str:
        """The cited text followed by external worksheet destinations that fit.

        Search units and their offsets always refer to the unchanged text.
        Every linked cell remains in the structured evidence even if no
        destination fits in the remaining token budget.
        """
        from ._sheet_links import model_text

        return model_text(self, self._limit)

    @property
    def layers(self) -> list[EmbeddingLayer]:
        """Return the available content, scope, detail and relation views."""
        return embedding_layers(self)

    @property
    def units(self) -> list[EmbeddingLayer]:
        """Return detail units when present, otherwise the content layer.

        Each span gives zero-based character offsets in the packet text, with
        the end excluded. Use source_ids for the unit and excerpt_source_ids
        for the wider excerpt. Its first lead characters supply missing context.
        The remainder equals the packet slice selected by excerpt_span.
        """
        layers = _layers(self, True)
        units = [x for x in layers if x["kind"] == "detail" and "span" in x]
        return units or [x for x in layers if x["kind"] == "content"]


def _unique(parts):
    return list(dict.fromkeys(p for p in parts if p))


def _fits(value, budget):
    return len(value.encode()) <= budget or count_tokens(value) <= budget


def _scope(packet, refs):
    # Pure coordinates and generated filenames make poor subject labels.
    titles = []
    ids = []
    for r in refs:
        if r.get("kind") not in {"heading", "sheet", "grid"} or r.get("signal") in {
            "grid",
            "source",
            "prominent",
        }:
            continue
        title = unlinked(r.get("title", ""))
        if title and len(title) <= 240:
            titles.append(title)
            ids.append(r.get("id"))
    if not titles:
        titles = [unlinked(v) for v in packet.get("context", ()) if isinstance(v, str)]
        titles = [v for v in titles if len(v) <= 240]
    source = next(iter(packet.get("evidence", ())), {})
    if source.get("layout"):
        titles.extend(source.get(k) for k in ("layout", "layer", "block"))
    elif source.get("sheet") and source["sheet"] not in titles:
        titles.insert(0, source["sheet"])
    return " › ".join(_unique(titles)), _unique(ids)


def _table(text):
    lines = text.splitlines()
    for i, line in enumerate(lines[1:5], 1):
        if "|" in line and "-" in line and re.fullmatch(r"[|:\s-]+", line):
            return lines[i - 1], lines[i + 1 :]
    return "", lines


def _relations(refs):
    for ref in refs:
        kind = ref.get("signal")
        if kind not in {
            "xref",
            "lookup",
            "depends_on",
            "row_label",
            "plots",
            "invokes",
            "calls",
            "read",
            "write",
            "reference",
            "caption",
            "continues",
            "inside",
        }:
            continue
        subject = ref.get("mention") or ref.get("cell")
        target = ref.get("title")
        if not target:
            continue
        text = f"{subject} → {target}" if subject else target
        if ref.get("value") is not None:
            field = ref.get("field")
            text += f" | {field}: {ref['value']}" if field else f" = {ref['value']}"
        yield text, ref.get("id")


def _lists(text, span, lists, others):
    """Whether a stretch is one of the lists, with nothing but headings above it. `others` are the places of all other
    texts."""
    start, end = span[0], span[0] + len(text[slice(*span)].rstrip())
    return any(a < end <= b and not any(x < a and start < y for x, y in others) for a, b in lists)


def embedding_layers(packet: dict) -> list[EmbeddingLayer]:
    """Project a single packet, without looking up neighboring text or running a workflow."""
    return _layers(packet if isinstance(packet, ChunkPacket) else ChunkPacket(packet), False)


def _layers(packet: dict, excerpts: bool) -> list[EmbeddingLayer]:
    """The layers of a packet; with `excerpts`, its content and detail layers carry what a hit gives."""
    primary = passage(packet)
    if not primary.strip():
        return []
    # Native spans and contextual passages use block IDs, not graph IDs.
    if "evidence" not in packet and ("block_ids" in packet or "block_index" in packet):
        locations = packet.get("sources") or [packet.get("source", {})]
        keys = packet.get("block_ids") or [f"b{packet['block_index'] + 1}"]
        packet = {
            **packet,
            "context": packet.get("headings") or [packet.get("heading")],
            "evidence": [{**loc, "id": key} for loc, key in zip(locations, keys, strict=True)],
        }
    refs = packet.get("context_nodes") or []
    evidence = _unique(e.get("id") for e in packet.get("evidence", ()))
    budget = min(256, getattr(packet, "_limit", 4096))
    layers: list[EmbeddingLayer] = []
    seen: dict[str, set] = {}
    counts = {}
    # One count of tokens for the units of the passage and for the excerpts that widen them: the lines beside a unit
    # were counted when its text was cut.
    measure = counter(getattr(packet, "_headings", ()))
    # Where the cited blocks stand in the passage, in passage order, where ingest() could place them all. They
    # neither overlap nor go back (_units.place), but a caption can stand within the place of its table.
    placed = [(e["span"], e["id"]) for e in packet.get("evidence", ()) if "span" in e and e.get("id")]
    starts = [a for (a, _), _ in placed]
    ends = list(accumulate((b for (_, b), _ in placed), max))

    def touched(start, end, sources):
        """The blocks that [start, end) of the passage touches, with `sources`, in passage order: as a unit cites the
        blocks of its own span, its excerpt cites those of its stretch. All blocks where their places are not
        known."""
        if not placed:
            return _unique(evidence + sources)
        near = {
            key for (_, b), key in placed[bisect_right(ends, start) : bisect_left(starts, end)] if b > start
        }
        return _unique([key for key in evidence if key in near or key in sources] + sources)

    def add(kind: LayerKind, text, sources, span=None, names="", key=None, repeated=False):
        if key is None:
            text = pictured(text, packet)
            key = " ".join(text.split())
        # A unit is dropped only for another one that gives the same words too: a search may embed the units alone, and
        # they must cover the passage even where the scope layer repeats one of them, as the column names of a table
        # do. The search text of two sums can leave out all that tells them apart.
        before = seen.setdefault(key, set())
        # Only repeated index words need a second comparison of source
        # spans. Most cells have long, unique labels and values.
        same = (
            tuple(f"{names}\n{packet['text'][slice(*span)]}".split())
            if kind == "detail" and (before or repeated)
            else ()
        )
        if not key or (same in before if kind == "detail" else before):
            return
        before |= {kind, same}
        counts[kind] = counts.get(kind, 0) + 1
        layer = {"id": f"{kind}.{counts[kind]}", "kind": kind, "text": text, "source_ids": sources}
        if span is not None:
            layer["span"] = span
            if excerpts:
                of = {"tall": getattr(packet, "_tall", False), "sheet": packet.get("kind") == "row"}
                start, end, names = widen(packet["text"], span[0], span[1], names, measure=measure, **of)
                for figure in packet.get("figures") or ():
                    # The last lines of a figure say nothing without its title.
                    if figure["span"][0] < start < figure["span"][1] <= span[0]:
                        start = min(figure["span"][1] + 1, span[0])
                stretch = packet["text"][start:end]
                layer["excerpt"] = f"{names}\n{stretch}" if names else stretch
                layer["lead"] = len(names) + 1 if names else 0
                layer["excerpt_span"] = [start, end]
                layer["excerpt_source_ids"] = touched(start, end, sources)
        layers.append(layer)

    primary_key = " ".join(primary.split())
    add("content", primary, evidence, [0, len(packet["text"])], key=primary_key)
    if budget < 8:
        return layers
    # The search units: those the native reader cut (packed worksheet rows), else the units of a long
    # passage. A passage that fits in one unit is searched by its content layer, and so is one of which a unit reads
    # like all of it, as that of the slide below the title of a deck can: the others have no word of their own.
    native = getattr(packet, "_units", None)
    pieces = heads(native, packet["text"]) if native is not None else units(packet, primary, UNIT, measure)
    slides = any(e.get("slide") is not None for e in packet.get("evidence", ()))
    pieces = told(packet["text"], pieces, measure, slides)
    keys = [" ".join(piece[0].split()) for piece in pieces]
    if (native is None and len(pieces) < 2) or primary_key in keys:
        pieces, keys = [], []
    # units() returns only details or content. Scope and relations are
    # separate layers, computed only when the caller asks for them.
    if not excerpts:
        scope, parents = _scope(packet, refs)
        scope = projections(packet)[0](scope)
        place = shared(packet)
        header, lines = _table(packet["text"][slice(*place)] if place else packet["text"])
        if header:
            header, _ = table(packet, header, lines)
        anchor = ""
        if packet.get("kind") == "row":
            data = packet.get("data", {})
            cells = data.get("cells", [])
            identity = data.get("identity") or next(iter(cells), None)
            if identity:
                anchor = _typed_signs(identity["value"])
        elif packet.get("kind") == "record":
            data = packet.get("data")
            if isinstance(data, dict):
                fields = [k for k in data if isinstance(k, str) and len(k) < 80]
                anchor = _typed_signs(" | ".join(fields[:16]))
        elif header:
            anchor = header
        named = "\n".join(_unique([scope, anchor]))
        if named and " ".join(named.split()) not in keys and _fits(named, budget):
            add("scope", named, _unique(parents + evidence) if anchor else parents or evidence)
    # Keep the original passage intact. The units of a long passage are finer search keys, each for the
    # stretch of the passage that it covers, while the caller still returns the same parent packet.
    own = set()
    repeated = set()
    for i, (text, start, end, cited, names) in enumerate(pieces):
        clean = pictured(text, packet)
        if clean is not text:
            keys[i] = " ".join(clean.split())
            pieces[i] = (clean, start, end, cited, names)
        if keys[i] in own:
            repeated.add(keys[i])
        own.add(keys[i])
    for (text, start, end, cited, names), key in zip(pieces, keys, strict=True):
        add("detail", text, cited, [start, end], names, key=key, repeated=key in repeated)
    if lists := packet.get("contents"):
        places = [entry["span"] for entry in packet.get("evidence", ()) if "span" in entry]
        others = [(x, y) for x, y in places if not any(a <= x and y <= b for a, b in lists)]
        for layer in layers[0 if len(pieces) < 2 else 1 :]:
            if "span" in layer and _lists(packet["text"], layer["span"], lists, others):
                layer["contents"] = True
    if excerpts:
        return layers
    # Each relation is explicitly grounded in this already-filtered packet.
    # Do not infer targets from prose or reread an entire related sheet.
    line = ""
    src = []
    for value, identifier in _relations(refs):
        value = _typed_scripts(value)
        if not _fits(value, budget):
            continue
        if line and not _fits(line + "\n" + value, budget):
            add("relation", line, _unique(evidence + src))
            line = ""
            src = []
        line = line + "\n" + value if line else value
        src.append(identifier)
    if line:
        add("relation", line, _unique(evidence + src))
    return layers


def layered_records(path: str, packets: list[ChunkPacket]) -> Iterator[LayeredRecord]:
    for packet in packets:
        yield {
            "schema": "doctwill.layers.v1",
            "path": path,
            "document_sha256": packet["document"]["sha256"],
            "chunk_id": packet["id"],
            "layers": packet.layers,
            "packet": packet,
        }
