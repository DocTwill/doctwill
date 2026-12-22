"""Which values a reader's output still ties to a merged cell: rule 15 of CONDITIONS-032.md.

`grids()` reads the tables of an output, whoever wrote it: HTML and XHTML tables with their spans, pipe tables, the
passages of doctwill.ingest() with cell addresses (`R1C3:R1C4=Spring`) or with rows (`North | Oslo | 101`), and lists of
cells from structured output. `ties()` finds in them the pairs that merged_truth.py takes from the file itself. A cell of
the output stands for a text of the file when their letters and digits are the same, or when the text is one part of a
joined name (`2023 / Revenue`, `2023 - Revenue`, `2023.Revenue`, `Revenue: 101`).

`copies()` writes the tables of the file in four ways: right with spans, right with repeated text, wrong with the text
once and empty cells, wrong with the covered cells left out. `countable()` drops the pairs that a wrong copy would keep and
the false pairs that a right copy would show, the same for every reader.
"""

from __future__ import annotations

import html
import json
import re
import sys
from collections import Counter, defaultdict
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
    """Which of the wanted keys stand in a text, and in which of its parts."""

    def __init__(self, wanted):
        self.wanted, self.known = wanted, {}

    def __call__(self, raw):
        """[(key, first part, last part)]; the whole text is one run of all its parts."""
        if (hit := self.known.get(raw)) is not None:
            return hit
        text = plain(raw)
        out = {}
        parts = [p for p in PART.split(text) if key(p)] if len(text) < 4000 else [text]
        n = len(parts)
        for k in forms(text) & self.wanted:
            out[k] = (0, max(0, n - 1))
        if n > 1:
            # Every run of neighbouring parts; of a long list only the short runs.
            for size in range(1, n) if n <= 12 else (1, 2, 3):
                for i in range(n - size + 1):
                    run = "\n".join(parts[i : i + size])
                    found = forms(run) if size == 1 else {"t:" + key(run)}
                    for k in found & self.wanted:
                        out.setdefault(k, (i, i + size - 1))
        hit = [(k, a, b) for k, (a, b) in out.items()]
        self.known[raw] = hit
        return hit


# -------------------------------------------------------------------------------------------- the tables of an output


class Grid:
    """Cells (row, column, last row, last column, text, names, above): `names` are the joined names that a passage writes
    before the value, `above` the labels in the line right above. `spans`: the table marks its merged cells."""

    __slots__ = ("cells", "height", "spans", "width")

    def __init__(self, cells, spans, width, height):
        self.cells, self.spans, self.width, self.height = cells, spans, width, height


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
RULE = re.compile(r"\s*:?-+:?\s*")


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


def pipe_tables(text):
    lines, i = text.split("\n"), 0
    while i < len(lines):
        if "|" not in lines[i]:
            i += 1
            continue
        block = []
        while i < len(lines) and "|" in lines[i]:
            block.append(bars(lines[i]))
            i += 1
        rules = [k for k, row in enumerate(block) if row and all(RULE.fullmatch(c) for c in row)]
        if not rules:
            continue
        # The line above a rule opens a table: two tables can follow each other without an empty line.
        starts = [k - 1 for k in rules if k]
        for k, start in enumerate(starts):
            end = starts[k + 1] if k + 1 < len(starts) else len(block)
            rows = [row for j, row in enumerate(block[start:end], start) if j not in rules]
            rows[0] = named_once(rows[0])
            yield rows_grid(rows)


def markdown_grids(text):
    found, rest = html_tables(text) if "<t" in text or "<T" in text else ([], text)
    return [found + list(pipe_tables(rest))]


PLACE = re.compile(r"(?:^|(?<=\| ))(?:(?P<names>[^|]*?) )?R(\d+)C(\d+)(?::R(\d+)C(\d+))?=")
SHEET = re.compile(r"(?:.*!)?\$?[A-Z]{1,3}\$?\d+(?::\$?[A-Z]{1,3}\$?\d+)?(?: \u203a .*)?")


def passage_grids(text):
    """The tables of one passage of ingest()."""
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
    pipes = list(pipe_tables(rest))
    if pipes:
        return found + pipes
    # Rows of a worksheet: each table below a line with its place, then lines with bars.
    for block in re.split(r"\n\s*\n", rest):
        lines = block.split("\n")
        if lines and SHEET.fullmatch(lines[0].strip()):
            lines = lines[1:]
        rows = [bars(line) for line in lines]
        if any(len(row) > 1 for row in rows):
            found.append(rows_grid(rows))
    return found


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
        return [passage_grids(p) for p in json.loads(body)]
    if form == "structured":
        return structured_grids(body)
    return markdown_grids(body)


