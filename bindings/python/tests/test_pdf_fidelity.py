"""Complete fields, including their values and identities, must survive conversion."""

from pathlib import Path

import doctwill
import pytest


def test_pdf_repeated_digits_and_column_separation(tmp_path: Path):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    pdfmetrics = pytest.importorskip("reportlab.pdfbase.pdfmetrics")
    path = tmp_path / "checks.pdf"
    page = canvas.Canvas(str(path), pagesize=(600, 800), invariant=1)
    page.setFont("Helvetica", 12)
    rows = [
        ("Invoice ", "9", "9", " dated 2022-11-08"),
        ("Code: ", "0", "0", "1", "1", "3", "2", "3", "2"),
        ("Credit: $", "2", "2", "0", ".", "0", "0"),
        ("Rate: ", "1", "1", "%"),
        ("Year ", "2", "0", "0", "0"),
    ]
    for i, parts in enumerate(rows):
        x = 60
        for part in parts:
            page.drawString(x, 740 - 35 * i, part)
            x += pdfmetrics.stringWidth(part, "Helvetica", 12)
    page.drawString(60, 510, "Lot 9")
    page.drawString(60, 510, "Lot 9")
    page.save()
    raw = doctwill.load(path)
    layout = doctwill.read_layout(path)
    for parts in rows:
        assert "".join(parts) in raw.content
        assert any("".join(parts) in c.text for c in layout.chunks(128))
    assert "Lot 99" not in raw.content


def test_filled_rules_and_aligned_repeated_digits(tmp_path: Path):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    path = tmp_path / "scales.pdf"
    page = canvas.Canvas(str(path), pagesize=(500, 600), invariant=1)
    page.setFont("Courier", 10)
    for base in (150, 330):
        for x in (50, 150, 250, 350):
            page.rect(x - 1.1, base, 2.2, 76, fill=1, stroke=0)
        for y in (base, base + 38, base + 76):
            for x in (50, 150, 250):
                page.rect(x + 1.1, y - 1.1, 97.8, 2.2, fill=1, stroke=0)
        for i, label in enumerate(("Category", "Rate", "Limit")):
            page.drawString(65 + i * 100, base + 53, label)
        page.drawString(65, base + 14, "Zone")
        page.drawString(165, base + 14, "7")
        page.drawString(171, base + 14, "7%")
        page.drawString(265, base + 14, "700")
    page.save()
    doc = doctwill.load(path, include_table_cells=True)
    assert len(doc.tables) == 2
    for t in doc.tables:
        assert (t["rows"], t["columns"]) == (2, 3)
        cells = {(c["row"], c["column"]): c["text"] for c in t["cells"]}
        assert (cells[1, 2], cells[2, 2]) == ("Rate", "77%")
        assert (cells[1, 3], cells[2, 3]) == ("Limit", "700")


@pytest.mark.parametrize(
    "pieces,limit",
    [
        (["Earlier 88\n\n", "年 5 月 17 日火災；三、" + "X" * 13], 28),
        (["公示日期為87年1月7**\n", "日修正公布"], 24),
    ],
)
def test_wrapped_dates_remain_with_context(pieces, limit):
    import re

    chunks = doctwill.split_table_text(
        "".join(pieces), max_size=limit, measure=len, split_text=lambda s: pieces
    )
    assert all(len(s) <= limit for s in chunks)
    assert "".join(chunks) == "".join(pieces)
    assert any(
        re.search(r"[0-9]{2}年[0-9]月[0-9]{1,2}日(火災|修正)", re.sub(r"[\s*]", "", c)) for c in chunks
    )


def test_never_reconnect_dates_across_page_markers():
    parts = ["Invoice 99", "<!-- page 2 -->", "年12月8日 copy"]
    chunks = doctwill.split_table_text("\n".join(parts), max_size=32, measure=len, split_text=lambda s: parts)
    assert chunks[0] == parts[0] and "page 2" in chunks[1]


