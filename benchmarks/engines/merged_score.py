"""Compare one source grid to exported cells, without inferring spans from repeated text."""

import html
import json
import re
from collections import Counter

from lxml.html import fromstring

TABLE = re.compile(r"<table\b[^>]*>.*?</table>", re.IGNORECASE | re.DOTALL)
TAG = re.compile(r"<!--.*?-->|</?[A-Za-z][^<>]*>", re.DOTALL)
# The generator only emits compact alphanumeric labels, integers and percentages.
TOKEN = re.compile(r"[a-zA-Z]+[0-9]*|[0-9]+(?:\.[0-9]+)?%?")


def clean(value):
    return " ".join(html.unescape(value).strip(" \n\t*_").split())


def html_table(raw):
    rows = fromstring(raw).xpath(".//tr")
    taken, cells = set(), []
    for r, row in enumerate(rows):
        c = 0
        for cell in row.xpath("./th|./td"):
            while (r, c) in taken:
                c += 1
            h, w = int(cell.get("rowspan", 1)), int(cell.get("colspan", 1))
            if not (0 < h <= 512 and 0 < w <= 512 and h * w <= 4096):
                raise ValueError("Invalid span")
            tile = {(y, x) for y in range(r, r + h) for x in range(c, c + w)}
            if taken & tile:
                raise ValueError("Overlapping spans")
            taken.update(tile)
            cells.append((r, c, h, w, cell.text_content()))
            c += w
    return len(rows), max((x + 1 for _, x in taken), default=0), cells


def markdown_tables(text):
    # Single-level HTML or pipe tables. Ground truth contains no literal pipe characters.
    for match in TABLE.finditer(text):
        yield html_table(match.group())
    lines = TABLE.sub("\n", text).splitlines()
    i = 0
    while i < len(lines):
        if "|" not in lines[i]:
            i += 1
            continue
        rows = []
        while i < len(lines) and "|" in lines[i]:
            line = lines[i].strip().removeprefix("|").removesuffix("|")
            rows.append([clean(TAG.sub(" ", s)) for s in line.split("|")])
            i += 1
        if len(rows) < 2 or not all(re.fullmatch(r":?-+:?", v) for v in rows[1]):
            continue
        del rows[1]
        # Some exporters synthesize a blank header to satisfy Markdown's header rule.
        if not any(rows[0]):
            del rows[0]
        yield (
            len(rows),
            max(map(len, rows), default=0),
            [(r, c, 1, 1, s) for r, row in enumerate(rows) for c, s in enumerate(row)],
        )


def anchors(cells):
    return Counter((r, c, h, w, clean(s)) for r, c, h, w, s in cells if h * w > 1 or clean(s))


def kind(h, w):
    return "both" if min(h, w) > 1 else "vertical" if h > 1 else "horizontal"


def compare_grid(expected, tables, visible):
    """One expected table. Index predictions by table so split tables cannot reuse origin (0,0)."""
    n, m, cells = expected
    wanted = anchors(cells)
    rendered = [anchors(t[2]) for t in tables]
    first = rendered[0] if rendered else Counter()

    def positions(items):
        return Counter((r, c, s) for r, c, _, _, s in items.elements() if s)

    def spans(grids):
        return Counter(
            (i, r, c, h, w) for i, t in enumerate(grids) for r, c, h, w, _ in t.elements() if h * w > 1
        )

    source = Counter(s for *_, s in wanted.elements() if s)
    found = Counter(TOKEN.findall(visible))
    predicted = spans(rendered)
    gold = spans([wanted])
    matched = predicted & gold
    result = {
        "tables": len(tables),
        "labels": source.total(),
        "found": (source & found).total(),
        "positioned": (positions(wanted) & positions(first)).total(),
        "expected": gold.total(),
        "predicted": predicted.total(),
        "matched": matched.total(),
        "labeled_merges": sum(h * w > 1 for _, _, h, w, _ in (first & wanted).elements()),
        "exact": int(len(tables) == 1 and tuple(tables[0][:2]) == (n, m) and wanted == first),
    }
    for group in ("horizontal", "vertical", "both"):
        for name, counter in [("expected", gold), ("matched", matched)]:
            result[group + "_" + name] = sum(kind(h, w) == group for *_, h, w in counter.elements())
    return result


def score(expected, body, mode):
    if mode == "native":
        tables = json.loads(body) if body else []
        visible = " ".join(s for _, _, cells in tables for *_, s in cells)
    else:
        tables = list(markdown_tables(body))
        visible = html.unescape(TAG.sub(" ", body))
    return compare_grid(expected, tables, visible)
