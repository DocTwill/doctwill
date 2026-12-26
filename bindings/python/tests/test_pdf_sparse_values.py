"""Sparse columns whose only populated fields touch their neighbors."""

import doctwill
import pytest
from test_pdf_paint import canvas, rows, width


def sparse(path, *, gap=5, n=20, active=1, columns=8, measurement=False):
    page = canvas(path)
    page.setFont("Helvetica", 10)
    x = 172
    a, b, c = "27", "Wire", "7.50"
    stops = [52, x, x + width(a) + gap, x + width(a + "Wire") + 2 * gap, 324, 399, 467, 540][:columns]
    header = ["Stock", "N", "Key", "Amt", "Weight", "Cases", "Bags", "Fees"][:columns]
    expected = [header]
    for i in range(n):
        terms = [
            f"Supply {i}",
            str(10 + i),
            "",
            "",
            str(132 + i * 2),
            str(16 + i),
            str(318 + i),
            str(270 + i),
        ]
        if i < active:
            terms[1:4] = [a, b, c]
        if measurement and i < active:
            terms[1:4] = ["27 x 7.50", "", ""]
        expected.append(terms[:columns])
    for i, record in enumerate(expected):
        for j, word in enumerate(record):
            if word:
                page.drawString(stops[j], 715 - i * 15, word)
    page.save()
    doc = doctwill.load(path, include_table_cells=True)
    return doc, expected


@pytest.mark.parametrize("gap", [3, 5, 7])
@pytest.mark.parametrize("active", [1, 2])
def test_the_headings_and_one_complete_record_show_the_sparse_columns(tmp_path, gap, active):
    doc, expected = sparse(tmp_path / "sparse.pdf", gap=gap, active=active)
    assert rows(doc.content) == expected, doc.content[:230]
    assert [t["columns"] for t in doc.tables] == [len(expected[0])]


def test_a_size_with_a_multiplication_sign_stays_together(tmp_path):
    doc, _ = sparse(tmp_path / "size.pdf", measurement=True, gap=3)
    assert "27 x 7.50" in doc.content
