"""Render table-local cell addresses for retrieval from native and saved layouts."""

from __future__ import annotations

import html
import re
from collections.abc import Iterable

# Deliberately accept only the flat, escaped HTML emitted by the Rust grid.
# Arbitrary input HTML belongs to the caller's normal text path.
STARTS = {"<table>", '<table border="1" style="border-collapse: collapse; width: 100%;">'}
_CELL = re.compile(
    r'<(th|td)(?: rowspan="([1-9][0-9]{0,6})")?(?: colspan="([1-9][0-9]{0,4})")?>((?:[^<]|<br>)*)</\1>'
)


def html_cells(lines):
    active = []
    width = None
    for number, row in enumerate(lines, 1):
        if not row.startswith("<tr>") or not row.endswith("</tr>"):
            raise ValueError("Unexpected table row")
        pos = 4
        column = 0
        while pos < len(row) - 5:
            cell = _CELL.match(row, pos)
            if cell is None:
                raise ValueError("Unexpected table cell")
            pos = cell.end()
            while column < len(active) and active[column] >= number:
                column += 1
            height = int(cell[2] or 1)
            span = int(cell[3] or 1)
            end = column + span
            if (
                end > 16384
                or number + height - 1 > len(lines)
                or any(v >= number for v in active[column:end])
            ):
                raise ValueError("Invalid merged range")
            active[column:end] = [number + height - 1] * span
            text = html.unescape(cell[4].replace("<br>", " "))
            if text or span > 1 or height > 1:
                yield number, column + 1, height, span, text
            column = end
        if width is None:
            width = len(active)
        if pos != len(row) - 5 or width != len(active) or any(v < number for v in active[column:]):
            raise ValueError("Incomplete merged table")


def reference(row, column, height, width):
    start = f"R{row}C{column}"
    if height == width == 1:
        return start
    return f"{start}:R{row + height - 1}C{column + width - 1}"


def pack(cells: Iterable, heading, limit, measure):
    """Pack whole anchors. Only a single oversized value is cut, repeating its range."""
    from .layout import _split

    prefix = heading + "\n" if heading and measure(heading + "\n") <= limit // 4 else ""
    pending = ""
    last_row = None
    for row, column, height, width, value in cells:
        tag = reference(row, column, height, width) + "="
        field = tag + value
        sep = " | " if last_row == row else "\n"
        combined = pending + sep + field if pending else prefix + field
        last_row = row
        if measure(combined) <= limit:
            pending = combined
            continue
        if pending:
            yield pending
            pending = ""
        if measure(prefix + field) <= limit:
            pending = prefix + field
            continue
        fixed = prefix + tag
        if measure(fixed + value[:1]) > limit:
            fixed = tag
        if measure(fixed + value[:1]) > limit:
            raise ValueError("Chunk budget cannot fit a table range")
        if not value:
            yield fixed
        else:
            for part in _split(value, fixed, limit, measure):
                if not part.startswith(fixed):
                    raise ValueError("Chunk budget cannot repeat a table range")
                yield part
    if pending:
        yield pending


def chunk_html(lines, heading, limit, measure):
    if len(lines) < 3 or lines[0] not in STARTS or lines[-1] != "</table>":
        return None
    try:
        return list(pack(html_cells(lines[1:-1]), heading, limit, measure)) or None
    except ValueError:
        # Malformed markup or impossibly small budget. Preserve the source.
        return None
