"""Generate adversarial source layouts and test the installed library without OCR."""

import argparse
import csv
import datetime as dt
import io
import json
import tempfile
import unicodedata
import zipfile
from collections import Counter
from pathlib import Path

import doctwill
import xlsxwriter
from docx import Document
from pptx import Presentation
from pptx.util import Inches
from reportlab.lib import colors
from reportlab.lib.pagesizes import A4
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from reportlab.pdfgen.canvas import Canvas
from reportlab.platypus import Table, TableStyle


def norm(s):
    return "".join(unicodedata.normalize("NFC", s).split())


def scope(chunk):
    return [r["title"] for r in chunk.context_nodes if r["signal"] != "source" and r.get("title")]


class Ledger:
    def __init__(self):
        self.rows = {}

    def test(self, dimension, metric, file, key, passed, problem="missing"):
        ref = (dimension, metric, str(file), str(key))
        if ref in self.rows:
            raise ValueError(f"Duplicate probe {ref}")
        self.rows[ref] = (int(bool(passed)), "" if passed else problem)

    def save(self, folder):
        with (folder / "probes.csv").open("w", newline="", encoding="utf8") as f:
            w = csv.writer(f, lineterminator="\n")
            w.writerow(["dimension", "metric", "case", "key", "passed", "failure"])
            w.writerows([*k, *self.rows[k]] for k in sorted(self.rows))
        totals = Counter(k[:2] for k in self.rows)
        hits = Counter(k[:2] for k, v in self.rows.items() if v[0])
        with (folder / "metrics.csv").open("w", newline="") as f:
            w = csv.writer(f, lineterminator="\n")
            w.writerow(["dimension", "metric", "passed", "expected"])
            for k, n in sorted(totals.items()):
                w.writerow([*k, hits[k], n])


def continuation(root, out):
    # The last page starts an unrelated ledger with identical column geometry.
    for i in range(12):
        name = f"books-{i:02}.pdf"
        file = root / name
        canvas = Canvas(str(file), pagesize=A4, invariant=1)
        expected = []
        for page in (1, 2, 3):
            title = "Alder" if page < 3 else "Cedar"
            repeat = page != 2 or i % 2 == 0
            header = ["Order", "Batch", "Pallets", "Charge"]
            if page != 2 or i % 3 != 0:
                canvas.setFont("Helvetica-Bold", 15)
                label = f"Chapter {1 if page < 3 else 2} {title} distribution"
                canvas.drawString(52, 779, label if page != 2 else f"Table {i + 1} (continued)")
            if page == 1:
                canvas.setFont("Helvetica", 11)
                canvas.drawString(52, 751, f"Table {i + 1} distribution orders")
            data = [
                [f"WX{i:02}{page}{n:02}", f"Q{n:03}", str(n + 10), str(300000 + i * 100 + page * 10 + n)]
                for n in range(8)
            ]
            expected.append((page, title, repeat, header, data))
            t = Table(([header] if repeat else []) + data, colWidths=[124, 102, 87, 111], rowHeights=25)
            t.setStyle(TableStyle([("GRID", (0, 0), (-1, -1), 0.8, colors.black)]))
            t.wrap(490, 680)
            t.drawOn(canvas, 52, 494)
            canvas.showPage()
        canvas.save()
        d = doctwill.load(file, include_table_cells=True)
        g = doctwill.read_layout(file)
        chunks = g.chunks(208, graph_aided=True)
        for page, title, repeat, header, data in expected:
            tables = [t for t in d.tables if t["source"].get("page") == page]
            observed = []
            for t in tables:
                cells = {(v["row"], v["column"]): v["text"] for v in t["cells"]}
                observed.extend([[cells.get((j, k)) for k in range(1, 5)] for j in range(1, t["rows"] + 1)])
            for irow, row in enumerate(data):
                key = row[0]
                index = irow + int(repeat)
                out.test(
                    "pagination",
                    "row_coordinates",
                    name,
                    key,
                    len(observed) > index and observed[index] == row,
                    "wrong coordinate, value or page",
                )
                hits = [c for c in chunks if key in c.text and {s["page"] for s in c.sources} == {page}]
                out.test(
                    "pagination", "row_citation", name, key, any(all(v in c.text for v in row) for c in hits)
                )
                if page == 2:
                    out.test(
                        "pagination",
                        "repeated_header" if repeat else "inherited_header",
                        name,
                        key,
                        any(all(v in "\n".join([c.text, *scope(c)]) for v in header + row) for c in hits),
                        "header absent from continuation",
                    )
                if page == 3:
                    out.test(
                        "contamination",
                        "new_table_reset",
                        name,
                        key,
                        any(title in " ".join(scope(c)) and "Alder" not in " ".join(scope(c)) for c in hits),
                        "wrong or missing section on new table",
                    )
            if page == 2 and not repeat:
                out.test(
                    "pagination",
                    "first_row_is_data",
                    name,
                    str(page),
                    bool(tables) and all(t["headers"] != data[0] for t in tables),
                    "first data row promoted to header or missing table",
                )


