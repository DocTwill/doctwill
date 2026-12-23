"""Which values a reader's output still ties to a merged cell: rule 15 of CONDITIONS-032.md.

`grids()` reads the tables of an output, whoever wrote it: HTML and XHTML tables with their spans, pipe tables, the
passages of doctwill.ingest() with cell addresses (`R1C3:R1C4=Spring`) or with rows (`North | Oslo | 101`), and lists of
cells from structured output. `ties()` finds in them the pairs that merged_truth.py takes from the file itself. A cell of
the output stands for a text of the file when their letters and digits are the same, or when the text is one part of a
joined name (`2023 / Revenue`, `2023 - Revenue`, `2023.Revenue`, `Revenue: 101`). A cell that also holds a value from
beyond the merged cell is no such name: there the reader ran several columns together.

`copies()` writes the tables of the file in four ways: right with spans, right with repeated text, wrong with the text
once and empty cells, wrong with the covered cells left out. `countable()` drops the pairs that a wrong copy would keep and
the false pairs that a right copy would show, the same for every reader.
"""

from __future__ import annotations

import html
import json
import re
import sys
from bisect import bisect_left
from collections import Counter, defaultdict
from itertools import islice
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from merged_truth import forms, key, pairs, tables

FAR = 1 << 60

# --------------------------------------------------------------------------------------------------- texts of one cell

BREAK = re.compile(r"<(?:br|/p|/div|/li|/h[1-6]|p|div|li|hr|/tr|/td|/th)\b[^>]*>", re.IGNORECASE)
TAG = re.compile(r"<!--.*?-->|</?[a-zA-Z][^<>]*>", re.DOTALL)
PICTURE = re.compile(r"!\[[^\]]*\]\([^)]*\)")
LINK = re.compile(
    r"(?<!!)\[((?:[^\[\]]|\\.)*)\]\((?:<[^>]*>|[^()\s]*(?:\([^()]*\)[^()\s]*)*)(?:\s+\"[^\"]*\")?\)"
)
ESCAPE = re.compile(r"\\([^\w\s])")
# What sets the parts of a joined name apart. A point or a dash between two figures does not.
PART = re.compile(
    r"\n|\s[/\-\u2013\u2014\u00b7\u203a>|]\s|:\s|\.\s|(?<=[^\d\s])\.(?=\S)|(?<=\S)\.(?=[^\d\s])"
)
GROUP = re.compile(r"\d{3}(?!\d)")
NOTHING = re.compile(r"\s*(?:nan|unnamed: \d+(?:_level_\d+)?)?\s*", re.IGNORECASE)


def plain(raw):
    """The text of a cell without markup; a line break stays one."""
    if "<" in raw:
        raw = TAG.sub("", BREAK.sub("\n", raw))
    if "](" in raw:
        raw = LINK.sub(r"\1", PICTURE.sub("", raw))
    if "\\" in raw:
        raw = ESCAPE.sub(r"\1", raw)
    return html.unescape(raw) if "&" in raw else raw


def empty(raw):
    """Nothing to see: also pandas' NaN and "Unnamed: 3"."""
    return NOTHING.fullmatch(plain(raw)) is not None


