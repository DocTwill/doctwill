"""Build linked facts without opening a single engine export."""

from __future__ import annotations

import hashlib
import json
import re
import sqlite3
import sys
import unicodedata
from collections import defaultdict
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT))
from benchmarks.qa import office, sheets

GRIDS = {"merged", "earlier-grids"}
CONTROLS = GRIDS | {"offline", "field-controls", "matched"}
FORMATS = sheets.FORMATS | office.FORMATS
ROW_COLUMN = re.compile(r"aligns with “(.+?)” in ([A-Z]+\d+) and falls below “(.+?)” in ([A-Z]+\d+)\?$")
ROW = re.compile(r"on the row with “(.+?)” in ([A-Z]+\d+), what is stored")
LOCATION = re.compile(r"(?:\| '((?:[^']|'')+)'!|\()([A-Z]+\d+)(?::([A-Z]+\d+))?\)?$")
LINK = re.compile(r"(?:'((?:[^']|'')+)'|([\w.]+))!\$?[A-Z]{1,3}(?:\$?\d+|:\$?[A-Z]{1,3}\b)", re.IGNORECASE)


def norm(value):
    return " ".join(unicodedata.normalize("NFKC", str(value)).casefold().split())


def cross_reference(formula, owner):
    # Quoted Excel strings may contain text like "See Sales!D7". External
    # workbook links and structured references need a separate resolver.
    if "[" in formula:
        return False
    expression = re.sub(r'"(?:[^"]|"")*"', "", formula)
    return any(norm((m[1] or m[2]).replace("''", "'")) != norm(owner) for m in LINK.finditer(expression))


def label(s):
    return 2 <= len(s) <= 90 and any(c.isalpha() for c in s)


OFFICIAL = {
    r["file"]
    for r in map(json.loads, (ROOT / "benchmarks/complete/manifests/rich.jsonl").read_text().splitlines())
    if r["group"] == "official"
}


def cohort(group, name):
    if group in CONTROLS:
        return "control"
    if group in {"government", "original", "holdout", "workbooks"} or name in OFFICIAL:
        return "public"
    return "mixed"


class Bank:
    def __init__(self):
        self.groups = defaultdict(dict)
        self.offsets = {}
        self.chart_styles = {}

    def add(self, facet, loc, *values):
        key = tuple(norm(x) for x in values)
        if not all(key) or any(len(x) > 512 for x in key):
            return
        self.groups[facet].setdefault(key, loc)

    def row(self, loc, left, value, header="", sheet=""):
        left, value, header = map(norm, (left, value, header))
        if not label(left) or not value or len(value) > 140 or value == left:
            return
        self.add("row_pair", loc, left, value)
        if sheet:
            self.add("sheet_row_pair", loc, sheet, left, value)
        if label(header) and len({left, header, value}) == 3:
            for kind in ("header_row_value", "header_row_1024", "header_row_4096"):
                self.add(kind, loc, left, header, value)

    def limited(self, limit=32):
        result = {}
        for facet, items in sorted(self.groups.items()):
            pairs = sorted(items.items())
            if len(pairs) > limit:
                pairs = [pairs[int((i + 0.5) * len(pairs) / limit)] for i in range(limit)]
            result[facet] = pairs
        return result


