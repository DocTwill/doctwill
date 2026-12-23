"""Run the examples users copy from the guides, with only generated local files."""

import json
import os
import re
import shutil
import sys
import warnings
import zipfile
from pathlib import Path

import doctwill
import xlsxwriter
import xlwt
from made_formulas import pdf as formula_pdf
from test_convert import workbook
from test_media_files import movie_deck, recording, tone
from test_ocr_reading import page as scan_page
from test_ocr_reading import scanned
from test_pdf_math import page as formula_page
from test_pdf_table_parts import make, site
from test_powerbi import package as powerbi_package
from test_powerbi import report as powerbi_report

ROOT = Path(__file__).resolve().parents[3]
# Identify only examples that contact a provider. Keep this list narrow so new examples run.
HOSTED = {
    ("ocr.md", 'ocr="gemini"'),
    ("ocr.md", "max_concurrency=8"),
    ("ocr.md", 'doubt["read"]'),
    ("ocr.md", "OCRAgent.from_provider("),
    ("video.md", 'video="openai"'),
    ("video.md", 'doctwill.Video("openai", execution="client")'),
}


def examples():
    for path in sorted((ROOT / "docs").glob("*.md")):
        text = path.read_text(encoding="utf-8")
        for block in re.finditer(
            r"^(`{3,}|~{3,})python[ \t]*\n(.*?)^\1[ \t]*$", text, re.MULTILINE | re.DOTALL
        ):
            line = text.count("\n", 0, block.start(2))
            yield path, "\n" * line + block[2]


def inputs(folder):
    (folder / "sales.pbix").write_bytes(powerbi_package())
    (folder / "sales.pbip").write_text('{"version":"1.0","artifacts":[{"report":{"path":"Sales.Report"}}]}')
    report = folder / "Sales.Report"
    report.mkdir()
    (report / "definition.pbir").write_text('{"version":"4.0","datasetReference":{"byConnection":{}}}')
    layout = json.dumps(powerbi_report())
    (report / "report.json").write_text(layout)
    with zipfile.ZipFile(folder / "sales.pbit", "w") as template:
        template.writestr("Version", "1.30".encode("utf-16le"))
        template.writestr("Report/Layout", layout.encode("utf-16le"))
        template.writestr("DataModelSchema", '{"model":{"tables":[{"name":"Store"}]}}'.encode("utf-16le"))
    (folder / "parts.csv").write_text("Part,Price\nMotor,45\n", encoding="utf-8")
    (folder / "events.jsonl").write_text('{"id":1}\n\n{"id":2}\n', encoding="utf-8")
    workbook(folder / "plant.xlsm")
    for name in ("receiving.xlsm", "report.xlsx", "ledger.xlsx"):
        shutil.copyfile(folder / "plant.xlsm", folder / name)
    with xlsxwriter.Workbook(folder / "orders.xlsx") as book:
        for sheet, rows in (
            ("Orders", [("Branch", "SKU", "Qty"), ("Café", "A-4", 9), ("Nord", "B-2", 5)]),
            ("Price list", [("Plant", "Item", "Cost"), ("Café", "A-4", 43), ("Nord", "B-2", 20)]),
        ):
            page = book.add_worksheet(sheet)
            for number, row in enumerate(rows):
                page.write_row(number, 0, row)
    old = xlwt.Workbook()
    sheet = old.add_sheet("Sales")
    for number, row in enumerate([("Part", "Count"), ("Motor", 5), ("Rotor", 2)]):
        for column, value in enumerate(row):
            sheet.write(number, column, value)
    old.save(str(folder / "historical.xls"))

    def first(page):
        page.text(60, 560, "Table 2. Service visits")
        page.rule(566)
        page.rows(578, [("Region", "Visits", "Tests", "Rate")], font="Helvetica-Bold")
        page.rule(582)
        page.rows(594, [site(n) for n in range(10)])

    def second(page):
        page.text(60, 60, "Table 2 (continued)")
        page.rule(66)
        page.rows(78, [site(n) for n in range(10, 16)])
        page.rule(152)

    make(folder / "report.pdf", first, second)
    shutil.copyfile(folder / "report.pdf", folder / "manual.pdf")
    (folder / "scan.pdf").write_bytes(scanned([scan_page("INVENTORY 78421")]))
    formula_pdf(folder / "paper.pdf", formula_page())
    for directory in ("incoming", "inbox"):
        target = folder / directory
        target.mkdir()
        notes = "".join(f"Field note {n} from Paris. " for n in range(180))
        (target / "notes.md").write_text(f"# Visits\n\n{notes}", encoding="utf-8")


