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
    assert sorted(re.findall(r"\d+(?:[.,]\d+)*", text)) == sorted([left, right])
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
