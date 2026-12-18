"""Cells as shown or as stored: every form of the cells of the table rows with their header, in the workbook formats.

  python -I benchmarks/claims/shown.py OUT [--jobs 6]

The facet bank's table rows with their header (`header_row_value`) hold one form of each cell. XLS, XLSX and XLSM
hold the value that the file stores (`1234.5`); ODS holds the text that the sheet shows (`1,234.50`), or the stored
value where a cell shows none. A person sees the shown form, a reader may print either, and neither is wrong
(decided on 17 December 2026). So the four workbook formats take one rule for every reader: a cell counts if the
text has it as shown or as stored, the rest of the fact unchanged.

OUT/shown.jsonl.gz has one line per file of those formats with table rows: `forms`, for each fact of the bank's
`header_row_value` in its order, every form of its cell. The scorers add them as the facet `header_row_shown`
(chunking/rag/facets/evidence.py's with_shown(), given `--shown`): the same facts, each cell matched in any of its
forms. The shown form of a number comes from the cell's number format by the bank's own rule (probes.display_options:
the stored value, the value at the format's decimals with or without grouping, with its per cent, currency and
brackets, and Excel's 15 digits; since the fourth reading, 17 December 2026, also scaled by a thousand for each comma
after its last digit, without its minus under a section for negatives that shows none, and with a colour or a locale
in brackets showing nothing; since round 5 of the review, a negative number under a section of its own as that
section shows it, with its own decimals, scale, per cent, currency, minus or brackets). XLSX and XLSM take the format from styles.xml through the bank's own add_display(),
which made its display facets; XLS from the BIFF format records (xlrd); ODS from the text that the cell shows, beside
its stored `office:value`. A reader that rounds a cell otherwise than its format matches no form. Dates, times and
text keep the one form that the bank has. OUT/identity.json is the record (benchmarks/identity.py), with counts per
format. Corpus files are read as data: no workbook is opened by an office program.
"""

from __future__ import annotations

import argparse
import gzip
import importlib
import io
import json
import re
import sys
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent
BENCH = HERE.parent
WORKBOOKS = ("xls", "xlsx", "xlsm", "ods")
FACET = "header_row_value"
XLS_CELL = re.compile(r"^BIFF sheet (\d+) \| '(?:[^']|'')*'!\$?([A-Z]+)\$?(\d+)$")
CELL = re.compile(r"\| '((?:[^']|'')+)'!\$?([A-Z]+)\$?(\d+)$")
GRID = re.compile(r"^(.+)/R(\d+)C(\d+)$")  # the generated grids' locators: sheet/row/column
SHOWN = re.compile(
    r"^(?P<open>\()?(?P<minus>-)?(?P<currency>[$£¥€])?(?P<space> )?(?P<whole>\d{1,3}(?:,\d{3})+|\d+)"
    r"(?:\.(?P<decimals>\d+))?(?P<percent>%)?(?P<close>\))?$"
)
NUMBERS = ("float", "percentage", "currency")  # ODS value types with a stored number


def probes():
    """chunking/rag/facets/probes.py, which made the bank, as a module of its package."""
    if str(BENCH) not in sys.path:
        sys.path.insert(0, str(BENCH))
    return importlib.import_module("chunking.rag.facets.probes")


def column(letters):
    n = 0
    for char in letters:
        n = n * 26 + ord(char) - 64
    return n


def letters(n):
    out = ""
    while n:
        n, digit = divmod(n - 1, 26)
        out = chr(digit + 65) + out
    return out


def stored_number(value):
    """A stored number as the bank writes XLS numbers: an integer without a point, else Python's shortest form."""
    number = float(value)
    return str(int(number)) if number.is_integer() else str(number)


def pattern_of(shown):
    """The number format that a cell's shown text implies (`1,234.50` -> `#,##0.00`), or None for any other text."""
    m = SHOWN.match(shown.strip())
    if not m or bool(m["open"]) != bool(m["close"]):
        return None
    body = ("#,##0" if "," in m["whole"] else "0") + ("." + "0" * len(m["decimals"]) if m["decimals"] else "")
    pattern = (m["currency"] or "") + body + ("%" if m["percent"] else "")
    return f"{pattern};({pattern})" if m["open"] else pattern


