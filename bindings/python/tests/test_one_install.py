"""What the readers took from openpyxl, python-pptx and chardet is part of doctwill now.

python-pptx writes the test deck and openpyxl is the reference for column letters; neither is
imported while doctwill reads.
"""

import io
import re
import struct
import subprocess
import sys
from pathlib import Path

import doctwill
import pytest
from doctwill._columns import get_column_letter
from doctwill._native import guess_encoding, route
from doctwill.layout import DocumentGraph, _slides, read_layout
from doctwill.workbook.delimited import Delimited


def test_document_format_covers_native_names_and_extensions():
    # Read the spellings from Format::detect so a new suffix needs no second list here.
    # With no bytes to inspect, the compiled router always uses the file extension.
    core = Path(__file__).resolve().parents[3] / "crates/core/src/lib.rs"
    source = core.read_text(encoding="utf-8")
    patterns = source.split("match ext.as_str() {", 1)[1].split("_ =>", 1)[0]
    extensions = set(re.findall(r'"([^"]+)"', patterns))
    names = {route(f"empty.{ext}", b"")[0] for ext in extensions}
    # Native metadata serializes the Format variants in lowercase.
    variants = source.split("pub enum Format {", 1)[1].split("}", 1)[0]
    assert names == {v.lower() for v in re.findall(r"^\s*(\w+),", variants, re.MULTILINE)}
    # These are read by their content, and a batch takes them from a folder or an archive.
    by_content = set(re.findall(r'"([^"]+)"', source.split("const KNOWN_BY_CONTENT", 1)[1].split("];", 1)[0]))
    assert len(by_content) == 14 and not by_content & extensions
    assert {fmt.value for fmt in doctwill.DocumentFormat} == names | extensions | by_content
    assert doctwill.DocumentFormat.MARKDOWN.value == "md"


def test_public_functions_without_extras(tmp_path, monkeypatch):
    """Only the parent creates fixtures with third-party packages. The reader starts clean."""
    import xlsxwriter
    from test_hidden_pictures import opendocument
    from test_macro_passages import project
    from test_native_workbook import small_xls
    from test_office_text import paragraph, word
    from test_opendocument import row, table
    from test_passage_parity import drawing_labels, dwg_records, word_binary
    from test_picture_files import cases
    from test_regressions import emf_bitmap
    from test_speaker_notes import odp, ppt
    from test_without_text import TEXT, pdf

    monkeypatch.delenv("DOCTWILL_DWG2DXF", raising=False)
    for ext, text in {
        "txt": "Cold storage\n",
        "md": "# Essai\n\nUne expérience.",
        "html": "<html><body>Rapport</body></html>",
        "xhtml": '<html xmlns="http://www.w3.org/1999/xhtml"><body>Rapport</body></html>',
        "xml": "<root><item>報表</item></root>",
        "rtf": r"{\rtf1\ansi Record 271}",
        "eml": "Subject: Test\r\nContent-Type: text/plain\r\n\r\nMessage body\r\n",
        "csv": "Name,Count\nBolt,3\nNut,4\n",
        "tsv": "Name\tCount\nBolt\t3\nNut\t4\n",
        "json": '[{"part":"screw"}]',
        "jsonl": '{"part":"rod"}\n{"part":"valve"}\n',
    }.items():
        (tmp_path / f"data.{ext}").write_text(text, encoding="utf-8")
    pdf(tmp_path / "page.pdf", [TEXT])
    write_deck(tmp_path / "deck.pptx")
    for ext in ("dxf", "dxfb"):
        drawing_labels(tmp_path / f"plan.{ext}")
    for ext, data in {
        "docx": word(paragraph("Stock list")),
        "doc": word_binary(),
        "ppt": ppt(),
        "pps": ppt(),
        "xls": small_xls(),
        "odt": opendocument("odt", "<text:p>Metals</text:p>", {}),
        "ods": opendocument("ods", table(row("Name", "Count"), row("Bolt", "3")), {}),
        "odp": odp(),
        "dwg": dwg_records(),
        "emf": emf_bitmap(),
    }.items():
        (tmp_path / f"sample.{ext}").write_bytes(data)
    for ext in ("xlsx", "xlsm"):
        with xlsxwriter.Workbook(tmp_path / f"ledger.{ext}") as wb:
            sheet = wb.add_worksheet("帳本")
            sheet.write_row("A1", ["When", "Quantity", "Total"])
            sheet.write("A2", 61, wb.add_format({"num_format": 14}))
            sheet.write("B2", 4)
            sheet.write_formula("C2", "=B2*3", None, 12)
            if ext == "xlsm":
                wb.add_vba_project(io.BytesIO(project("Sub Inspect()\r\nEnd Sub")), is_stream=True)
    # Pick one encoding per image format. In cases(), "JPEG" is a standalone
    # image and "jpeg" is the compression method of a TIFF.
    aliases = {"JPEG2000": "jp2", "PPM": "pnm", "tiff_lzw": "tiff"}
    extra = {"webp", "heic", "ico", "dib", "psd", "pict", "eps", "jxl", "jxr"}
    for kind, data, _ in cases():
        if kind.isupper() or kind in aliases or kind in extra:
            ext = aliases.get(kind, kind.lower())
            (tmp_path / f"image.{ext}").write_bytes(data)
    script = Path(__file__).with_name("without_extras.py")
    subprocess.run([sys.executable, "-I", str(script), str(tmp_path)], check=True)


