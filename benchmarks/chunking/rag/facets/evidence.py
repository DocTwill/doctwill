"""Match typed facts in a single serialized export, without engine-name branches."""

from __future__ import annotations

import csv
import html
import re
from collections import defaultdict
from functools import lru_cache

from lxml import etree as ET

try:
    from .probes import norm
except ImportError:
    from probes import norm

TABLE = re.compile(r"<table\b[^>]*>.*?</table\s*>", re.IGNORECASE | re.DOTALL)
SEP = re.compile(r"^[\s|:-]+$")
DECIMAL = re.compile(r"([+-]?(?:0|[1-9][0-9]*))\.([0-9]+)\Z")
HEADING = re.compile(r"^#{1,6}\s+(.+)$")
LINK = re.compile(r"!?\[([^\]]*)\]\([^)]*\)")
TAGS = re.compile(r"</?(?:strong|em|br|b|i|u|sup|sub|span)(?:\s[^>]*)?/?>", re.IGNORECASE)
EMPHASIS = re.compile(r"(?<!\w)(\*{1,3}|_{1,3})(?=\S)(.+?)(?<=\S)\1(?!\w)")
# field_binding as the bank has it, matched after links, emphasis and inline tags are taken out of every reader's
# lines alike (table cells lose them already, in field()). Both counts are reported: the first keeps the markup.
PLAIN = "field_binding_plain"
CHARTS = {"chart_triplet", "chart_display"}
# header_row_value with every form of its cell, as shown or as stored (claims/shown.py; decided on 17 December
# 2026): one rule for the four workbook formats, given by with_shown().
SHOWN = "header_row_shown"
DISPLAY = {"chart_display", "row_display", "header_display", "cache_display", "cache_offset", SHOWN}
SCOPED = {"sheet_row_pair", "cross_sheet_cache", "cache_display", "cache_offset"}
ROW_KINDS = DISPLAY | {
    "row_pair",
    "header_row_value",
    "header_row_1024",
    "header_row_4096",
    "sheet_row_pair",
    "vertical_group",
    "stacked_header",
    "grid_anchor",
    "covered_rectangle",
    "cross_sheet_cache",
    "chart_triplet",
}
FEATURES = {
    "explicit_span": "span",
    "formula_binding": "formula",
    "cross_sheet_formula": "formula",
    "chart_range": "ref",
    "defined_range": "ref",
    "module_procedure": "declaration",
    "drawing_bounds": "range",
}


@lru_cache(maxsize=32768)
def canonical(value):
    s = norm(value)
    if "." in s and (m := DECIMAL.fullmatch(s)):
        s = (m[1] + "." + m[2].rstrip("0")).rstrip(".")
    return s


def with_plain(facets):
    """The bank's facets, and PLAIN beside field_binding: the same label and value facts."""
    if "field_binding" in facets and PLAIN not in facets:
        return {**facets, PLAIN: facets["field_binding"]}
    return facets


def with_shown(facets, forms):
    """The facets, and SHOWN beside header_row_value: its facts, each cell given in every form of `forms` (one list
    per fact, in the bank's order, from claims/shown.py's shown.jsonl.gz). No forms: the facets unchanged."""
    facts = facets.get("header_row_value")
    if not facts or forms is None:
        return facets
    if len(forms) != len(facts):
        raise ValueError(f"{len(forms)} forms for {len(facts)} facts of header_row_value")
    return {**facets, SHOWN: [([*vals[:-1], "\x1f".join(f)], loc) for (vals, loc), f in zip(facts, forms)]}


def unmarked(line):
    """A text line without links (their text stays), emphasis and inline tags."""
    if "&" in line:
        line = html.unescape(line)
    if "<" in line:
        line = TAGS.sub(" ", line)
    if "](" in line:
        line = LINK.sub(r"\1", line)
    while True:
        bare = EMPHASIS.sub(r"\2", line)
        if bare == line:
            return line
        line = bare


def field(text):
    if "&" in text:
        text = html.unescape(text)
    if "<" in text:
        text = TAGS.sub(" ", text)
    if "](" in text:
        text = LINK.sub(r"\1", text)
    if "*" in text:
        text = text.strip().strip("*")
    return canonical(text.strip())


