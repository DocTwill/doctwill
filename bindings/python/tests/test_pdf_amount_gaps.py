"""Amounts which overlap the blanks in another run on the same line."""

import re

import doctwill
import pytest
from test_pdf_direction import positioned
from test_pdf_paint import canvas, width


def statement(path, runs, size=9):
    page = canvas(path)
    page.setFont("Helvetica", size)
    page.drawString(72, 700, "A report for the winter at the North Station and the West Station.")
    page.drawString(72, 688, "Each station submits its figures when the last of the visitors leave.")
    page.drawString(72, 640, "Last month's figures")
    for x, text in runs:
        page.drawString(x, 640, text)
    page.save()
    return doctwill.load(path).content


@pytest.mark.parametrize("reverse", [False, True])
@pytest.mark.parametrize(
    "sign, left, right, size",
    [
        ("$", "281,557,153", "632,102,657", 9),
        ("£", "209.85", "989.14", 12),
        ("€", "12.567,38", "74.561,44", 8),
    ],
)
def test_amount_printed_inside_the_blank_after_a_currency_sign(tmp_path, sign, left, right, size, reverse):
    x = 205
    blanks = int(width(left, size) / width(" ", size)) + 2
    runs = [(x, sign + " " * blanks + right), (x + width(sign, size), left)]
    text = statement(tmp_path / "balance.pdf", runs[::-1] if reverse else runs, size)
    assert re.findall(r"\d+(?:[.,]\d+)*", text) == [left, right]
    assert text.count(sign) == 1


@pytest.mark.parametrize(
    "left, right", [("$24.", "00"), ("14", ".85"), ("12,", "723"), ("458", "787"), ("Line 46", "023")]
)
@pytest.mark.parametrize("overlap", [0, 0.5, 3])
def test_adjacent_digit_runs_remain_one_number(tmp_path, left, right, overlap):
    runs = [(204, left), (204 + width(left, 9) - overlap, right)]
    text = statement(tmp_path / "reference.pdf", runs)
    assert left + right in text


@pytest.mark.parametrize("parts", [("1402", "/", "09", "/", "23"), ("123", "456")])
def test_date_or_reference_drawn_from_the_right(tmp_path, parts):
    runs = []
    x = 96
    for part in parts:
        runs.append((x, 200, part))
        x += 6 * len(part)
    runs.append((x + 6, 200, "تاریخ"))
    text = positioned(tmp_path, runs[::-1])
    assert "".join(parts) in text


@pytest.mark.parametrize("blanks", [5, 6])
def test_digits_filling_the_entire_space_after_a_sign_touch_the_next_digits(tmp_path, blanks):
    # In Helvetica the advance of a digit is twice that of a space.
    runs = [(205, "$" + " " * blanks + "222"), (205 + width("$", 9), "222")]
    text = statement(tmp_path / "touching.pdf", runs)
    assert "222222" in text


def account_book(path, padded, reverse=False, count=12, step=17, sign="$", grouped=False):
    """Only the middle sheet can paint figures in the spaces of a second amount."""
    page = canvas(path)
    for n, name in enumerate(("Eastern", "Northern", "Western")):
        page.setFont("Helvetica-Bold", 17)
        page.drawString(42, 712, f"{name} district account statement")
        page.setFont("Helvetica", 10)
        page.drawString(42, 684, "Amounts exclude the service fee and the cost of materials.")
        xs = [38, 187, 385, 510]
        page.setFont("Helvetica-Bold", 10)
        for x, header in zip(xs, ("Location", "Figures", "Orders", "Receipts")):
            page.drawString(x + 4, 642, header)
        page.setFont("Helvetica", 10)
        if n != 1:
            for x in [*xs, 580]:
                page.line(x, 654, x, 637 - step * 5)
            for i in range(6):
                page.line(38, 637 - step * i, 580, 637 - step * i)
        lines = []
        for i in range(count if n == 1 else 5):
            y = 642 - (i + 1) * step
            first, last = str(710421 + i), str(185532 + i)
            x = xs[1] + 4
            gap = round(width(first, 10) / width(" ", 10)) + 4
            if n == 1 and padded:
                pair = [(x, y, sign + " " * gap + last), (x + width(sign, 10), y, first)]
            else:
                pair = [(x, y, sign + first), (x + width(sign + " " * gap, 10), y, last)]
            line = [
                (42, y, f"Station {i + 1}"),
                *(pair[::-1] if reverse else pair),
                (389, y, str(2430 + i)),
                (514, y, str(57120 + i)),
            ]
            lines.append(line)
        for row in zip(*lines, strict=True) if grouped and n == 1 else lines:
            for values in row:
                page.drawString(*values)
        page.drawString(42, 118, "The director signs the report on the last working day.")
        page.showPage()
    page.save()
    return doctwill.load(path, include_table_cells=True)


