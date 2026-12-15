"""Source-bound graph projection. No retrieval, inference, or network access."""

from __future__ import annotations

import re
from collections import Counter
from dataclasses import replace
from statistics import median

# A heading must be a source block, never a generated summary or a data cell.
_SCOPE = re.compile(
    r"^(?:(?:chapter|part|appendix|annex|book|volume)\s+(?:[A-Z]|\d+|[IVXLCDM]+)\b|第[零〇一二三四五六七八九十百千兩0-9]+[編章篇]|[壹貳參肆伍陸柒捌玖拾佰]+\s*、)",
    re.IGNORECASE,
)
_SUB = re.compile(
    r"^(?:(?:section|article|claim|note|item)\s+\d+[A-Za-z]?\b|§+\s*\d|第[零〇一二三四五六七八九十百千兩0-9]+[節條項]|[一二三四五六七八九十百]+\s*、)",
    re.IGNORECASE,
)
_NUM = re.compile(r"^(\d{1,3}(?:\.\d{1,3}){1,4})[.、]?\s+\S")
_MARKUP = re.compile(r"(?:\*\*|__|^#{1,6}\s+)")
_TEXT = {"normal", "text", "paragraph", "heading", "title", "section"}
_ANCHORS = {"heading", "sheet", "grid"}
_BOUND = {
    "row",
    "formula",
    "control",
    "procedure",
    "cad",
    "record",
    "code",
    "grid",
    "sheet",
    "notes",
    "header",
    "footer",
}


def _scope(b):
    s = b.source
    return s.get("sheet"), s.get("slide"), s.get("layout"), s.get("insert")


def _clean(text):
    return " ".join(_MARKUP.sub("", text).split())


def _height(b):
    box = b.source.get("bbox_pt")
    if box and len(box) == 4:
        return (box[3] - box[1]) / max(1, len(b.text.splitlines()))
    return 0


def _numbering(text):
    if _SCOPE.match(text):
        return 1
    if _SUB.match(text):
        return 2
    if m := _NUM.match(text):
        return min(6, 1 + m[1].count("."))
    return None