def hierarchy(root, out):
    for ext in ("md", "docx", "html", "xml", "txt"):
        file = root / f"hierarchy.{ext}"
        elements = []
        truth = []
        word = Document()
        if ext == "xml":
            elements.append("<manual>")
        for i, area in enumerate(("North", "South", "West", "East"), 1):
            title = f"Chapter {i} {area}"
            if ext == "xml":
                elements.append(f"<chapter><title>{title}</title>")
            elif ext == "html":
                elements.append(f"<h1>{title}</h1>")
            elif ext == "docx":
                word.add_heading(title, level=1)
            else:
                elements.append(("# " if ext == "md" else "") + title)
            for j, field in enumerate(("Packing", "Calibration", "Release"), 1):
                subtitle = f"Section {j} {field}"
                if ext == "xml":
                    elements.append(f"<section><title>{subtitle}</title>")
                elif ext == "html":
                    elements.append(f"<h2>{subtitle}</h2>")
                elif ext == "docx":
                    word.add_heading(subtitle, level=2)
                else:
                    elements.append(("## " if ext == "md" else "") + subtitle)
                key = f"GO{i:02}{j:03}"
                text = f"Verify alignment and record the final reading on the plant inspection sheet. Lot {key} requires sign off."
                truth.append((key, area, field))
                if ext == "xml":
                    elements.append(f"<p>{text}</p></section>")
                elif ext == "html":
                    elements.append(f"<p>{text}</p>")
                elif ext == "docx":
                    word.add_paragraph(text)
                else:
                    elements.append(text)
            if ext == "xml":
                elements.append("</chapter>")
        if ext == "xml":
            elements.append("</manual>")
        if ext == "docx":
            word.save(file)
        else:
            file.write_text("\n\n".join(elements), encoding="utf8")
        graph = doctwill.read_layout(file)
        chunks = graph.chunks(112, graph_aided=True)
        for key, area, field in truth:
            selected = [c for c in chunks if key in c.text]
            paths = [scope(c) for c in selected]
            correct = any(len(p) >= 2 and area in p[-2] and field in p[-1] for p in paths)
            out.test(
                "hierarchy",
                "ancestor_path",
                file.name,
                key,
                correct,
                "expected parent and child missing or disordered",
            )
            out.test(
                "contamination",
                "sibling_exclusion",
                file.name,
                key,
                correct
                and all(
                    not any(
                        other != area and other in " ".join(p) for other in ("North", "South", "West", "East")
                    )
                    for p in paths
                ),
                "wrong or incomplete branch",
            )


