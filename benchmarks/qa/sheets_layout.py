"""Independent layout evidence for workbooks with little or no cell text."""

import io
import re
import struct
from collections import Counter
from zipfile import ZipFile

import olefile
import xlrd

if __package__:
    from .sheets import admissible, coord, flat, part_rels, rel_id, worksheet_stream, xml
    from .sheets_layout_review import CHECKED_LAYOUT
else:
    from sheets import admissible, coord, flat, part_rels, rel_id, worksheet_stream, xml
    from sheets_layout_review import CHECKED_LAYOUT


def drawing(z, part, name):
    rels = part_rels(z, part)
    for n, item in enumerate(xml(z.read(part)), 1):
        props = item.find(".//{*}cNvPr")
        start = item.find(".//{*}from")
        if props is None or start is None:
            continue
        label = props.get("name")

        def cell(el):
            return coord(int(el.findtext("{*}row")) + 1, int(el.findtext("{*}col")) + 1)

        stop = item.find(".//{*}to")
        bounds = cell(start) + (":" + cell(stop) if stop is not None else "")
        base = f"{part} anchor {n}"
        scope = f"drawing {n} (“{label}”) on “{name}”"
        if stop is None:
            prompt = f"At which cell does {scope} start?"
        else:
            prompt = f"Which cell range connects the start and end markers of {scope}?"
        yield "drawing_anchor", prompt, bounds, base + "/markers"
        text = flat("".join(t.text or "" for t in item.findall(".//{*}t")))
        if text:
            yield "drawing_text", f"What text is stored inside {scope}?", text, base + "/text"
        image = item.find(".//{*}blip")
        if image is not None:
            ref = next((v for k, v in image.attrib.items() if k.endswith("}embed")), None)
            if rels.get(ref) in z.namelist():
                yield (
                    "drawing_media",
                    f"Which package image supplies {scope}?",
                    rels[ref],
                    base + "/blip/@embed",
                )