# ------------------------------------------------------------------------------------------------------------ the ties


class Hits:
    """Where the wanted texts stand in one table."""

    def __init__(self, grid, find, lenient):
        self.grid, self.lenient = grid, lenient and not grid.spans
        self.at = defaultdict(list)  # key -> [(cell number, first part, last part)]
        self.names = defaultdict(
            list
        )  # key -> [(cell number, first part, last part)] in the names before a value
        self.above = defaultdict(set)  # key -> cell numbers under a line that holds it
        for i, cell in enumerate(grid.cells):
            for k, a, b in find(cell[4]):
                self.at[k].append((i, a, b))
            if cell[5]:
                for k, a, b in find(cell[5]):
                    self.names[k].append((i, a, b))
            if cell[6]:
                for k, _, _ in find(cell[6]):
                    self.above[k].add(i)
        self.filled, self.roofs = None, {}

    def of(self, keys, where):
        return {hit for k in keys for hit in where.get(k, ())}

    def reach(self, i, way):
        """The columns (rows) that cell i covers; in the lenient reading also the empty cells after it."""
        r0, c0, r1, c1 = self.grid.cells[i][:4]
        first, last = (c0, c1) if way == "across" else (r0, r1)
        if not self.lenient:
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

    def roof(self, keys, way):
        """column -> the last row of the highest T above it (row -> the last column of the first T beside it)."""
        if (known := self.roofs.get((keys, way))) is not None:
            return known
        out = {}
        for i, _, _ in self.of(keys, self.at):
            first, last = self.reach(i, way)
            end = self.grid.cells[i][2 if way == "across" else 3]
            for p in range(first, last + 1):
                if out.get(p, FAR) > end:
                    out[p] = end
        self.roofs[keys, way] = out
        return out

    def tied(self, t, v, way, whole=True):
        """How many times V stands below (beside) T. whole: V must lie inside T; else it is enough that they overlap."""
        out = set()
        roof = self.roof(t, way)
        inside_t = defaultdict(list)
        for i, a, b in self.of(t, self.at):
            inside_t[i].append((a, b))
        named_t = {i for i, _, _ in self.of(t, self.names)} if way == "across" else self.of_above(t)
        for i, a, _ in self.of(v, self.at):
            r0, c0, r1, c1 = self.grid.cells[i][:4]
            places, start = (range(c0, c1 + 1), r0) if way == "across" else (range(r0, r1 + 1), c0)
            test = all if whole else any
            if (
                roof
                and test(roof.get(p, FAR) < start for p in places)
                or any(last < a for _, last in inside_t.get(i, ()))
                or i in named_t
            ):
                out.add(i)
        # Both in the names before one value: `Spring / Sales R3C3=101` ties Sales to Spring.
        before = defaultdict(list)
        for i, _, b in self.of(t, self.names):
            before[i].append(b)
        for i, a, _ in self.of(v, self.names):
            if any(b < a for b in before.get(i, ())):
                out.add(("names", self.grid.cells[i][5]))
        return len(out)

    def of_above(self, keys):
        return {i for k in keys for i in self.above.get(k, ())}


def wanted_keys(good, bad):
    out = set()
    for p in (*good, *bad):
        out |= p.t | p.v | (p.w or frozenset())
    return out


def ties(groups, good, bad, lenient=False, find=None):
    """(kept, false): for each pair (false pair) whether the output shows it, as often as it stands there."""
    find = find or Finder(wanted_keys(good, bad))
    hits = [Hits(g, find, lenient) for group in groups for g in group if g.cells]
    known = {}

    def times(t, v, way, whole):
        k = t, v, way, whole
        if k not in known:
            known[k] = sum(h.tied(t, v, way, whole) for h in hits)
        return known[k]

    def mark(rows, right):
        left, out = {}, []
        for p in rows:
            if p.sign not in left:
                n = times(p.t, p.v, p.way, right)
                if right and p.w is not None:
                    n = min(n, times(p.t, p.w, p.way, True))
                left[p.sign] = n
            out.append(left[p.sign] > 0)
            left[p.sign] -= 1
        return out

    return mark(good, True), mark(bad, False)