def table_facts(bank, table, grid):
    """Count an anchor once. Resolve vertical and horizontal coverage before relating headers."""
    rows = defaultdict(list)
    for c in table.cells:
        value = norm(c.value)
        if not value or len(value) > 140:
            continue
        loc = f"{table.loc}/{c.address}"
        if grid:
            bank.add("grid_anchor", loc, c.row, c.col, value)
        if c.height * c.width > 1:
            bank.add("explicit_span", loc, value, c.height, c.width)
            if grid:
                bank.add("covered_rectangle", loc, c.row, c.col, c.height, c.width, value)
        rows[c.row].append(c)
    # Use only the first compact, textual band as a potential column heading.
    h = next(
        (
            r
            for r, cs in rows.items()
            if r <= 8 and len(cs) >= 2 and sum(label(norm(c.value)) for c in cs) >= 0.75 * len(cs)
        ),
        None,
    )
    heads = {}
    if h:
        for c in rows[h]:
            if label(norm(c.value)) and c.width <= 256:
                for col in range(c.col, c.col + c.width):
                    heads[col] = c
    groups = {}
    for r, cs in rows.items():
        for c in cs:
            if c.col == 1 and 1 < c.height <= 1000 and label(norm(c.value)):
                for rr in range(r, r + c.height):
                    groups[rr] = c
        for c in cs[1:]:
            left = cs[0]
            if left.col >= c.col or not label(norm(left.value)):
                continue
            loc = f"{table.loc}/{c.address}"
            above = heads.get(c.col)
            title = above.value if above and above.row + above.height <= r else ""
            bank.row(loc, left.value, c.value, title)
            group = groups.get(r)
            if group and group.row < r and len({group.value, left.value, c.value}) == 3:
                bank.add("vertical_group", loc, group.value, left.value, c.value)
            if above and title and above.width > 1 and r > h + 1:
                child = next((v for v in rows.get(h + 1, []) if v.col == c.col and v.width == 1), None)
                if child and label(norm(child.value)) and len({title, child.value, left.value, c.value}) == 4:
                    bank.add("stacked_header", loc, title, child.value, left.value, c.value)


def point_map(section):
    if section is None or section.find(".//{*}lvl") is not None:
        return {}
    return {p.get("idx"): p.findtext("{*}v", "") for p in section.iter("{*}pt") if p.get("idx")}


def chart_facts(bank, path):
    # Follow embedded chart relationships, ignoring unattached parts and external references.
    with ZipFile(path) as z:
        if not any("/charts/" in name for name in z.namelist()):
            return
        if path.suffix == ".docx":
            parts = ["word/document.xml"]
        elif path.suffix == ".pptx":
            rels = sheets.part_rels(z, "ppt/presentation.xml")
            parts = [
                rels.get(sheets.rel_id(el))
                for el in office.xml(z, "ppt/presentation.xml").findall("{*}sldIdLst/{*}sldId")
            ]
        else:
            rels = sheets.part_rels(z, "xl/workbook.xml")
            parts = []
            for s in office.xml(z, "xl/workbook.xml").findall("{*}sheets/{*}sheet"):
                p = rels.get(sheets.rel_id(s))
                if not p or s.get("state", "visible") not in {"visible", "show"}:
                    continue
                parts.extend(
                    part
                    for part in sheets.part_rels(z, p).values()
                    if part.startswith("xl/drawings/") and part.endswith(".xml")
                )
        for part in parts:
            if part not in z.NameToInfo:
                continue
            obj = office.xml(z, part)
            if obj.get("show") in ("0", "false"):
                continue
            links = sheets.part_rels(z, part)
            for ref in obj.iter("{*}chart"):
                target = links.get(sheets.rel_id(ref))
                if target not in z.NameToInfo:
                    continue
                chart = office.xml(z, target)
                for i, ser in enumerate(chart.findall(".//{*}plotArea//{*}ser"), 1):
                    title = ser.find("{*}tx")
                    name = (
                        next((v.text for v in title.iter("{*}v") if v.text), "") if title is not None else ""
                    )
                    points = point_map(ser.find("{*}cat"))
                    values = point_map(ser.find("{*}val"))
                    if not label(norm(name)):
                        continue
                    style = ser.findtext("{*}val/.//{*}formatCode", "")
                    for idx, category in points.items():
                        val = values.get(idx)
                        if val and category and len({norm(name), norm(category), norm(val)}) == 3:
                            loc = f"{target}/series:{i}/pt:{idx}"
                            bank.add("chart_triplet", loc, name, category, val)
                            bank.chart_styles[loc] = style


