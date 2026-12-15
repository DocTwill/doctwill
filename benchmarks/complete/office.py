"""Independent OOXML checks. Read package parts without following external targets."""

import hashlib
import posixpath
import re
import unicodedata
import zipfile
from collections import Counter
from decimal import Decimal, InvalidOperation
from pathlib import PurePosixPath

from lxml import etree
from openpyxl.utils import get_column_letter


def xml(z, path):
    return etree.fromstring(z.read(path), etree.XMLParser(resolve_entities=False, no_network=True))


def clean(s):
    return "".join(unicodedata.normalize("NFC", s).split())


def tag(n):
    return n.tag.rsplit("}", 1)[-1] if isinstance(n.tag, str) else ""


def attr(n, name, default=None):
    return (
        next((v for k, v in n.attrib.items() if k.rsplit("}", 1)[-1] == name), default)
        if n is not None
        else default
    )


def rels(z, part):
    p = PurePosixPath(part)
    key = str(p.parent / "_rels" / (p.name + ".rels"))
    if key not in z.namelist():
        return {}
    return {
        r.get("Id"): posixpath.normpath(posixpath.join(str(p.parent), r.get("Target", ""))).lstrip("/")
        for r in xml(z, key)
        if r.get("TargetMode") != "External"
    }


def parts(z, base, kind):
    locations = rels(z, base)
    for n, node in enumerate(xml(z, base).iter("{*}" + kind), 1):
        rid = next((v for k, v in node.items() if k.endswith("}id")), None)
        if rid and rid in locations:
            yield n, node, locations[rid]


def word_cells(table):
    rows = []
    active = {}
    for i, row in enumerate(table.findall("{*}tr"), 1):
        c = 1 + int(attr(row.find("{*}trPr/{*}gridBefore"), "val", "0"))
        new = {}
        for tc in row.findall("{*}tc"):
            span = int(attr(tc.find("{*}tcPr/{*}gridSpan"), "val", "1"))
            v = tc.find("{*}tcPr/{*}vMerge")
            if v is not None and attr(v, "val", "continue") == "continue" and c in active:
                anchor = active[c]
                anchor[2] += 1
                new[c] = anchor
            else:
                # Nested table text belongs to its own cell.
                text = "".join(
                    t.text or ""
                    for t in tc.iter("{*}t")
                    if next(t.iterancestors("{*}tc"), None) is tc
                    and not any(tag(a) in ("del", "moveFrom") for a in t.iterancestors())
                )
                anchor = [i, c, 1, span, clean(text)]
                rows.append(anchor)
                if v is not None and attr(v, "val") == "restart":
                    new[c] = anchor
            c += span
        active = new
    return rows


def powerpoint_cells(table):
    rows = []
    for i, row in enumerate(table.findall("{*}tr"), 1):
        for j, tc in enumerate(row.findall("{*}tc"), 1):
            if any(tc.get(k) in ("1", "true") for k in ("hMerge", "vMerge")):
                continue
            value = "".join(t.text or "" for t in tc.iter("{*}t"))
            rows.append([i, j, int(tc.get("rowSpan", 1)), int(tc.get("gridSpan", 1)), clean(value)])
    return rows


def office_truth(path):
    refs = {}
    with zipfile.ZipFile(path) as z:
        if path.suffix == ".docx":
            for n, t in enumerate(xml(z, "word/document.xml").iter("{*}tbl"), 1):
                refs[0, n] = word_cells(t)
        else:
            for i, _, part in parts(z, "ppt/presentation.xml", "sldId"):
                slide = xml(z, part)
                if slide.get("show") in ("0", "false"):
                    continue

                def order(table):
                    frame = next(table.iterancestors("{*}graphicFrame"), None)
                    xy = frame.find("{*}xfrm/{*}off") if frame is not None else None
                    return (int(attr(xy, "y", "0")), int(attr(xy, "x", "0")))

                for n, t in enumerate(sorted(slide.iter("{*}tbl"), key=order), 1):
                    refs[i, n] = powerpoint_cells(t)
    return refs


def reconcile(result, key, reference, predicted):
    want = Counter(reference)
    got = Counter(predicted)
    result[key + "_expected"] = want.total()
    result[key + "_reported"] = got.total()
    result[key + "_matched"] = (want & got).total()


def compare_tables(truth, doc, out):
    def anchors(cells):
        return Counter(tuple(c) for c in cells if c[-1] or c[2] * c[3] > 1)

    count = Counter()
    actual = {}
    for t in doc.tables if doc is not None else []:
        slide = t["source"].get("slide", 0)
        count[slide] += 1
        actual[slide, count[slide]] = [
            [c["row"], c["column"], c["rowspan"], c["colspan"], clean(c["text"])] for c in t.get("cells", [])
        ]

    def records(source, mode):
        for key, cells in source.items():
            for r, c, h, w, value in cells:
                if mode == "spans" and h * w > 1:
                    yield (*key, r, c, h, w)
                if mode == "position" and value:
                    yield (*key, r, c, value)
                if mode == "values" and value:
                    yield (*key, value)

    for mode in ("spans", "position", "values"):
        reconcile(out, mode, records(truth, mode), records(actual, mode))
    out["tables"] = len(truth)
    out["tables_found"] = len(actual)
    out["populated"] = sum(bool(anchors(c)) for c in truth.values())
    out["tables_exact"] = sum(
        bool(anchors(c)) and anchors(c) == anchors(actual.get(k, [])) for k, c in truth.items()
    )
    out["extra_tables"] = len(actual.keys() - truth.keys())