@pytest.mark.parametrize("field,cut", [("009381724", 4), ("-1.15%", 2), ("2025-07-24", 6), ("$1,452.60", 3)])
def test_linked_numeric_fields_preserve_text_and_limit(field, cut):
    pieces = ["Prior context " + field[:cut], field[cut:] + " due"]
    original = "".join(pieces)
    result = doctwill.split_table_text(original, max_size=20, measure=len, split_text=lambda _: pieces)
    assert "".join(result) == original
    assert all(len(piece) <= 20 for piece in result)
    assert any(field in piece for piece in result)


def test_numeric_fields_never_bridge_missing_whitespace():
    parts = ["First 0123", "45678 second"]
    assert (
        doctwill.split_table_text(" ".join(parts), max_size=20, measure=len, split_text=lambda _: parts)
        == parts
    )


def test_pdf_decimal_grouping_respects_grid_and_whitespace(tmp_path: Path):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    path = tmp_path / "rates.pdf"
    page = canvas.Canvas(str(path), pagesize=(500, 500), invariant=1)
    page.setFont("Courier", 10)
    for x in (50, 160, 270, 380):
        page.line(x, 160, x, 250)
    for y in (160, 190, 220, 250):
        page.line(50, y, 380, y)
    for i, label in enumerate(("Item", "Rate", "Amount")):
        page.drawString(62 + i * 110, 230, label)
    for y, word in [(200, "West"), (170, "East")]:
        page.drawString(62, y, word)
        page.drawString(172, y, "47.")
        page.drawString(190, y, "85")
        page.drawString(202, y, "%")
        page.drawString(282, y, "$1,")
        page.drawString(300, y, "452")
        page.drawString(318, y, ".")
        page.drawString(324, y, "6")
    page.save()
    doc = doctwill.load(path, include_table_cells=True)
    values = [c["text"] for t in doc.tables for c in t["cells"]]
    assert values.count("47.85%") == values.count("$1,452.6") == 2


def test_standalone_pipe_in_math_does_not_abort_document(tmp_path: Path):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    path = tmp_path / "math.pdf"
    page = canvas.Canvas(str(path), pagesize=(480, 600), invariant=1)
    for label in ("Opening lesson", "Practice exercises", "Appendix material"):
        page.drawString(60, 500, label)
        if label == "Practice exercises":
            page.drawString(60, 430, "|")
            page.drawString(60, 320, "Exercise number 53671")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.metadata["page_count"] == 3
    for phrase in ("Opening lesson", "Exercise number 53671", "Appendix material"):
        assert phrase in doc.content


@pytest.mark.parametrize("seed", [0, 1, 4, 7, 12, 17])
def test_unruled_financial_rows_keep_column_groups(tmp_path: Path, seed):
    pytest.importorskip("reportlab")
    from benchmarks.realworld.aligned import create
    from benchmarks.realworld.check_aligned import check_table, score

    path = tmp_path / "summary.pdf"
    case = create(path, seed)
    # The last column of one of them runs over the edge of its page.
    path.write_bytes(path.read_bytes().replace(b"0 0 780 530", b"0 0 800 530"))
    check_table(path, case)
    md = doctwill.load(path).content
    parts = doctwill.split_table_text(md, max_size=650, measure=len, split_text=lambda v: [v])
    assert all(len(s) <= 650 for s in parts)
    values, present, rows, headers = score(parts, case)
    assert values == present == rows == headers


def test_left_aligned_paragraphs_are_not_a_grid(tmp_path: Path):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    p = tmp_path / "no-table.pdf"
    page = canvas.Canvas(str(p), pagesize=(600, 500), invariant=1)
    for i in range(8):
        for x, label in [(30, "Opening sentence"), (225, "Heading only"), (405, "Paragraph")]:
            page.drawString(x, 440 - 16 * i, label)
    page.save()
    text = doctwill.load(p).content
    assert "Opening sentence" in text
    assert "<td colspan=" not in text