def sheet_qa(bank, kind, q, answer, loc):
    m = LOCATION.search(loc)
    if m:
        sheet = (m[1] or "").replace("''", "'")
        cell = m[2]
        row, col = sheets.split_coord(cell)
        if kind in {"row_column", "row_lookup"}:
            p = (ROW_COLUMN if kind == "row_column" else ROW).search(q)
            if not p:
                return
            lr, lc = sheets.split_coord(p[2])
            if lr != row or lc >= col:
                return
            if kind == "row_column":
                hr, hc = sheets.split_coord(p[4])
                if hr >= row or hc != col:
                    return
            bank.row(loc, p[1], answer, p[3] if kind == "row_column" else "", sheet)
        elif kind == "merged_value" and m[3]:
            br, bc = sheets.split_coord(m[3])
            if br >= row and bc >= col and br + bc > row + col:
                bank.add("explicit_span", loc, answer, br - row + 1, bc - col + 1)
        elif kind in {"formula", "cross_sheet_formula"}:
            if kind == "formula":
                bank.add("formula_binding", loc, sheet, cell, answer)
            elif cross_reference(answer, sheet):
                bank.add("cross_sheet_formula", loc, sheet, cell, answer)
    if kind == "vba_declaration":
        module = re.search(r"VBA/(.+?) line \d+", loc)
        proc = re.search(r"declared by (Sub|Function)", q)
        if module and proc:
            bank.add("module_procedure", loc, module[1], proc[1], answer)
    elif kind == "named_range" and "definedName " in loc:
        name = loc.split("definedName ", 1)[1].split(" (", 1)[0]
        if name and "!" in answer:
            bank.add("defined_range", loc, name, answer)
    elif kind == "chart_source":
        anchor = re.search(r"'(.+?)'!([A-Z]+\d+) \|", loc)
        if anchor and "!" in answer:
            bank.add("chart_range", loc, anchor[1].replace("''", "'"), anchor[2], answer)
    elif kind == "drawing_anchor":
        pair = re.search(r"drawing \d+ \(“(.+?)”\) on “(.+?)”", q)
        if pair:
            bank.add("drawing_bounds", loc, pair[2], pair[1], answer)


def workbook(bank, path, grid):
    for sheet in sheets.xlsx(path.read_bytes()):
        if not sheet.rows:
            continue
        if grid:
            cells = []
            for r, row in sheet.rows.items():
                for c, v in row.items():
                    end = sheet.merges.get(sheets.coord(r, c))
                    y, x = sheets.split_coord(end) if end else (r, c)
                    cells.append(office.Cell(r, c, v, y - r + 1, x - c + 1))
            table_facts(bank, office.Table(sheet.name, cells, 0, 0), True)
        for addr, f in sheet.formulas.items():
            cached = sheet.value(addr)
            r, c = sheets.split_coord(addr)
            if not cached or not cross_reference(f, sheet.name):
                continue
            row = sheet.rows[r]
            left = next(((k, v) for k, v in row.items() if k < c and label(norm(v)) and v != cached), None)
            if left:
                bank.add("cross_sheet_cache", sheet.loc(addr), sheet.name, left[1], cached)
                bank.offsets[sheet.loc(addr)] = c - left[0]


def section_shows(number, section):
    """What one section of a number format shows of `number`: [(the number as rounded, [its absolute value as shown, in
    every grouping, currency and spacing that the section allows])], one per scale: the stored one, and the one that
    commas right after the last digit give (a thousand each). None where the section shows no plain number (a
    condition, a date or time, text, an exponent, no digit). A colour or a locale in [...] shows nothing ([$€-407]
    shows its symbol); quoted, escaped, spacing and fill characters are no codes."""
    from decimal import ROUND_HALF_UP, Decimal

    pattern = section.strip()
    if not pattern or re.search(r"\[[^\]]*[<>=]", pattern):  # a condition chooses the section
        return None
    symbols = re.findall(r"\[\$([^\]-]+)", pattern)
    pattern = re.sub(r"\[(?![hms]+\])[^\]]*\]", "", pattern, flags=re.IGNORECASE)
    code = re.sub(r'"[^"]*"|\\.|_.|\*.', "", pattern)
    if not code or re.search(r"[ymdhs@?]|[eE][+-]", code, re.IGNORECASE):
        return None
    decimal = re.search(r"[0#](?:[#,0]*)(?:\.([0#]+))?", code)
    if not decimal:
        return None
    digits = len(decimal[1] or "")
    if digits > 15:
        return None
    pct = "%" in code
    tail = re.match(r",*", code[decimal.end() :])[0]
    scale = len(tail) if decimal[1] else len(decimal[0]) - len(decimal[0].rstrip(","))
    found = []
    for thousands in sorted({0, scale}):
        value = number * (100 if pct else 1) / Decimal(1000) ** thousands
        value = value.quantize(Decimal(1).scaleb(-digits), rounding=ROUND_HALF_UP)
        texts = []
        for grouping in ("", ",") if "," in code else ("",):
            text = format(abs(value), f"{grouping}.{digits}f") + ("%" if pct else "")
            for currency in dict.fromkeys(["", *re.findall(r"[$£¥€]", pattern), *symbols]):
                texts += [currency + sep + text for sep in (["", " "] if currency else [""])]
        found.append((value, texts))
    return found


