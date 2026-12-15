"""Independent Office questions from OOXML/ODF parts and sandboxed LibreOffice legacy proxies.

Run with Python 3.12, lxml, Pillow and olefile. See office.md for scope, exclusions and evaluation.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import re
import shutil
import subprocess
import tempfile
from collections import Counter, defaultdict
from dataclasses import dataclass
from pathlib import Path
from posixpath import normpath
from zipfile import ZipFile

import olefile
from lxml import etree as ET

LEGACY = {"ppt": "pptx", "pps": "pptx", "rtf": "docx", "doc": "docx"}
FORMATS = {"pptx", "docx", "odt", "odp", *LEGACY}
LO_DEFAULT = "/Applications/LibreOffice.app/Contents/MacOS/soffice"
SANDBOX = '(version 1) (allow default) (deny network-outbound (remote ip "*:*"))'
PROFILE = """<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry">
<item oor:path="/org.openoffice.Office.Common/Security/Scripting">
<prop oor:name="MacroSecurityLevel" oor:op="fuse"><value>3</value></prop>
<prop oor:name="DisableMacrosExecution" oor:op="fuse"><value>true</value></prop>
</item></oor:items>"""


def inventory(root):
    sources = {}
    for record in map(json.loads, (root / "manifest.jsonl").read_text().splitlines()):
        ext = record["format"]
        if ext not in FORMATS:
            continue
        name = record["file"]
        digest = record["sha256"]
        if not re.fullmatch("[0-9a-f]{64}", digest) or name != digest + "." + ext:
            raise ValueError(name)
        path = root / "files" / name
        if name in sources or hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError(name)
        sources[name] = path.resolve()
    return sources


def allowed(path):
    if path.suffix == ".rtf":
        return path.read_bytes().startswith(b"{\\rtf")
    if not olefile.isOleFile(path):
        return False
    with olefile.OleFileIO(path) as ole:
        return not any(
            item.casefold() in {"vba", "macros", "_vba_project_cur"}
            for stream in ole.listdir(streams=True, storages=True)
            for item in stream
        )


def render(sources, cache, soffice):
    proxies = {}
    skipped = {}
    for ext, target in LEGACY.items():
        paths = [p for p in sources.values() if p.suffix == "." + ext]
        if not paths:
            continue
        dest = (cache / ext).resolve()
        dest.mkdir(exist_ok=True, parents=True)
        pending = []
        for path in paths:
            if not allowed(path):
                skipped[path.name] = "not approved for conversion"
                continue
            output = dest / (path.stem + "." + target)
            proxies[path.name] = output
            if not output.exists():
                pending.append(path)
        for start in range(0, len(pending), 32):
            if not Path("/usr/bin/sandbox-exec").exists():
                raise RuntimeError("Legacy conversion requires macOS sandbox-exec or an existing proxy cache")
            with tempfile.TemporaryDirectory() as tmp:
                profile = Path(tmp) / "profile"
                (profile / "user").mkdir(parents=True)
                (profile / "user/registrymodifications.xcu").write_text(PROFILE)
                cmd = [
                    "/usr/bin/sandbox-exec",
                    "-p",
                    SANDBOX,
                    soffice,
                    "-env:UserInstallation=" + profile.as_uri(),
                    "--headless",
                    "--norestore",
                    "--convert-to",
                    "docx:Office Open XML Text" if target == "docx" else "pptx",
                    "--outdir",
                    str(dest),
                    *map(str, pending[start : start + 32]),
                ]
                subprocess.run(cmd, check=True, timeout=240, capture_output=True)
    for name, path in proxies.items():
        if not path.is_file():
            skipped[name] = "no legacy proxy"
    return proxies, skipped


def xml(z, name):
    info = z.getinfo(name)
    if info.file_size > 64 << 20:
        raise ValueError("oversized document part")
    return ET.fromstring(z.read(info), ET.XMLParser(resolve_entities=False, load_dtd=False, no_network=True))


def local(el):
    return el.tag.rsplit("}", 1)[-1] if isinstance(el.tag, str) else ""


def attr(el, key, default=""):
    if el is not None:
        for name, val in el.attrib.items():
            if name.rsplit("}", 1)[-1] == key:
                return val
    return default


def number(el, key, default=1):
    value = int(attr(el, key, default))
    if not 0 <= value <= 65536:
        raise ValueError("invalid dimension")
    return value


def clean(text):
    return " ".join(text.split())


def text_content(el, odf=False):
    def words(node):
        tag = local(node)
        if tag in (
            "del",
            "moveFrom",
            "instrText",
            "fld",
            "txbxContent",
            "annotation",
            "Fallback",
            "tracked-changes",
        ):
            return
        if tag in ("s", "tab", "br", "cr", "line-break"):
            yield " "
        if tag == "t" or odf:
            yield node.text or ""
        for child in node:
            yield from words(child)
            if odf:
                yield child.tail or ""

    return clean("".join(words(el)))


@dataclass
class Cell:
    row: int
    col: int
    value: str
    height: int = 1
    width: int = 1

    @property
    def address(self):
        return f"R{self.row}C{self.col}"

    @property
    def end(self):
        return f"R{self.row + self.height - 1}C{self.col + self.width - 1}"


@dataclass
class Table:
    loc: str
    cells: list[Cell]
    rows: int
    cols: int


@dataclass
class Paragraph:
    loc: str
    text: str
    heading: bool = False


def direct_children(node, tags):
    # Word content controls may wrap a table row or an individual cell.
    for item in node:
        if local(item) in tags:
            yield item
        elif local(item) in {"sdt", "sdtContent", "customXml", "ins", "moveTo"}:
            yield from direct_children(item, tags)


def table(node, loc, mode):
    odf = mode == "odf"
    rows = node.iter("{*}table-row") if odf else direct_children(node, {"tr"})
    cells = []
    nr = nc = 0
    prior = {}
    for row in rows:
        if odf and next((a for a in row.iterancestors() if local(a) == "table"), None) is not node:
            continue
        for _ in range(number(row, "number-rows-repeated")):
            nr += 1
            active = {}
            col = number(row.find("{*}trPr/{*}gridBefore"), "val", 0)
            cells_in_row = direct_children(row, {"tc", "table-cell", "covered-table-cell"})
            for item in (el for el in cells_in_row for _ in range(number(el, "number-columns-repeated"))):
                col += 1
                if col > 65536:
                    raise ValueError("excessive number of columns")
                if mode == "word":
                    width = number(item.find("{*}tcPr/{*}gridSpan"), "val")
                    merge = item.find("{*}tcPr/{*}vMerge")
                    if merge is not None and attr(merge, "val", "continue") == "continue":
                        if col in prior and prior[col].width == width:
                            active[col] = prior[col]
                            active[col].height += 1
                        col += width - 1
                        continue
                    height = 1
                elif mode == "ppt":
                    if any(attr(item, k) in {"1", "true"} for k in ("hMerge", "vMerge")):
                        continue
                    width, height = number(item, "gridSpan"), number(item, "rowSpan")
                else:
                    if local(item) == "covered-table-cell":
                        continue
                    width, height = (
                        number(item, "number-columns-spanned"),
                        number(item, "number-rows-spanned"),
                    )
                parts = [
                    text_content(p, odf)
                    for p in item.iter("{*}p")
                    if next((a for a in p.iterancestors() if local(a) in {"tc", "table-cell"}), None) is item
                    and not any(local(a) in ("del", "moveFrom", "Fallback") for a in p.iterancestors())
                ]
                cell = Cell(nr, col, clean(" ".join(parts)), height, width)
                cells.append(cell)
                if mode == "word":
                    if merge is not None:
                        active[col] = cell
                    col += width - 1
                if len(cells) > 200_000:
                    raise ValueError("large table")
            nc = max(nc, col + number(row.find("{*}trPr/{*}gridAfter"), "val", 0))
            prior = active
    return Table(loc, cells, nr, nc)


def word(z):
    tree = xml(z, "word/document.xml")
    yield from graphics(z, tree, "word/document.xml", "body")
    para = tab = 0
    for item in tree.iter():
        tag = local(item)
        if tag not in {"p", "tbl"} or any(
            local(a) in ("del", "moveFrom", "Fallback") for a in item.iterancestors()
        ):
            continue
        if tag == "tbl":
            tab += 1
            yield table(item, f"body/table:{tab}", "word")
        elif not any(local(a) == "tbl" for a in item.iterancestors()):
            value = text_content(item)
            if value:
                para += 1
                style = attr(item.find("{*}pPr/{*}pStyle"), "val").lower()
                yield Paragraph(f"body/p:{para}", value, style.startswith(("title", "heading")))


def slides(z):
    pres = xml(z, "ppt/presentation.xml")
    rel = xml(z, "ppt/_rels/presentation.xml.rels")
    paths = {
        r.get("Id"): normpath("ppt/" + r.get("Target"))
        if not r.get("Target").startswith("/")
        else r.get("Target")[1:]
        for r in rel
        if r.get("Type", "").endswith("/slide") and r.get("TargetMode") != "External"
    }
    pictures = set()
    for ix, slide_id in enumerate(pres.findall("{*}sldIdLst/{*}sldId"), 1):
        key = next(val for k, val in slide_id.attrib.items() if k.endswith("}id"))
        slide = xml(z, paths[key])
        if attr(slide, "show") in {"0", "false"}:
            continue
        yield from graphics(z, slide, paths[key], f"slide:{ix}", pictures)
        yield from shape_layout(slide, f"slide:{ix}")
        table_id = shape_id = 0
        for item in slide.iter():
            tag = local(item)
            if tag not in ("sp", "tbl") or any(local(a) == "Fallback" for a in item.iterancestors()):
                continue
            prefix = f"slide:{ix}"
            if tag == "tbl":
                table_id += 1
                yield table(item, f"{prefix}/table:{table_id}", "ppt")
                continue
            shape_id += 1
            placeholder = attr(item.find(".//{*}ph"), "type")
            if placeholder in ("sldNum", "dt", "ftr", "hdr") or attr(item.find(".//{*}cNvPr"), "hidden") in (
                "1",
                "true",
            ):
                continue
            for pi, para in enumerate(item.findall("{*}txBody/{*}p"), 1):
                value = text_content(para)
                if value:
                    yield Paragraph(
                        f"{prefix}/shape:{shape_id}/p:{pi}", value, placeholder in ("title", "ctrTitle")
                    )


def open_document(z, deck):
    body = xml(z, "content.xml").find("{*}body")
    scopes = body.iter("{*}page") if deck else [body]
    for ix, root in enumerate(scopes, 1):
        if attr(root, "visibility") == "hidden":
            continue
        prefix = f"slide:{ix}" if deck else "body"
        para = tab = 0
        for item in root.iter():
            tag = local(item)
            if tag not in {"table", "p", "h"} or any(
                local(a) in ("notes", "annotation", "tracked-changes") for a in item.iterancestors()
            ):
                continue
            if tag == "table":
                tab += 1
                yield table(item, f"{prefix}/table:{tab}", "odf")
            elif not any(local(a) == "table" for a in item.iterancestors()):
                value = text_content(item, True)
                if value:
                    para += 1
                    title = tag == "h" or any(attr(a, "class") == "title" for a in item.iterancestors())
                    yield Paragraph(f"{prefix}/p:{para}", value, title)


def read(path):
    with ZipFile(path) as z:
        if path.suffix == ".docx":
            yield from word(z)
        elif path.suffix == ".pptx":
            yield from slides(z)
        else:
            yield from open_document(z, path.suffix == ".odp")


@dataclass
class Question:
    locator: str
    question: str
    answer: str
    kind: str
    scoring: str = "located_text"
    origin: str = "rule"


def clean_value(value):
    return bool(re.search(r"\w", value)) and len(value) <= 130 and not re.fullmatch(r"[\d\s]{40,}", value)


def phrase_questions(loc, scope, value, kind):
    """Test a labelled value, a missing measured quantity or a bounded, contiguous quotation."""
    if not re.search(r"\w", value):
        return
    label_match = re.fullmatch(r"([^\d:：=]{2,50}?)\s*(?:[:：=]\s*|\s+(?=[+−-]?\d))(.{1,110})", value)
    if label_match and re.search(r"[^\W\d_]", label_match[1]) and clean_value(label_match[2]):
        yield Question(
            loc, f"In {scope}, what is given after “{label_match[1]}”?", label_match[2], kind + "_label"
        )
        return
    if len(value) <= 90 and clean_value(value):
        yield Question(loc, f"What text appears in {scope}?", value, kind)
        return
    for sn, sentence in enumerate(re.split(r"(?<=[.?。!！])\s+(?=[^\W\d_])", value)[:12], 1):
        words = sentence.split()
        if len(words) < 8:
            continue
        for m in re.finditer(
            r"(?<![\w.])(?:[$£€¥])?[+-]?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?%?(?!\w)", sentence
        ):
            left = sentence[: m.start()].split()[-9:]
            right = sentence[m.end() :].split()[:7]
            if len(left) < 3 or len(right) < 2 or m[0] in left + right:
                continue
            context = " ".join([*left, "[…]", *right])
            if len(context) <= 180:
                yield Question(
                    loc, f"In {scope}, which figure completes “{context}”?", m[0], kind + "_number"
                )
                break
        else:
            anchor = " ".join(words[:7])
            answer = " ".join(words[7:14])
            if len(anchor) < 100 and clean_value(answer) and answer not in anchor and len(set(words)) >= 5:
                yield Question(
                    loc,
                    f"In {scope}, what {len(words[7:14])} words immediately follow “{anchor}” in sentence {sn}?",
                    answer,
                    kind + "_quote",
                )


def human_locator(loc):
    return ", ".join(
        section.replace(":", " ").replace("p ", "paragraph ")
        if section.startswith("p:")
        else section.replace(":", " ")
        for section in loc.split("/")
    )


def repeated_sections(paras):
    """Compare numeric codes by their printed numbers, never assume they're additive amounts."""
    titles = []
    records = []
    for para in paras:
        title = re.fullmatch(r"(Chapter|Part|Section)\s+\d+\s+.{1,90}", para.text, re.IGNORECASE)
        if title:
            titles.append(para)
            records.append({})
            continue
        field = re.fullmatch(r"([^\W\d_][\w .-]{0,45}?)\s*[:=]?\s+(\d{1,18})", para.text)
        if not field or not records or field[1] in records[-1]:
            return
        records[-1][field[1]] = int(field[2])
    if len(records) < 3 or not records[0] or len({t.text for t in titles}) != len(titles):
        return
    keys = list(records[0])
    if any(list(record) != keys for record in records):
        return
    unit = titles[0].text.split()[0].lower()
    if not all(title.text.lower().startswith(unit + " ") for title in titles):
        return
    loc = f"{paras[0].loc}..{paras[-1].loc}"
    yield Question(
        loc,
        f"How many numbered {unit}s contain the same set of numeric fields?",
        str(len(titles)),
        "section_count",
        "integer",
    )
    if len(keys) > 1 and len(", ".join(keys)) <= 130:
        yield Question(
            loc,
            f"Which numeric field names occur in every {unit}? List them in source order.",
            ", ".join(keys),
            "repeated_fields",
            "ordered_list",
        )
    for key in keys:
        values = [r[key] for r in records]
        for adjective, op in (("smallest", min), ("largest", max)):
            baseline = op(values)
            if values.count(baseline) != 1:
                continue
            value = titles[values.index(baseline)].text
            yield Question(
                f"{loc}/field:{key}",
                f"Comparing the printed integers for “{key}” across {unit}s, which {unit} has the {adjective} number? Give its full heading.",
                value,
                "section_comparison",
                "comparison",
            )