def language(root, out):
    locales = {
        "zh-TW": "製造批號　零件編碼　應付金額",
        "zh-CN": "设备编号　生产批次　应付金额",
        "ja": "出荷番号　検査記録　納入予定",
        "en": "Assembly lot and payment terms",
        "mixed": "倉庫 A-5・Tokyo 東京　温度 23.5 °C",
    }
    for ext in ("txt", "md", "html", "docx", "pptx", "xlsx", "jsonl", "xml"):
        file = root / f"labels.{ext}"
        word = Document()
        pres = Presentation()
        records = []
        expected = []
        for i, (locale, words) in enumerate(locales.items()):
            for j in range(4):
                key = f"ML{i}{j:02}"
                value = f"{key} {words} {61570 + i * 13 + j}"
                expected.append((locale, key, value))
                word.add_paragraph(value)
                slide = pres.slides.add_slide(pres.slide_layouts[6])
                slide.shapes.add_textbox(Inches(0.5), Inches(1), Inches(8), Inches(2)).text = value
                if ext == "jsonl":
                    records.append(json.dumps({"text": value}, ensure_ascii=False))
                elif ext in ("html", "xml"):
                    records.append(f"<p>{value}</p>")
                else:
                    records.append(value)
        if ext == "docx":
            word.save(file)
        elif ext == "pptx":
            pres.save(file)
        elif ext == "xlsx":
            with xlsxwriter.Workbook(file) as book:
                sheet = book.add_worksheet("Labels")
                sheet.write_row(0, 0, ["ID", "Language", "Label"])
                for n, (lang, key, v) in enumerate(expected, 1):
                    sheet.write_row(n, 0, [key, lang, v])
        elif ext in ("xml", "html"):
            file.write_text("<article>" + "".join(records) + "</article>", encoding="utf8")
        else:
            file.write_text("\n".join(records), encoding="utf8")
        doc = doctwill.load(file)
        chunks = doctwill.read_layout(file).chunks(160, graph_aided=True, pack_rows=False)
        for lang, key, value in expected:
            out.test("language", "text_" + lang, file.name, key, norm(value) in norm(doc.content))
            out.test(
                "language",
                "chunk_" + lang,
                file.name,
                key,
                any(norm(value) in norm(c.text) and c.sources for c in chunks),
            )
    for vertical in (False, True):
        font = UnicodeCIDFont("HeiseiMin-W3", isVertical=vertical)
        pdfmetrics.registerFont(font)
        file = root / ("vertical.pdf" if vertical else "horizontal.pdf")
        pdf = Canvas(str(file), pagesize=A4, invariant=1)
        for n in range(8):
            pdf.setFont(font.fontName, 17)
            pdf.drawString(390 if vertical else 60, 700, "出荷番号" + str(1201 + n) + "検査記録")
            pdf.showPage()
        pdf.save()
        g = doctwill.read_layout(file)
        for n in range(8):
            body = "".join(b.text for b in g.blocks if b.source.get("page") == n + 1)
            out.test(
                "language",
                "vertical_pdf" if vertical else "horizontal_pdf",
                file.name,
                n + 1,
                "出荷番号" + str(1201 + n) + "検査記録" in norm(body),
                "glyphs missing or reordered",
            )