def section_sign(section):
    """How a section for negatives marks the number: ("before" or "after" its digits, or None for no minus; whether it
    has brackets). A quoted or escaped minus is shown; a colour or a locale in [...], a space the width of a character
    (_x) and a fill (*x) are not."""
    plain = re.sub(r"\[[^\]]*\]|_.|\*.", "", section)
    digit = re.search(r"[0#?]", plain)
    minus = plain.find("-")
    where = None if minus < 0 or not digit else "before" if minus < digit.start() else "after"
    return where, "(" in plain


def display_options(value, style):
    """A fixed-format numeric alternative must be justified by the source style. Every form counts that the file
    stores or shows, whatever grouping, currency, space or bracket it carries (decided on 17 December 2026): commas
    right after the number's last digit scale it by a thousand each (`#,##0,` shows 1234567 as `1,235`), and a negative
    number under a format with a section of its own for negatives shows as that section shows it: with its own
    decimals, scale, per cent and currency, and with no minus unless that section has one, or in its brackets
    (`#,##0.00;#,##0.00` shows -1234.5 as `1,234.50`, `0.00;0.0` shows -1.234 as `1.2`, `#,##0;#,##0,` shows -1234567
    as `1,235`). The number's own sign under the first section stays a form (`-1,234.50`). A colour or a locale in
    brackets shows nothing (`[Red]#,##0.00` and `[$-409]#,##0.00` show 1234.5 as `1,234.50`)."""
    from decimal import ROUND_HALF_UP, Decimal, InvalidOperation, localcontext

    if not re.fullmatch(r"-?(?:0|[1-9]\d*)(?:\.\d+)?(?:e[+-]?\d+)?", value):
        return [value]
    choices = {value}
    try:
        with localcontext() as ctx:
            ctx.prec = 50
            number = Decimal(value)
            if abs(number.adjusted()) > 40:
                return [value]
            if len(number.as_tuple().digits) > 15:
                choices.add(
                    format(
                        number.quantize(Decimal(1).scaleb(number.adjusted() - 14), rounding=ROUND_HALF_UP),
                        "f",
                    )
                )
            sections = style.split(";")
            first = section_shows(number, sections[0])
            if first is None:
                return sorted(choices)
            own = section_shows(number, sections[1]) if number < 0 and len(sections) > 1 else None
            for rounded, texts in first:
                for text in texts:
                    if rounded >= 0:
                        choices.add(text)
                        continue
                    choices.add("-" + text)
                    if own is None and len(sections) == 1 and "(" in style:
                        choices.add("(" + text + ")")
            if (
                own is not None
            ):  # the section for negatives, chosen by the stored sign, marks the number its own way
                where, brackets = section_sign(sections[1])
                for _, texts in own:
                    for text in texts:
                        text = "-" + text if where == "before" else text + "-" if where == "after" else text
                        choices.add("(" + text + ")" if brackets else text)
    except InvalidOperation:
        pass
    return sorted(choices)


