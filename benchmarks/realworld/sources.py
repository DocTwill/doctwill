"""Independent text witnesses. Preserve visible strings and decimal values without relying on DocTwill."""

import csv
import hashlib
import io
import json
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

from lxml import etree as et


def parse(data):
    return et.fromstring(data, parser=et.XMLParser(resolve_entities=False, no_network=True))


def powerpoint(z):
    result = []
    pages = 0
    # Presentation relationships determine the author order.
    rels = {n.get("Id"): n.get("Target") for n in parse(z.read("ppt/_rels/presentation.xml.rels"))}
    for s in parse(z.read("ppt/presentation.xml")).iter("{*}sldId"):
        rid = next((v for k, v in s.attrib.items() if k.endswith("}id")), None)
        if not rid:
            continue
        name = rels[rid]
        node = parse(z.read(name.lstrip("/") if name.startswith("/") else "ppt/" + name))
        if node.get("show") in ("0", "false"):
            continue
        pages += 1
        for para in node.iter("{*}p"):
            txt = "".join(t.text or "" for t in para.iter("{*}t"))
            if txt:
                result.append(txt)
    return "\n".join(result), {"pages": pages}


def word(z):
    tree = parse(z.read("word/document.xml"))
    result = []
    # An OOXML text box can contain a table (and therefore paragraphs)
    # inside a paragraph. Visit each leaf once. Legacy fallback drawings
    # duplicate their modern AlternateContent choice.
    for fallback in list(tree.iter("{*}Fallback")):
        parent = fallback.getparent()
        if parent.find("{*}Choice") is not None:
            parent.remove(fallback)
    for run in list(tree.iter("{*}r")):
        if run.find("{*}rPr/{*}vanish") is not None:
            run.getparent().remove(run)
    for para in tree.iter("{*}p"):
        values = []
        for c in para.iter():
            if not c.tag.endswith(("}t", "}br", "}tab")):
                continue
            owner = next(c.iterancestors("{*}p"), None)
            if owner is para:
                values.append((c.text or "") if c.tag.endswith("}t") else " ")
        if any(values):
            result.append("".join(values))
    return "\n".join(result), {"tables": sum(1 for _ in tree.iter("{*}tbl"))}


def spreadsheet(z):
    strings = []
    if "xl/sharedStrings.xml" in z.namelist():
        for _, element in et.iterparse(
            io.BytesIO(z.read("xl/sharedStrings.xml")),
            events=("end",),
            tag="{*}si",
            no_network=True,
            resolve_entities=False,
        ):
            strings.append("".join(t.text or "" for t in element.iter("{*}t")))
            element.clear()
    targets = {n.get("Id"): n.get("Target") for n in parse(z.read("xl/_rels/workbook.xml.rels"))}
    vals = []
    cells = 0
    visible = 0
    for sheet in parse(z.read("xl/workbook.xml")).iter("{*}sheet"):
        if sheet.get("state", "visible") != "visible":
            continue
        rid = next((v for k, v in sheet.attrib.items() if k.endswith("}id")), None)
        if not rid:
            continue
        path = targets[rid]
        path = path.lstrip("/") if path.startswith("/") else "xl/" + path
        if "chartsheets" in path:
            continue
        visible += 1
        hidden = set()
        with z.open(path) as stream:
            for _, e in et.iterparse(
                stream, events=("end",), tag=("{*}row", "{*}col"), no_network=True, resolve_entities=False
            ):
                if e.tag.endswith("}col"):
                    if e.get("hidden") in ("1", "true"):
                        hidden.update(range(int(e.get("min")), min(16384, int(e.get("max"))) + 1))
                    continue
                if e.get("hidden") not in ("1", "true"):
                    for c in e.iterchildren("{*}c"):
                        if hidden:
                            col = 0
                            for l in c.get("r", ""):
                                if l.isdigit():
                                    break
                                col = col * 26 + ord(l) - 64
                            if col in hidden:
                                continue
                        ty = c.get("t", "n")
                        val = c.findtext("{*}v")
                        if ty == "inlineStr":
                            val = "".join(t.text or "" for t in c.iter("{*}t"))
                        if not val:
                            continue
                        cells += 1
                        if ty == "s":
                            val = strings[int(val)]
                        elif ty not in ("str", "inlineStr"):
                            continue
                        if val.strip():
                            vals.append(val)
                e.clear()
    return "\n".join(vals), {"sheets": visible, "cells": cells, "strings": len(vals)}


def plain(path):
    return path.read_bytes().decode("utf-8-sig")


def leaves(value):
    if isinstance(value, dict):
        for v in value.values():
            yield from leaves(v)
    elif isinstance(value, list):
        for v in value:
            yield from leaves(v)
    elif isinstance(value, (int, float, str)) and not isinstance(value, bool):
        yield str(value)