def data_types(root, out):
    path = root / "typed.xlsx"
    checks = []
    with xlsxwriter.Workbook(path) as wb:
        s = wb.add_worksheet("Parts")
        s.write_row(0, 0, ["SKU", "Price", "Margin", "Date", "Enabled", "Bin", "Unit", "Precise"])
        money = wb.add_format({"num_format": '"$"#,##0.00;("$"#,##0.00)'})
        ratio = wb.add_format({"num_format": "0.00%"})
        when = wb.add_format({"num_format": "yyyy-mm-dd"})
        code = wb.add_format({"num_format": "000000"})
        for n in range(1, 33):
            key = f"000{n:04d}"
            amount = (1000 + n + 0.25) * (-1 if n % 2 else 1)
            rate = (n - 16) / 1000
            date = dt.date(2024, 2, 10) + dt.timedelta(days=n)
            unit = ("m²", "kg", "μm", "kWh")[n % 4]
            precise = str(984710000000000000 + n)
            values = [key, amount, rate, date, bool(n % 2), n, unit, precise]
            for col, (v, fmt) in enumerate(
                zip(values, [None, money, ratio, when, None, code, None, None], strict=True)
            ):
                s.write(n, col, v, fmt)
            price = "$" + format(abs(amount), ",.2f")
            rendered = [
                key,
                "(" + price + ")" if amount < 0 else price,
                f"{rate:.2%}",
                date.isoformat(),
                str(bool(n % 2)).lower(),
                f"{n:06d}",
                unit,
                precise,
            ]
            checks.append((n + 1, values, rendered))
    d = doctwill.load(path, include_table_cells=True)
    with doctwill.read_workbook(path) as book:
        actual = {r.number: r.values for table in book.sheets[0].tables for r in table.iter_rows()}
    cells = {(c["row"], c["column"]): c["text"] for t in d.tables for c in t.get("cells", [])}
    for row, values, rendered in checks:
        for j, (typ, v, display) in enumerate(
            zip(
                ("identifier", "money", "percent", "date", "boolean", "zero_fill", "unit", "long_id"),
                values,
                rendered,
                strict=True,
            ),
            1,
        ):
            typed = actual.get(row, ())
            value = typed[j - 1] if len(typed) >= j else None
            if typ == "percent":
                out.test(
                    "semantics",
                    "percent_numeric_value",
                    path.name,
                    row,
                    type(value) in (int, float) and value == v,
                )
            out.test(
                "semantics",
                "typed_" + typ,
                path.name,
                row,
                type(value) is type(v) and value == v,
                "wrong type or value",
            )
            out.test(
                "semantics",
                "rendered_" + typ,
                path.name,
                row,
                cells.get((row, j)) == display,
                "incorrect cell rendering",
            )


