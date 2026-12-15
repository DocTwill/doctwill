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