def cell(anchor, name):
    marker = anchor.find("{*}" + name)
    if marker is None:
        return None
    return get_column_letter(1 + int(marker.findtext("{*}col"))) + str(1 + int(marker.findtext("{*}row")))


def point(v):
    try:
        return Decimal(str(v))
    except InvalidOperation:
        return str(v)


def workbook_truth(path, out):
    images = []
    charts = []
    series = []
    formulas = []
    procs = []
    points = []
    level_points = []
    fallback = []
    buttons = []
    with zipfile.ZipFile(path) as z:
        names = set(z.namelist())
        out["pivot_tables"] = sum(bool(re.fullmatch("xl/pivotTables/pivotTable[0-9]+.xml", n)) for n in names)
        out["connections"] = int("xl/connections.xml" in names)
        out["model_part"] = int(any(n.startswith("xl/model/") for n in names))
        out["has_vba"] = int("xl/vbaProject.bin" in names)
        out["sheets"] = 0
        if "docProps/core.xml" in names:
            created = xml(z, "docProps/core.xml").findtext("{*}created", "")
            if re.match(r"(?:19|20)\d\d-", created):
                out["created_year"] = int(created[:4])
        for _, sheet, part in parts(z, "xl/workbook.xml", "sheet"):
            if sheet.get("state", "visible") != "visible" or not part.startswith("xl/worksheets/"):
                continue
            out["sheets"] += 1
            label = sheet.get("name")
            relationships = rels(z, part)
            if not relationships and path.suffix == ".xlsx":
                continue
            if path.suffix == ".xlsm":
                for target in sorted(set(relationships.values())):
                    if not target.startswith("xl/drawings/") or target not in names:
                        continue
                    for element in xml(z, target).iter():
                        action = element.text if tag(element) == "FmlaMacro" else element.get("macro")
                        if action and action.strip():
                            buttons.append((label, action.strip().removeprefix("[0]!")))
            # Stream worksheet XML, retaining only formula addresses and drawing IDs.
            ids = []
            hidden = set()
            with z.open(part) as stream:
                for _, node in etree.iterparse(
                    stream,
                    events=("end",),
                    tag=("{*}drawing", "{*}col", "{*}row"),
                    no_network=True,
                    resolve_entities=False,
                ):
                    if tag(node) == "col" and node.get("hidden") in ("1", "true"):
                        for x in range(int(node.get("min")), min(16384, int(node.get("max"))) + 1):
                            hidden.add(get_column_letter(x))
                    if (
                        tag(node) == "row"
                        and path.suffix == ".xlsm"
                        and node.get("hidden") not in ("1", "true")
                    ):
                        for c in node.iterchildren("{*}c"):
                            addr = c.get("r", "")
                            if (
                                addr
                                and c.find("{*}f") is not None
                                and addr.rstrip("0123456789") not in hidden
                            ):
                                formulas.append((label, addr))
                    if tag(node) == "drawing":
                        ids.append(attr(node, "id"))
                    node.clear()
                    while node.getprevious() is not None:
                        del node.getparent()[0]
            for rid in ids:
                if rid not in relationships:
                    continue
                drawing = relationships[rid]
                mapping = rels(z, drawing)
                for a in xml(z, drawing):
                    if tag(a) not in ("twoCellAnchor", "oneCellAnchor", "absoluteAnchor"):
                        continue
                    start = cell(a, "from")
                    end = cell(a, "to")
                    for pic in a.iter("{*}pic"):
                        for blip in pic.iter("{*}blip"):
                            target = mapping.get(attr(blip, "embed"))
                            if target in names:
                                destination = (
                                    fallback
                                    if any(tag(n) == "Fallback" for n in pic.iterancestors())
                                    else images
                                )
                                destination.append(
                                    (label, start, end, hashlib.sha256(z.read(target)).hexdigest())
                                )
                    for link in a.iter("{*}chart"):
                        target = mapping.get(attr(link, "id"))
                        if target not in names:
                            continue
                        charts.append((label, start, end))
                        for series_index, s in enumerate(xml(z, target).iter("{*}ser")):
                            for child in s:
                                role = tag(child)
                                if role not in ("cat", "val", "xVal", "yVal"):
                                    continue
                                for ordinal, level in enumerate(child.iter("{*}lvl")):
                                    for pt in level.findall("{*}pt"):
                                        value = pt.findtext("{*}v")
                                        if value is not None and pt.get("idx") is not None:
                                            level_points.append(
                                                (
                                                    label,
                                                    start,
                                                    series_index,
                                                    ordinal,
                                                    int(pt.get("idx")),
                                                    value,
                                                )
                                            )
                                for pt in child.iter("{*}pt"):
                                    value = pt.findtext("{*}v")
                                    if value is not None and pt.get("idx") is not None:
                                        points.append(
                                            (
                                                label,
                                                start,
                                                series_index,
                                                "x" if role in ("cat", "xVal") else "y",
                                                int(pt.get("idx")),
                                                point(value),
                                            )
                                        )
                                for expression in child.iter("{*}f"):
                                    if expression.text:
                                        series.append(
                                            (
                                                label,
                                                start,
                                                "x" if role in ("cat", "xVal") else "y",
                                                expression.text,
                                            )
                                        )
        if out["has_vba"]:
            from oletools.olevba import VBA_Parser

            source = VBA_Parser("vbaProject.bin", data=z.read("xl/vbaProject.bin"))
            try:
                for _, _, module, text in source.extract_macros():
                    if not text:
                        continue
                    for m in re.finditer(
                        r"(?im)^[ \t]*(?:(?:public|private|static|friend)[ \t]+)*(?:sub|function|property[ \t]+(?:get|let|set))[ \t]+([^\W\d]\w*)",
                        text,
                    ):
                        procs.append((module.rsplit(".", 1)[0].casefold(), m[1].casefold()))
            finally:
                source.close()
    return images, charts, series, formulas, procs, points, fallback, buttons, level_points