class Finder:
    """Which of the wanted keys stand in a text, and where in it. A key is found as the whole text, as a run of parts that
    a sign sets apart (`2023 / Revenue`), or in a name joined with spaces (`2023 Revenue`): there, every word before it
    must belong to texts of `heads`, the cells of the file above the value, and after it come such texts or a number."""

    def __init__(self, wanted, heads=frozenset()):
        self.wanted, self.heads, self.known = wanted, heads | wanted, {}

    def __call__(self, raw):
        """[(key, first word, last word, whether the text is a joined name)]"""
        if (hit := self.known.get(raw)) is not None:
            return hit
        text = plain(raw).strip()  # some readers fill the cells of a column up to one width
        parts = [p.split() for p in PART.split(text) if key(p)] if len(text) < 4000 else [text.split()]
        starts = [0]
        for part in parts:
            starts.append(starts[-1] + len(part))
        words = [w for part in parts for w in part]
        out = {(k, 0, max(0, len(words) - 1)) for k in forms(text) & self.wanted}
        if len(parts) > 1:
            # Every run of neighbouring parts; of a long list only the short runs.
            for size in range(1, len(parts)) if len(parts) <= 12 else (1, 2, 3):
                for i in range(len(parts) - size + 1):
                    run = " ".join(words[starts[i] : starts[i + size]])
                    found = forms(run) if size == 1 else {"t:" + key(run)}
                    out |= {(k, starts[i], starts[i + size] - 1) for k in found & self.wanted}
        if 1 < len(words) <= 120:
            out |= set(self.joined(words, starts))
        # A text that a cell of the file holds as a whole is no joined name, whatever stands in it.
        single = not forms(text).isdisjoint(self.heads)
        self.known[raw] = hit = [(k, a, b, not single) for k, a, b in sorted(out)]
        return hit

    def joined(self, words, starts):
        """The wanted keys in a name that a reader joined with spaces from the texts of several cells."""
        n, runs = len(words), defaultdict(list)
        reached = set(starts)
        for i in range(n):
            if i in reached:
                for j in range(i + 1, n + 1):
                    if j < n and words[j - 1][-1].isdigit() and GROUP.match(words[j]):
                        continue  # 8 000 is one number
                    run = " ".join(words[i:j])
                    keys = (forms(run) if j - i <= 3 else {"t:" + key(run)}) & self.heads
                    if keys and j - i < n:
                        reached.add(j)
                        runs[i].append((j, keys))
        # What follows has to be such texts again up to the end, or, after words, to hold a number (a date, a year).
        closed = set(starts)
        loose = closed | {j for j in reached if any(c.isdigit() for w in words[j:] for c in w)}
        for good in (closed, loose):
            for i in sorted(runs, reverse=True):
                if any(j in good for j, _ in runs[i]):
                    good.add(i)
        for i, found in runs.items():
            for j, keys in found:
                if j in (loose if any(c.isalpha() for w in words[i:j] for c in w) else closed):
                    for k in keys & self.wanted:
                        yield k, i, j - 1


# -------------------------------------------------------------------------------------------- the tables of an output


class Grid:
    """Cells (row, column, last row, last column, text, names, above): `names` are the joined names that a passage writes
    before the value, `above` the labels in the line right above. `spans`: the table marks its merged cells."""

    __slots__ = ("cells", "height", "spans", "width")

    def __init__(self, cells, spans, width, height):
        if any("\u2190" in x[4] or "\u2191" in x[4] for x in cells):
            cells = arrows(cells)
        self.cells, self.spans, self.width, self.height = cells, spans, width, height


ARROW = re.compile(r"[\s*_]*([\u2190\u2191])[\s*_]*")


def arrows(cells):
    """The cells, row by row, with the texts that arrows stand for. An arrow alone in a cell says that the text of the
    nearest filled cell on its left (\u2190) or above it (\u2191) stands here too: DocTwill's ingest() writes so where a
    merged cell covers a place and its text is not repeated. An arrow with nothing on that side stays what it is."""
    out, last = [], {}  # column -> the first and last row and the text of the last filled cell in it
    for cell in sorted(cells, key=lambda x: (x[0], x[1])):
        r, c, r1, c1, raw = cell[:5]
        if m := ARROW.fullmatch(plain(raw)):
            columns = (c,) if m.group(1) == "\u2191" else range(c - 1, -1, -1)
            near = (last[k] for k in columns if k in last)
            # On the left the cell has to stand in this row, or to reach down to it.
            raw = next((x[2] for x in near if m.group(1) == "\u2191" or x[0] <= r <= x[1]), raw)
            cell = (r, c, r1, c1, raw, *cell[5:])
        out.append(cell)
        if not empty(raw):
            last.update(dict.fromkeys(range(c, c1 + 1), (r, r1, raw)))
    return out