def add_display(path, facets, offsets):
    from lxml import etree as ET
    from openpyxl.styles.numbers import BUILTIN_FORMATS

    wanted = defaultdict(dict)
    for k in ("row_pair", "header_row_value", "cross_sheet_cache"):
        for vals, locator in facets.get(k, []):
            address = LOCATION.search(locator)
            if address:
                part = locator.split(" ", 1)[0]
                wanted[part][address[2]] = locator
    if not wanted:
        return
    formats = {}
    with ZipFile(path) as z:
        if "xl/styles.xml" in z.namelist():
            root = office.xml(z, "xl/styles.xml")
            defined = {
                **BUILTIN_FORMATS,
                **{
                    int(x.get("numFmtId")): x.get("formatCode", "")
                    for x in root.findall("{*}numFmts/{*}numFmt")
                },
            }
            ids = [int(x.get("numFmtId", "0")) for x in root.findall("{*}cellXfs/{*}xf")]
            for part, refs in wanted.items():
                if part not in z.NameToInfo:
                    continue
                with z.open(part) as f:
                    stream, _ = sheets.worksheet_stream(f)
                    for _, row in ET.iterparse(
                        stream, events=("end",), tag="{*}row", resolve_entities=False, no_network=True
                    ):
                        for cell in row.iterchildren("{*}c"):
                            addr = cell.get("r")
                            if addr not in refs:
                                continue
                            loc = refs.pop(addr)
                            ix = int(cell.get("s", "0"))
                            if ix < len(ids) and cell.get("t", "n") == "n":
                                formats[loc] = defined.get(ids[ix], "")
                        if not refs:
                            break
                        row.clear()
                        while row.getprevious() is not None:
                            del row.getparent()[0]
    for k, target in [
        ("row_pair", "row_display"),
        ("header_row_value", "header_display"),
        ("cross_sheet_cache", "cache_display"),
    ]:
        if k not in facets:
            continue
        records = []
        for vals, loc in facets[k]:
            options = display_options(vals[-1], formats[loc]) if loc in formats else [vals[-1]]
            records.append(([*vals[:-1], "\x1f".join(options)], loc))
        facets[target] = records
        if target == "cache_display":
            facets["cache_offset"] = [([*v[:-1], str(offsets[l]), v[-1]], l) for v, l in records]


def extract(job):
    root, name, fmt, group = job
    path = root / "corpus" / "files" / name
    if hashlib.sha256(path.read_bytes()).hexdigest() != path.stem:
        raise ValueError(name)
    bank = Bank()
    db = sqlite3.connect((root / "bank/qa.sqlite").as_uri() + "?mode=ro&immutable=1", uri=True)
    questions = db.execute(
        "SELECT kind,question,answer,locator FROM qa WHERE file=? ORDER BY id", (name,)
    ).fetchall()
    db.close()
    for kind, q, a, l in questions:
        if fmt in sheets.FORMATS:
            sheet_qa(bank, kind, q, a, l)
        elif kind == "paragraph_label":
            match = re.search(r"what is given after “(.+?)”\?", q)
            if match:
                bank.add("field_binding", l, match[1], a)
    if fmt in {"docx", "pptx", "odt", "odp"}:
        for item in office.source(path):
            if isinstance(item, office.Table):
                table_facts(bank, item, group in GRIDS)
    if fmt in {"xlsx", "xlsm", "docx", "pptx"}:
        chart_facts(bank, path)
    if fmt in {"xlsx", "xlsm"} and (group in GRIDS or any(k == "cross_sheet_formula" for k, *_ in questions)):
        workbook(bank, path, group in GRIDS)
    facets = bank.limited()
    if "chart_triplet" in facets:
        facets["chart_display"] = [
            ([*v[:-1], "\x1f".join(display_options(v[-1], bank.chart_styles[loc]))], loc)
            for v, loc in facets["chart_triplet"]
        ]
    if fmt in {"xlsx", "xlsm"} and group not in CONTROLS:
        add_display(path, facets, bank.offsets)
    return {
        "file": name,
        "format": fmt,
        "group": group,
        "cohort": cohort(group, name),
        "qa": len(questions),
        "facets": facets,
    }


if __name__ == "__main__":
    import argparse
    import gzip
    from concurrent.futures import ProcessPoolExecutor

    cli = argparse.ArgumentParser()
    cli.add_argument("root", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--jobs", type=int, default=5)
    args = cli.parse_args()
    root = args.root.resolve()
    inputs = map(json.loads, (root / "corpus/manifest.jsonl").read_text().splitlines())
    jobs = [(root, r["file"], r["format"], r["group"]) for r in inputs if r["format"] in FORMATS]
    with ProcessPoolExecutor(args.jobs) as pool, gzip.open(args.out, "wt") as out:
        for n, row in enumerate(pool.map(extract, jobs), 1):
            out.write(json.dumps(row, sort_keys=True, ensure_ascii=False) + "\n")
            if n % 250 == 0:
                print(n, flush=True)