def prose(paras):
    yield from repeated_sections(paras)
    previous = ""
    current = ""
    for obj in paras:
        section = obj.loc.split("/")[0]
        if current != section:
            current = section
            previous = ""
        scope = human_locator(obj.loc)
        if obj.heading and clean_value(obj.text):
            yield Question(obj.loc, f"What heading appears in {scope}?", obj.text, "heading")
        else:
            if previous and obj.text not in previous and len(previous) <= 70:
                scope += f" after “{previous}”"
            yield from phrase_questions(obj.loc, scope, obj.text, "paragraph")
        if obj.heading or re.match(r"^(?:chapter|section|part)\s+\d+\b", obj.text, re.IGNORECASE):
            previous = obj.text


def grids(obj):
    scope = human_locator(obj.loc)
    merged = [c for c in obj.cells if c.height > 1 or c.width > 1]
    valid = (
        obj.rows > 0
        and obj.cols > 0
        and all(
            c.width and c.height and c.row + c.height - 1 <= obj.rows and c.col + c.width - 1 <= obj.cols
            for c in obj.cells
        )
    )
    if not valid:
        return
    if obj.rows * obj.cols > 1:
        yield Question(
            obj.loc,
            f"What are the logical dimensions of {scope}, in rows by columns, including covered cells?",
            f"{obj.rows}x{obj.cols}",
            "table_dimensions",
            "grid_dimensions",
        )
        if merged:
            yield Question(
                obj.loc,
                f"How many merged rectangles are there in {scope}, counting each anchor once?",
                str(len(merged)),
                "table_merge_count",
                "integer",
            )
    top = {}
    left = {}
    for c in obj.cells:
        if not c.value or len(c.value) > 45:
            continue
        if c.row <= 2 and c.width > 1:
            for j in range(c.col, c.col + c.width):
                top[j] = c
        if c.col == 1 and c.height > 1:
            for j in range(c.row, c.row + c.height):
                left[j] = c
    for c in obj.cells:
        loc = f"{obj.loc}/{c.address}"
        if c.height > 1 or c.width > 1:
            yield Question(
                loc,
                f"In {scope}, which inclusive RnCm:RnCm range does the merged cell anchored at {c.address} cover?",
                f"{c.address}:{c.end}",
                "table_span",
                "grid_range",
            )
        if not c.value:
            continue
        context = []
        for item in (left.get(c.row), top.get(c.col)):
            if (
                item
                and item is not c
                and c.value not in item.value
                and not re.fullmatch(r"[A-Z]\d{4,}", item.value)
            ):
                context.append(f"{item.address} reads “{item.value}”")
        relation = " (" + ", ".join(context) + ")" if context else ""
        if clean_value(c.value):
            kind = "table_covered_value" if c.end != c.address else "table_value"
            yield Question(
                loc,
                f"In {scope}{relation}, what text occupies row {c.row + c.height - 1}, column {c.col + c.width - 1}, including any merge covering that position?",
                c.value,
                kind,
            )
        else:
            yield from phrase_questions(loc, f"{scope}, cell {c.address}", c.value, "table")


