"""Spreadsheet questions from original package parts, BIFF records and text.

Run with Python 3.12, lxml, oletools and xlrd from benchmarks/complete/public-requirements.txt.
python benchmarks/qa/sheets.py CORPUS/manifest.jsonl OUT/sheets.jsonl.gz --audit OUT/sheets-audit.jsonl --jobs 4
No conversion engine, workbook recalculation, remote links or macros are used.
"""

import argparse
import csv
import gzip
import hashlib
import io
import json
import math
import posixpath
import re
import sys
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path
from zipfile import ZipFile

import xlrd
from lxml import etree as ET

if __package__:
    from .sheets_review import CHECKED, reviews
else:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from sheets_review import CHECKED, reviews

FORMATS = {"csv", "tsv", "xlsx", "xlsm", "xls", "ods"}
COORD = re.compile(r"([A-Z]+)([1-9][0-9]*)$")
NUMBER = re.compile(r"[-+]?\d[\d,]*(?:\.\d+)?(?:[eE][+-]?\d+)?%?$")
SYNTHETIC = {"merged", "earlier-grids", "field-controls", "matched", "offline"}


def coord(row, column):
    letters = ""
    while column:
        column, digit = divmod(column - 1, 26)
        letters = chr(digit + 65) + letters
    return letters + str(row)


def split_coord(ref):
    letters, row = COORD.fullmatch(ref.replace("$", "").upper()).groups()
    column = 0
    for char in letters:
        column = column * 26 + ord(char) - 64
    return int(row), column


def flat(value):
    return " ".join(str(value).split())


def digest(data):
    return hashlib.sha256(data).hexdigest()


@dataclass
class Sheet:
    name: str
    part: str
    rows: dict = field(default_factory=dict)
    formulas: dict = field(default_factory=dict)
    merges: dict = field(default_factory=dict)
    extras: list = field(default_factory=list)

    def loc(self, ref):
        if not self.name:
            row, col = split_coord(ref)
            return f"{self.part} record {row}, field {col} ({ref})"
        escaped = self.name.replace("'", "''")
        return f"{self.part} | '{escaped}'!{ref}"

    def value(self, ref):
        row, col = split_coord(ref)
        return self.rows.get(row, {}).get(col, "")