def compare_workbook(path, truth, doc, out):
    import doctwill

    images = []
    charts = []
    series = []
    points = []
    fallback_images = []
    levels_seen = []
    if truth[0] or truth[1] or truth[6]:
        try:
            with doctwill.read_workbook(path) as wb:
                for s in wb.sheets:
                    if s.state != "visible":
                        continue
                    for image in s.images:
                        destination = fallback_images if getattr(image, "is_fallback", False) else images
                        destination.append(
                            (s.name, image.from_cell, image.to_cell, hashlib.sha256(image.read()).hexdigest())
                        )
                    for chart in s.charts:
                        charts.append((s.name, chart.from_cell, chart.to_cell))
                        for series_index, v in enumerate(chart.series):
                            # Unchanged coordinates and denominator for old readers.
                            # Independently require the original level ordinal for
                            # each point in a multi-level category cache.
                            levels = getattr(v, "category_levels", ()) or (tuple(enumerate(v.categories)),)
                            for ordinal, level in enumerate(levels):
                                for n, vv in level:
                                    if vv is None:
                                        continue
                                    points.append((s.name, chart.from_cell, series_index, "x", n, point(vv)))
                                    if len(levels) > 1:
                                        levels_seen.append(
                                            (s.name, chart.from_cell, series_index, ordinal, n, str(vv))
                                        )
                            values = getattr(v, "value_literals", ()) or v.values
                            points.extend(
                                (s.name, chart.from_cell, series_index, "y", n, point(vv))
                                for n, vv in enumerate(values)
                                if vv is not None
                            )
                            for role, expr in [("x", v.categories_range), ("y", v.values_range)]:
                                if expr:
                                    series.append((s.name, chart.from_cell, role, expr))
            out["typed"] = "ok"
        except Exception as exc:  # noqa: BLE001 - document the failing reader, keep labels
            out["typed"] = type(exc).__name__
    meta = doc.metadata if doc else {}
    flows = meta.get("workflows", {})
    procs = [(p["module"].casefold(), p["name"].casefold()) for p in flows.get("procedures", [])]
    formulas = [(r["sheet"], r["cell"]) for r in meta.get("formulas", ())]
    if path.suffix == ".xlsm":
        out["vba"] = flows.get("vba", "missing")
        out["controls"] = len(flows.get("controls", ()))
        out["flow_partial"] = int(bool(flows.get("partial")))
    out["fallback_picture"] = len(truth[6])
    out["fallback_present"] = (Counter(truth[6]) & Counter(fallback_images)).total()
    if path.suffix == ".xlsm":
        reconcile(out, "button", truth[7], [(e["sheet"], e["target"]) for e in flows.get("controls", ())])
    reconcile(out, "levels", truth[8], levels_seen)
    out["point_duplicate_axes"] = len(truth[5]) - len({r[:-1] for r in truth[5]})

    # Compare the numeric representation independently of exact XML strings.
    def binary(rows):
        for entry in rows:
            v = entry[-1]
            yield (*entry[:-1], float(v) if isinstance(v, Decimal) and v.is_finite() else v)

    out["point_binary_match"] = (Counter(binary(truth[5])) & Counter(binary(points))).total()
    for name, want, got in zip(
        ("picture", "chart", "series", "formula", "procedure", "points"),
        truth[:6],
        [images, charts, series, formulas, procs, points],
        strict=True,
    ):
        if name in ("formula", "procedure") and path.suffix != ".xlsm":
            continue
        reconcile(out, name, want, got)