def sheet_parts(z):
    """{sheet name: its part} of an XLSX or XLSM package."""
    from lxml import etree

    def xml(name):
        return etree.fromstring(z.read(name), parser=etree.XMLParser(resolve_entities=False, no_network=True))

    if "xl/workbook.xml" not in z.namelist() or "xl/_rels/workbook.xml.rels" not in z.namelist():
        return {}
    targets = {r.get("Id"): r.get("Target", "") for r in xml("xl/_rels/workbook.xml.rels")}
    rel = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"
    parts = {}
    for sheet in xml("xl/workbook.xml").iter("{*}sheet"):
        target = targets.get(sheet.get(rel), "")
        if target:
            parts[sheet.get("name")] = target.lstrip("/") if target.startswith("/") else "xl/" + target
    return parts


def xlsx_forms(path, facts):
    """Every form of each fact's cell in an XLSX or XLSM file, by the bank's own add_display(): the generated grids'
    locators (`Matrix/R2C5`) are first written as the cells' addresses in their part."""
    with ZipFile(path) as z:
        parts = sheet_parts(z)
    located = []
    for vals, loc in facts:
        m = GRID.match(loc)
        if m and m[1] in parts:
            name = m[1].replace("'", "''")
            loc = f"{parts[m[1]]} | '{name}'!{letters(int(m[3]))}{m[2]}"
        located.append((vals, loc))
    facets = {FACET: located}
    probes().add_display(path, facets, {})
    shown = facets.get("header_display") or [(vals, loc) for vals, loc in located]
    return [vals[-1].split("\x1f") for vals, _ in shown]


def xls_book_forms(book, facts):
    """Every form of each fact's cell in an XLS workbook opened by xlrd with formatting_info: a number by its BIFF
    number format, anything else as the bank has it."""
    display = probes().display_options
    out = []
    for vals, loc in facts:
        forms = [vals[-1]]
        m = XLS_CELL.match(loc)
        if m and int(m[1]) <= book.nsheets:
            sheet = book.sheet_by_index(int(m[1]) - 1)
            row, col = int(m[3]) - 1, column(m[2]) - 1
            if row < sheet.nrows and col < sheet.ncols:
                cell = sheet.cell(row, col)
                if cell.ctype == 2:  # xlrd.XL_CELL_NUMBER
                    found = book.format_map.get(book.xf_list[cell.xf_index].format_key)
                    forms = display(vals[-1], found.format_str if found else "")
        out.append(forms)
    return out


def xls_forms(path, facts):
    import xlrd

    book = xlrd.open_workbook(
        file_contents=path.read_bytes(), formatting_info=True, on_demand=True, logfile=io.StringIO()
    )
    try:
        return xls_book_forms(book, facts)
    finally:
        book.release_resources()


def ods_cells(root, wanted):
    """{(sheet, row, column): (value type, stored value)} of the wanted cells of an ODS content.xml, counted as the
    bank counts them (repeated rows and columns, covered cells)."""
    T = "{urn:oasis:names:tc:opendocument:xmlns:table:1.0}"
    O = "{urn:oasis:names:tc:opendocument:xmlns:office:1.0}"
    found = {}
    rows = defaultdict(list)
    for sheet, row, col in wanted:
        rows[sheet].append((row, col))
    for table in root.findall(".//{*}spreadsheet/{*}table"):
        name = table.get(T + "name")
        if name not in rows:
            continue
        r = 1
        for row in table.iter("{*}table-row"):
            if next(row.iterancestors(tag=T + "table"), None) is not table:
                continue
            repeats = int(row.get(T + "number-rows-repeated", 1))
            here = [(rr, cc) for rr, cc in rows[name] if r <= rr < r + repeats]
            if here:
                c = 1
                for cell in row:
                    if not isinstance(cell.tag, str):
                        continue
                    local = cell.tag.rsplit("}", 1)[-1]
                    if local not in ("table-cell", "covered-table-cell"):
                        continue
                    span = int(cell.get(T + "number-columns-repeated", 1))
                    for rr, cc in here:
                        if local == "table-cell" and c <= cc < c + span:
                            found[name, rr, cc] = (cell.get(O + "value-type"), cell.get(O + "value"))
                    c += span
            r += repeats
    return found