def without_arrows(body, form="markdown"):
    """The output with these two arrows as other signs, which stand for nothing: the rule of 0.3.2 reads them so."""
    for arrow, sign in (("\u2190", "\u21d0"), ("\u2191", "\u21d1")):
        body = body.replace(arrow, sign)
        if form != "markdown":  # JSON
            body = body.replace(json.dumps(arrow)[1:-1], sign)
    return body


MARK = re.compile(r"<(/?)(table|tr|td|th)\b([^>]*)>", re.IGNORECASE)
SPAN = re.compile(r"(row|col)span\s*=\s*[\"']?\s*(\d+)", re.IGNORECASE)


def html_tables(text):
    """(grids, the text without them). Tables inside a cell are tables of their own; their text is not the cell's."""
    out, stack, rest, at = [], [], [], 0
    for m in MARK.finditer(text):
        closing, tag, attributes = m.group(1), m.group(2).lower(), m.group(3)
        if attributes.endswith("/") and tag in ("td", "th", "tr", "table") and not closing:
            # <td /> of XHTML: an empty cell
            if tag in ("td", "th") and stack and stack[-1]["row"] is not None:
                put(stack[-1], attributes, "")
            continue
        if tag == "table":
            if not closing:
                if not stack:
                    rest.append(text[at : m.start()])
                elif stack[-1]["open"] is not None:
                    stack[-1]["text"].append(text[stack[-1]["from"] : m.start()])
                stack.append(
                    {
                        "cells": [],
                        "row": None,
                        "r": -1,
                        "open": None,
                        "text": [],
                        "from": 0,
                        "busy": {},
                        "width": 0,
                        "spans": False,
                    }
                )
            elif stack:
                done = stack.pop()
                close(done, text, m.start())
                out.append(Grid(done["cells"], done["spans"], done["width"], done["r"] + 1))
                if stack:
                    stack[-1]["from"] = m.end()
                else:
                    at = m.end()
            continue
        if not stack:
            continue
        t = stack[-1]
        if tag == "tr":
            close(t, text, m.start())
            if not closing:
                t["r"] += 1
                t["row"] = 0
        elif closing:
            close(t, text, m.start())
        else:
            close(t, text, m.start())
            if t["row"] is None:
                t["r"], t["row"] = t["r"] + 1, 0
            t["open"], t["text"], t["from"] = attributes, [], m.end()
    while stack:  # an output that was cut short
        done = stack.pop()
        close(done, text, len(text))
        out.append(Grid(done["cells"], done["spans"], done["width"], done["r"] + 1))
        at = len(text)
    rest.append(text[at:])
    return out, "\n".join(rest)


def close(t, text, end):
    if t["open"] is not None:
        t["text"].append(text[t["from"] : end])
        put(t, t["open"], "".join(t["text"]))
        t["open"], t["text"] = None, []


def put(t, attributes, raw):
    """The next free place of the row; `busy` holds the columns that a cell above still covers, with its last row."""
    h = w = 1
    for name, n in SPAN.findall(attributes):
        n = min(max(1, int(n)), 1 << 20)
        if name.lower() == "row":
            h = n
        else:
            w = min(n, 1 << 14)
    r, c, busy = t["r"], t["row"], t["busy"]
    while busy.get(c, -1) >= r:
        c += 1
    if h > 1:
        for j in range(c, c + w):
            busy[j] = r + h - 1
    if h > 1 or w > 1:
        t["spans"] = True
    t["cells"].append((r, c, r + h - 1, c + w - 1, raw, None, None))
    t["row"], t["width"] = c + w, max(t["width"], c + w)


BAR = re.compile(r"(?<!\\)\|")
RULE = re.compile(r"\s*:?-{3,}:?\s*")  # a row of single dashes is a row of the table


def bars(line):
    line = line.strip()
    line = line.removeprefix("|")
    if line.endswith("|") and not line.endswith("\\|"):
        line = line[:-1]
    return BAR.split(line)


def named_once(header):
    """pandas numbers the names that come again in a header (`Q1.1`): take the number off."""
    seen, out = set(), []
    for cell in header:
        text = cell.strip()
        m = re.fullmatch(r"(.+)\.(\d+)", text, re.DOTALL)
        if m and m.group(1) in seen:
            text = m.group(1)
        seen.add(text)
        out.append(text)
    return out