def account_snapshot(doc, page):
    raw = doc.content.encode()
    selected = [(i, b) for i, b in enumerate(doc.blocks) if b["source"].get("page") == page]
    first, origin = selected[0][0], selected[0][1]["start"]
    boxes = doc.metadata.get("block_boxes", {})
    blocks = [
        (
            dict(b, start=b["start"] - origin, end=b["end"] - origin),
            raw[b["start"] : b["end"]],
            boxes.get(str(i)),
        )
        for i, b in selected
    ]
    tables = []
    for table in doc.tables:
        if table["source"].get("page") == page:
            table = dict(table)
            for key in ("start_block", "end_block"):
                if key in table:
                    table[key] -= first
            tables.append(table)
    assert blocks and tables
    return blocks, tables


@pytest.mark.parametrize("reverse", [False, True])
@pytest.mark.parametrize("grouped", [False, True])
def test_repeated_currency_blanks_do_not_change_other_pages(tmp_path, reverse, grouped):
    mixed = account_book(tmp_path / "padded.pdf", True, reverse, grouped=grouped)
    control = account_book(tmp_path / "ordinary.pdf", False, reverse, grouped=grouped)
    for page in (1, 3):
        assert account_snapshot(mixed, page) == account_snapshot(control, page)
    shown = set(re.findall(r"\d+", mixed.content))
    for i in range(5, 12):
        assert {str(710421 + i), str(185532 + i)} <= shown


@pytest.mark.parametrize("reverse", [False, True])
@pytest.mark.parametrize("prefix", ["$", "£", "€", "×", "1250 ×", "%", "Cost"])
def test_overlaid_figures_keep_their_printed_left_to_right_order(tmp_path, prefix, reverse):
    size, x = 9, 206
    fixed = prefix + " " * 16 + "73.50"
    inserted = "217.06"
    parts = [(x, fixed), (x + width(prefix, size), inserted)]
    text = statement(tmp_path / "figures.pdf", parts[::-1] if reverse else parts, size)
    values = re.findall(r"\d+(?:[.,]\d+)*", text)
    assert values[-2:] == ["217.06", "73.50"]
    assert text.count(prefix) == 1


@pytest.mark.parametrize("joins", [("122.", "50"), ("123", ".719"), ("450,", "130")])
def test_fraction_fragments_filling_an_accounting_blank_stay_together(tmp_path, joins):
    left, right = joins
    size, x = 10, 211
    blanks = round(width(left, size) / width(" ", size))
    parts = [(x, "$" + " " * blanks + right), (x + width("$", size), left)]
    text = statement(tmp_path / "amount.pdf", parts, size)
    assert left + right in text
    assert left + right in statement(tmp_path / "again.pdf", parts[::-1], size)