def dirty(root, out):
    for name, data, opts, values in [
        (
            "fin.csv",
            b'\xef\xbb\xbfSKU,Qty\r\n"part, blue",0036\r\n"gear""kit",0741\r\n',
            {},
            ("part, blue", "0036", "0741"),
        ),
        ("notes.tsv", '編號\t備註\n00015\t"first\nsecond"\n'.encode(), {}, ("00015", "first", "second")),
        ("cjk.txt", "資料核對 A-0009".encode("big5"), {"encoding": "big5"}, ("資料核對", "A-0009")),
        ("jp.txt", "出荷番号 00713".encode("shift_jis"), {"encoding": "shift_jis"}, ("出荷番号", "00713")),
        ("bom.txt", "領料單 08127".encode("utf-16"), {}, ("領料單", "08127")),
        (
            "fragment.xml",
            b'<orders><row><"Cost>778</"Cost></row><row><"Cost>256</"Cost></row></orders>',
            {},
            ("Cost", "778", "256"),
        ),
        (
            "missing.html",
            b"<table><tr><th>Site<th>Units<tr><td>East<td>321<tr><td>West<td>160",
            {},
            ("East", "321", "West", "160"),
        ),
        ("sparse.jsonl", b'{"id":"0011"}\n{]\n\n{"id":"2209"}', {}, ("0011", "2209")),
        ("text.log", b"top\rnext\r\ntrailing   0062", {}, ("top", "next", "0062")),
        (
            "wrapped.eml",
            b"Subject: Work order\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nLot=20A=2D15\r\nPrice=20568",
            {},
            ("A-15", "568"),
        ),
    ]:
        try:
            doc = doctwill.load_bytes(name, data, **opts)
            ok = all(v in doc.content for v in values)
            if name.endswith((".xml", ".jsonl")):
                ok = ok and bool(doc.warnings)
            problem = "missing literal or recovery warning"
        except doctwill.DocumentError as e:
            ok = False
            problem = type(e).__name__
        out.test("dirty", "recover", name, 1, ok, problem)
    for name, data, opts in [
        ("mismatch.xml", b"<r><a>123</b></r>", {}),
        ("ambiguous.xml", b'<r><"a>1</"a><a>2</a></r>', {}),
        ("bad.json", b'{"a":4,', {}),
        ("strict.ndjson", b'{"ok":1}\nnot-json', {"strict_jsonl": True}),
        ("partial.docx", b"PK\x03\x04", {}),
        ("partial.xlsx", b"PK\x03\x04", {}),
        ("invalid.txt", b"\xffab\xc8", {}),
        ("oversize.txt", b"not enough room", {"max_input_bytes": 5}),
        ("wide.csv", b"A,B,C\n1,2,3\n", {"max_cells": 3}),
        ("empty.dwg", b"AC1004" + bytes(128), {}),
    ]:
        try:
            doctwill.load_bytes(name, data, **opts)
        except doctwill.DocumentError:
            ok = True
        else:
            ok = False
        out.test("dirty", "safe_rejection", name, 1, ok, "silent acceptance")
    path = root / "mixed.zip"
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("a/order.txt", "A012")
        z.writestr("bad.json", "{")
        z.writestr("b/order.txt", "B077")
    batch = list(doctwill.Loader().batch(path, workers=2))
    out.test(
        "dirty",
        "member_isolation",
        path.name,
        1,
        len(batch) == 3
        and bool(batch[1].error)
        and batch[0].document.content.strip().removeprefix("## ") == "A012"
        and batch[2].document.content.strip().removeprefix("## ") == "B077",
    )
    # Bad files must not silently produce another document's cached result.
    loader = doctwill.Loader(cache_dir=root / "doc-cache")
    for n in range(12):
        value = f"C{n + 1:04d}"
        result = loader.load_bytes("same.txt", value.encode())
        out.test(
            "contamination",
            "cache_by_content",
            "same.txt",
            n,
            result.content.strip().removeprefix("## ") == value,
            "stale result",
        )


def references(root, out):
    # References point backwards to a different branch. Containment and
    # coincidental repetition of a reference number do not qualify.
    for ext in ("md", "html", "xml", "txt"):
        file = root / f"refs.{ext}"
        rows = []
        for i in range(9):
            if ext == "md":
                rows.append(f"## Target-{i}\n\nLimit VALUE{i:03} confirmed.\n")
            elif ext == "html":
                rows.append(f'<h2 id="target-{i}">Target-{i}</h2><p>Limit VALUE{i:03} confirmed.</p>')
            elif ext == "xml":
                rows.append(
                    f'<sec id="target-{i}"><title>Target-{i}</title><p>Limit VALUE{i:03} confirmed.</p></sec>'
                )
            else:
                rows.append(f"Article {i + 100} Target-{i}\nLimit VALUE{i:03} confirmed.")
        for n in range(12):
            i = (n * 5) % 9 if n < 9 else n
            if ext == "md":
                rows.append(f"## Condition {n}\n\nTrace{n:03} applies [the limit](#target-{i}).\n")
            elif ext == "html":
                rows.append(
                    f'<h2>Condition {n}</h2><p>Trace{n:03} applies <a href="#target-{i}">the limit</a>.</p>'
                )
            elif ext == "xml":
                rows.append(
                    f'<sec><title>Condition {n}</title><p>Trace{n:03} applies <xref rid="target-{i}">the limit</xref>.</p></sec>'
                )
            else:
                rows.append(
                    f"Section {n + 20} Condition\nTrace{n:03} applies the limit in Article {i + 100}."
                )
        content = "\n".join(rows)
        file.write_text("<article>" + content + "</article>" if ext in ("xml", "html") else content)
        g = doctwill.read_layout(file)
        chunks = g.chunks(120, graph_aided=True)
        for n in range(12):
            i = (n * 5) % 9 if n < 9 else n
            hits = [c for c in chunks if f"Trace{n:03}" in c.text]
            ids = {k for c in hits for k in c.block_ids}
            parents = {v.parent for v in g.blocks if v.id in ids and v.parent}
            targets = {e["target"] for e in g.relations if e["source"] in ids | parents}
            targets.update(r["id"] for c in hits for r in c.context_nodes if r["signal"] != "source")
            linked = {
                k
                for k in range(9)
                for v in g.blocks
                if v.id in targets and (f"Target-{k}" in v.text or f"VALUE{k:03}" in v.text)
            }
            out.test("references", "reference_source", file.name, n, bool(hits))
            if n < 9:
                out.test(
                    "references",
                    "correct_destination",
                    file.name,
                    n,
                    linked == {i},
                    "absent or wrong destination",
                )
            else:
                out.test(
                    "references",
                    "missing_target_abstention",
                    file.name,
                    n,
                    bool(hits) and not linked,
                    "dangling reference resolved or source lost",
                )