def _candidates(graph):
    """Detect source headings using text and geometry only."""
    heights = [
        _height(b) for b in graph.blocks if b.kind in _TEXT and len(b.text) > 45 and b.source.get("bbox_pt")
    ]
    body = median(heights) if heights else 0
    seen = Counter()
    out = []
    for i, b in enumerate(graph.blocks):
        if b.kind not in _TEXT or not b.text or b.source.get("sheet") or b.source.get("slide"):
            continue
        if b.attributes.get("numeric_field") or len(b.text) > 192:
            continue
        text = _clean(b.text)
        if not 2 <= len(text) <= 150 or not any(c.isalpha() for c in text):
            continue
        if "|" in text or re.search(r"\.{3,}|…{2,}|(?:\d[,\d]*\s+){3}", text):
            continue
        level = _numbering(text)
        bold = b.text.strip().startswith("**") and b.text.strip().endswith("**")
        capitals = text.isupper() and sum(v.isalpha() for v in text) >= 5
        large = body > 0 and _height(b) >= body * 1.25 and "\n" not in b.text
        if not (level or bold or capitals or large or b.kind == "heading"):
            continue
        if not level and (
            len(text) > 112 or text.endswith((".", ",", "。", "；", ";")) or len(text.split()) > 14
        ):
            continue
        if b.kind == "heading":
            reason = "native"
        elif level:
            reason = "numbering"
        elif large:
            reason = "prominent"
        elif capitals:
            reason = "capitalized"
        else:
            reason = "emphasis"
        rec = {
            "id": b.id,
            "position": i,
            "page": b.source.get("page"),
            "title": text,
            "level": level or (2 if large or capitals else 3),
            "signal": reason,
        }
        seen[text.casefold()] += 1
        out.append(rec)
    pages = len({b.source.get("page") for b in graph.blocks})
    return [r for r in out if r["signal"] == "native" or seen[r["title"].casefold()] <= max(3, pages // 6)]


def project(graph):
    """Derive a separate tree strictly from the current document."""
    selected = {
        v["id"]: (v["level"], v["signal"])
        for v in _candidates(graph)
        if v["signal"] == "numbering"
        or (v["signal"] in ("capitalized", "prominent") and len(v["title"].split()) >= 2)
    }
    if not selected:
        return graph
    new = []
    stack = []
    previous = None
    native = {}
    for b in graph.blocks:
        area = _scope(b)
        if area != previous:
            stack.clear()
            previous = area
        if b.kind in _BOUND or any(v is not None for v in area):
            new.append(b)
            continue
        if b.kind == "heading":
            native[b.id] = min(6, 1 + native.get(b.parent, 0))
        if b.id in selected or b.kind == "heading":
            level, reason = selected.get(b.id, (native.get(b.id, 1), "native"))
            while stack and stack[-1][0] >= level:
                stack.pop()
            parent = stack[-1][1] if stack else None
            new.append(
                replace(
                    b,
                    kind="heading",
                    parent=parent,
                    attributes={
                        **b.attributes,
                        "outline_level": level,
                        "outline_signal": reason,
                        "boundary": True,
                    },
                )
            )
            stack.append((level, b.id))
        elif stack and (b.parent is None or b.parent in native):
            new.append(replace(b, parent=stack[-1][1]))
        else:
            new.append(b)
    return replace(graph, blocks=new, relations=list(graph.relations), warnings=list(graph.warnings))


def sections(graph):
    """Return inclusive subtree extents with links to immutable source blocks."""
    records = {}
    for i, b in enumerate(graph.blocks):
        if b.kind in _ANCHORS:
            records[b.id] = {
                "id": b.id,
                "title": _clean(b.text),
                "parent": b.parent,
                "kind": b.kind,
                "signal": b.attributes.get("outline_signal", "native"),
                "first_block": i,
                "last_block": i,
                "first_page": b.source.get("page"),
                "last_page": b.source.get("page"),
                "source": b.source,
            }
        # Fold the current leaf into every active ancestor. Individual data rows never
        # become document headings merely because they contain bold or capitalized text.
        key = b.parent
        child_position = i
        while key in records:
            owner = records[key]
            if owner["first_block"] >= child_position:
                raise ValueError("Invalid outline parent")
            child_position = owner["first_block"]
            owner["last_block"] = i
            if page := b.source.get("page"):
                owner["last_page"] = page
            key = owner["parent"]
    if records:
        return list(records.values())
    # Without an explicit hierarchy expose real source groups rather than invent headings.
    result = []
    previous = None
    for i, b in enumerate(graph.blocks):
        scope = (_scope(b), b.source.get("page"), b.source.get("page_hint"), b.source.get("layer"))
        if scope != previous:
            result.append(
                {
                    "id": b.id,
                    "kind": "scope",
                    "title": _scope_label(b.source) or graph.filename,
                    "signal": "source",
                    "parent": None,
                    "first_block": i,
                    "last_block": i,
                    "first_page": b.source.get("page"),
                    "last_page": b.source.get("page"),
                    "source": b.source,
                }
            )
            previous = scope
        else:
            result[-1]["last_block"] = i
    return result


def title_path(lookup, b):
    path = []
    visited = set()
    key = b.parent
    while key in lookup:
        if key in visited:
            raise ValueError("Cycle in section path")
        visited.add(key)
        node = lookup[key]
        if node.kind in _ANCHORS and node.text:
            path.append(node)
        key = node.parent
    return list(reversed(path))


def _compose(text, nodes, budget, measure):
    """Index at most two corroborated labels, never truncating or rewriting the body."""
    labels = []
    for node in reversed(nodes):
        title = _clean(node.text)
        if node.attributes.get("outline_signal") == "prominent" or not title or len(title) > 112:
            continue
        if title.casefold() in text.casefold() or title in labels:
            continue
        proposed = " › ".join([title, *labels]) + "\n" + text
        if measure(proposed) <= budget:
            labels.insert(0, title)
        if len(labels) == 2:
            break
    return " › ".join(labels) + "\n" + text if labels else text


def _link_index(graph, lookup):
    """Only explicit edges carry cross-section context. Never expand a whole sheet."""
    cells = {}
    if graph.relations and any(e["type"] in ("depends_on", "lookup") for e in graph.relations):
        from ._associations import visible_cells

        cells = visible_cells(graph, lookup)
    links = {}
    for edge in graph.relations:
        key = edge["source"]
        if key not in lookup or edge["target"] not in lookup:
            continue
        node = lookup[edge["target"]]
        signal = edge["type"]
        ref = {"id": node.id, "kind": node.kind, "source": node.source, "signal": signal}
        if signal == "row_label":
            ref.update(
                title=f"{edge['sheet']}!{edge['address']}",
                value=edge["value"],
                source={"sheet": edge["sheet"], "cell": edge["address"]},
            )
        elif signal == "caption":
            ref["title"] = node.text
        elif signal == "continues":
            ref["title"] = edge.get("header") or edge.get("caption") or f"Table on page {node.source['page']}"
        elif signal == "xref":
            # Linked headings are not ancestors of the referring passage.
            ref.update(
                kind="reference",
                target_kind=node.kind,
                reference=edge["reference"],
                mention=edge["mention"],
                title=_clean(node.text)[:256],
            )
        elif signal in {"depends_on", "lookup", "read", "write", "reference", "plots"}:
            if signal in {"depends_on", "lookup"}:
                scalar = cells.get((edge["sheet"].casefold(), edge["range"].replace("$", "").upper()))
                if scalar:
                    ref.update(scalar)
                if signal == "lookup":
                    ref["key_cells"] = edge["key_cells"]
                    ref["target_keys"] = edge["target_keys"]
                    ref["field"] = edge["field"]
            ref["title"] = "!".join(str(edge[k]) for k in ("sheet", "range") if edge.get(k))
            if edge.get("cell"):
                ref["cell"] = edge["cell"]
        elif signal in {"invokes", "calls"}:
            ref["title"] = ".".join(node.source[k] for k in ("module", "procedure") if node.source.get(k))
        elif signal == "inside":
            ref["title"] = f"R{edge['row']}C{edge['column']}"
        else:
            continue
        links.setdefault(key, []).append(ref)
    return links


def _scope_label(source):
    if source.get("sheet"):
        return "!".join(str(source[k]) for k in ("sheet", "range") if source.get(k))
    if source.get("layout"):
        return " › ".join(str(source[k]) for k in ("layout", "layer", "block") if source.get(k))
    for key in ("slide", "page", "page_hint", "row", "element", "first"):
        if source.get(key) is not None:
            return f"{key} {source[key]}"
    return ""


def enrich(graph, chunks, budget, measure, *, index_titles=False):
    """Join context using only graph evidence. Preserve the primary chunk and its citations."""
    from .layout import GraphChunk

    tree = project(graph)
    lookup = {b.id: b for b in tree.blocks}
    links = _link_index(graph, lookup)
    result = []
    for c in chunks:
        nodes = title_path(lookup, lookup[c.block_ids[0]])
        # No conflicting title is propagated over a heading boundary inside an existing chunk.
        for key in c.block_ids[1:]:
            if not nodes:
                break
            other = title_path(lookup, lookup[key])
            while nodes and (len(other) < len(nodes) or nodes[-1].id != other[len(nodes) - 1].id):
                nodes.pop()
        refs = [
            {
                "id": n.id,
                "kind": n.kind,
                "title": _clean(n.text),
                "source": n.source,
                "signal": n.attributes.get("outline_signal", "native"),
            }
            for n in nodes
        ]
        # Keep sheet coordinates, slide numbers and physical CAD placements explicit.
        if (
            c.parent in lookup
            and lookup[c.parent].kind == "grid"
            and not any(n.id == c.parent for n in nodes)
        ):
            grid = lookup[c.parent]
            refs.append(
                {
                    "id": grid.id,
                    "kind": "grid",
                    "title": _scope_label(grid.source),
                    "signal": "grid",
                    "source": dict(grid.source),
                }
            )
        seen = set()
        for key, loc in zip(c.block_ids, c.sources, strict=True):
            for ref in links.get(key, ()):
                if ref.get("mention") and ref["mention"] not in c.text:
                    continue
                coords = ref.get("key_cells") or ([ref["cell"]] if ref.get("cell") else [])
                if loc.get("columns") and any(
                    address.rstrip("0123456789") not in loc["columns"] for address in coords
                ):
                    continue
                token = (
                    ref["id"],
                    ref["signal"],
                    ref.get("cell"),
                    ref.get("title"),
                    tuple(ref.get("key_cells", ())),
                )
                if token not in seen:
                    refs.append(ref)
                    seen.add(token)
        if not refs or c.sources[0].get("layout") or c.sources[0].get("slide"):
            refs.append(
                {
                    "id": c.block_ids[0],
                    "kind": lookup[c.block_ids[0]].kind,
                    "signal": "source",
                    "source": c.sources[0],
                    "title": _scope_label(c.sources[0]) or graph.filename,
                }
            )
        result.append(
            GraphChunk(
                c.text,
                c.block_ids,
                c.sources,
                c.parent,
                c.index,
                _compose(c.text, nodes, budget, measure) if index_titles else c.text,
                refs,
            )
        )
    return result