def rows_grid(rows):
    cells = [(r, c, r, c, raw, None, None) for r, row in enumerate(rows) for c, raw in enumerate(row)]
    return Grid(cells, False, max(map(len, rows), default=0), len(rows))


def framed(line):
    line = line.strip()
    return len(line) > 1 and line[0] == "|" and line[-1] == "|" and line[-2] != "\\"


def pipe_tables(text, bare=True):
    """The tables written with bars. With `bare`, rows that all begin and end with a bar are a table without a rule too:
    ingest() writes a table without a header so, and a cell with an empty line cuts a table in two."""
    lines, i = text.split("\n"), 0
    while i < len(lines):
        if "|" not in lines[i]:
            i += 1
            continue
        block, first = [], i
        while i < len(lines) and "|" in lines[i]:
            block.append(bars(lines[i]))
            i += 1
        rules = [k for k, row in enumerate(block) if row and all(RULE.fullmatch(c) for c in row)]
        if not rules:
            if bare and all(map(framed, lines[first:i])):
                yield rows_grid(block)
            continue
        # The line above a rule opens a table: two tables can follow each other without an empty line. Lines before the
        # first one belong to it: ingest() can set the rule below the second row.
        starts = [k - 1 for k in rules if k]
        for start in starts:
            block[start] = named_once(block[start])
        if starts:
            starts[0] = 0
        for k, start in enumerate(starts):
            end = starts[k + 1] if k + 1 < len(starts) else len(block)
            yield rows_grid([row for j, row in enumerate(block[start:end], start) if j not in rules])


def markdown_grids(text):
    found, rest = html_tables(text) if "<t" in text or "<T" in text else ([], text)
    return [found + list(pipe_tables(rest))]


PLACE = re.compile(r"(?:^|(?<=\| ))(?:(?P<names>[^|]*?) )?R(\d+)C(\d+)(?::R(\d+)C(\d+))?=")
SHEET = re.compile(r"(?:.*!)?\$?[A-Z]{1,3}\$?\d+(?::\$?[A-Z]{1,3}\$?\d+)?(?: \u203a .*)?")


def passage_grids(text, kind=None):
    """The tables of one passage of ingest(). Passages that tell in words what a workbook holds (its formulas, its
    controls) are of other kinds than `row` and `table`; their lines are no rows."""
    found, rest = html_tables(text) if "<table" in text else ([], text)
    if any(PLACE.search(line) for line in rest.split("\n")):
        cells, above = [], None
        for line in rest.split("\n"):
            marks = list(PLACE.finditer(line))
            if not marks:
                above = line
                continue
            for m, following in zip(marks, [*marks[1:], None], strict=True):
                raw = line[m.end() : following.start() if following else len(line)]
                raw = raw.rstrip().removesuffix("|").rstrip() if following else raw
                r, c = int(m.group(2)) - 1, int(m.group(3)) - 1
                r1, c1 = int(m.group(4) or r + 1) - 1, int(m.group(5) or c + 1) - 1
                cells.append((r, c, r1, c1, raw, m.group("names"), above))
            above = None
        return [*found, Grid(cells, True, 0, 0)]
    # A row of a worksheet has no bars at its ends: one that begins and ends with a bar has empty cells there.
    pipes = list(pipe_tables(rest, bare=kind not in (None, "row")))
    if pipes:
        return found + pipes
    if kind not in (None, "row"):
        return found
    # Rows of a worksheet: each table below a line with its place, then lines with bars.
    for block in re.split(r"\n\s*\n", rest):
        lines = block.split("\n")
        if lines and SHEET.fullmatch(lines[0].strip()):
            lines = lines[1:]
        found += sheet_rows(
            [BAR.split(line) for line in lines]
        )  # no bar at the ends: an empty first cell stays
    return found


NAMED = re.compile(r": ")