def packets(root, out):
    # Composite-key gold is independent of the lookup graph. The target rows
    # are reversed, with a duplicate key, a blank and an unmatched source.
    f = root / "locations.xlsx"
    rows = [
        (region, f"000{i:02d}", str(74000 + 100 * site + i))
        for site, region in enumerate(("North", "West", "East"))
        for i in range(10)
    ]
    with xlsxwriter.Workbook(f) as book:
        sales = book.add_worksheet("Orders")
        master = book.add_worksheet("Quotes")
        private = book.add_worksheet("Private")
        private.write_row(0, 0, ["CODE", "PRICE"])
        private.write_row(1, 0, ["DisallowedPrivate", 989899])
        private.hide()
        sales.write_row(0, 0, ["Order", "Site", "SKU", "Terms"])
        master.write_row(0, 0, ["Site", "SKU", "Rate", "Confidential"])
        for n, (site, sku, _) in enumerate(rows, 1):
            sales.write_row(n, 0, [f"ORD{n:04d}", site, sku, "net thirty"])
        for n, (site, sku, value) in enumerate(reversed(rows), 1):
            master.write_row(n, 0, [site, sku, int(value), "SecretColumn"])
        master.write_row(31, 0, ["North", "00000", 79999, "SecretColumn"])
        sales.write_row(31, 0, ["ORD0031", "Void", "00004", "net thirty"])
        sales.write_row(32, 0, ["ORD0032", "West", None, "net thirty"])
    doc = doctwill.read_agent(f)
    graph = doc.graph
    graph.link_records("Orders", "Quotes", keys={"Site": "Site", "SKU": "SKU"}, fields=["Rate"])
    for budget in (1024, 2048, 4096):
        packets = list(doc.chunks(max_text_size=256, max_size=budget, category="data", graph_aided=True))
        for n in range(1, 33):
            selected = [p for p in packets if f"ORD{n:04d}" in p["text"]]
            evidence = [r for p in selected for r in p.get("context_nodes", []) if r["signal"] == "lookup"]
            raw = json.dumps(selected, ensure_ascii=False)
            out.test(
                "contamination",
                "other_column_or_hidden",
                budget,
                n,
                bool(selected) and "DisallowedPrivate" not in raw and "SecretColumn" not in raw,
            )
            out.test(
                "evidence",
                "within_json_budget",
                budget,
                n,
                bool(selected)
                and all(
                    len(json.dumps(p, ensure_ascii=False, separators=(",", ":"))) <= budget for p in selected
                ),
            )
            if n in (1, 31, 32):
                out.test("contamination", "ambiguous_or_missing", budget, n, bool(selected) and not evidence)
                continue
            site, sku, value = rows[n - 1]
            expected = "C" + str(32 - n)
            legal = [
                r
                for r in evidence
                if r.get("value") == value
                and r.get("field") == "Rate"
                and r.get("source") == {"sheet": "Quotes", "cell": expected}
            ]
            complete = any(
                site in p["text"]
                and sku in p["text"]
                and p["evidence"][0]["sheet"] == "Orders"
                and any(v in legal for v in p.get("context_nodes", ()))
                for p in selected
            )
            out.test(
                "evidence",
                "single_packet_" + str(budget),
                f.name,
                n,
                complete,
                "missing source key, target value or address",
            )
            out.test(
                "contamination",
                "wrong_target",
                budget,
                n,
                bool(selected) and not any(r.get("value") not in (None, value) for r in evidence),
                "value from a different site",
            )


