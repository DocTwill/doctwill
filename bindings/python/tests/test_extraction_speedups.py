"""Fidelity checks for selective page processing and the compact Python bridge."""

import doctwill
import pytest


@pytest.mark.parametrize("ext", ["csv", "xlsx", "docx", "pptx", "pdf"])
def test_grouping_preserves_table_slices_and_block_origins(tmp_path, ext):
    if ext == "csv":
        path = tmp_path / "rows.csv"
        path.write_text("分區,Volume\n" + "北部,250\n" * 500)
    else:
        for name in ["xlsxwriter", "docx", "pptx", "reportlab", "PIL"]:
            pytest.importorskip(name)
        from benchmarks.make_corpus import make

        make(tmp_path)
        filename = {"pdf": "table.pdf", "docx": "merged.docx", "pptx": "merged.pptx", "xlsx": "ledger.xlsx"}
        path = tmp_path / filename[ext]
    converted = doctwill.UnifiedDocumentLoader(ocr_provider=None).load(path)
    doc = converted.native
    blocks, raw = doc.blocks, doc.content.encode()
    tables = {t["start_block"]: t["end_block"] for t in doc.tables}
    assert tables
    expected = []
    i = 0
    while i < len(blocks):
        b = blocks[i]
        end = tables.get(i, i + 1)
        expected.append(
            (
                i,
                "table" if i in tables else b["kind"],
                b["level"],
                b["source"],
                raw[b["start"] : blocks[end - 1]["end"]].decode(),
            )
        )
        i = end
    assert list(map(tuple, doc._compat_blocks())) == expected
    assert [t["content"] for t in converted.tables] == [t[-1] for t in expected if t[1] == "table"]
    if ext == "csv":
        assert len(converted.json_content) == 1
        assert len(doc.blocks) == 501


def test_ruled_pdf_orders_mixed_font_runs_by_position(tmp_path):
    pdf = pytest.importorskip("reportlab.pdfgen.canvas")
    path = tmp_path / "dates.pdf"
    c = pdf.Canvas(str(path), pagesize=(320, 400), invariant=1)
    c.setFont("Helvetica", 10)
    for x in [25, 150, 290]:
        c.line(x, 210, x, 300)
    for y in (210, 255, 300):
        c.line(25, y, 290, y)
    c.drawString(32, 275, "On")
    c.drawString(160, 275, "Description")
    c.drawString(160, 225, "Opening")
    # Separate print runs put the digits on a slightly higher baseline.
    for x, t in ((32, "2025"), (69, "03"), (94, "18")):
        c.drawString(x, 225.8, t)
    for x in (58, 85):
        c.drawString(x, 225, "/")
    c.save()
    direct = doctwill.load(path, include_table_cells=True)
    grid = direct.tables[0]
    assert grid["rows"] == grid["columns"] == 2
    assert grid["cells"][2]["text"].replace(" ", "") == "2025/03/18"
    assert direct.content == doctwill.load(path, estimate_ocr=True).content
    assert direct.content == doctwill.load(path, image_references=True).content


def test_placed_vector_chart_keeps_positions_without_pairing_series(tmp_path):
    pdf = pytest.importorskip("reportlab.pdfgen.canvas")
    path = tmp_path / "figures.pdf"
    c = pdf.Canvas(str(path), pagesize=(360, 420), invariant=1)
    c.drawString(25, 390, "Quarterly volumes")
    c.addLiteral("/Artifact << /O /Layout /BBox [40 50 320 350] >> BDC /PlacedPDF /MC0 BDC")
    c.rect(50, 65, 210, 245)
    for x, y, s in (
        (90, 230, "12%"),
        (175, 280, "88%"),
        (75, 130, "Repeat customers"),
        (75, 110, "New customers"),
    ):
        c.drawString(x, y, s)
    c.addLiteral("EMC EMC")
    c.save()
    doc = doctwill.load(path)
    assert doc.content.count("12%") == doc.content.count("88%") == 1
    (figure,) = doc.metadata["figure_text"]
    assert figure["page"] == 1
    assert {r["text"] for r in figure["runs"]} == {"12%", "88%", "Repeat customers", "New customers"}
    assert all(len(r["bbox_pt"]) == 4 for r in figure["runs"])
    assert doc.blocks[figure["block_index"]]["source"]["page"] == 1