def sample(row, size=0):
    # Inspect the front, then a regular spread across large sheets. When a
    # declared dimension is stale, retain periodic samples outside it too.
    return row <= 80 or row % (max(2, size // 100) if size else 127) == 0 or row == size


def text_table(raw, fmt):
    text = raw.decode("utf-8-sig")
    lines = text.splitlines()
    sep = (
        "\t"
        if fmt == "tsv"
        or (
            sum("\t" in line for line in lines[:50]) >= 3
            and sum("\t" in line for line in lines[:50]) > sum("," in line for line in lines[:50])
        )
        else ","
    )
    sheet = Sheet("", fmt.upper())
    reader = csv.reader(io.StringIO(text, newline=""), delimiter=sep)
    for r, values in enumerate(reader, 1):
        if sample(r, len(lines)):
            sheet.rows[r] = {c: flat(v) for c, v in enumerate(values, 1) if v.strip()}
    yield sheet


def biff(raw):
    book = xlrd.open_workbook(file_contents=raw, formatting_info=True, on_demand=True, logfile=io.StringIO())
    try:
        for idx in range(book.nsheets):
            sh = book.sheet_by_index(idx)
            if sh.visibility:
                book.unload_sheet(idx)
                continue
            sheet = Sheet(sh.name, f"BIFF sheet {idx + 1}")
            for r in range(sh.nrows):
                if not sample(r + 1, sh.nrows) or getattr(sh.rowinfo_map.get(r), "hidden", False):
                    continue
                values = {}
                for c, cell in enumerate(sh.row(r)):
                    if getattr(sh.colinfo_map.get(c), "hidden", False):
                        continue
                    if cell.ctype == xlrd.XL_CELL_NUMBER and math.isfinite(cell.value):
                        value = str(int(cell.value)) if cell.value.is_integer() else str(cell.value)
                    elif cell.ctype == xlrd.XL_CELL_DATE:
                        try:
                            when = xlrd.xldate_as_datetime(cell.value, book.datemode)
                        except (ValueError, OverflowError):
                            continue
                        value = when.date().isoformat() if not cell.value % 1 else when.isoformat()
                        if 0 <= cell.value < 1:
                            value = when.time().isoformat()
                    elif cell.ctype == xlrd.XL_CELL_TEXT:
                        value = flat(cell.value)
                    else:
                        continue
                    if value:
                        values[c + 1] = value
                if values:
                    sheet.rows[r + 1] = values
            for r0, r1, c0, c1 in sh.merged_cells:
                sheet.merges[coord(r0 + 1, c0 + 1)] = coord(r1, c1)
            book.unload_sheet(idx)
            yield sheet
    finally:
        book.release_resources()


def xml(data):
    return ET.fromstring(data, parser=ET.XMLParser(resolve_entities=False, no_network=True))


def part_rels(z, part):
    directory, name = posixpath.split(part)
    rels = posixpath.join(directory, "_rels", name + ".rels")
    if rels not in z.namelist():
        return {}
    return {
        r.get("Id"): posixpath.normpath(posixpath.join(directory, r.get("Target"))).lstrip("/")
        for r in xml(z.read(rels))
        if r.get("TargetMode") != "External" and r.get("Target")
    }


def rel_id(element):
    return next((v for k, v in element.attrib.items() if k.endswith("}id")), None)


def rich_text(node):
    if node is None:
        return ""
    # Exclude phonetic runs (rPh) and preserve spaces between adjacent rich runs.
    return flat("".join(t.text or "" for t in node.findall("{*}t") + node.findall("{*}r/{*}t")))


def figures(z, sheet, drawing):
    if drawing not in z.namelist():
        return
    rels = part_rels(z, drawing)
    for n, anchor in enumerate(xml(z.read(drawing)), 1):
        marker = anchor.find("{*}from")
        scope = f"sheet “{sheet.name}”, drawing {n}"
        if marker is None:
            loc = f"{sheet.part} | {drawing} anchor {n}"
        else:
            cell = coord(int(marker.findtext("{*}row")) + 1, int(marker.findtext("{*}col")) + 1)
            loc = f"{sheet.loc(cell)} | {drawing} anchor {n}"
            scope += f" anchored at {cell}"
        props = anchor.find(".//{*}cNvPr")
        if props is not None and props.get("descr"):
            sheet.extras.append(
                (
                    "figure_description",
                    f"What alternative text accompanies the object on {scope}?",
                    props.get("descr"),
                    loc,
                )
            )
        chart = anchor.find(".//{*}chart")
        if chart is None:
            continue
        path = rels.get(rel_id(chart))
        if not path or path not in z.namelist():
            continue
        root = xml(z.read(path))
        title = flat("".join(t.text or "" for t in root.findall(".//{*}chart/{*}title//{*}t")))
        if title:
            sheet.extras.append(
                (
                    "chart_title",
                    f"What title appears on the chart on {scope}?",
                    title,
                    f"{loc} | {path} title",
                )
            )
        for ix, series in enumerate(root.findall(".//{*}plotArea//{*}ser"), 1):
            base = f"{loc} | {path} series {ix}"
            for key, purpose in [
                ("val", "values"),
                ("cat", "categories"),
                ("xVal", "x coordinates"),
                ("yVal", "y coordinates"),
            ]:
                formula = series.findtext(f"{{*}}{key}//{{*}}f")
                if formula:
                    sheet.extras.append(
                        (
                            "chart_source",
                            f"For the chart on {scope}, which source supplies series {ix} {purpose}?",
                            formula,
                            f"{base}/{key}/f",
                        )
                    )
            for pt in series.findall("{*}val//{*}pt")[:8]:
                if pt.get("idx") is None:
                    continue
                index = int(pt.get("idx"))
                sheet.extras.append(
                    (
                        "chart_point",
                        f"In the chart on {scope}, what value is cached for series {ix}, point {index + 1}?",
                        pt.findtext("{*}v") or "",
                        f"{base}/val/pt[@idx={index}]/v",
                    )
                )


def workflow(data):
    # Parse only the embedded OLE project. Do not open the workbook, execute
    # instructions, resolve links, retrieve connections, or copy code bodies.
    from oletools.olevba import VBA_Parser

    module = Sheet("VBA", "xl/vbaProject.bin")
    declaration = re.compile(
        r"^\s*(?:(?:Public|Private|Friend|Static)\s+)*(Sub|Function)\s+([\w]+)\s*(?:\(|$)", re.IGNORECASE
    )
    project = VBA_Parser(filename="vbaProject.bin", data=data)
    try:
        for _, stream, name, source in project.extract_macros():
            if not stream or not stream.casefold().startswith("vba/"):
                continue
            ordinal = Counter()
            for line_no, line in enumerate(source.splitlines(), 1):
                match = declaration.match(line)
                if not match:
                    continue
                kind, identifier = match.groups()
                kind = kind.title()
                ordinal[kind] += 1
                q = f"Which VBA identifier is declared by {kind} number {ordinal[kind]} in module “{name}”?"
                module.extras.append(
                    ("vba_declaration", q, identifier, f"{module.part} | {stream} line {line_no}")
                )
    finally:
        project.close()
    return module


def package_fields(book):
    meta = Sheet("Workbook", "xl/workbook.xml")
    for entry in book.findall("{*}definedNames/{*}definedName"):
        name = entry.get("name", "")
        if not name or entry.get("hidden") in ("true", "1") or name.startswith("_xlnm."):
            continue
        value = entry.text or ""
        # Only internal cell/range names, never connection strings or external files.
        if not re.fullmatch(r"(?:'[^'\[\]]+'|[\w.]+)!\$?[A-Z]+\$?\d+(?::\$?[A-Z]+\$?\d+)?", value):
            continue
        idx = entry.get("localSheetId")
        scope_text = "workbook" if idx is None else f"sheet {int(idx) + 1}"
        meta.extras.append(
            (
                "named_range",
                f"Which range is assigned to the {scope_text} name “{name}”?",
                value,
                f"{meta.part} | definedName {name} ({scope_text})",
            )
        )
    return meta


def worksheet_stream(stream):
    # Some damaged producers leave a line of non-XML text between the XML
    # declaration and the real worksheet root. Discard only that preamble.
    head = stream.read(4096)
    match = re.match(rb"((?:\xef\xbb\xbf)?<\?xml[^>]+>\s*)[^<\s][^<]*(<(?:(?:\w+):)?worksheet\b)", head)
    if match:
        return io.BytesIO(match[1] + head[match.start(2) :] + stream.read()), True
    stream.seek(0)
    return stream, False


def xlsx(raw):
    with ZipFile(io.BytesIO(raw)) as z:
        book = xml(z.read("xl/workbook.xml"))
        parts = part_rels(z, "xl/workbook.xml")
        yield package_fields(book)
        if "xl/vbaProject.bin" in z.namelist():
            yield workflow(z.read("xl/vbaProject.bin"))
        strings = []
        if "xl/sharedStrings.xml" in z.namelist():
            with z.open("xl/sharedStrings.xml") as stream:
                for _, si in ET.iterparse(
                    stream, events=("end",), tag="{*}si", resolve_entities=False, no_network=True
                ):
                    strings.append(rich_text(si))
                    si.clear()
        for node in book.findall("{*}sheets/{*}sheet"):
            if node.get("state", "visible") not in ("visible", "show"):
                continue
            part = parts.get(rel_id(node))
            if (
                not part
                or part not in z.namelist()
                or not part.startswith(("xl/worksheets/", "xl/chartsheets/"))
            ):
                continue
            sheet = Sheet(node.get("name"), part)
            hidden = []
            size = 0
            last_row = 0
            drawings = []
            tags = tuple(
                "{*}" + t
                for t in ("row", "col", "dimension", "mergeCell", "drawing", "dataValidation", "tablePart")
            )
            tables = []
            with z.open(part) as stream:
                stream, repaired = worksheet_stream(stream)
                if repaired:
                    sheet.part += " (after non-XML preamble)"
                for _, elem in ET.iterparse(
                    stream, events=("end",), tag=tags, resolve_entities=False, no_network=True
                ):
                    tag = ET.QName(elem).localname
                    if tag == "dimension":
                        suffix = elem.get("ref", "").rsplit(":", 1)[-1]
                        if COORD.fullmatch(suffix):
                            size = split_coord(suffix)[0]
                    elif tag == "col" and elem.get("hidden") in ("true", "1"):
                        hidden.append((int(elem.get("min")), int(elem.get("max"))))
                    elif tag == "mergeCell" and ":" in elem.get("ref", ""):
                        first, last = elem.get("ref").replace("$", "").split(":")
                        if COORD.fullmatch(first) and COORD.fullmatch(last):
                            sheet.merges[first] = last
                    elif tag == "tablePart":
                        tables.append(rel_id(elem))
                    elif tag == "dataValidation" and elem.get("sqref"):
                        region = elem.get("sqref")
                        for key, prompt in (("formula1", "first"), ("formula2", "second")):
                            value = elem.findtext("{*}" + key)
                            if value:
                                sheet.extras.append(
                                    (
                                        "validation_rule",
                                        f"{scope(sheet)}, what is the {prompt} validation expression for {region}?",
                                        value,
                                        f"{sheet.part} | dataValidation {region}/{key}",
                                    )
                                )
                    elif tag == "drawing":
                        drawings.append(rel_id(elem))
                    elif tag == "row":
                        r = last_row = int(elem.get("r", last_row + 1))
                        if sample(r, size) and elem.get("hidden") not in ("true", "1"):
                            values = {}
                            c = 0
                            for cell in elem.iterchildren("{*}c"):
                                ref = cell.get("r", coord(r, c + 1))
                                if not COORD.fullmatch(ref):
                                    continue
                                row, c = split_coord(ref)
                                if row != r or any(lo <= c <= hi for lo, hi in hidden):
                                    continue
                                formula = cell.findtext("{*}f")
                                if formula:
                                    sheet.formulas[ref] = flat(formula)
                                kind = cell.get("t")
                                v = cell.findtext("{*}v") or ""
                                if kind == "inlineStr":
                                    v = rich_text(cell.find("{*}is"))
                                elif kind == "s":
                                    v = strings[int(v)] if v.isdecimal() and int(v) < len(strings) else ""
                                elif kind in ("b", "e"):
                                    continue
                                if v.strip():
                                    values[c] = flat(v)
                            if values:
                                sheet.rows[r] = values
                        elem.clear()
                        while elem.getprevious() is not None:
                            del elem.getparent()[0]
            if drawings or tables:
                rels = part_rels(z, part)
                for rel in tables:
                    path = rels.get(rel)
                    if path in z.namelist():
                        table = xml(z.read(path))
                        if table.get("displayName") and table.get("ref"):
                            sheet.extras.append(
                                (
                                    "table_range",
                                    f"{scope(sheet)}, what range belongs to table “{table.get('displayName')}”?",
                                    table.get("ref"),
                                    f"{path} | table/@ref",
                                )
                            )
                for rel in drawings:
                    if rel in rels:
                        figures(z, sheet, rels[rel])
            yield sheet


T = "{urn:oasis:names:tc:opendocument:xmlns:table:1.0}"
O = "{urn:oasis:names:tc:opendocument:xmlns:office:1.0}"


def odf_text(node):
    # The model collapses visible whitespace but must not glue words that
    # were separated by an explicit text:s, tab or hard line break.
    text = [node.text or ""]
    for child in node:
        if isinstance(child.tag, str):
            tag = ET.QName(child).localname
            if tag in ("s", "tab", "line-break"):
                text.append(" ")
            elif tag not in ("annotation", "note"):
                text.append(odf_text(child))
        text.append(child.tail or "")
    return "".join(text)


def ods(raw):
    with ZipFile(io.BytesIO(raw)) as z:
        root = xml(z.read("content.xml"))
        style_ns = "{urn:oasis:names:tc:opendocument:xmlns:style:1.0}"
        hidden_styles = {
            st.get(style_ns + "name")
            for st in root.findall(".//{*}style")
            if st.get(style_ns + "name")
            and any(el.get(T + "display") == "false" for el in st.findall("{*}table-properties"))
        }
        for table in root.findall(".//{*}spreadsheet/{*}table"):
            if table.get(T + "display") == "false" or table.get(T + "style-name") in hidden_styles:
                continue
            sheet = Sheet(table.get(T + "name"), "content.xml")
            r = 1
            hidden = []
            col = 1
            for attr in table.iter("{*}table-column"):
                count = int(attr.get(T + "number-columns-repeated", 1))
                if attr.get(T + "visibility", "visible") != "visible":
                    hidden.append((col, col + count - 1))
                col += count
            for row in table.iter("{*}table-row"):
                if next(row.iterancestors(tag=T + "table"), None) is not table:
                    continue
                repeats = int(row.get(T + "number-rows-repeated", 1))
                if sample(r) and row.get(T + "visibility", "visible") == "visible":
                    c = 1
                    values = {}
                    for cell in row:
                        if not isinstance(cell.tag, str) or ET.QName(cell).localname not in (
                            "table-cell",
                            "covered-table-cell",
                        ):
                            continue
                        span = int(cell.get(T + "number-columns-repeated", 1))
                        if ET.QName(cell).localname == "table-cell" and not any(
                            a <= c <= b for a, b in hidden
                        ):
                            v = flat(" ".join(odf_text(p) for p in cell.findall("{*}p")))
                            if not v:
                                v = (
                                    cell.get(O + "string-value")
                                    or cell.get(O + "date-value")
                                    or cell.get(O + "value")
                                    or ""
                                )
                            if v:
                                values[c] = v
                            f = cell.get(T + "formula")
                            if f:
                                sheet.formulas[coord(r, c)] = f
                            rs = int(cell.get(T + "number-rows-spanned", 1))
                            cs = int(cell.get(T + "number-columns-spanned", 1))
                            if rs > 1 or cs > 1:
                                sheet.merges[coord(r, c)] = coord(r + rs - 1, c + cs - 1)
                        c += span
                    if values:
                        sheet.rows[r] = values
                r += repeats
            yield sheet


def read(raw, fmt):
    if fmt in ("csv", "tsv"):
        return text_table(raw, fmt)
    if fmt == "xls":
        return biff(raw)
    if fmt == "ods":
        return ods(raw)
    return xlsx(raw)


def sensitive(v):
    return bool(
        re.search(
            r"(?i)https?://|[\w.+-]+@[\w.-]+\.\w+|password|\btoken\b|api[_ -]?key|secret|connectionstring|[A-Za-z0-9+/]{35,}",
            v,
        )
    )


def useful(value):
    v = flat(value)
    return (
        2 <= len(v) <= 155
        and not sensitive(v)
        and v.casefold()
        not in {"n/a", "none", "null", "nan", "true", "false", "(all)", "#ref!", "#n/a", "field", "value"}
        and any(ch.isalnum() for ch in v)
        and "\ufffd" not in v
        and not any(ord(ch) < 32 for ch in v)
    )


def label(value):
    return (
        useful(value)
        and len(value) <= 62
        and not NUMBER.fullmatch(value)
        and not re.fullmatch("[A-Za-z]{1,3}\\d{3,}", value)
        and sum(ch.isalpha() for ch in value) >= 2
    )


def scope(sheet):
    return f"On sheet “{sheet.name}”" if sheet.name else "In the delimited table"


def raw_questions(sheet):
    yield from sheet.extras
    intro = scope(sheet)
    for first, last in sheet.merges.items():
        value = sheet.value(first)
        if not useful(value):
            continue
        loc = sheet.loc(first) + ":" + last
        yield "merged_value", f"{intro}, what is recorded in the merged range {first}:{last}?", value, loc
        if label(value) or re.fullmatch("[A-Za-z]{1,3}\\d{3,}", value):
            yield (
                "merge_extent",
                f"{intro}, which cell is the lower-right corner of the merged area starting at {first} and labelled “{value}”?",
                last,
                loc,
            )
    for ref, f in sheet.formulas.items():
        kind = "cross_sheet_formula" if "!" in f else "formula"
        yield kind, f"{intro}, what formula is stored at {ref}, without recalculating it?", f, sheet.loc(ref)

    # Refer to actual above/left cells. No inferred schema, no application of
    # one header across unrelated sections without its explicit address.
    above = {}
    observed = Counter(v for row in sheet.rows.values() for v in row.values())
    for r, row in sheet.rows.items():
        texts = {c: v for c, v in row.items() if label(v)}
        if (
            not above
            and r <= 18
            and len(texts) >= 2
            and len(texts) >= 0.75 * len(row)
            and max(map(len, texts.values())) <= 50
            and sum(map(len, texts.values())) <= 24 * len(texts)
        ):
            above = {c: (r, v) for c, v in texts.items()}
        columns = list(row)
        if len(columns) > 24:
            columns = [columns[i * (len(columns) - 1) // 23] for i in range(24)]
        for col in columns:
            ref = coord(r, col)
            if ref in sheet.merges:
                continue
            value = row[col]
            if not useful(value):
                continue
            left = min(
                ((c, row[c]) for c in columns if c < col and label(row[c]) and row[c] != value),
                key=lambda cell: (observed[cell[1]], cell[0]),
                default=None,
            )
            header = above.get(col)
            if header and header[0] == r:
                header = None
            cell = ref if sheet.name else f"record {r}, field {col}"
            loc = sheet.loc(ref)
            if sheet.name and ref in sheet.formulas:
                kind = "cached_value"
                query = f"What result is cached for the formula in {cell}?"
            elif header and left:
                kind = "row_column"
                query = f"At {cell}, what entry aligns with “{left[1]}” in {coord(r, left[0])} and falls below “{header[1]}” in {coord(header[0], col)}?"
            elif header:
                kind = "column_lookup"
                query = f"Which entry is at {cell} below “{header[1]}” in {coord(header[0], col)}?"
            elif left:
                kind = "row_lookup"
                query = f"On the row with “{left[1]}” in {coord(r, left[0])}, what is stored at {cell}?"
            else:
                kind = "cell_value"
                query = f"What is the stored entry at {cell}?"
            yield kind, f"{intro}, {query[:1].lower() + query[1:]}", value, loc


def admissible(question, answer):
    a = flat(answer).casefold()
    return (
        useful(answer)
        and a not in flat(question).casefold()
        and len(question) <= 285
        and not sensitive(question)
    )


def candidate_groups(sheet, key):
    groups = defaultdict(list)
    seen = set()
    for kind, q, a, loc in raw_questions(sheet):
        a = flat(a)
        if not admissible(q, a) or (kind, a.casefold()) in seen:
            continue
        seen.add((kind, a.casefold()))
        rank = digest(f"{key}|{kind}|{loc}".encode())
        groups[kind].append((rank, q, a, loc))
    return {k: sorted(g)[:45] for k, g in groups.items()}


def select(file, groups, reviewed, cap):
    output = []
    used_questions, used_answers, used_locators = set(), set(), set()

    def add(kind, q, answer, loc, origin):
        value = flat(answer)
        if (
            not admissible(q, value)
            or q.casefold() in used_questions
            or value.casefold() in used_answers
            or loc in used_locators
        ):
            return False
        used_questions.add(q.casefold())
        used_answers.add(value.casefold())
        used_locators.add(loc)
        output.append(
            {"file": file, "question": q, "answer": value, "kind": kind, "locator": loc, "origin": origin}
        )
        return True

    for entry in reviewed:
        if not add(*entry, "agent"):
            raise ValueError(f"Duplicate or ambiguous reviewed fact at {entry[-1]}")
    # Equal turns across kinds, then worksheets. A huge single table must not
    # crowd out small charts, merged regions, or cross-sheet formulas.
    by_kind = defaultdict(list)
    for sheet, kind, group in groups:
        by_kind[kind].append((digest(f"{file}|{sheet}".encode()), iter(group)))
    queues = {kind: [g for _, g in sorted(v, key=lambda x: x[0])] for kind, v in by_kind.items()}
    while len(output) < cap and queues:
        for kind in list(queues):
            streams = queues[kind]
            while streams:
                group = streams.pop(0)
                if any(add(kind, q, a, loc, "rule") for _, q, a, loc in group):
                    streams.append(group)
                    break
            if not streams:
                del queues[kind]
            if len(output) >= cap:
                break
    return output


def generate(work):
    path, info = work
    file = info["file"]
    raw = path.read_bytes()
    if digest(raw) != info["sha256"] or file != info["sha256"] + "." + info["format"]:
        raise ValueError(f"Digest mismatch for {file}")
    groups = []
    reviewed = []
    for sheet in read(raw, info["format"]):
        options = candidate_groups(sheet, file)
        groups.extend((sheet.part + sheet.name, k, g) for k, g in options.items())
        reviewed.extend(reviews(file, sheet))
    if len(reviewed) != sum(
        len(data.strip().splitlines()) for (source, _), (_, data) in CHECKED.items() if source == file
    ):
        raise ValueError(f"Missing reviewed sheet in {file}")
    return select(file, groups, reviewed, 30 if info["group"] in SYNTHETIC else 40)


def inspected(work):
    if __package__:
        from .sheets_layout import supplement
    else:
        from sheets_layout import supplement

    path, info = work
    status = "ok"
    try:
        records = generate(work)
    except (xlrd.compdoc.CompDocError, xlrd.biffh.XLRDError, ET.XMLSyntaxError) as exc:
        print(f"{path.name} grid omitted: {type(exc).__name__} {exc}", file=sys.stderr, flush=True)
        records, status = [], type(exc).__name__
    if len(records) < 30 and info["format"] in ("xls", "xlsx", "xlsm"):
        raw = path.read_bytes()
        if digest(raw) != info["sha256"]:
            raise ValueError(f"Changed input for {path.name}")
        try:
            supplement(raw, info["file"], records)
        except (xlrd.compdoc.CompDocError, xlrd.biffh.XLRDError, ET.XMLSyntaxError) as exc:
            print(f"{path.name} layout omitted: {type(exc).__name__} {exc}", file=sys.stderr, flush=True)
            status = type(exc).__name__
    return records, status


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("manifest", type=Path)
    cli.add_argument("output", type=Path)
    cli.add_argument("--jobs", type=int, default=1)
    cli.add_argument("--audit", type=Path)
    args = cli.parse_args()
    rows = [
        obj for obj in map(json.loads, args.manifest.read_text().splitlines()) if obj["format"] in FORMATS
    ]
    if len({r["file"] for r in rows}) != len(rows):
        raise ValueError("Duplicate source")
    work = [(args.manifest.parent / "files" / r["file"], r) for r in rows]
    counts = defaultdict(Counter)
    audit = []
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with (
        ProcessPoolExecutor(max_workers=args.jobs) as pool,
        args.output.open("wb") as out,
        gzip.GzipFile(fileobj=out, filename="", mode="wb", mtime=0) as archive,
    ):
        for i, (info, (records, status)) in enumerate(zip(rows, pool.map(inspected, work), strict=True), 1):
            audit.append(
                {
                    "file": info["file"],
                    "status": status,
                    "count": len(records),
                    "agent": sum(rec["origin"] == "agent" for rec in records),
                    "group": info["group"],
                }
            )
            summary = counts[info["format"]]
            summary.update(
                {
                    "files": 1,
                    "at_least_30": int(len(records) >= 30),
                    "short": int(0 < len(records) < 30),
                    "empty": int(not records),
                    "questions": len(records),
                    "agent": sum(r["origin"] == "agent" for r in records),
                }
            )
            for record in records:
                archive.write((json.dumps(record, ensure_ascii=False, sort_keys=True) + "\n").encode())
            if i % 100 == 0:
                print(i, flush=True)
    if args.audit:
        args.audit.parent.mkdir(parents=True, exist_ok=True)
        args.audit.write_text(
            "".join(json.dumps(row, sort_keys=True) + "\n" for row in audit), encoding="utf-8"
        )
    print(json.dumps(counts, sort_keys=True, indent=2))


if __name__ == "__main__":
    main()
