"""Source-backed text projections for indexing. No model, storage or query policy."""

from __future__ import annotations

import re
from collections.abc import Iterator
from typing import Literal, TypedDict

from ._native import count_tokens

LayerKind = Literal["content", "scope", "detail", "relation"]


class EmbeddingLayer(TypedDict):
    id: str
    kind: LayerKind
    text: str
    source_ids: list[str]


class LayeredRecord(TypedDict):
    schema: str
    path: str
    document_sha256: str
    chunk_id: str
    layers: list[EmbeddingLayer]
    packet: dict


class ChunkPacket(dict):
    """A normal chunk.v1 dictionary. Its vector projections are computed only on demand."""

    __slots__ = ("_limit",)

    def __init__(self, packet: dict, limit: int = 4096):
        super().__init__(packet)
        self._limit = limit

    @property
    def layers(self) -> list[EmbeddingLayer]:
        return embedding_layers(self)


def _unique(parts):
    return list(dict.fromkeys(p for p in parts if p))


def _fits(value, budget):
    return len(value.encode()) <= budget or count_tokens(value) <= budget


def _group(lines, prefix, budget):
    """Keep a row or line intact when possible. Repeat only the explicit scope and header."""
    from .layout import _split

    pending = ""
    for line in lines:
        if not line.strip():
            continue
        attempt = pending + "\n" + line if pending else prefix + line
        if _fits(attempt, budget):
            pending = attempt
            continue
        if pending:
            yield pending
            pending = ""
        if _fits(prefix + line, budget):
            pending = prefix + line
        else:
            yield from _split(line, prefix, budget, count_tokens)
    if pending:
        yield pending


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
        title = r.get("title", "")
        if title and len(title) <= 240:
            titles.append(title)
            ids.append(r.get("id"))
    if not titles:
        titles = [v for v in packet.get("context", ()) if isinstance(v, str) and len(v) <= 240]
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


def embedding_layers(packet: dict) -> list[EmbeddingLayer]:
    """Project a single packet, without looking up neighboring text or running a workflow."""
    primary = packet.get("index_text") or packet["text"]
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
    scope, parents = _scope(packet, refs)
    budget = min(256, getattr(packet, "_limit", 4096))
    layers: list[EmbeddingLayer] = []
    seen = set()
    counts = {}

    def add(kind: LayerKind, text, sources):
        key = " ".join(text.split())
        if not key or key in seen:
            return
        seen.add(key)
        counts[kind] = counts.get(kind, 0) + 1
        layers.append({"id": f"{kind}.{counts[kind]}", "kind": kind, "text": text, "source_ids": sources})

    add("content", primary, evidence)
    if budget < 8:
        return layers
    body = packet["text"]
    header, lines = _table(body)
    anchor = ""
    if packet.get("kind") == "row":
        data = packet.get("data", {})
        cells = data.get("cells", [])
        identity = data.get("identity") or next(iter(cells), None)
        if identity:
            anchor = identity["value"]
    elif packet.get("kind") == "record":
        data = packet.get("data")
        if isinstance(data, dict):
            keys = [k for k in data if isinstance(k, str) and len(k) < 80]
            anchor = " | ".join(keys[:16])
    elif header:
        anchor = header
    named = "\n".join(_unique([scope, anchor]))
    if named and _fits(named, budget):
        add("scope", named, _unique(parents + evidence) if anchor else parents or evidence)
    # Keep the original passage intact. Local details provide finer search keys
    # for a long body, while the caller still returns the same parent packet.
    if not _fits(body, budget) or (header and len(lines) > 1):
        prefix = ""
        for label in _unique([scope, header]):
            if _fits(prefix + label + "\n", budget // 2):
                prefix += label + "\n"
        if not header and prefix and body.startswith(prefix):
            lines = body[len(prefix) :].splitlines()
        if header and len(lines) <= 16:
            parts = (piece for line in lines for piece in _group([line], prefix, budget))
        else:
            parts = _group(lines, prefix, budget)
        for part in parts:
            add("detail", part, _unique(parents + evidence))
    elif anchor and packet.get("kind") == "row":
        # A compact value-only projection keeps repeated schema labels from
        # dominating nearest-neighbor search on short tabular records.
        values = [c["value"] for c in cells if c.get("value")]
        compact = " | ".join(_unique([scope, anchor, *values]))
        if _fits(compact, budget):
            add("detail", compact, _unique(parents + evidence))
    # Each relation is explicitly grounded in this already-filtered packet.
    # Do not infer targets from prose or reread an entire related sheet.
    line = ""
    src = []
    for value, identifier in _relations(refs):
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