def layout_evidence(path):
    """Verify the reviewed observations against original package records, including true empty inputs."""
    with ZipFile(path) as z:
        if path.suffix == ".docx":
            body = xml(z, "word/document.xml").find("{*}body")
            return {
                "word/document.xml/body/nonempty_text": str(
                    sum(bool(clean(t.text or "")) for t in body.iter("{*}t"))
                ),
                "word/document.xml/body/paragraphs": str(len(body.findall("{*}p"))),
            }
        if path.suffix == ".odp":
            page = xml(z, "content.xml").find("{*}body/{*}presentation/{*}page")
            name = attr(page, "master-page-name")
            master = next(o for o in xml(z, "styles.xml").iter("{*}master-page") if attr(o, "name") == name)
            footer = next(f for f in master.findall("{*}frame") if attr(f, "class") == "footer")
            title = next(f for f in page.findall("{*}frame") if attr(f, "class") == "title")
            return {
                f"slide:1/styles.xml/master-page:{name}/footer": text_content(footer, True),
                "slide:1/content.xml/title": str(
                    sum(bool(text_content(p, True)) for p in title.iter("{*}p"))
                ),
            }
        pres = xml(z, "ppt/presentation.xml")
        slide_ids = pres.findall("{*}sldIdLst/{*}sldId")
        facts = {"ppt/presentation.xml/sldIdLst": str(len(slide_ids))}
        if not slide_ids:
            return facts
        key = next(v for k, v in slide_ids[0].attrib.items() if k.endswith("}id"))
        first = next(t for t in xml(z, "ppt/_rels/presentation.xml.rels") if attr(t, "Id") == key)
        part = normpath("ppt/" + attr(first, "Target"))
        tree = xml(z, part).find("{*}cSld/{*}spTree")
        facts["slide:1/spTree/objects"] = str(
            sum(local(o) in {"pic", "sp", "cxnSp", "graphicFrame", "grpSp"} for o in tree)
        )
        facts["slide:1/spTree/grpSp"] = str(len(list(tree.iter("{*}grpSp"))))
        rel = xml(z, "ppt/slides/_rels/" + Path(part).name + ".rels")
        for r in rel:
            if attr(r, "Type").endswith("/notesSlide") and attr(r, "TargetMode") != "External":
                notes = xml(z, normpath("ppt/slides/" + attr(r, "Target")))
                facts["slide:1/notes/body"] = clean(
                    " ".join(
                        text_content(o)
                        for o in notes.iter("{*}sp")
                        if attr(o.find(".//{*}ph"), "type") == "body"
                    )
                )
        pic = tree.find("{*}pic/{*}blipFill/{*}blip")
        if pic is not None:
            link = next(r for r in rel if attr(r, "Id") == attr(pic, "link"))
            facts["slide:1/picture:1/relationship"] = attr(link, "TargetMode")
            facts["slide:1/picture:1/embedded"] = str(int(bool(attr(pic, "embed"))))
        shapes = list(tree.iter("{*}sp"))
        if len(shapes) == 1:
            geom = attr(shapes[0].find("{*}spPr/{*}prstGeom"), "prst")
            facts["slide:1/shape:1/prstGeom"] = geom
            xf = shapes[0].find("{*}spPr/{*}xfrm")
            if geom == "chevron" and not attr(xf, "rot") and not attr(xf, "flipH"):
                facts["slide:1/shape:1/point"] = "right"
            size = pres.find("{*}sldSz")
            off, ext = xf.find("{*}off"), xf.find("{*}ext")
            if all(
                2 * int(off.get(axis)) + int(ext.get("c" + axis)) == int(size.get("c" + axis))
                for axis in ("x", "y")
            ):
                facts["slide:1/shape:1/center"] = "center"
        by_type = defaultdict(list)
        for shape in shapes:
            by_type[attr(shape.find("{*}spPr/{*}prstGeom"), "prst")].append(shape)
        for kind, group in by_type.items():
            loc = "slide:1/spTree/prstGeom:" + kind
            facts[loc] = str(len(group))
            fills = {attr(o.find("{*}spPr/{*}solidFill/{*}srgbClr"), "val") for o in group}
            if len(fills) == 1:
                facts[loc + "/solidFill"] = next(iter(fills))
        gray = []
        for s in by_type["rect"]:
            color = attr(s.find("{*}spPr/{*}solidFill/{*}srgbClr"), "val")
            if len(color) == 6 and color[:2] == color[2:4] == color[4:] and color[:2] not in {"00", "FF"}:
                gray.append(s)
        if gray:
            sizes = [s.find("{*}spPr/{*}xfrm/{*}ext") for s in gray]
            facts["slide:1/spTree/rect/portrait"] = str(
                sum(int(s.get("cx")) < int(s.get("cy")) for s in sizes)
            )
            facts["slide:1/spTree/rect/landscape"] = str(
                sum(int(s.get("cx")) > int(s.get("cy")) for s in sizes)
            )
            facts["slide:1/spTree/rect/solidFill"] = attr(
                gray[0].find("{*}spPr/{*}solidFill/{*}srgbClr"), "val"
            )
        return facts


