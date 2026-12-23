"""The slide reader supplies places. Only the native document supplies visible text.

A slide may include SmartArt, automatic numbering, chart notes and picture descriptions.
Walking only the drawing shapes misses those. Conversely a chart cache may name points
that its embedded workbook hides. Match a place to the native reading on the same slide,
never copy text out of a cache to fill in a missing block.
"""

from __future__ import annotations

import re
from collections import Counter, defaultdict
from dataclasses import dataclass, field


@dataclass
class Reading:
    kind: str
    text: str
    source: dict
    attributes: dict = field(default_factory=dict)
    shape: int | None = None
    # The place of its first block, and that of a table among the tables of the document.
    index: int = 0
    table: int | None = None


def _table(table, source, text):
    """Keep the layout's plain slide rows and its original merged-cell anchors."""
    cells = table.get("cells")
    if cells is None:
        return Reading("table", text, source)
    columns = table["columns"]

    def rows():
        remaining = iter(cells)
        cell = next(remaining, None)
        for row in range(1, table["rows"] + 1):
            values = [""] * columns
            while cell and cell["row"] == row:
                values[cell["column"] - 1] = cell["text"]
                cell = next(remaining, None)
            yield " | ".join(values)

    body = "\n".join(rows())
    result = Reading("table", body, source)
    if table["merges"]:
        result.attributes["cells"] = [
            (c["row"], c["column"], c["rowspan"], c["colspan"], c["text"]) for c in cells
        ]
    return result


def aside(meta):
    """The blocks that passages leave out: the number of a slide, and the words of a foot that an earlier slide has said."""
    lines = meta.get("page_furniture", ())
    return {n for line in lines for n in range(line.get("start_block", 0), line.get("end_block", 0))}


def whole_charts(blocks, meta):
    """The blocks of a document with the caption, series tables and notes of each chart as one, by its source block
    range. A heading above them stays a block of its own."""
    ends = {c["start_block"]: c["end_block"] for c in meta.get("charts", ()) if "start_block" in c}
    if not ends:
        return blocks
    out, charts, lines, end = [], [], [], 0
    for block in blocks:
        index, kind, _, source, text = block
        if index in ends:
            lines, end = [], ends[index]
        if index >= end or (index in ends and kind == "heading"):
            out.append(block)
            continue
        if not lines:
            charts.append([index, "chart", None, source, lines])
            out.append(charts[-1])
        lines.append(text)
    for chart in charts:
        chart[-1] = "\n".join(chart[-1])
    return out


def by_slide(doc):
    """The blocks of each slide, with each chart as one."""
    meta = doc.metadata
    ids = meta.get("block_shapes", ())
    tables = {table["start_block"]: (n, table) for n, table in enumerate(doc.tables)}
    slides = defaultdict(list)
    blocks, away = whole_charts(doc._compat_blocks(plain=True), meta), aside(meta)
    for index, kind, level, source, text in blocks:
        if index in away:
            continue
        if kind == "table" and index in tables:
            number, table = tables[index]
            reading = _table(table, source, text)
            reading.table = number
        else:
            attributes = {}
            if kind == "heading":
                text, attributes["level"] = text.lstrip("#").strip(), level
            reading = Reading(kind, text, source, attributes)
        reading.index = index
        if index < len(ids):
            reading.shape = ids[index]
        slides[source.get("slide")].append(reading)
    return slides


def label(text):
    """The whole label of a group member without emphasis or list punctuation."""
    text = re.sub(r"(?m)^(?:- |\d+\. )", "", text).replace("*", "")
    return " ".join(text.split())


def group_labels(blocks):
    """Keep the existing section boundary for a distinct group label.
    This concerns heading context only. Shape ids supply all coordinates.
    """
    texts = [(b.shape, label(b.text)) for b in blocks if b.kind not in ("table", "chart")]
    counts = Counter(t for _, t in texts)
    return {s: t for s, t in texts if counts[t] == 1 and t}