def test_column_letters_match_openpyxl():
    from openpyxl.utils import get_column_letter as reference

    assert [get_column_letter(n) for n in range(1, 18279)] == [reference(n) for n in range(1, 18279)]
    for wrong in (0, 18279, True, "A", 2.0):
        with pytest.raises(ValueError, match="Invalid column index"):
            get_column_letter(wrong)


def test_compatibility_folders_keep_pictures_and_their_notices(tmp_path):
    from PIL import Image

    Image.new("RGB", (32, 32), "blue").save(tmp_path / "a.ico")
    (tmp_path / "b.eps").write_bytes(
        b"%!PS-Adobe-3.0 EPSF-3.0\n%%BeginPreview: 8 2 1 1\n%aa55\n%%EndPreview\n"
    )
    # A binary EPSF header, a PostScript section and no bitmap preview.
    program = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 10 10\nshowpage\n%%EOF\n"
    header = struct.pack("<7IH", 0xC6D3D0C5, 30, len(program), 0, 0, 0, 0, 0xFFFF)
    (tmp_path / "c.eps").write_bytes(header + program)
    wmf = struct.pack("<HHHIHIHIH", 1, 9, 0x300, 12, 0, 3, 0, 3, 0)
    (tmp_path / "d.wmf").write_bytes(wmf)
    (tmp_path / "e.txt").write_text("Last document", encoding="utf-8")
    loader = doctwill.UnifiedDocumentLoader(ocr_provider=None)
    for recursive in (False, True):
        docs = loader.load_directory(tmp_path, recursive=recursive, max_workers=2)
        assert [doc.metadata.format.value for doc in docs] == ["ico", "eps", "eps", "wmf", "txt"]
        assert docs[-1].content == "Last document"
        for doc in docs[:-1]:
            assert doc.metadata.extra["warnings"]
            assert doc.native.warnings == doc.metadata.extra["warnings"]
        assert docs[2].metadata.extra["incomplete"] and not docs[2].content
        assert any("EPS" in w and "preview" in w for w in docs[2].native.warnings)
    results = loader.batch_process(tmp_path, save_files=False)
    assert len(results) == 5 and all(item["status"] == "success" for item in results.values())
    assert all(item["warnings"] for item in results.values() if item["format"] != "txt")

    # The notice is only for a recognized drawing that did not need to supply pixels.
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("short.eps", header)
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("empty.wmf", b"")
    with pytest.raises(doctwill.LimitError, match="max_media_bytes"):
        doctwill.load_bytes("file.wmf", wmf, max_media_bytes=1)
    with pytest.raises(doctwill.UnsupportedFormatError):
        doctwill.load_bytes("file.eps", header + program, extract_images=True)

    class Reader:
        def recognize(self, picture, neighbors):
            pytest.fail("There is no preview to send")

    with pytest.raises(doctwill.UnsupportedFormatError):
        doctwill.load_bytes("file.eps", header + program, ocr=Reader())