def worksheet(z, part, name):
    with z.open(part) as raw:
        view, _ = worksheet_stream(raw)
        root = xml(view.read())
    scope = f"sheet “{name}”"
    rels = part_rels(z, part)
    for item in root.findall("{*}drawing"):
        path = rels.get(rel_id(item))
        if path in z.namelist():
            yield from drawing(z, path, name)
    for target in rels.values():
        if target.startswith("xl/comments") and target in z.namelist():
            for comment in xml(z.read(target)).findall(".//{*}comment"):
                ref = comment.get("ref")
                text = flat("".join(t.text or "" for t in comment.findall(".//{*}t")))
                yield (
                    "comment",
                    f"What is the full note attached to {ref} on {scope}?",
                    text,
                    f"{target} comment {ref}",
                )
    seen = set()
    for control in root.findall(".//{*}control"):
        number = control.get("shapeId")
        if not number or number in seen:
            continue
        seen.add(number)
        label = control.get("name")
        loc = f"{part} control {number}"
        target = rels.get(rel_id(control))
        if label:
            yield (
                "control_name",
                f"What is the name of control shape {number} on {scope}?",
                label,
                loc + "/@name",
            )
            if target in z.namelist():
                yield (
                    "control_binding",
                    f"Which package part is linked to the {label} control on {scope}?",
                    target,
                    loc + "/@r:id",
                )
    for tag, attr, kind, question in [
        ("autoFilter", "ref", "filter_range", "What range has the worksheet filter"),
        ("pane", "topLeftCell", "pane_origin", "Which cell starts the scrollable pane"),
        ("dataValidation", "sqref", "validation_scope", "Which cells are covered by the validation rule"),
        (
            "dataValidation",
            "operator",
            "validation_operator",
            "Which comparison operator is specified for validation",
        ),
        ("dataValidation", "prompt", "validation_message", "What prompt is displayed by the validation rule"),
        ("conditionalFormatting", "sqref", "format_scope", "Which range receives conditional formatting"),
        ("rowBreaks", "count", "row_break_count", "How many horizontal print breaks are registered"),
        ("pageSetup", "orientation", "print_orientation", "Which page orientation is explicitly saved"),
    ]:
        nodes = root.findall(".//{*}" + tag)
        for ix, node in enumerate(nodes, 1):
            value = node.get(attr)
            if value:
                ordinal = f" (entry {ix})" if len(nodes) > 1 else ""
                yield kind, f"{question} on {scope}{ordinal}?", value, f"{part} {tag}[{ix}]/@{attr}"
    for tag, axis in [("rowBreaks", "row"), ("colBreaks", "column")]:
        for ix, br in enumerate(root.findall(f"{{*}}{tag}/{{*}}brk"), 1):
            if br.get("man") == "1":
                yield (
                    "print_break",
                    f"Which {axis} index is stored for manual print break {ix} on {scope}?",
                    br.get("id"),
                    f"{part} {tag}/brk[{ix}]",
                )
    for ix, expr in enumerate(root.findall(".//{*}cfRule/{*}formula"), 1):
        if expr.text:
            yield (
                "format_expression",
                f"What formula is recorded for conditional formatting expression {ix} on {scope}?",
                expr.text,
                f"{part} cfRule/formula[{ix}]",
            )
    merges = root.findall("{*}mergeCells/{*}mergeCell")
    if merges:
        yield (
            "merge_count",
            f"How many merged regions are explicitly defined on {scope}?",
            str(len(merges)),
            f"{part} mergeCells/mergeCell count",
        )
        # Spread probes across source order. A single row must identify
        # exactly one range before a row-only question can be unambiguous.
        rows = Counter()
        ranges = []
        for item in merges:
            if match := re.fullmatch(r"[A-Z]+(\d+):[A-Z]+\1", item.get("ref", "")):
                rows[match[1]] += 1
                ranges.append((match[1], item.get("ref")))
        if len(merges) == 1:
            yield (
                "merged_range",
                f"Which range forms the only merged area on {scope}?",
                merges[0].get("ref"),
                f"{part} mergeCell[1]",
            )
        for ix in range(min(len(ranges), 30)):
            r, ref = ranges[ix * (len(ranges) - 1) // max(1, min(len(ranges), 30) - 1)]
            if rows[r] == 1:
                yield (
                    "merged_range",
                    f"Which range forms the single horizontal merge confined to row {r} on {scope}?",
                    ref,
                    f"{part} mergeCell row {r}",
                )
    for dim in root.findall("{*}dimension"):
        extent = dim.get("ref", "")
        if ":" in extent:
            yield (
                "declared_extent",
                f"Which cell range is declared as the dimension of {scope}?",
                extent,
                f"{part} dimension/@ref",
            )
    # Distinguish a stored zero, an error and a genuinely empty cell.
    cells = root.findall("{*}sheetData/{*}row/{*}c")
    if 0 < len(cells) <= 20:
        by_col = {}
        seen_values = set()
        for c in cells:
            ref = c.get("r", "")
            if not COORD.fullmatch(ref):
                continue
            v = c.findtext("{*}v")
            if c.get("t", "n") == "n" and v is not None:
                by_col.setdefault(re.sub("[0-9]", "", ref), []).append((ref, v))
                if v in ("0", "1") and v not in seen_values:
                    seen_values.add(v)
                    yield (
                        "value_location",
                        f"Where is the first stored numeric {v} in document order on {scope}?",
                        ref,
                        f"{part} cell {ref}/v",
                    )
            if c.get("vm"):
                yield (
                    "rich_value_location",
                    f"Which cell on {scope} references value metadata index {c.get('vm')}?",
                    ref,
                    f"{part} cell {ref}/@vm",
                )
        for col, entries in by_col.items():
            if 2 <= len(entries) <= 8 and all(len(value) == 1 for _, value in entries):
                yield (
                    "numeric_sequence",
                    f"Which numeric values are stored down column {col} of {scope}, in source order?",
                    ", ".join(v for _, v in entries),
                    f"{part} column {col}/v",
                )


COORD = re.compile(r"[A-Z]+[1-9][0-9]*")


def package(raw):
    with ZipFile(io.BytesIO(raw)) as z:
        path = "xl/workbook.xml"
        book = xml(z.read(path))
        tabs = book.findall("{*}sheets/{*}sheet")
        rels = part_rels(z, path)
        if len(tabs) > 1:
            yield (
                "sheet_order",
                "What are the tab names in workbook order, including any hidden tabs?",
                ", ".join(tab.get("name") for tab in tabs),
                path + " sheets",
            )
        for entry in book.findall("{*}definedNames/{*}definedName"):
            if entry.get("name") == "_xlnm.Print_Area" and entry.get("localSheetId") is not None:
                n = int(entry.get("localSheetId"))
                if n < len(tabs) and entry.text and "#REF!" not in entry.text:
                    yield (
                        "print_area",
                        f"Which print area is saved for “{tabs[n].get('name')}”?",
                        entry.text,
                        f"{path} Print_Area sheet {n + 1}",
                    )
        for ix, tab in enumerate(tabs, 1):
            name = tab.get("name")
            part = rels.get(rel_id(tab))
            if tab.get("state") in ("hidden", "veryHidden"):
                yield (
                    "hidden_tab",
                    f"Which tab in position {ix} is explicitly marked {tab.get('state')}?",
                    name,
                    f"{path} sheet[{ix}]/@state",
                )
                continue
            if not part or part not in z.namelist():
                continue
            if part.startswith("xl/macrosheets/"):
                yield (
                    "macro_sheet",
                    f"Which tab at position {ix} links to an Excel macro sheet?",
                    name,
                    f"{path} sheet[{ix}]/@r:id",
                )
            if part.startswith("xl/worksheets/"):
                yield from worksheet(z, part, name)
        for n in z.namelist():
            if n.startswith("xl/pivotTables/") and n.endswith(".xml"):
                pivot = xml(z.read(n))
                if pivot.get("name"):
                    yield (
                        "pivot_name",
                        f"What is the name of the pivot table defined in {n}?",
                        pivot.get("name"),
                        f"{n} @name",
                    )
                    loc = pivot.find("{*}location")
                    if loc is not None:
                        yield (
                            "pivot_range",
                            f"What location is assigned to the “{pivot.get('name')}” pivot table?",
                            loc.get("ref"),
                            f"{n} location/@ref",
                        )


def legacy(raw):
    with olefile.OleFileIO(raw) as ole:
        key = "Workbook" if ole.exists("Workbook") else "Book"
        data = ole.openstream(key).read()
    # Report only an observed, bounded BIFF record header on a damaged
    # container. This says nothing about the readability of the cell grid.
    start = data.find(b"\x09\x08\x10\x00\x00\x06\x05\x00")
    if start >= 0 and start + 24 <= len(data):
        kind, size = struct.unpack_from("<HH", data, start + 20)
        if kind == 0x2F and start + 24 + size <= len(data):
            yield (
                "biff_marker",
                "Which BIFF record type immediately follows the workbook globals header?",
                "FILEPASS",
                f"{key} BIFF offset {start + 20} record 0x002F",
            )
            return
    book = xlrd.open_workbook(file_contents=raw, formatting_info=True, on_demand=True, logfile=io.StringIO())
    try:
        if book.nsheets > 1:
            yield (
                "sheet_order",
                "Which worksheet names are stored in BIFF tab order?",
                ", ".join(book.sheet_names()),
                f"{key} BOUNDSHEET",
            )
        for ix in range(book.nsheets):
            sh = book.sheet_by_index(ix)
            if not sh.visibility:
                for (r, c), note in sh.cell_note_map.items():
                    cell = coord(r + 1, c + 1)
                    yield (
                        "comment",
                        f"What is the full note attached to {cell} on “{sh.name}”?",
                        flat(note.text),
                        f"{key} {sh.name}!{cell} NOTE",
                    )
            book.unload_sheet(ix)
        # Consult BIFF OBJ records inside the actual worksheet substreams.
        # ftCmo object type 8 denotes a picture, 9 a polygon.
        offsets = {}
        pos = 0
        while pos + 4 <= len(data):
            kind, size = struct.unpack_from("<HH", data, pos)
            body = data[pos + 4 : pos + 4 + size]
            if kind == 0x85 and len(body) >= 8 and body[5] == 0:
                offsets[int.from_bytes(body[:4], "little")] = len(offsets)
            pos += 4 + size
            if kind == 0x0A:
                break
        for offset, idx in offsets.items():
            if idx >= book.nsheets:
                continue
            counts = Counter()
            pos = offset
            while pos + 4 <= len(data):
                kind, size = struct.unpack_from("<HH", data, pos)
                body = data[pos + 4 : pos + 4 + size]
                if kind == 0x5D and len(body) >= 6 and body[:2] == b"\x15\x00":
                    counts[int.from_bytes(body[4:6], "little")] += 1
                pos += 4 + size
                if kind == 0x0A:
                    break
            for code, label in [(8, "picture"), (9, "polygon"), (25, "comment"), (6, "text box")]:
                if counts[code]:
                    yield (
                        "object_sheet",
                        f"Which worksheet in position {idx + 1} contains a BIFF {label} object?",
                        book.sheet_names()[idx],
                        f"{key} worksheet at {offset} OBJ type {code}",
                    )
    finally:
        book.release_resources()


def supplement(raw, file, records):
    if len(records) >= 30 or not file.endswith((".xlsx", ".xlsm", ".xls")):
        return records
    items = list(legacy(raw) if file.endswith(".xls") else package(raw))
    checks = CHECKED_LAYOUT.get(file, {})
    found = set()
    for kind, q, a, loc in items:
        if loc in checks:
            expected, query = checks[loc]
            if a != expected:
                raise ValueError(f"Layout evidence changed in {file} {loc}")
            found.add(loc)
            if not admissible(query, a):
                raise ValueError(f"Unusable review at {file} {loc}")
    if found != set(checks):
        raise ValueError(f"Missing layout evidence for {file} {set(checks) - found}")
    for kind, q, a, loc in sorted(items, key=lambda item: item[3] not in checks):
        if len(records) >= 30:
            break
        if loc in checks:
            a, q = checks[loc]
        if not a or a == "default" or not admissible(q, a):
            continue
        if any(
            r["locator"] == loc
            or r["answer"].casefold() == a.casefold()
            or r["question"].casefold() == q.casefold()
            for r in records
        ):
            continue
        records.append(
            {
                "file": file,
                "kind": kind,
                "question": q,
                "answer": a,
                "locator": loc,
                "origin": "agent" if loc in checks else "rule",
            }
        )
    return records