def test_guides_run_as_written(tmp_path, monkeypatch):
    inputs(tmp_path)
    monkeypatch.chdir(tmp_path)
    if sys.platform != "win32":
        # The guide checks the local call path. The provider tests cover Tesseract's output.
        binary = tmp_path / "tesseract"
        binary.write_text(
            "#!/bin/sh\n"
            "printf '%s\\n' 'INVENTORY 78421' > \"$2.txt\"\n"
            "printf '5\\t1\\t1\\t1\\t1\\t1\\t0\\t0\\t80\\t20\\t95\\tINVENTORY\\n' > \"$2.tsv\"\n",
            encoding="utf-8",
        )
        binary.chmod(0o755)
        monkeypatch.setenv("PATH", str(tmp_path), prepend=os.pathsep)
    else:
        # The test also runs on hosts without a local OCR executable. The
        # native reader can consume the same image with an in-process recognizer.
        from test_ocr_reading import Reader

        monkeypatch.setattr("doctwill.ocr.setting._tesseract", lambda languages: (Reader(), languages))
    compiled = set()
    ran = set()
    for path, source in examples():
        code = compile(source, str(path), "exec")
        providers = {key for key in HOSTED if key[0] == path.name and key[1] in source}
        if providers:
            assert len(providers) == 1 and compiled.isdisjoint(providers)
            compiled.update(providers)
            continue
        scope = {}
        with warnings.catch_warnings():
            exec(code, scope)  # noqa: S102
        ran.add(path.name)
        if "records" in scope:
            assert scope["row"] == ["Motor", "45"]
            assert (scope["number"], scope["value"]) == (3, {"id": 2})
        if "stats" in scope:
            assert scope["stats"]["linked"] == 2 and scope["prices"]
        if "chunks" in scope:
            assert scope["chunks"]
        if path.name == "ingestion.md" and 'packet["kind"] == "formula"' in source:
            formula = scope["formula"]
            assert formula["sheet"] == "Costs" and formula["expression"].startswith("=")
            assert formula["cached"] and formula["words"]
        if path.name == "formulas.md" and "doc" in scope:
            assert r"$$S_n = \sum_{i=1}^n" in scope["doc"].content and scope["doc"].metadata["math"]["latex"]
        if path.name == "ocr.md" and "preview" in scope:
            assert scope["preview"].warnings
            assert scope["doc"].readings[0]["status"] == "read"
        if path.name == "ocr.md" and "doctwill.to_png(" in source:
            png = (tmp_path / "page-1.png").read_bytes()
            assert png.startswith(b"\x89PNG\r\n\x1a\n")
            assert png == scope["png"] and scope["number"] == 1
        if path.name == "video.md" and "read" in scope:
            read = scope["read"]
            answer = read(b"example", {"duration_seconds": 1.0, "media_type": "video/mp4"})
            assert [s["kind"] for s in answer["statements"]] == ["speech", "screen"]
            assert read(b"example", {"duration_seconds": 0.1, "media_type": "video/mp4"}) == []
            deck = movie_deck(tone(), recording(2, "audioFile", "s"))
            doc = doctwill.load_bytes("talk.pptx", deck, video=read)
            assert doc.readings[0]["status"] == "read"
            assert "Good morning" in doc.content and "Session 1" not in doc.content
        if "handed" in scope:
            (item,) = doctwill.ingest("incoming")
            packet = item.chunks[0]
            assert len(packet.units) > 1
            seen = scope["handed"]([(packet, u) for u in packet.units])
            assert len(seen) == 1 and seen[0][1]
        if 'doctwill.load("report.pdf")' in source:
            assert scope["part"]["signal"] == "numbered_caption"
    assert compiled == HOSTED
    required = {"convert", "agent-output", "ingestion", "tables", "loaders", "ocr", "video"}
    assert {f"{name}.md" for name in required} <= ran