def write_deck(path: Path) -> None:
    from pptx import Presentation
    from pptx.chart.data import CategoryChartData, XyChartData
    from pptx.enum.chart import XL_CHART_TYPE
    from pptx.enum.shapes import MSO_CONNECTOR, MSO_SHAPE
    from pptx.util import Inches

    deck = Presentation()
    slide = deck.slides.add_slide(
        deck.slide_layouts[5]
    )  # title only: the title takes its place from the layout
    slide.shapes.title.text = "Plant costs"
    pump = slide.shapes.add_shape(MSO_SHAPE.RECTANGLE, Inches(1), Inches(2), Inches(2), Inches(1))
    pump.text = "Pump"
    valve = slide.shapes.add_shape(MSO_SHAPE.RECTANGLE, Inches(5), Inches(2), Inches(2), Inches(1))
    valve.text = "Valve"
    line = slide.shapes.add_connector(MSO_CONNECTOR.STRAIGHT, 0, 0, 0, 0)
    line.begin_connect(pump, 3)
    line.end_connect(valve, 1)
    hidden = slide.shapes.add_textbox(Inches(1), Inches(6), Inches(2), Inches(1))
    hidden.text = "Hidden words"
    hidden._element.nvSpPr.cNvPr.set("hidden", "1")
    turned = slide.shapes.add_textbox(Inches(7), Inches(6), Inches(2), Inches(1))
    turned.text = "Turned"
    turned.rotation = 30
    group = slide.shapes.add_group_shape()
    group.shapes.add_textbox(Inches(0.5), Inches(5), Inches(1), Inches(0.5)).text = "Inside"
    table = slide.shapes.add_table(2, 3, Inches(1), Inches(3.5), Inches(6), Inches(1)).table
    table.cell(0, 0).merge(table.cell(0, 1))
    table.cell(0, 0).text = "Item"
    table.cell(0, 2).text = "Cost"
    table.cell(1, 0).text = "Pump"
    table.cell(1, 1).text = "Main"
    table.cell(1, 2).text = "1200"
    costs = CategoryChartData()
    costs.categories = ["Q1", "Q2"]
    costs.add_series("Cost", (1200, 1300))
    slide.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, Inches(1), Inches(5), Inches(3), Inches(2), costs)
    flow = XyChartData()
    series = flow.add_series("Flow")
    series.add_data_point(1, 10)
    series.add_data_point(2, 20)
    slide.shapes.add_chart(XL_CHART_TYPE.XY_SCATTER, Inches(4), Inches(5), Inches(3), Inches(2), flow)
    share = CategoryChartData()
    share.categories = ["Steel", "Labour"]
    share.add_series("Share", (60, 40))
    pie = slide.shapes.add_chart(XL_CHART_TYPE.PIE, Inches(7), Inches(5), Inches(2), Inches(2), share).chart
    # python-pptx writes no 3-D pie; rename the plot so the reader meets one.
    plot = pie._chartSpace.find(".//{http://schemas.openxmlformats.org/drawingml/2006/chart}pieChart")
    plot.tag = "{http://schemas.openxmlformats.org/drawingml/2006/chart}pie3DChart"
    slide.notes_slide.notes_text_frame.text = "Speaker note"
    skipped = deck.slides.add_slide(deck.slide_layouts[5])
    skipped.shapes.title.text = "Slide that is not shown"
    skipped._element.set("show", "0")
    deck.save(path)


def test_slides_are_read_without_python_pptx(tmp_path, monkeypatch):
    path = tmp_path / "deck.pptx"
    write_deck(path)
    monkeypatch.setitem(sys.modules, "pptx", None)  # any import of python-pptx now fails
    graph = DocumentGraph("deck.pptx", "d")
    _slides(graph, io.BytesIO(path.read_bytes()), None, True)
    blocks = {b.text: b for b in graph.blocks}
    title = blocks["Plant costs"]
    assert title.kind == "heading" and title.source["slide"] == 1
    left, top, right, bottom = title.source["bbox_pt"]
    assert right > left and bottom > top, "the title has the place its layout gives it"
    assert blocks["Pump"].parent == title.id and blocks["Pump"].source["bbox_pt"] == [
        72.0,
        144.0,
        216.0,
        216.0,
    ]
    assert (
        blocks["Inside"].source["bbox_pt"] == [36.0, 360.0, 108.0, 396.0]
        and blocks["Inside"].source["groups"]
    )
    assert {
        "source": blocks["Pump"].id,
        "type": "connected_to",
        "target": blocks["Valve"].id,
    } in graph.relations
    assert "Hidden words" not in blocks and "Slide that is not shown" not in blocks
    assert any(w.startswith("Unrotated bounds: slide 1") for w in graph.warnings)
    table = next(b for b in graph.blocks if b.kind == "table")
    assert table.text == "Item |  | Cost\nPump | Main | 1200"
    assert table.attributes["cells"][0] == (1, 1, 1, 2, "Item")
    # The series come from the same visibility-filtered tables as load(),
    # including the 3-D pie. Geometry comes from the corresponding frame.
    charts = [b for b in graph.blocks if b.kind == "chart"]
    assert [b.text for b in charts] == [
        "Column chart: Cost\n| Category | Cost |\n| --- | --- |\n| Q1 | 1200 |\n| Q2 | 1300 |",
        "Scatter chart: Flow\n| X | Flow |\n| --- | --- |\n| 1 | 10 |\n| 2 | 20 |",
        "Pie chart: Share\n| Category | Share |\n| --- | --- |\n| Steel | 60 |\n| Labour | 40 |",
    ]
    assert [b.source["bbox_pt"][0] for b in charts] == [72, 288, 504]
    assert blocks["Speaker note"].kind == "notes"
    layout = read_layout(path, include_notes=True)
    assert [(b.kind, b.text) for b in layout.blocks] == [(b.kind, b.text) for b in graph.blocks]