def sheet_rows(rows):
    """The table of these rows, and each row apart whose cells are written `Name: value` with names that no row gives.
    Such a row leaves empty cells out, so the names say in which column a value stands."""
    said = iter(rows_grid(rows).cells)
    rows = [[next(said)[4] for _ in row] for row in rows]  # a name can stand over a column as an arrow
    out, cells, columns, width = [], [], {}, 0
    for r, row in enumerate(rows):
        named, last = [], -1
        for raw in row:
            if raw.strip():
                named.append(split_name(raw, columns, last))
                if named[-1] and named[-1][0] is not None:
                    last = named[-1][0]
        if named and all(named):
            placed = all(x[0] is not None for x in named)
            line = [
                (r, x[0] if placed else i, r, x[0] if placed else i, x[2], x[1], None)
                for i, x in enumerate(named)
            ]
            if placed:
                cells += line
            else:
                out.append(Grid(line, True, len(line), 1))
            continue
        if len(row) == 1:
            continue  # a line of its own, in no column
        for c, raw in enumerate(row):
            cells.append((r, c, r, c, raw, None, None))
            if (k := key(plain(raw))) and not k.isdigit():
                columns.setdefault(k, [])
                if c not in columns[k]:
                    columns[k].append(c)
        width = max(width, len(row))
    return [Grid(cells, False, width, len(rows)), *out] if cells else out


def split_name(raw, columns, last):
    """(column or None, name, value) of `Name: value`; a long name can be cut short with an ellipsis. Of several columns
    with this name it is the first one after the column of the cell before."""
    first = None
    for m in NAMED.finditer(raw):
        name, value = raw[: m.start()].strip(), raw[m.end() :].strip()
        k = key(plain(name))
        if not k or not value:
            continue
        places = columns.get(k, ())
        if not places and name.endswith("\u2026"):
            places = sorted(c for known, x in columns.items() if known.startswith(k) for c in x)
        if places:
            return next((c for c in places if c > last), places[0]), name, value
        first = first or (None, name, value)
    return first


def structured_grids(body):
    """[[rows, columns, [[row, column, rowspan, colspan, text], ...]], ...] from benchmarks/engines/worker.py --tables."""
    out = []
    for rows, cols, cells in json.loads(body):
        # Structured cells mark their places and spans; an empty cell is empty.
        out.append(
            Grid([(r, c, r + h - 1, c + w - 1, s, None, None) for r, c, h, w, s in cells], True, cols, rows)
        )
    return [out]


def grids(body, form):
    """The tables of an output, in groups that a tie has to stay in: a whole text, or one passage."""
    if form == "passages":
        return [
            passage_grids(p) if isinstance(p, str) else passage_grids(p[1], p[0]) for p in json.loads(body)
        ]
    if form == "structured":
        return structured_grids(body)
    return markdown_grids(body)


# ------------------------------------------------------------------------------------------------------------ the ties


