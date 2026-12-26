"""The act of separating amounts must not regroup the labels and values around them."""

import re
from collections import Counter

import doctwill
import pytest
from test_pdf_paint import canvas, width


@pytest.mark.parametrize("gap", [3, 8])
def test_currency_padding_does_not_swallow_values_from_another_column(tmp_path, gap):
    path = tmp_path / "postings.pdf"
    sheet = canvas(path, size=(610, 810))
    sheet.setFont("Helvetica-Bold", 9)
    sheet.drawString(48, 740, "Cash movement report for the southern warehouses")
    sheet.setFont("Helvetica", 9)
    sheet.drawString(48, 706, "All balances use the daily rate retained in the activity record.")
    sheet.drawString(48, 694, "The following ledger is divided by service in the order of posting.")
    sheet.setFont("Helvetica-Bold", 9)
    titles = ["Listing", "Left amount", "Rate", "Share", "Balance", "Current"]
    for x, title in zip([50, 155, 241, 320, 455, 527], titles):
        sheet.drawString(x, 664, title)
    sheet.setFont("Helvetica", 9)
    expected = []
    labels = ["Advances", "Rental", "Repairs", "Capital", "Holding"]
    for i, label in enumerate(labels):
        y = 640 - 12 * i
        first, second = f"{182 + i},{774 + i}.55", f"{326 + i},{364 + i}.96"
        blanks = round(width(first, 9) / width(" ", 9)) + gap
        values = [str(684 + i), first, second, str(125442 + i * 13), str(36801 + i * 31)]
        expected.extend(values)
        sheet.drawString(50, y, label)
        sheet.drawString(155, y, values[0])
        sheet.drawString(241 + width("$", 9), y, first)
        sheet.drawString(241, y, "$" + " " * blanks + second)
        sheet.drawString(455, y, values[3])
        sheet.drawString(527, y, values[4])
    sheet.drawString(563, 616, "Items 17")
    sheet.drawString(48, 532, "Items are summarized by the accounting department before filing.")
    sheet.save()

    doc = doctwill.load(path)
    raw = doc.content.encode()
    blocks = [raw[b["start"] : b["end"]].decode() for b in doc.blocks]
    assert len(blocks) == 24
    assert doc.blocks[0]["kind"] == "heading"
    # A change to the amount gap used to pull three of these blocks into
    # the previous monetary line, which belongs to a different posting.
    assert all(blocks.count(str(684 + i)) == 1 for i in range(1, len(labels)))
    # Each amount has two decimal places. Count its digits independently
    # of the separator, which is covered in the amount tests.
    shown = re.findall(r"\d+,\d{3}\.\d{2}|\d+", doc.content)
    assert Counter(shown) == Counter([*expected, "17"])


def test_amount_padding_preserves_the_section_heading_and_the_line_of_column_names(tmp_path):
    """The producer paints all labels before any of the paired figures."""
    path = tmp_path / "entries.pdf"
    page = canvas(path, size=(620, 840))
    page.setFont("Helvetica-Bold", 12)
    page.drawString(48, 792, "Regional accounts for the previous month")
    page.setFont("Helvetica", 8)
    page.drawString(48, 766, "The services below were booked at the applicable local rate.")
    page.setFont("Helvetica-Bold", 10.16)
    page.drawString(48, 627, "Current entries")
    page.setFont("Helvetica", 8)
    fields = ["Posting", "Units", "Amount", "Total", "Balance", "Credit"]
    for x, text in zip([48, 155, 238, 327, 455, 527], fields):
        page.drawString(x, 612, text)
    names = ["Accrual", "Supplies", "Duty", "Property", "Reports", "Licences", "Rent", "Hardware", "Capital"]
    for i, label in enumerate(names):
        page.drawString(48, 590 - 10 * i, label)
    figures = []
    for i in range(len(names)):
        left, right = f"{187 + i},{230 + i}.65", f"{316 + i},{230 + i}.65"
        figures.extend([left, right])
        blanks = round(width(left, 8) / width(" ", 8)) + 5
        page.drawString(238 + width("$", 8), 590 - 10 * i, left)
        page.drawString(238, 590 - 10 * i, "$" + " " * blanks + right)
    page.setFont("Helvetica-Bold", 10)
    page.drawString(48, 469, "Investments")
    page.setFont("Helvetica", 8)
    page.drawString(48, 452, "These figures are consolidated at the end of the month for publication.")
    page.save()

    doc = doctwill.load(path)
    raw = doc.content.encode()
    headings = [
        (b["level"], raw[b["start"] : b["end"]].decode()) for b in doc.blocks if b["kind"] == "heading"
    ]
    assert headings == [
        (1, "# Regional accounts for the previous month"),
        (2, "## Current entries"),
        (2, "## Investments"),
    ]
    assert " ".join(fields) in doc.content.splitlines()
    assert len(doc.blocks) == 20
    assert all(doc.content.count(value) == 1 for value in figures + names)


@pytest.mark.parametrize("merged", [False, True], ids=["markdown", "html"])
@pytest.mark.parametrize("target", ["https://example.org/notes?ref=$39142", "mailto:$39142@example.org"])
def test_currency_readout_cannot_edit_a_link_destination(tmp_path, target, merged):
    from test_pdf_link_cells import table

    path = tmp_path / "links.pdf"
    sheet = canvas(path)
    heads = [["Group", "Report"]] if merged else [["Port", "Area", "Report"]]
    body = [[name, "West", [(f"Check {name}", target)]] for name in ("Red", "Blue", "Green")]
    table(sheet, (72, 180, 330, 500), 700, heads + body, wide=(0,) if merged else ())
    sheet.setFont("Helvetica", 10)
    sheet.drawString(72, 482, "The following charges are subject to annual changes.")
    sheet.drawString(72, 462, "Charges")
    sheet.drawString(205, 462, "$" + " " * 7 + "391")
    sheet.drawString(205 + width("$", 10), 462, "42")
    sheet.save()

    doc = doctwill.load(path)
    destination = f'href="{target}"' if merged else f"]({target})"
    assert doc.content.count(destination) == len(body)
    assert doc.render("html").count(f'href="{target}"') == len(body)
    assert all(doc.content.count(f"Check {name}") == 1 for name, *_ in body)
