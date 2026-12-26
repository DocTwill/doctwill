"""A full-width table separates the introduction from the columns below."""

import doctwill
import pytest
from test_pdf_paint import canvas, lines, rows


def mixed(path, order, cols=8, grid=False, *, headline=True):
    p = canvas(path)
    for token in order:
        if token == "a":
            p.setFont("Helvetica-Bold" if headline else "Helvetica", 15 if headline else 10)
            p.drawString(57, 754, "Operational review")
        if token == "b":
            p.setFont("Helvetica-Bold" if headline else "Helvetica", 15 if headline else 10)
            p.drawString(57, 736, "Annual expenditure")
        if token == "p":
            lines(
                p,
                57,
                699,
                [
                    "The department has examined the expense reports from every regional service center.",
                    "All recorded transactions are reflected in the totals shown below.",
                ],
            )
        if token == "c":
            p.setFont("Helvetica", 10)
            p.drawString(57, 664, "Table 2. Project expenses")
        if token == "t":
            table = [["Project", "Reserved", "Initial", "Paid", "Balance"]] + [
                [k, str(197 + i), str(112 - i), str(12 + i), str(91 + 5 * i)]
                for i, k in enumerate(["Repair", "Envelope", "Gutters", "Profile", "Screen", "Approaches"])
            ]
            xs = [57, 215, 302, 404, 497]
            for i, row in enumerate(table):
                p.setFont("Helvetica-Bold" if i == 0 else "Helvetica", 9)
                for j, word in enumerate(row):
                    p.drawString(xs[j], 640 - 16 * i, word)
            if grid:
                for i in range(8):
                    p.line(53, 651 - 16 * i, 552, 651 - 16 * i)
                for x in [53, 211, 298, 400, 493, 552]:
                    p.line(x, 651, x, 539)
        if token in ("l", "r") and cols:
            left = token == "l"
            x = 56 if left else 316
            words = (
                [
                    "Every committee member received the figures",
                    "separately and confirmed the amounts before",
                    "the work was approved. Additional funds went",
                    "to the maintenance team early in the summer.",
                ]
                if left
                else [
                    "Repairs began in late spring and continued",
                    "throughout the summer while the space was",
                    "unused. These expenses are scheduled on a",
                    "rolling basis according to local conditions.",
                ]
            )
            lines(p, x, 500, (words * 6)[:cols], 10, 13)
    p.save()
    return doctwill.load(path)


@pytest.mark.parametrize("order", ["btapclr", "tabpclr", "bpltcar", "abptlrc"])
@pytest.mark.parametrize("cols", [8, 16])
def test_the_introduction_precedes_the_table_and_both_columns(tmp_path, order, cols):
    doc = mixed(tmp_path / "lower.pdf", order, cols)
    words = [
        "Operational review",
        "Annual expenditure",
        "department",
        "Table 2",
        "Reserved",
        "Every committee",
        "Repairs began",
    ]
    places = [doc.content.index(word) for word in words]
    assert places == sorted(places), doc.content[:550]
    assert doc.content.count("Operational review") == doc.content.count("Annual expenditure") == 1
    assert len(rows(doc.content)) == 7


@pytest.mark.parametrize("grid", [True, False])
def test_a_plain_table_without_following_columns_keeps_its_caption(tmp_path, grid):
    doc = mixed(tmp_path / "plain.pdf", "abptlrc", 0, grid=grid)
    assert doc.content.index("Table 2") < doc.content.index("Reserved")
    assert len(rows(doc.content)) == 7