class Hits:
    """Where the wanted texts stand in one table."""

    def __init__(self, grid, find):
        self.grid, self.filled, self.roofs, self.headings, self.lone = grid, None, {}, {}, None
        # key -> [(cell number, first word, last word)]: in the cells, and in the names before a value
        self.at, self.names = defaultdict(list), defaultdict(list)
        self.above = defaultdict(set)  # key -> cell numbers under a line that holds it
        self.several = set()  # rows with a joined name: each stands for several rows of the file
        self.inside, self.title = {}, {}  # cell number -> all that stands in it, and in the names before it
        for i, cell in enumerate(grid.cells):
            if found := find(cell[4]):
                self.inside[i] = found
            for k, a, b, joined in found:
                self.at[k].append((i, a, b))
                if joined:
                    self.several.add(cell[0])
            if cell[5]:
                self.title[i] = find(cell[5])
                for k, a, b, _ in self.title[i]:
                    self.names[k].append((i, a, b))
            if cell[6]:
                for k, *_ in find(cell[6]):
                    self.above[k].add(i)

    def of(self, keys, where):
        return {hit for k in keys for hit in where.get(k, ())}

    def single(self):
        """Whether the whole table is one cell with text: then it shows no rows and no columns."""
        if self.lone is None:
            self.lone = sum(1 for _ in islice((x for x in self.grid.cells if not empty(x[4])), 2)) < 2
        return self.lone

    def reach(self, i, way, lenient):
        """The columns (rows) that cell i covers; in the lenient reading also the empty cells after it."""
        r0, c0, r1, c1 = self.grid.cells[i][:4]
        first, last = (c0, c1) if way == "across" else (r0, r1)
        if not lenient or self.grid.spans:
            return first, last
        if self.filled is None:
            self.filled = {(x[0], x[1]) for x in self.grid.cells if not empty(x[4])}
        if way == "across":
            while last + 1 < self.grid.width and (r0, last + 1) not in self.filled:
                last += 1
        else:
            while last + 1 < self.grid.height and (last + 1, c0) not in self.filled:
                last += 1
        return first, last

    def roof(self, keys, way, lenient):
        """column -> the last row of the highest T above it (row -> the last column of the first T beside it)."""
        if (known := self.roofs.get((keys, way, lenient))) is not None:
            return known
        out = {}
        for i, _, _ in self.of(keys, self.at):
            first, last = self.reach(i, way, lenient)
            end = self.grid.cells[i][2 if way == "across" else 3]
            for p in range(first, last + 1):
                if out.get(p, FAR) > end:
                    out[p] = end
        self.roofs[keys, way, lenient] = out
        return out

    def tied(self, t, v, way, whole=True, lenient=False, apart=frozenset()):
        """How many times (a name ties V to T, V stands below or beside T). whole: V must lie inside T; else (for a false
        pair) it is enough that they overlap; but in a row that joins several rows of the file, a value of the row above
        the label is no fault. apart: the keys of the values on the other side of the merged cell's edge than V. A cell
        that holds one of them besides T and V is no name: there the reader ran the columns (rows) together."""

        def name(heads, found, a, b):
            more = [
                (x, y)
                for k, x, y, _ in found
                if k in apart and (y < a or x > b) and k not in v and k not in t
            ]
            return any(last < a and all(x <= last and first <= y for x, y in more) for first, last in heads)

        if not any(k in self.at or k in self.names for k in v):
            return 0, 0
        named, placed = set(), set()
        roof = self.roof(t, way, lenient)
        inside_t, before, lines = self.heading(t)
        above = before if way == "across" else before.keys() | lines
        if not roof and not inside_t and not above:
            return 0, 0
        test = all if whole else any
        for i, a, b in self.of(v, self.at):
            r0, c0, r1, c1 = self.grid.cells[i][:4]
            span, start = (range(c0, c1 + 1), r0) if way == "across" else (range(r0, r1 + 1), c0)
            if i in above or i in inside_t and name(inside_t[i], self.inside[i], a, b) and not self.single():
                named.add(i)
            elif way == "down" and not whole and r0 in self.several:
                continue
            elif roof and test(roof.get(p, FAR) < start for p in span):
                placed.add(i)
        # Both in the names before one value: `Spring / Sales R3C3=101` ties Sales to Spring.
        for i, a, b in self.of(v, self.names):
            if i in before and name(before[i], self.title[i], a, b):
                named.add(self.grid.cells[i][5])
        return len(named), len(placed)

    def heading(self, t):
        """Where T stands in cells and in the names before values (cell -> its first and last words), and the cells below a
        line with T."""
        if (known := self.headings.get(t)) is None:
            inside, before = {}, {}
            for where, out in ((self.at, inside), (self.names, before)):
                for i, a, b in self.of(t, where):
                    out.setdefault(i, []).append((a, b))
            known = self.headings[t] = inside, before, {i for k in t for i in self.above.get(k, ())}
        return known


def wanted_keys(good, bad):
    out = set()
    for p in (*good, *bad):
        out |= p.t | p.v | (p.w or frozenset())
    return out


def finder(good, bad):
    return Finder(wanted_keys(good, bad), set().union(*(p.heads for p in (*good, *bad))))


def places(groups, good, bad, find=None):
    """Where the texts of the pairs stand in the tables of an output."""
    find = find or finder(good, bad)
    return [Hits(g, find) for group in groups for g in group if g.cells]