def html_rows(fragment, spans):
    root = ET.fromstring(fragment.encode(), ET.HTMLParser(no_network=True, recover=True, encoding="utf-8"))
    if root is None:
        return
    prior = {}
    for r, tr in enumerate(root.iter("tr")):
        current = {k: v for k, v in prior.items() if v[0] > r}
        col = 0
        for cell in tr:
            if cell.tag not in ("td", "th"):
                continue
            value = field("".join(cell.itertext()))
            try:
                height = int(cell.get("rowspan", "1"))
                width = int(cell.get("colspan", "1"))
            except ValueError:
                return
            if not 1 <= width <= 16384 or not 1 <= height <= 1048576:
                return
            while col in current:
                col += 1
            if col + width > 16384:
                return
            if height > 1 or width > 1:
                spans.add((value, str(height), str(width)))
            for j in range(col, col + width):
                current[j] = (r + height, value)
            col += width
        prior = current
        yield [current.get(j, (0, ""))[1] for j in range(max(current, default=-1) + 1)]


def text_rows(text, fmt):
    """Yield (channel, raw fields). Markdown, TSV, vertical tab cells and original CSV."""
    vertical = []
    for line in text.splitlines():
        if fmt == "ods" and line.startswith("\t") and "\t" not in line.lstrip("\t"):
            # ODF plain-text dumps can put each cell on a separate indented
            # line. The empty indented line terminates a logical record.
            if line.strip():
                vertical.append(line.lstrip("\t"))
            elif vertical:
                yield "vertical", vertical
                vertical = []
            continue
        if fmt in {"doc", "docx", "odt", "rtf"} and line.startswith("\t") and line.count("\t") == 1:
            vertical.append(line[1:])
            continue
        if vertical:
            yield "vertical", vertical
            vertical = []
        stripped = line.strip()
        if stripped.startswith("|") and stripped.endswith("|"):
            if SEP.fullmatch(stripped) and "-" in stripped:
                continue
            body = stripped[1:-1]
            fields = (
                body.split("|")
                if "\\|" not in body
                else [c.replace("\\|", "|") for c in re.split(r"(?<!\\)\|", body)]
            )
            yield "pipe", fields
        elif "\t" in line:
            # TSV source preserves its leading empty field. Spreadsheet exporters
            # may insert a tab before every row, an additional empty first cell.
            fields = line.split("\t")
            if fields and not fields[0] and fmt != "tsv":
                fields = fields[1:]
            yield "tab", fields
        elif fmt == "csv" and "," in stripped:
            try:
                yield "csv", next(csv.reader([line]))
            except csv.Error:
                yield "line", [stripped]
        else:
            yield "line", [stripped]
    if vertical:
        yield "vertical", vertical


