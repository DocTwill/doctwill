"""Render table-local cell addresses for retrieval from native and saved layouts."""

from __future__ import annotations

import html
import re
from collections.abc import Iterable
from itertools import chain, islice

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


def _with_column_groups(records, prefix, limit, measure):
    """Keep short grouped column names with their numeric data rows."""
    rows = {}
    for r, c, h, w, v in records:
        if h != 1 or (r > 1 and w != 1) or not v or len(v) > 80:
            return None
        rows.setdefault(r, []).append((c, w, v))
    if len(rows) < 5 or set(rows) != set(range(1, len(rows) + 1)):
        return None
    heads, labels = rows[1], rows[2]
    if not any(w > 1 for _, w, _ in heads) or any(c == 1 for c, _, _ in heads + labels):
        return None
    columns = [c for c, _, _ in labels]
    if columns != list(range(2, len(columns) + 2)) or columns != [
        c + i for c, w, _ in heads for i in range(w)
    ]:
        return None
    if any(not any(ch.isalpha() for ch in v) and v not in ("%", "％") for _, _, v in heads + labels):
        return None

    def line(row):
        return " | ".join(f"{reference(row, c, 1, w)}={value}" for c, w, value in rows[row])

    header = prefix + line(1) + "\n" + line(2)
    # A large header can starve the data. In that case keep the regular
    # streaming path, which can also handle oversized individual fields.
    if measure(header) > limit // 2:
        return None
    pieces = []
    current = header
    for row in range(3, len(rows) + 1):
        fields = rows[row]
        if [c for c, _, _ in fields] != [1, *columns] or not any(ch.isalpha() for ch in fields[0][2]):
            return None
        if any(not re.fullmatch(r"[0-9 ,.+$%％()¥€£−–-]+", value) for _, _, value in fields[1:]):
            return None
        detail = "\n" + line(row)
        if measure(current + detail) > limit:
            if current == header or measure(header + detail) > limit:
                return None
            pieces.append(current)
            current = header
        current += detail
    return [*pieces, current]


def pack(cells: Iterable, heading, limit, measure):
    """Pack whole anchors and repeat compact grouped headers for numeric tables."""
    stream = iter(cells)
    first = next(stream, None)
    if first is None:
        return
    cells = chain((first,), stream)
    if first[0] == 1 and first[1] == 2 and first[2] == 1 and first[3] > 1:
        # Limit lookahead for large worksheets.
        batch = list(islice(cells, 513))
        if len(batch) <= 512:
            prefix = heading + "\n" if heading and measure(heading + "\n") <= limit // 4 else ""
            grouped = _with_column_groups(batch, prefix, limit, measure)
            if grouped:
                yield from grouped
                return
        cells = chain(batch, cells)
    yield from _pack_cells(cells, heading, limit, measure)


def _pack_cells(cells, heading, limit, measure):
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