def reference(path):
    ext = path.suffix.lower()
    if ext == ".pdf":
        r = subprocess.run(
            ["pdftotext", "-layout", "-enc", "UTF-8", str(path), "-"],
            capture_output=True,
            timeout=26,
            check=True,
        )
        val = r.stdout.decode("utf-8")
        return val, {"pages": val.count("\f")}
    if ext in (".xlsx", ".docx", ".pptx", ".ods"):
        with zipfile.ZipFile(path) as z:
            if ext == ".xlsx":
                return spreadsheet(z)
            if ext == ".docx":
                return word(z)
            if ext == ".pptx":
                return powerpoint(z)
            dom = parse(z.read("content.xml"))
            # ODS comments are stored as paragraphs under annotation elements.
            for note in list(dom.iter("{*}annotation")):
                note.getparent().remove(note)
            return "\n".join("".join(n.itertext()) for n in dom.iter("{*}p")), {}
    if ext == ".xls":
        import xlrd

        x = xlrd.open_workbook(path, on_demand=True)
        try:
            return "\n".join(
                str(c.value)
                for sheet in x.sheets()
                if not sheet.visibility
                for n in range(sheet.nrows)
                if n not in sheet.rowinfo_map or not sheet.rowinfo_map[n].hidden
                for c in sheet.row(n)
                if c.ctype == xlrd.XL_CELL_TEXT
            ), {}
        finally:
            x.release_resources()
    if ext == ".doc":
        with tempfile.TemporaryDirectory() as root:
            subprocess.run(
                [
                    shutil.which("soffice") or "/Applications/LibreOffice.app/Contents/MacOS/soffice",
                    "-env:UserInstallation=" + Path(root, "profile").as_uri(),
                    "--headless",
                    "--convert-to",
                    "txt:Text (encoded):UTF8",
                    "--outdir",
                    root,
                    str(path),
                ],
                capture_output=True,
                timeout=32,
                check=True,
            )
            return plain(Path(root, path.stem + ".txt")), {}
    if ext == ".xml":
        return "\n".join(t for t in parse(path.read_bytes()).itertext() if t.strip()), {}
    if ext == ".json":
        return "\n".join(leaves(json.loads(plain(path)))), {}
    csv.field_size_limit(2097152)
    rows = csv.reader(io.StringIO(plain(path), newline=""))
    return "\n".join(" ".join(row) for row in rows), {}


def workbook(package, path, *, include_formulas=True, **options):
    with package.read_workbook(path, include_formulas=include_formulas, **options) as book:
        h = hashlib.sha256()
        n = 0

        def add(obj):
            h.update(str(obj).encode())
            h.update(b"\n")

        for sheet in book.sheets:
            add(repr(sheet))
            for table in sheet.tables:
                for row in table.iter_rows():
                    add(
                        (
                            row.number,
                            row.values,
                            row.filled_from,
                            row.hidden,
                            row.summary,
                            row.links,
                            row.comments,
                            row.uncached_formulas,
                        )
                    )
                    n += 1
        return h.hexdigest(), {"rows": n, "sheets": len(book.sheets)}


def layout(package, path, encoder):
    def measure(text):
        return len(encoder.encode(text, disallowed_special=()))

    sheet = path.suffix == ".xlsx"
    source = (
        package.iter_spreadsheet_chunks(path, 256, measure=measure) if sheet else package.read_layout(path)
    )
    records = package.iter_contextual_records(
        source, window=0 if sheet else 1, chunk_size=256, context_size=512, measure=measure
    )
    messages = []
    max_seen = peak = 0
    billed = 0
    missing = over = leak = 0
    for idx, record in enumerate(records):
        chunk = record.chunk
        ask = record.request()
        n = measure(chunk.text)
        m = measure(ask["document"])
        peak = max(peak, m)
        max_seen = max(max_seen, n)
        if not sheet:
            billed += m + n + 120
        if n > 256 or m > 512:
            over += 1
        if (
            not chunk.sources
            or len(chunk.block_ids) != len(chunk.sources)
            or chunk.index != idx
            or ask["chunk"] != chunk.text
        ):
            missing += 1
        for key in ("page", "sheet", "slide"):
            if len({s.get(key) for s in chunk.sources}) > 1:
                leak += 1
        messages.append(chunk.text)
    return "\n\n".join(messages), {
        "chunks": len(messages),
        "max_chunk": max_seen,
        "max_context": peak,
        "input_estimate": billed,
        "over_budget": over,
        "invalid": missing,
        "cross_boundary": leak,
    }