class Match:
    def __init__(self, facets):
        facets = with_plain(facets)
        self.requests = {
            k: [tuple(canonical(v) for v in vals) for vals, _ in pairs] for k, pairs in facets.items()
        }
        self.aliases = {
            (k, i): {canonical(x) for x in vals[-1].split("\x1f")}
            for k, pairs in facets.items()
            if k in DISPLAY
            for i, (vals, _) in enumerate(pairs)
        }
        self.matches = defaultdict(set)
        self.signals = set()
        self.anchors = defaultdict(list)
        self.columns = set()
        self.scope_names = set()
        self.chart = defaultdict(set)
        for k, requests in self.requests.items():
            for i, v in enumerate(requests):
                if k in {"row_pair", "row_display"}:
                    self.anchors[v[0]].append((k, i, v))
                elif k.startswith("header_row") or k == "header_display":
                    self.columns.add(v[1])
                    self.anchors[v[0]].append((k, i, v))
                elif k in SCOPED:
                    self.anchors[v[1]].append((k, i, v))
                    self.scope_names.add(v[0])
                elif k == "vertical_group":
                    self.anchors[v[0]].append((k, i, v))
                elif k == "stacked_header":
                    self.columns.update(v[:2])
                    self.anchors[v[2]].append((k, i, v))
                elif k in CHARTS:
                    for value in self.aliases.get((k, i), (v[2],)):
                        self.chart[v[0]].add((v[1], value, k, i))
                    self.columns.update(v[:2])
                    self.anchors[v[0]].append((k, i, v))
                    self.anchors[v[1]].append((k, i, v))
        self.scope = ""
        self.headers = {}
        self.position = 0
        self.grid = []
        self.spans = set()
        self.cats = []
        self.channel = ""
        self.seeking_rows = bool(set(facets) & ROW_KINDS)

    def reset(self, channel):
        self.headers.clear()
        self.position = 0
        self.channel = channel

    def vector(self, name, categories, values):
        if len(categories) != len(values) or not values:
            return
        pairs = set(zip(categories, values))
        for cat, value, k, i in self.chart[name]:
            if (cat, value) in pairs:
                self.matches[k].add(i)

    def chart_line(self, text):
        if len(text) > 65536:
            return
        if ":" in text and "," in text:
            title, tail = text.split(":", 1)
            name = field(title)
            fields = [field(s) for s in tail.split(",")]
            if name in {"categories", "category", "labels"}:
                self.cats = fields
            elif name in self.chart and self.cats:
                self.vector(name, self.cats, fields)
            else:
                self.cats = []
        else:
            self.cats = []
        if "," in text or "\t" in text:
            fields = [field(s) for s in text.rstrip("\t").split("\t" if "\t" in text else ",")]
            starts = [i for i, x in enumerate(fields) if x in self.chart]
            for i, j in zip(starts, starts[1:] + [len(fields)]):
                vec = fields[i + 1 : j]
                if len(vec) % 2 == 0 and len(vec) > 0:
                    n = len(vec) // 2
                    self.vector(fields[i], vec[:n], vec[n:])

    def row(self, cells):
        if not any(cells):
            if self.grid and len(self.grid) < 256:
                self.grid.append(cells)
            return
        if len(cells) > 1:
            self.signals.add("rows")
        if ("grid_anchor" in self.requests or "covered_rectangle" in self.requests) and len(self.grid) < 256:
            self.grid.append(cells)
        lefts = self.anchors.keys() & set(cells)
        if lefts:
            for left in lefts:
                start = cells.index(left)
                for k, i, values in self.anchors[left]:
                    if i in self.matches[k]:
                        continue
                    acceptable = self.aliases.get((k, i), (values[-1],))
                    if not any(v in cells for v in acceptable):
                        continue
                    for j, value in enumerate(cells):
                        if j <= start or value not in acceptable:
                            continue
                        if k == "cache_offset" and j - start != int(values[2]):
                            continue
                        if k in SCOPED and self.scope != values[0]:
                            continue
                        if k == "vertical_group" and values[1] not in cells[start + 1 : j]:
                            continue
                        if k.startswith("header_row") or k == "header_display":
                            anchor = self.headers.get((j, values[1]))
                            if anchor is None:
                                continue
                            if k in {"header_row_1024", "header_row_4096"} and self.position + sum(
                                len(c) + 1 for c in cells[: j + 1]
                            ) - anchor > int(k.rsplit("_", 1)[1]):
                                continue
                        if k == "stacked_header":
                            top = self.headers.get((j, values[0]))
                            leaf = self.headers.get((j, values[1]))
                            if top is None or leaf is None or not top < leaf:
                                continue
                        if k in CHARTS:
                            other = values[0] if left == values[1] else values[1]
                            if (j, other) not in self.headers:
                                continue
                        self.matches[k].add(i)
                        break
        if self.columns:
            for j, value in enumerate(cells):
                if value in self.columns:
                    self.headers[j, value] = self.position
                self.position += len(value) + 1

    def text(self, text, fmt):
        previous_empty = False
        for channel, fields in text_rows(text, fmt):
            if channel == "line":
                line = fields[0]
                if not line and not previous_empty and self.channel in {"vertical", "tab"}:
                    previous_empty = True
                    continue
                self.reset("")
                if not line:
                    continue
                if self.scope_names:
                    m = HEADING.match(line)
                    name = field(m[1] if m else line)
                    self.scope = name
                    if m or name in self.scope_names:
                        self.signals.add("scope")
                if self.chart:
                    self.chart_line(line)
                continue
            previous_empty = False
            self.cats = []
            if self.channel != channel:
                self.reset(channel)
            cells = [field(x) for x in fields]
            self.row(cells)
            if self.chart and channel == "tab":
                self.chart_line("\t".join(fields))

    def check_grid(self):
        for k in ("grid_anchor", "covered_rectangle"):
            for i, values in enumerate(self.requests.get(k, [])):
                r, c = map(int, values[:2])
                h, w = (1, 1) if k == "grid_anchor" else map(int, values[2:4])
                if r + h - 1 <= len(self.grid) and all(
                    len(row) >= c + w - 1 and all(x == values[-1] for x in row[c - 1 : c + w - 1])
                    for row in self.grid[r - 1 : r + h - 1]
                ):
                    self.matches[k].add(i)
        if self.spans:
            self.signals.add("span")
        for i, vals in enumerate(self.requests.get("explicit_span", [])):
            if vals in self.spans:
                self.matches["explicit_span"].add(i)

    def structural(self, text):
        if "field_binding" in self.requests:
            raw = [x for x in text.splitlines() if x.strip()]
            for kind, lines in (("field_binding", map(norm, raw)), (PLAIN, (norm(unmarked(x)) for x in raw))):
                lines = list(lines)
                for i, (key, value) in enumerate(self.requests[kind]):
                    pair = re.compile(
                        r"(?<!\w)" + re.escape(key) + r"[\s:=：|*_]+?" + re.escape(value) + r"(?!\w)"
                    )
                    if any(key in l and pair.search(l) for l in lines):
                        self.matches[kind].add(i)
        features = self.requests.keys() & FEATURES.keys() - {"explicit_span"}
        if not features:
            return
        if "!" in text and re.search(r"!\$?[A-Za-z]{1,3}\$?\d+", text):
            self.signals.add("ref")
        if re.search(r"\$?[A-Za-z]{1,3}\$?\d+:\$?[A-Za-z]{1,3}\$?\d+", text):
            self.signals.add("range")
        if re.search(r"(?:^|[\s|])=(?:[\w'$]+[!(\d]|[A-Z]{1,3}\d+)|<f[ >]", text):
            self.signals.add("formula")
        if re.search(r"\b(?:Sub|Function)\s+\w+\s*\(", text, re.IGNORECASE):
            self.signals.add("declaration")
        for kind in features:
            if FEATURES[kind] not in self.signals:
                continue
            for i, values in enumerate(self.requests[kind]):
                # Require owner, address or declaration, and payload in one
                # source line. Looser document-wide token presence is unsafe.
                if kind == "module_procedure":
                    mod, decl, ident = values
                    tokens = (mod, decl + " " + ident + "(")
                else:
                    tokens = values
                required = [re.compile(r"(?<!\w)" + re.escape(v) + r"(?!\w)") for v in tokens[:-1]]
                payload = re.compile(
                    r"(?<!\w)" + re.escape(tokens[-1]) + ("" if kind == "module_procedure" else r"(?!\w)")
                )
                for line in map(norm, text.splitlines()):
                    if len(line) > 1024 or not payload.search(line):
                        continue
                    # A target reference can itself contain the source coordinate.
                    context = payload.sub(" ", line)
                    if all(p.search(context) for p in required):
                        self.matches[kind].add(i)
                        break

    def run(self, text, fmt):
        self.structural(text)
        if self.seeking_rows or "explicit_span" in self.requests:
            end = 0
            for table in TABLE.finditer(text):
                if self.seeking_rows:
                    self.text(text[end : table.start()], fmt)
                self.reset("html")
                for row in html_rows(table.group(0), self.spans):
                    if self.seeking_rows:
                        self.row(row)
                self.reset("")
                end = table.end()
            if self.seeking_rows:
                self.text(text[end:], fmt)
            self.check_grid()
        result = {}
        for k in self.requests:
            channel = FEATURES.get(k, "rows" if k in ROW_KINDS and k not in CHARTS else None)
            observable = channel is None or channel in self.signals
            if k in SCOPED:
                observable = observable and "scope" in self.signals
            result[k] = len(self.matches[k]) if observable else None
        return result