def test_ingest_reads_a_deck_with_its_layout(tmp_path, monkeypatch):
    path = tmp_path / "deck.pptx"
    write_deck(path)
    monkeypatch.setitem(sys.modules, "pptx", None)
    [item] = doctwill.ingest(path)
    assert item.status in ("ok", "partial") and not any("Layout unavailable" in w for w in item.warnings)
    assert any("Pump" in packet["text"] for packet in item.chunks)


def test_ingest_reads_a_workbook_without_openpyxl(tmp_path, monkeypatch):
    import datetime as dt

    import xlsxwriter

    path = tmp_path / "book.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Costs")
        sheet.write_row("A1", ["Part", "Units", "Price", "Total"], book.add_format({"bold": True}))
        for row, part in enumerate(["Pump", "Valve", "Pipe"], 2):
            sheet.write_row(row - 1, 0, [part, row, 2.5])
            sheet.write_formula(row - 1, 3, f"=B{row}*C{row}", None, 2.5 * row)
        sheet.write_datetime("F2", dt.datetime(2026, 5, 4), book.add_format({"num_format": "d mmm yyyy"}))
        chart = book.add_chart({"type": "line"})
        chart.add_series({"categories": "=Costs!$A$2:$A$4", "values": "=Costs!$D$2:$D$4"})
        sheet.insert_chart("H2", chart)
    monkeypatch.setitem(sys.modules, "openpyxl", None)
    [item] = doctwill.ingest(path)
    assert item.status == "ok", item.warnings
    text = "\n".join(packet["text"] for packet in item.chunks)
    assert "Total (D2:D4: Pump, Valve, Pipe) = Units (column B) × Price (column C)" in text
    assert "4 May 2026" in text
    assert "4 May 2026" in doctwill.convert(path)


def test_ingest_routes_by_content_and_decodes_like_load(tmp_path, monkeypatch):
    monkeypatch.setitem(sys.modules, "chardet", None)
    report = tmp_path / "report.pdf"
    report.write_text("# Plan\n\n- pump\n- valve\n", encoding="utf-8")
    [item] = doctwill.ingest(report)
    assert item.format == "md" and item.status == "partial"
    assert "report.pdf is Markdown, not PDF: read as Markdown." in item.warnings
    notes = tmp_path / "notes.txt"
    notes.write_bytes("Café crème, Größe 3 €\n".encode("cp1252") * 20)
    [item] = doctwill.ingest(notes)
    assert "Inferred text encoding windows-1252" in item.warnings
    assert "Café crème, Größe 3 €" in item.chunks[0]["text"]
    assert "Café crème, Größe 3 €" in doctwill.load(notes).content
    assert "Café crème, Größe 3 €" in doctwill.convert(notes, to="text")


def test_delimited_guesses_with_the_native_decoder():
    assert guess_encoding("Größe;Preis\n".encode("cp1252") * 8) == "windows-1252"
    assert Delimited._guess("Größe;Preis\n".encode("cp1252") * 8) == "cp1252"
    assert Delimited._guess("臺灣電力公司,發電量,單價,備註\n".encode("big5") * 16) == "cp950"
    assert guess_encoding(b"plain ascii") == "UTF-8"