@pytest.mark.parametrize("reverse", [False, True])
@pytest.mark.parametrize("sign", ["£", "×"])
def test_uneven_amounts_in_the_text_of_a_scan_follow_their_positions(tmp_path, reverse, sign):
    from test_pdf_characters import scan
    from test_pdf_order import page, t

    first, second = "128.75", "43.02"
    left = t(215, 166.4, first, 10)
    padded = t(210, 166, sign + " " * (len(first) + 3) + second, 10)
    layer = scan(612, 792) + b"q 3 Tr\n"
    layer += t(72, 72, "The cost estimate for the period under examination.", 10)
    layer += t(72, 90, "Authorised by the accounting department in the spring.", 10)
    layer += t(72, 166, "Summer results", 10) + (left + padded if reverse else padded + left)
    doc = doctwill.load(page(tmp_path / "scan.pdf", layer + b"Q"))
    assert re.findall(r"\d+\.\d+", doc.content) == [first, second]
    assert doc.content.count(sign) == 1


@pytest.mark.parametrize("reverse", [False, True])
def test_both_amounts_stay_inside_their_original_ruled_cell(tmp_path, reverse):
    from test_pdf_paint import rows

    path = tmp_path / "grid.pdf"
    sheet = canvas(path)
    sheet.setFont("Helvetica", 10)
    for x in [40, 180, 400, 530]:
        sheet.line(x, 715, x, 595)
    for i in range(7):
        sheet.line(40, 715 - i * 20, 530, 715 - i * 20)
    heads = ["Posting", "Amounts", "Reference"]
    for x, title in zip([44, 184, 404], heads):
        sheet.drawString(x, 700, title)
    wanted = []
    for i, label in enumerate(["Advances", "Repairs", "Lease", "Supplies", "Invoices"]):
        y = 680 - i * 20
        first, second, ref = str(37264 + i), str(86532 + i), str(793450 + i)
        sheet.drawString(44, y, label)
        entries = [(184, "$" + " " * 19 + second), (184 + width("$", 10), first)]
        for x, text in entries[::-1] if reverse else entries:
            sheet.drawString(x, y, text)
        sheet.drawString(404, y, ref)
        wanted.append([label, f"$ {first} {second}", ref])
    sheet.save()
    doc = doctwill.load(path, include_table_cells=True)
    assert len(doc.tables) == 1
    table = doc.tables[0]
    assert (table["headers"], table["rows"], table["columns"]) == (heads, 6, 3)
    assert rows(doc.content) == [heads, *wanted]
    assert [v["text"] for v in table["cells"]] == [s for row in [heads, *wanted] for s in row]


def test_an_overlaid_amount_cannot_reverse_an_independent_literal_pair(tmp_path):
    path = tmp_path / "overlap.pdf"
    sheet = canvas(path)
    sheet.setFont("Helvetica", 10)
    phrase = "The separately listed values are $ 418.90 726.56."
    sheet.drawString(72, 708, phrase)
    sheet.drawString(72, 687, "The following line is taken from another statement.")
    sheet.drawString(72, 648, "Opening amounts")
    sheet.drawString(205, 648, "$" + " " * 16 + "418.90")
    sheet.drawString(205 + width("$", 10), 648, "726.56")
    sheet.save()
    text = " ".join(doctwill.load(path).content.split())
    assert phrase in text
    assert text.count("418.90") == text.count("726.56") == 2


def test_amount_readout_never_changes_a_link_destination_with_the_same_digits(tmp_path):
    path = tmp_path / "address.pdf"
    sheet = canvas(path)
    sheet.setFont("Helvetica", 10)
    target = "https://example.org/report?ref=$39142"
    label = "Open the complete report"
    sheet.drawString(72, 707, label)
    sheet.linkURL(target, (72, 704, 72 + width(label, 10), 718), relative=0)
    sheet.drawString(72, 687, "This line is above two independently drawn amounts.")
    sheet.drawString(72, 648, "Charges")
    sheet.drawString(205, 648, "$" + " " * 7 + "391")
    sheet.drawString(205 + width("$", 10), 648, "42")
    sheet.save()
    doc = doctwill.load(path)
    assert target in doc.content
    assert label in doc.content
    assert "42 391" in doc.content
