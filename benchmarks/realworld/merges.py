"""Audit Office merge origins against the unmodified Office XML, without a second renderer."""

import collections
import json
from zipfile import ZipFile

import doctwill
from lxml import etree
from openpyxl.utils.cell import range_boundaries
from run import ROOT, files
from sources import parse


def excel(z):
    rels = {n.get("Id"): n.get("Target") for n in parse(z.read("xl/_rels/workbook.xml.rels"))}
    for sheet in parse(z.read("xl/workbook.xml")).iter("{*}sheet"):
        if sheet.get("state", "visible") != "visible":
            continue
        rid = next(v for k, v in sheet.attrib.items() if k.endswith("}id"))
        path = rels[rid]
        path = path.lstrip("/") if path.startswith("/") else "xl/" + path
        if "chartsheets" in path:
            continue
        with z.open(path) as stream:
            for _, node in etree.iterparse(
                stream,
                events=("end",),
                tag=("{*}mergeCell", "{*}row"),
                no_network=True,
                resolve_entities=False,
            ):
                if node.tag.endswith("}mergeCell"):
                    c, r, right, bottom = range_boundaries(node.get("ref"))
                    if c != right or r != bottom:
                        yield sheet.get("name"), r, c, bottom - r + 1, right - c + 1
                node.clear()


def slides(z):
    # XML stores shapes in stacking order. Native slide reading order
    # sorts the unrotated frames by their vertical and horizontal offsets.
    def position(table):
        frame = next((el for el in table.iterancestors() if el.tag.endswith("}graphicFrame")), None)
        offset = frame.find("{*}xfrm/{*}off") if frame is not None else None
        return (int(offset.get("y", 0)), int(offset.get("x", 0))) if offset is not None else (0, 0)

    rels = {n.get("Id"): n.get("Target") for n in parse(z.read("ppt/_rels/presentation.xml.rels"))}
    for slide, s in enumerate(parse(z.read("ppt/presentation.xml")).iter("{*}sldId"), 1):
        rid = next((v for k, v in s.attrib.items() if k.endswith("}id")), None)
        if not rid:
            continue
        path = rels[rid]
        node = parse(z.read(path.lstrip("/") if path.startswith("/") else "ppt/" + path))
        if node.get("show") in ("0", "false"):
            continue
        for ordinal, table in enumerate(sorted(node.iter("{*}tbl"), key=position), 1):
            for r, row in enumerate(table.findall("{*}tr"), 1):
                for c, cell in enumerate(row.findall("{*}tc"), 1):
                    if any(cell.get(key) in ("1", "true") for key in ("hMerge", "vMerge")):
                        continue
                    h, w = int(cell.get("rowSpan", 1)), int(cell.get("gridSpan", 1))
                    if h > 1 or w > 1:
                        yield f"{slide}/{ordinal}", r, c, h, w


def word(z):
    def val(element, key, default):
        node = element.find("{*}tcPr/{*}" + key)
        if node is None:
            return default
        return next((v for k, v in node.attrib.items() if k.endswith("}val")), "continue")

    for ordinal, table in enumerate(parse(z.read("word/document.xml")).iter("{*}tbl"), 1):
        active = {}
        anchors = []
        for r, row in enumerate(table.findall("{*}tr"), 1):
            new = {}
            c = 1
            for cell in row.findall("{*}tc"):
                width = int(val(cell, "gridSpan", "1"))
                v = val(cell, "vMerge", None)
                if v == "continue" and c in active:
                    active[c][3] += 1
                    new[c] = active[c]
                elif v == "restart" or width > 1:
                    anchor = [ordinal, r, c, 1, width]
                    anchors.append(anchor)
                    if v == "restart":
                        new[c] = anchor
                c += width
            active = new
        for a in anchors:
            if a[3] * a[4] > 1:
                yield tuple(a)


def detected(doc):
    ordinals = collections.Counter()
    for t in doc.tables:
        source = t["source"]
        slide = source.get("slide")
        ordinals[slide] += 1
        area = source.get("sheet", f"{slide}/{ordinals[slide]}" if slide else ordinals[slide])
        left, top = range_boundaries(t["range"])[:2] if t["range"] else (1, 1)
        for m in t["merges"]:
            yield area, m["row"] + top - 1, m["column"] + left - 1, m["rowspan"], m["colspan"]


def main():
    checks = {"xlsx": excel, "pptx": slides, "docx": word}
    report = []
    for entry in files("all"):
        name, ext = entry["file"], entry["ext"]
        if ext not in checks:
            continue
        path = ROOT / "files" / name
        with ZipFile(path) as z:
            raw = collections.Counter(checks[ext](z))
        got = collections.Counter(detected(doctwill.load(path)))
        declared = got
        if ext == "xlsx" and (raw or got):
            declared = collections.Counter()
            ranges = doctwill.load(path, include_table_cells=True).metadata.get("worksheet_merges", {})
            for sheet, refs in ranges.items():
                for ref in refs:
                    c, r, last, bottom = range_boundaries(ref)
                    declared[sheet, r, c, bottom - r + 1, last - c + 1] += 1
        report.append(
            {
                "file": name,
                "ext": ext,
                "expected": raw.total(),
                "rendered": got.total(),
                "rendered_matches": (raw & got).total(),
                "metadata_only": list((declared - got).elements()),
                "extracted": declared.total(),
                "matched": (raw & declared).total(),
                "missing": list((raw - declared).elements()),
                "extra": list((declared - raw).elements()),
                "unexpected_rendered": list((got - raw).elements()),
            }
        )
    for ext in checks:
        subset = [r for r in report if r["ext"] == ext and (r["expected"] or r["extracted"])]
        print(
            ext,
            len(subset),
            "with merges",
            sum(not r["missing"] and not r["extra"] for r in subset),
            "exact",
            [sum(r[k] for r in subset) for k in ("expected", "extracted", "matched")],
            flush=True,
        )
    (ROOT / f"office-{doctwill.__version__}.json").write_text(json.dumps(report, indent=2))
    if any(r["missing"] or r["extra"] or r["unexpected_rendered"] for r in report):
        raise SystemExit("Office merge comparison failed")


if __name__ == "__main__":
    main()
