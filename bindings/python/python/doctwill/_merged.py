"""Render table-local cell addresses for retrieval from native and saved layouts."""

from __future__ import annotations

import re
from collections.abc import Iterable
from functools import partial
from itertools import chain, islice

from ._index import _ADDRESS

# Deliberately accept only the flat, escaped HTML emitted by the Rust grid.
# Arbitrary input HTML belongs to the caller's normal text path.
STARTS = {"<table>", '<table border="1" style="border-collapse: collapse; width: 100%;">'}
# The text of a cell with its line breaks, its raised and lowered text, and each `<` that begins no tag, as in
# `p < 0.05`.
_TEXT = r"(?:[^<]|<br>|</?su[bp]>|<(?![A-Za-z/!?]))*"
_CELL = re.compile(
    rf'<(th|td)(?: rowspan="([1-9][0-9]{{0,6}})")?(?: colspan="([1-9][0-9]{{0,4}})")?>({_TEXT})(?:</\1>|(?=<t[dh][ >]|</tr>))'
)


def html_cells(lines):
    from html import unescape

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
            text = unescape(cell[4].replace("<br> ", " ").replace("<br>", " "))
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


# A text of more characters over the whole width of a table is a note, and no title of the rows below it.
TITLE = 100
_WIDE = re.compile(r"^R([1-9]\d*)C1:R\1C([1-9]\d*)=(.*)$", re.MULTILINE)


def wide(text, start=0):
    """The row, the last column and the text of a cell that begins in the first column, spans several and stands alone
    on the line at `start`, such as `R4C1:R4C5=Northern depots`. None for any other line."""
    m = _WIDE.match(text, start)
    return (int(m[1]), int(m[2]), m[3]) if m and not _ADDRESS.search(m[3]) else None


def title_lines(text):
    """The lines of a passage that hold such a cell."""
    return [m[0] for m in _WIDE.finditer(text) if not _ADDRESS.search(m[3])] if "C1:R" in text else []


def packed(parts, heading, limit, measure):
    """Passages of a table with the rows that follow each other in one passage while they fit. It says its heading and
    each title above its rows once."""
    out, told = [], {heading}
    for part in parts:
        rest = "\n".join(line for line in part.split("\n") if line not in told)
        if out and measure(f"{out[-1]}\n{rest}") <= limit:
            out[-1] += f"\n{rest}" if rest else ""
        else:
            out.append(part)
            told = {heading}
        told.update(title_lines(part))
    return out