def reviewed():
    results = defaultdict(list)
    for line in Path(__file__).with_name("office_review.txt").read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        if line.startswith("@"):
            name = line[1:]
            continue
        loc, question, answer, *category = line.split("|")
        if category:
            kind = "office_negative" if category[0] == "negative_control" else "office_layout"
            results[name].append(Question(loc, question, answer, kind, category[0], "agent"))
        else:
            results[name].append(Question(loc, question, answer, "office_reading", origin="agent"))
    return results


def select(objects, authored, extra=()):
    """No repeats within a file. Distribute the cap over categories and source positions."""
    paragraphs = [o for o in objects if isinstance(o, Paragraph)]
    tables = [o for o in objects if isinstance(o, Table)]
    seen = set()
    agent_locs = set()
    if authored:
        values = {o.loc: o.text for o in paragraphs}
        values.update({f"{o.loc}/{c.address}": c.value for o in tables for c in o.cells})
    for q in authored:
        if q.answer not in values.get(q.locator, "") or q.question in seen:
            raise ValueError(f"Check reviewer source: {q.locator}, {q.answer}")
        seen.add(q.question)
        agent_locs.add(q.locator)
    if len(authored) >= 30:
        return authored
    output = list(authored)
    categories = defaultdict(list)

    facts = set()

    def add(q):
        fact = (q.locator, q.kind, q.answer.casefold())
        if fact in facts:
            return
        if q.locator in agent_locs or q.question in seen:
            return
        if len(q.answer) >= 3 and q.answer.casefold() in q.question.casefold():
            return
        seen.add(q.question)
        facts.add(fact)
        categories[q.kind].append(q)

    for q in prose(paragraphs):
        add(q)
    for obj in tables:
        for q in grids(obj):
            add(q)
    supplementary = []
    for q in extra:
        if q.kind in LAYOUT_KINDS:
            supplementary.append(q)
        else:
            add(q)
    if len(output) + sum(map(len, categories.values())) < 30:
        for q in supplementary:
            add(q)
    sizes = {key: 0 for key in categories}
    while len(output) + sum(sizes.values()) < 50:
        previous = sum(sizes.values())
        for key, group in categories.items():
            if sizes[key] < len(group):
                sizes[key] += 1
            if len(output) + sum(sizes.values()) == 50:
                break
        if previous == sum(sizes.values()):
            break
    for key, group in categories.items():
        n = sizes[key]
        for i in range(n):
            output.append(group[int((i + 0.5) * len(group) / n)])
    return output