def counter(hits, lenient=False):
    """A function that gives how many times the tables tie V to T: (by a name, by its place). Only the tables that hold
    both are asked, and each question only once."""
    by, holders, known = defaultdict(set), {}, {}
    for n, h in enumerate(hits):
        for k in (*h.at, *h.names, *h.above):
            by[k].add(n)

    def holding(keys):
        if keys not in holders:
            holders[keys] = set().union(*(by.get(k, ()) for k in keys))
        return holders[keys]

    def times(t, v, way, whole, apart=frozenset()):
        k = t, v, way, whole, apart
        if k not in known:
            found = [hits[n].tied(t, v, way, whole, lenient, apart) for n in holding(t) & holding(v)]
            known[k] = sum(x[0] for x in found), sum(x[1] for x in found)
        return known[k]

    return times


def ties(hits, good, bad, lenient=False):
    """(kept, false): for each pair (false pair) whether the output shows it, as often as it stands there."""
    times = counter(hits, lenient)

    def mark(rows, others, right):
        merges, values = defaultdict(set), defaultdict(set)
        for p in rows:
            merges[p.sign].add((p.merge, p.way))
        for p in others:  # what stands on the other side of the edge of the same merged cell
            values[p.merge, p.way] |= p.v | (p.w or frozenset())
        sets, left, out = {}, {}, []
        for p in rows:
            if p.sign not in left:
                mine = frozenset(merges[p.sign])
                if mine not in sets:  # one set for all pairs of a merged cell
                    sets[mine] = frozenset().union(*(values.get(m, ()) for m in mine))
                named, placed = times(p.t, p.v, p.way, right, sets[mine])
                if right and p.w is not None:  # by its place V counts only with the value of the first column
                    placed = min(placed, sum(times(p.t, p.w, p.way, True, sets[mine])))
                left[p.sign] = named + placed
            out.append(left[p.sign] > 0)
            left[p.sign] -= 1
        return out

    return mark(good, bad, True), mark(bad, good, False)


# ---------------------------------------------------------------------------------------------- the copies of the file


def safe(text):
    return html.escape(text).replace("\n", "<br>").replace("|", "\\|").replace("\r", " ")


def copies(table, find=None):
    """The table in four ways of writing it: right with spans (HTML), right with repeated text, wrong with empty cells
    after the text, wrong without the covered cells. The first shows numbers as the sheet does, the others as stored.
    With `find`, only the rows in which it finds something; of a very wide table, only the columns that hold a cell."""
    rows = set()
    for x in table.cells:
        if x.r not in rows and (find is None or not find.wanted.isdisjoint(x.keys) or find(safe(x.shown))):
            rows.add(x.r)
    rows = sorted(rows)
    if len(rows) * table.cols <= WIDE:
        cols = range(table.cols)
    else:
        cols = sorted({x.c for x in table.cells})
    # (row, column) among these -> (cell, whether it starts here)
    at = {}
    for x in table.cells:
        i0, i1 = bisect_left(rows, x.r), bisect_left(rows, x.r + x.h)
        if i0 < i1:
            j0, j1 = bisect_left(cols, x.c), bisect_left(cols, x.c + x.w)
            for i in range(i0, i1):
                for j in range(j0, j1):
                    at[i, j] = x, (i, j) == (i0, j0), i1 - i0, j1 - j0
    spans, repeated, blank, short = ["<table>"], [], [], []

    for i in range(len(rows)):
        cells, again, once, left = [], [], [], []
        for j in range(len(cols)):
            x, start, h, w = at.get((i, j), (None, True, 1, 1))
            text = safe(x.text) if x else ""
            again.append(text)
            once.append(text if start else "")
            if start:
                span = (f' rowspan="{h}"' if h > 1 else "") + (f' colspan="{w}"' if w > 1 else "")
                cells.append(f"<td{span}>{html.escape(x.shown) if x else ''}</td>")
                left.append(text)
        spans.append("<tr>" + "".join(cells) + "</tr>")
        repeated.append("| " + " | ".join(again) + " |")
        blank.append("| " + " | ".join(once) + " |")
        short.append("| " + " | ".join(left) + " |")
    spans.append("</table>")
    rule = "| " + " | ".join(["---"] * max(1, len(cols))) + " |"
    head = "| " + " | ".join([""] * max(1, len(cols))) + " |"

    def pipes(lines):
        return "\n".join([head, rule, *lines])

    return "\n".join(spans), pipes(repeated), pipes(blank), pipes(short)