def ods_forms(path, facts):
    """Every form of each fact's cell in an ODS file: the text that it shows (the bank's form), its stored number, and
    the forms of that number by the format that the shown text implies."""
    from lxml import etree

    with ZipFile(path) as z:
        root = etree.fromstring(
            z.read("content.xml"),
            parser=etree.XMLParser(resolve_entities=False, no_network=True, huge_tree=True),
        )
    where = {}
    for i, (_, loc) in enumerate(facts):
        m = CELL.search(loc)
        if m:
            where[i] = (m[1].replace("''", "'"), int(m[3]), column(m[2]))
    cells = ods_cells(root, set(where.values()))
    display = probes().display_options
    out = []
    for i, (vals, _) in enumerate(facts):
        shown = vals[-1]
        forms = {shown}
        kind, value = cells.get(where.get(i), (None, None))
        if kind in NUMBERS and value:
            try:
                stored = stored_number(value)
            except ValueError:
                stored = None
            if stored is not None:
                forms.add(stored)
                pattern = pattern_of(shown)
                if pattern:
                    forms.update(display(stored, pattern))
        out.append(sorted(forms))
    return out


READERS = {"xls": xls_forms, "xlsx": xlsx_forms, "xlsm": xlsx_forms, "ods": ods_forms}


def unreadable():
    """What a damaged workbook raises in xlrd, zipfile or lxml."""
    import struct
    from zipfile import BadZipFile

    import xlrd
    from lxml import etree

    return (
        xlrd.biffh.XLRDError,
        xlrd.compdoc.CompDocError,
        BadZipFile,
        etree.XMLSyntaxError,
        struct.error,
        KeyError,
        IndexError,
        ValueError,
        AssertionError,
        EOFError,
        OSError,
    )


def forms_of(job):
    """(file, forms of its facts, or the error that kept them to the bank's one form)."""
    path, fmt, facts = job
    try:
        return path.name, READERS[fmt](path, facts), ""
    except unreadable() as exc:  # a file that its reader cannot open keeps the bank's form of every cell
        return path.name, [[vals[-1]] for vals, _ in facts], f"{type(exc).__name__}: {exc}"[:200]


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--jobs", type=int, default=6)
    a = p.parse_args()
    sys.path.insert(0, str(BENCH))
    import identity
    from local_data import root

    data = root()
    bank = data / "rag-0.2.0.dev8/facets-bank.jsonl.gz"
    corpus = data / "benchmark-0.2.0.dev7/corpus"
    jobs = []
    with gzip.open(bank, "rt") as f:
        for r in map(json.loads, f):
            facts = (r.get("facets") or {}).get(FACET)
            if r["format"] in WORKBOOKS and facts:
                jobs.append((corpus / "files" / r["file"], r["format"], facts))
    fmt = {path.name: f for path, f, _ in jobs}
    counts = defaultdict(Counter)
    errors = []
    a.out.mkdir(parents=True, exist_ok=True)
    rows = a.out / "shown.jsonl.gz"
    with gzip.open(rows, "wt", encoding="utf-8") as out, ProcessPoolExecutor(a.jobs) as pool:
        for name, forms, error in pool.map(forms_of, jobs, chunksize=4):
            out.write(json.dumps({"file": name, "forms": forms}, ensure_ascii=False) + "\n")
            counts[fmt[name]]["files"] += 1
            counts[fmt[name]]["facts"] += len(forms)
            counts[fmt[name]]["with another form"] += sum(len(f) > 1 for f in forms)
            if error:
                counts[fmt[name]]["files not read"] += 1
                errors.append({"file": name, "error": error})
    (a.out / "errors.jsonl").write_text("".join(json.dumps(e) + "\n" for e in errors))
    identity.write(
        a.out,
        "shown.py",
        "all",
        [path.name for path, _, _ in jobs],
        corpus=identity.sha256(corpus / "manifest.jsonl"),
        references={"bank": bank},
        rows="shown.jsonl.gz",
        checks={f: dict(c) for f, c in sorted(counts.items())},
    )
    for f, c in sorted(counts.items()):
        print(f, dict(c))


if __name__ == "__main__":
    main()