def chart_questions(chart, loc):
    scope = human_locator(loc)
    title = chart.find("{*}chart/{*}title")
    if title is not None:
        name = clean(" ".join(text_content(p) for p in title.iter("{*}p")))
        if not name:
            name = clean(" ".join(t.text or "" for t in title.iter("{*}v")))
        if clean_value(name):
            yield Question(loc, f"What title is recorded in {scope}?", name, "chart_title")
    for ix, series in enumerate(chart.iter("{*}ser"), 1):
        label = series.find("{*}tx")
        name = clean("".join(t.text or "" for t in label.iter("{*}v"))) if label is not None else ""
        ref = f"{loc}/series:{ix}"
        if clean_value(name):
            yield Question(ref, f"What is the name of series {ix} in {scope}?", name, "chart_series")
        categories = {}
        axis = "cat" if series.find("{*}cat") is not None else "xVal"
        for point in series.findall("{*}" + axis + "/.//{*}pt"):
            categories.setdefault(point.get("idx"), clean(point.findtext("{*}v", "")))
        for axis in ("val", "yVal", "bubbleSize"):
            for point in series.findall("{*}" + axis + "/.//{*}pt"):
                key = point.get("idx")
                value = clean(point.findtext("{*}v", ""))
                if not key or not key.isdigit() or not clean_value(value):
                    continue
                category = categories.get(key, "")
                label = f" ({category})" if clean_value(category) and category != value else ""
                series_name = f" ({name})" if clean_value(name) else ""
                dimension = {"val": "value", "yVal": "y-value", "bubbleSize": "bubble size"}[axis]
                yield Question(
                    f"{ref}/{axis}:{key}",
                    f"In {scope}, series {ix}{series_name}, what {dimension} is cached at zero-based point {key}{label}?",
                    value,
                    "chart_point",
                    "cached_value",
                )