COPIES = ("spans", "repeated", "blank", "short")
WIDE = 2_000_000  # cells of a table; above it the columns without a cell are left out of its copies


def copied_files(found, find=None):
    """name -> the whole file in that way."""
    parts = [copies(t, find) for t in found]
    return {name: "\n\n".join(p[i] for p in parts) for i, name in enumerate(COPIES)}


def judged(body, good, bad, form="markdown", find=None, lenient=False):
    """(kept, false) of an output."""
    return ties(places(grids(body, form), good, bad, find), good, bad, lenient)


def countable(good, bad, texts):
    """(pairs, false pairs, what the four copies make of them) that a test can tell: no wrong copy keeps the pair, no right
    copy shows the false one. What falls out changes what is looked for, so the rest is checked again until all of it
    stays."""
    while good:
        fewer, less, seen = checked(good, bad, texts)
        if (len(fewer), len(less)) == (len(good), len(bad)):
            return good, bad, seen
        good, bad = fewer, less
    return [], [], {}


def checked(good, bad, texts):
    find = finder(good, bad)
    seen = {name: judged(texts[name], good, bad, find=find) for name in COPIES}
    keep = [p for i, p in enumerate(good) if not seen["blank"][0][i] and not seen["short"][0][i]]
    lost = {p.sign for i, p in enumerate(good) if seen["blank"][0][i] or seen["short"][0][i]}
    wrong = {p.sign for i, p in enumerate(bad) if seen["spans"][1][i] or seen["repeated"][1][i]}
    # Nor one whose text stands a second time in the file, where it does cover the value, only in the other way.
    times = counter(places(grids(texts["repeated"], "markdown"), good, bad, find))
    other = {"across": "down", "down": "across"}
    wrong |= {p.sign for p in bad if any(times(p.t, p.v, other[p.way], True))}
    # A pair that stands several times falls out as a whole.
    return [p for p in keep if p.sign not in lost], [p for p in bad if p.sign not in wrong], seen


def file_pairs(path, fmt, tally=None):
    """(pairs, false pairs, tables of the file, what its four copies make of them) of one file."""
    found = tables(path, fmt)
    good, bad = pairs(found, tally)
    if not good:
        return [], [], found, {}
    find = finder(good, bad)
    good, bad, seen = countable(good, bad, copied_files(found, find))
    return good, bad, found, {name: shares(good, bad, *marks) for name, marks in seen.items()}


def shares(good, bad, kept, false):
    """Counts of one file: pairs and kept pairs by the shape of the merged cell, false pairs."""
    out = Counter()
    for p, ok in zip(good, kept, strict=True):
        out[p.shape] += 1
        out[p.shape + " kept"] += ok
    for p, wrong in zip(bad, false, strict=True):
        out["false of"] += 1
        out["false"] += wrong
    return dict(out)


def main():
    path, form = Path(sys.argv[1]), sys.argv[3] if len(sys.argv) > 3 else "markdown"
    good, bad, _, seen = file_pairs(path, path.suffix[1:].lower())
    print(len(good), "pairs", len(bad), "false pairs")
    for name, counts in seen.items():
        print(name, counts)
    if len(sys.argv) > 2:
        hits = places(grids(Path(sys.argv[2]).read_text(encoding="utf-8"), form), good, bad)
        kept, false = ties(hits, good, bad)
        lenient = shares(good, bad, *ties(hits, good, bad, lenient=True))
        print("output", shares(good, bad, kept, false), "lenient", lenient)
        for p, ok in zip((*good, *bad), (*kept, *false), strict=True):
            print(int(ok), p)


if __name__ == "__main__":
    main()