# ---------------------------------------------------------------------------------------------- the copies of the file


def copies(table):
    """The table in four ways of writing it: right with spans (HTML), right with repeated text, wrong with empty cells
    after the text, wrong without the covered cells. The first shows numbers as the sheet does, the others as stored."""
    rows = defaultdict(list)
    for x in table.cells:
        rows[x.r].append(x)
    covered = {}
    for x in table.cells:
        if x.h * x.w > 1:
            for r in range(x.r, x.r + x.h):
                for c in range(x.c, x.c + x.w):
                    covered[r, c] = x
    single = {(x.r, x.c): x for x in table.cells if x.h * x.w == 1}
    spans, repeated, blank, short = ["<table>"], [], [], []

    def safe(text):
        return html.escape(text).replace("\n", "<br>").replace("|", "\\|").replace("\r", " ")

    for r in range(table.rows):
        cells, again, once, left = [], [], [], []
        for c in range(table.cols):
            x = covered.get((r, c))
            if x is None:
                y = single.get((r, c))
                cells.append(f"<td>{html.escape(y.shown) if y else ''}</td>")
                for row in (again, once, left):
                    row.append(safe(y.text) if y else "")
                continue
            again.append(safe(x.text))
            start = (x.r, x.c) == (r, c)
            once.append(safe(x.text) if start else "")
            if start:
                span = (f' rowspan="{x.h}"' if x.h > 1 else "") + (f' colspan="{x.w}"' if x.w > 1 else "")
                cells.append(f"<td{span}>{html.escape(x.shown)}</td>")
                left.append(safe(x.text))
        spans.append("<tr>" + "".join(cells) + "</tr>")
        repeated.append("| " + " | ".join(again) + " |")
        blank.append("| " + " | ".join(once) + " |")
        short.append("| " + " | ".join(left) + " |")
    spans.append("</table>")
    rule = "| " + " | ".join(["---"] * max(1, table.cols)) + " |"
    head = "| " + " | ".join([""] * max(1, table.cols)) + " |"

    def pipes(lines):
        return "\n".join([head, rule, *lines])

    return "\n".join(spans), pipes(repeated), pipes(blank), pipes(short)


COPIES = ("spans", "repeated", "blank", "short")


def copied_files(found):
    """name -> the whole file in that way."""
    parts = [copies(t) for t in found]
    return {name: "\n\n".join(p[i] for p in parts) for i, name in enumerate(COPIES)}


def countable(good, bad, texts):
    """(pairs, false pairs) that a test can tell: no wrong copy keeps the pair, no right copy shows the false one."""
    find = Finder(wanted_keys(good, bad))
    seen = {name: ties(markdown_grids(texts[name]), good, bad, find=find) for name in COPIES}
    keep = [p for i, p in enumerate(good) if not seen["blank"][0][i] and not seen["short"][0][i]]
    lost = {p.sign for i, p in enumerate(good) if seen["blank"][0][i] or seen["short"][0][i]}
    wrong = {p.sign for i, p in enumerate(bad) if seen["spans"][1][i] or seen["repeated"][1][i]}
    # A pair that stands several times falls out as a whole.
    return [p for p in keep if p.sign not in lost], [p for p in bad if p.sign not in wrong]


def file_pairs(path, fmt, tally=None):
    """(pairs, false pairs, tables of the file, the four copies) of one file."""
    found = tables(path, fmt)
    good, bad = pairs(found, tally)
    if not good:
        return [], [], found, {}
    texts = copied_files([t for t in found if any(x.h * x.w > 1 for x in t.cells)])
    good, bad = countable(good, bad, texts)
    if not good:
        bad = []
    return good, bad, found, texts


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
    good, bad, _, texts = file_pairs(path, path.suffix[1:].lower())
    print(len(good), "pairs", len(bad), "false pairs")
    for name in COPIES if good else ():
        print(name, shares(good, bad, *ties(markdown_grids(texts[name]), good, bad)))
    if len(sys.argv) > 2:
        groups = grids(Path(sys.argv[2]).read_text(encoding="utf-8"), form)
        kept, false = ties(groups, good, bad)
        print(
            "output",
            shares(good, bad, kept, false),
            "lenient",
            shares(good, bad, *ties(groups, good, bad, lenient=True)),
        )
        for p, ok in zip((*good, *bad), (*kept, *false), strict=True):
            print(int(ok), p)


if __name__ == "__main__":
    main()