# Supplement short inputs with independent evidence from linked parts. Keep source
# objects distinct from what is visible after scaling, cropping or applying a theme.
LAYOUT_KINDS = {"plot_type", "plot_grouping", "axis_labels", "picture_size", "shape_presets", "shape_count"}


def chart_layout(chart, loc):
    scope = human_locator(loc)
    plots = chart.find("{*}chart/{*}plotArea")
    if plots is None:
        return
    seen = set()
    for ix, plot in enumerate((p for p in plots if local(p).endswith("Chart")), 1):
        part = f"{loc}/plot:{ix}"
        yield Question(
            part,
            f"Which OOXML chart element defines plot {ix} in {scope}?",
            local(plot),
            "plot_type",
            "xml_name",
        )
        grouping = attr(plot.find("{*}grouping"), "val")
        if grouping:
            yield Question(
                part + "/grouping",
                f"What grouping mode does plot {ix} use in {scope}?",
                grouping,
                "plot_grouping",
                "xml_name",
            )
        # A hierarchy needs multiple levels. A single list would lose that context.
        for idx, series in enumerate(plot.findall("{*}ser"), 1):
            cat = series.find("{*}cat")
            if cat is None or cat.find(".//{*}lvl") is not None:
                continue
            points = [(p.get("idx", ""), clean(p.findtext("{*}v", ""))) for p in cat.iter("{*}pt")]
            if len(points) < 2 or any(not key.isdigit() or not text for key, text in points):
                continue
            keys = [int(k) for k, _ in points]
            if len(set(keys)) != len(keys):
                continue
            labels = ", ".join(text for _, text in sorted(points, key=lambda p: int(p[0])))
            if clean_value(labels) and labels not in seen:
                seen.add(labels)
                yield Question(
                    f"{part}/series:{idx}/cat",
                    f"In {scope}, which category labels are cached for series {idx} of plot {ix}, in ascending point index order?",
                    labels,
                    "axis_labels",
                    "ordered_list",
                )