class _Titles:
    """The titles above the rows of a table: cells over its whole width. Those above the names of the columns are titles
    of the whole table, the others of the rows below them, up to the next one. Titles that follow each other belong
    together. A long text is a note, and ends the last title. A passage that begins below titles repeats them as the
    table writes them, with their address, so that it says once what its rows belong to."""

    def __init__(self, width, room, measure):
        self.width, self.room, self.measure = width, room, measure
        self.whole, self.group, self.lines, self.fresh = [], [], "", False

    def above(self, row, column, height, span, value):
        """What a passage repeats that begins with this cell. `fresh` tells then whether the cell is such a title."""
        if column == height == 1 < self.width == span:
            if not self.fresh:
                self.group, self.fresh = [], True
            lines = self._kept()
            if 0 < len(value) <= TITLE:
                self.group.append(f"{reference(row, column, height, span)}={value}\n")
            return lines
        if self.fresh:
            self.lines, self.fresh = self._kept(), False
        return self.lines

    def name(self):
        """Take the titles so far for those of the whole table, because the names of its columns follow. What fits in
        half of the room stands above every group, so that a passage has them all at its start or not at all."""
        self.whole, self.group = self._fit([*self.whole, *self.group], self.room // 2), []

    def _kept(self):
        left = self.room - sum(map(self.measure, self.whole))
        return "".join([*self.whole, *self._fit(self.group, left)])

    def _fit(self, lines, room):
        """The nearest titles that fit in the room."""
        kept = []
        for line in reversed(lines):
            room -= self.measure(line)
            if room < 0:
                break
            kept.append(line)
        return kept[::-1]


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


def pack(cells: Iterable, heading, limit, measure, width=0):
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
    yield from _pack_cells(cells, heading, limit, measure, width)


def _pack_cells(cells, heading, limit, measure, width=0):
    """Pack whole anchors. Only a single oversized value is cut, repeating its range. Given the `width` of the table,
    each passage begins with the titles over the whole width that name its first row."""
    from .layout import _split

    prefix = heading + "\n" if heading and measure(heading + "\n") <= limit // 4 else ""
    titles = _Titles(width, limit // 2, measure)
    pending = ""
    last_row = None
    for row, column, height, span, value in cells:
        above = titles.above(row, column, height, span, value)
        tag = reference(row, column, height, span) + "="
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
        leads = dict.fromkeys((prefix + above, prefix))
        lead = next((t for t in leads if measure(t + field) <= limit), None)
        if lead is not None:
            pending = lead + field
            continue
        fixed = next((t + tag for t in leads if measure(t + tag + value[:1]) <= limit), tag)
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


def _labeled_rows(cells, depth, heading, limit, measure, labels=None, *, tiered=False, width=0):
    """Repeat the right header path and any continuing group label on split rows. Given `labels`, the names of
    each column from the header of another part of the table, every row is data and no header is shown. A cell over
    the whole `width` names the rows below it, up to the next such cell. Each part has all that it needs to stand
    alone: `_join.join` leaves out the titles that a passage says already."""
    from itertools import groupby

    from ._units import NAMES, UNIT
    from .layout import _split

    body = labels is not None
    labels = {} if labels is None else labels
    head = []
    groups = {}
    titles = _Titles(width, limit // 2, measure)
    compact = False
    line_room = min(limit, UNIT) if tiered else limit
    prefix = heading + "\n" if heading and measure(heading + "\n") <= limit // 3 else ""
    for number, batch in groupby(cells, key=lambda c: c[0]):
        row = list(batch)
        above = titles.above(*row[0])
        if number <= depth:
            head.extend(row)
            if not titles.fresh:
                titles.name()
                _name(labels, row)
            continue
        if not body:
            yield from _pack_cells(head, heading, limit, measure)
            # When the names alone exceed a search unit's allowance, share
            # a parent between adjacent children on one line. Each new
            # line starts with its full path again.
            compact = (
                tiered and limit > UNIT and sum(measure(" / ".join(path)) for path in labels.values()) > NAMES
            )
            body = True
        if titles.fresh:
            line = f"{prefix}{above}{reference(*row[0][:4])}={row[0][4]}"
            if above and measure(line) <= limit:
                yield line
            else:
                yield from _pack_cells(row, heading, limit, measure)
            continue
        groups = {k: v for k, v in groups.items() if v[0] >= number}
        for r, c, h, w, value in row:
            if c <= 2 and h > 1 and value and len(value) <= 100:
                groups[c] = (r + h - 1, value)
        # Include only the first identifying field as a repeatable row key.
        keys = [item[1] for c, item in sorted(groups.items()) if not any(v[1] == c for v in row)]
        key = row[0][4] if row[0][1] == 1 and len(row[0][4]) <= 100 else ""

        def context(parts):
            line = " · ".join(dict.fromkeys(v for v in parts if v))
            return line + "\n" if line else ""

        group = above + context(keys)
        identity = above + context([*keys, key])
        pending = ""
        parent = ()
        for idx, (r, c, h, w, value) in enumerate(row):
            ref = reference(r, c, h, w) + "="
            # A value spanning several columns only inherits their common headings.
            path = [s for s in labels.get(c, []) if all(s in labels.get(k, []) for k in range(c + 1, c + w))]
            path = tuple(dict.fromkeys(path))
            label = " / ".join(path)
            field = (label + " " if label else "") + ref
            joined = path[-1] + " " + ref if compact and parent and parent == path[:-1] else field
            parent = path[:-1]
            longer = f"{pending} | {joined}{value}"
            # The titles above a line are said once in a passage, so they take nothing from the length of a line.
            own = longer.replace(above, "", 1) if above else longer
            if pending and measure(own) <= line_room and (not above or measure(longer) <= limit):
                pending = longer
                continue
            if pending:
                yield pending
                pending = ""
            scope = identity if idx else group
            label_only = scope.removeprefix(above) + field
            candidates = [
                prefix + scope + field,
                scope + field,
                label_only,
                prefix + field,
                field,
                scope + ref,
                ref,
            ]
            fit = next((t for t in candidates if measure(t + value) <= limit), None)
            if fit is not None:
                pending = fit + value
                continue
            tag = next(
                (t for t in candidates if measure(t + value[:1]) <= limit and measure(t) <= limit * 0.7), ref
            )
            for part in _split(value, tag, limit, measure):
                if not part.startswith(tag):
                    raise ValueError("Chunk cannot retain the source cell")
                yield part
        if pending:
            yield pending
    if not body:
        yield from _pack_cells(head, heading, limit, measure)


def _name(labels, row):
    """Add the names that one header row gives its columns."""
    for _, c, _, w, value in row:
        if value and len(value) <= 128:
            for col in range(c, c + w):
                labels.setdefault(col, []).append(value)


def _depth(rows):
    """How many rows of an HTML table head it, or 0 where none or all of them do."""
    depth = 0
    for line in rows:
        if "<th" not in line or "<td" in line:
            break
        depth += 1
    if not depth or depth >= len(rows) or depth > 8:
        return 0
    # Multi-tier headers are explicit in HTML. An Office corner spanning
    # two rows alongside horizontal groups also identifies the lower tier.
    if (
        depth == 1
        and len(rows) > 2
        and rows[0].startswith('<tr><th rowspan="2"')
        and 'colspan="' in rows[0]
        and "<td" in rows[1]
    ):
        depth = 2
    return depth


def _first_row(row):
    """The texts of the cells of a table's first row, and how many columns they fill."""
    from html import unescape

    cells = [
        (int(m[3] or 1), unescape(m[4].replace("<br> ", " ").replace("<br>", " ")))
        for m in _CELL.finditer(row)
    ]
    return [text.strip() for _, text in cells], sum(span for span, _ in cells)


def _titled(rows, texts, width):
    """Whether the only merged cells of a table below a row that names every column are titles over its whole width."""
    named = len(texts) == width > 1 and all(any(map(str.isalpha, text)) for text in texts[1:])
    title = re.compile(rf'<tr><(t[dh]) colspan="{width}">{_TEXT}(?:</\1>)?</tr>')
    merged = [row for row in rows[1:] if 'span="' in row] if named else []
    return bool(merged) and all(map(title.fullmatch, merged))


def header(lines):
    """The names that the header of an HTML table gives each of its columns, the texts of its first row and its
    width, or None where it has no header or is not a table of the Rust grid."""
    if len(lines) < 3 or lines[0] not in STARTS or lines[-1] != "</table>":
        return None
    rows = lines[1:-1]
    depth = _depth(rows)
    if not depth:
        return None
    labels = {}
    try:
        for number, column, height, width, value in html_cells(rows):
            if number > depth:
                break
            _name(labels, [(number, column, height, width, value)])
    except ValueError:
        return None
    return (labels, *_first_row(rows[0])) if labels else None


def chunk_html(lines, heading, limit, measure, labels=None):
    """Passages of an HTML table. Given `labels`, the names of each column from the header of the part of the
    table that this part continues, every row of this part is data."""
    if len(lines) < 3 or lines[0] not in STARTS or lines[-1] != "</table>":
        return None
    try:
        rows = lines[1:-1]
        texts, width = _first_row(rows[0])
        labeled = partial(_labeled_rows, html_cells(rows), width=width)
        if labels is not None:
            return list(labeled(0, heading, limit, measure, labels)) or None
        depth = _depth(rows)
        if depth and (
            depth > 1 or any('rowspan="' in line for line in rows[1:]) or _titled(rows, texts, width)
        ):
            tiered = depth > 1 and "<th" in rows[1]
            return list(labeled(depth, heading, limit, measure, tiered=tiered)) or None
        return list(pack(html_cells(rows), heading, limit, measure, width)) or None
    except ValueError:
        # Malformed markup or impossibly small budget. Preserve the source.
        return None