def figures(root, out):
    import struct
    import zlib

    # A small, deterministic raster for byte attribution only. No OCR.
    def png(i):
        def chunk(k, d):
            return struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))

        header = struct.pack(">2I5B", 64, 40, 8, 2, 0, 0, 0)
        data = (b"\0" + bytes((i, 65, 122)) * 64) * 40
        return (
            b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(data))
            + chunk(b"IEND", b"")
        )

    for n in range(6):
        f = root / f"operations-{n}.xlsx"
        xname = f"Readings {n}"
        with xlsxwriter.Workbook(f) as wb:
            raw = wb.add_worksheet(xname)
            dashboard = wb.add_worksheet("Dashboard")
            chart = wb.add_chart({"type": ("column", "line", "bar")[n % 3]})
            raw.write_row(0, 0, ["Week", "North", "South"])
            for j in range(1, 6):
                raw.write_row(j, 0, [j, n * 10 + j, n * 10 + 80 + j])
            for c in (1, 2):
                chart.add_series(
                    {"name": [xname, 0, c], "categories": [xname, 1, 0, 5, 0], "values": [xname, 1, c, 5, c]}
                )
            chart.set_title({"name": "Daily energy"})
            dashboard.insert_chart("B3", chart)
            for j, pos in enumerate(("B24", "J24")):
                dashboard.insert_image(
                    pos,
                    "frame.png",
                    {"image_data": io.BytesIO(png(n * 2 + j)), "description": f"Meter {n}-{j}"},
                )
        with doctwill.read_workbook(f) as book:
            s = next(s for s in book.sheets if s.name == "Dashboard")
            for j, pos in enumerate(("B24", "J24")):
                out.test(
                    "figures",
                    "image_bytes_anchor_alt",
                    f.name,
                    pos,
                    any(
                        img.from_cell == pos
                        and img.read() == png(n * 2 + j)
                        and img.description == f"Meter {n}-{j}"
                        for img in s.images
                    ),
                )
            for j in range(2):
                out.test(
                    "figures",
                    "series_points",
                    f.name,
                    j,
                    any(
                        ch.from_cell == "B3"
                        and ch.title == "Daily energy"
                        and len(ch.series) == 2
                        and tuple(ch.series[j].values) == tuple(n * 10 + 80 * j + k for k in range(1, 6))
                        for ch in s.charts
                    ),
                )
        graph = doctwill.read_layout(f)
        nodes = {b.id for b in graph.blocks if b.kind == "chart" and b.source["sheet"] == "Dashboard"}
        inputs = {
            e["range"].replace("$", "")
            for e in graph.relations
            if e["source"] in nodes and e["type"] == "plots" and e["sheet"] == xname
        }
        out.test(
            "figures",
            "graph_ranges",
            f.name,
            0,
            inputs == {"A2:A6", "B2:B6", "C2:C6"},
            "missing chart-to-range relation",
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    a = parser.parse_args()
    a.out.mkdir(exist_ok=True, parents=True)
    ledger = Ledger()
    with tempfile.TemporaryDirectory() as folder:
        for fn in (continuation, hierarchy, language, data_types, dirty, references, packets, figures):
            fn(Path(folder), ledger)
    ledger.save(a.out)
    print(len(ledger.rows), "probes")


if __name__ == "__main__":
    main()