def shape_layout(slide, scope):
    geometries = Counter()
    for o in slide.iter("{*}sp"):
        if (
            any(
                local(a) == "Fallback"
                or (local(a) == "grpSp" and attr(a.find("{*}nvGrpSpPr/{*}cNvPr"), "hidden") in {"1", "true"})
                for a in o.iterancestors()
            )
            or o.find(".//{*}ph") is not None
        ):
            continue
        if attr(o.find(".//{*}cNvPr"), "hidden") in {"1", "true"} or attr(
            o.find(".//{*}cNvSpPr"), "txBox"
        ) in {"1", "true"}:
            continue
        geom = attr(o.find("{*}spPr/{*}prstGeom"), "prst")
        if geom:
            geometries[geom] += 1
    names = ", ".join(geometries)
    if clean_value(names):
        yield Question(
            f"{scope}/spTree/prstGeom",
            f"Which distinct non-hidden DrawingML shape presets occur in {human_locator(scope)}, in first occurrence order, excluding pictures, placeholders and text boxes?",
            names,
            "shape_presets",
            "ordered_list",
        )
    for geom, count in geometries.items():
        if count > 1:
            yield Question(
                f"{scope}/spTree/prstGeom:{geom}",
                f"How many non-hidden shapes use the {geom} preset on {human_locator(scope)}, including nested groups but excluding pictures, placeholders and text boxes?",
                str(count),
                "shape_count",
                "integer",
            )


def picture_size(z, path, scope, images):
    from PIL import Image, UnidentifiedImageError

    try:
        with z.open(path) as stream, Image.open(stream, formats=("PNG", "JPEG", "TIFF", "GIF")) as picture:
            width, height = picture.size
    except (UnidentifiedImageError, OSError, Image.DecompressionBombError):
        return
    yield Question(
        f"{scope}/picture:{images}/{path}",
        f"What are the encoded pixel dimensions of embedded picture {images} in {human_locator(scope)} before cropping or resizing, in width by height order?",
        f"{width}x{height}",
        "picture_size",
        "pixel_dimensions",
    )


def graphics(z, root, part, scope, pictures=None):
    """Follow only local relationships referenced by a picture or chart in this part."""
    from posixpath import basename, dirname, join

    rels = join(dirname(part), "_rels", basename(part) + ".rels")
    if rels not in z.namelist():
        return
    if pictures is None:
        pictures = set()
    targets = {}
    for r in xml(z, rels):
        if r.get("TargetMode") == "External" or not r.get("Target"):
            continue
        destination = normpath(join(dirname(part), r.get("Target"))).lstrip("/")
        if destination in z.NameToInfo:
            targets[r.get("Id")] = destination
    charts = images = diagrams = 0
    # Word section headers and footers are not part of the body paragraph count.
    linked = set()
    for item in root.iter():
        if local(item) in {"headerReference", "footerReference"}:
            path = targets.get(attr(item, "id"))
            if path and path not in linked and path.endswith(".xml"):
                linked.add(path)
                for idx, para in enumerate(xml(z, path).iter("{*}p"), 1):
                    if any(local(a) in {"Fallback", "del", "moveFrom"} for a in para.iterancestors()):
                        continue
                    # Page numbers and dates can change when the legacy renderer repaginates.
                    if any(local(k) in {"fldChar", "fldSimple", "instrText"} for k in para.iter()):
                        continue
                    value = text_content(para)
                    if clean_value(value):
                        yield Question(
                            f"{path}/p:{idx}",
                            f"What text is in paragraph {idx} of linked {path}?",
                            value,
                            "running_text",
                        )
        if local(item) not in {"chart", "pic", "relIds"} or any(
            local(a) in {"Fallback", "del", "moveFrom"} for a in item.iterancestors()
        ):
            continue
        if local(item) == "relIds":
            path = targets.get(attr(item, "dm"))
            if path and path.endswith(".xml"):
                diagrams += 1
                for idx, point in enumerate(xml(z, path).findall("{*}ptLst/{*}pt"), 1):
                    if attr(point, "type", "node") not in {"node", "asst"}:
                        continue
                    value = clean(" ".join(text_content(p) for p in point.iter("{*}p")))
                    if clean_value(value):
                        yield Question(
                            f"{scope}/diagram:{diagrams}/point:{idx}",
                            f"In {human_locator(scope)}, what label appears at data point {idx} of diagram {diagrams}, counting all point records in document order?",
                            value,
                            "diagram_node",
                        )
        elif local(item) == "chart":
            path = targets.get(attr(item, "id"))
            if path and path.endswith(".xml"):
                charts += 1
                chart = xml(z, path)
                yield from chart_questions(chart, f"{scope}/chart:{charts}")
                yield from chart_layout(chart, f"{scope}/chart:{charts}")
        else:
            blip = item.find(".//{*}blip")
            if attr(blip, "embed") not in targets:
                continue
            images += 1
            target = targets[attr(blip, "embed")]
            if target not in pictures:
                pictures.add(target)
                yield from picture_size(z, target, scope, images)
            data = item.find(".//{*}cNvPr")
            for k in ("descr", "title"):
                value = clean(attr(data, k))
                if clean_value(value):
                    yield Question(
                        f"{scope}/picture:{images}",
                        f"What {('description' if k == 'descr' else 'title')} is assigned to embedded picture {images} in {human_locator(scope)}?",
                        value,
                        "image_alt",
                    )
                    break
    if images:
        yield Question(
            scope,
            f"How many embedded picture occurrences appear in {human_locator(scope)}, counting reused images separately?",
            str(images),
            "image_occurrences",
            "integer",
        )
    if charts > 1:
        yield Question(
            scope,
            f"How many embedded charts appear in {human_locator(scope)}?",
            str(charts),
            "chart_count",
            "integer",
        )


def deep_text(z):
    """Use a bounded Expat event stream for very deep XML. Never relax lxml's security limits."""
    from xml.parsers import expat

    engine = expat.ParserCreate(namespace_separator="}")
    depth = 0
    tags = []
    fragments = []
    paragraphs = []
    count = 0
    excluded = 0
    ignore = {"del", "moveFrom", "Fallback", "instrText"}

    def reject(*args):
        raise ValueError("no document types or external entities")

    def start(name, attrs):
        nonlocal depth, count, excluded
        depth += 1
        if depth > 32_768:
            raise ValueError("document nesting limit")
        key = name.rsplit("}", 1)[-1]
        tags.append(key)
        if key in ignore:
            excluded += 1
        if key == "p":
            count += 1
            fragments.append([count, []])
        if key in ("br", "tab") and fragments:
            fragments[-1][1].append(" ")

    def data(value):
        if fragments and tags[-1] == "t" and not excluded:
            fragments[-1][1].append(value)

    def end(name):
        nonlocal depth, excluded
        key = tags.pop()
        if key == "p":
            n, text = fragments.pop()
            value = clean("".join(text))
            if value:
                paragraphs.append(Paragraph(f"body/xml-paragraph:{n}", value))
        if key in ignore:
            excluded -= 1
        depth -= 1

    engine.StartDoctypeDeclHandler = engine.ExternalEntityRefHandler = reject
    engine.StartElementHandler = start
    engine.CharacterDataHandler = data
    engine.EndElementHandler = end
    engine.Parse(z.read("word/document.xml"), True)
    return paragraphs


def source(path):
    try:
        return list(read(path))
    except ET.XMLSyntaxError as exc:
        if "Excessive depth" not in str(exc) or path.suffix != ".docx":
            raise
        with ZipFile(path) as z:
            return deep_text(z)


def generate(root, cache, soffice, out, ledger):
    files = inventory(root)
    groups = {
        row["file"]: row.get("group", "")
        for row in map(json.loads, (root / "manifest.jsonl").read_text().splitlines())
    }
    proxies, skipped = render(files, cache, soffice)
    agent = reviewed()
    counts = Counter()
    kinds = Counter()
    out.parent.mkdir(exist_ok=True, parents=True)
    if ledger:
        ledger.parent.mkdir(exist_ok=True, parents=True)
    details = []
    with out.open("wb") as stream, gzip.GzipFile(filename="", fileobj=stream, mode="wb", mtime=0) as gz:
        for name, path in sorted(files.items()):
            method = "libreoffice_proxy" if name in proxies else "package_xml"
            records = []
            if not name in skipped:
                items = source(proxies.get(name, path))
                # A header-only RTF may render to a completely blank DOCX. Validate
                # any reviewed ASCII facts against raw bytes, never its empty proxy.
                if path.suffix == ".rtf" and not items and agent.get(name):
                    raw = path.read_bytes().decode("latin1")
                    if r"{\header" not in raw:
                        raise ValueError("Expected an RTF header")
                    items = [Paragraph("rtf:header", raw.split(r"{\header", 1)[1])]
                    method = "rtf_literal"
                if any(isinstance(o, Paragraph) and "/xml-paragraph:" in o.loc for o in items):
                    method = "package_xml_stream"
                authored = agent.get(name, [])
                if authored and authored[0].kind in {"office_layout", "office_negative"}:
                    evidence = layout_evidence(path)
                    for q in authored:
                        if evidence.get(q.locator) != q.answer:
                            raise ValueError(f"Check layout source: {name} {q.locator}")
                    records = authored
                else:
                    records = select(items, authored, [q for q in items if isinstance(q, Question)])
            status = skipped.get(
                name, "covered" if len(records) >= 30 else "partial" if records else "no_questions"
            )
            counts[path.suffix, status] += 1
            for q in records:
                row = {"file": name, "source_method": method, **vars(q)}
                gz.write((json.dumps(row, ensure_ascii=False, sort_keys=True) + "\n").encode())
                kinds[q.origin, q.kind] += 1
            details.append(
                {
                    "file": name,
                    "group": groups[name],
                    "negative": sum(q.scoring == "negative_control" for q in records),
                    "status": status,
                    "count": len(records),
                    "agent": sum(q.origin == "agent" for q in records),
                    "source_method": method,
                }
            )
    if ledger:
        ledger.write_text("".join(json.dumps(q) + "\n" for q in details))
    print("Files by extension and coverage", dict(sorted(counts.items())))
    print("Questions by origin and task", dict(sorted(kinds.items())))
    print(len(files), "files,", sum(kinds.values()), "questions")


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("--output", required=True, type=Path)
    cli.add_argument("--cache", type=Path, help="Persistent private LibreOffice conversion folder")
    cli.add_argument("--ledger", type=Path, help="Per-file counts, including zero-question inputs")
    cli.add_argument(
        "--soffice", default=LO_DEFAULT if Path(LO_DEFAULT).exists() else shutil.which("soffice")
    )
    args = cli.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        generate(args.root, args.cache or Path(tmp), args.soffice, args.output, args.ledger)


if __name__ == "__main__":
    main()
