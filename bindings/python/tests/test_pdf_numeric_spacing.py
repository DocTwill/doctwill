"""A gap improvised between two runs of digits needs numerical context."""

import doctwill
import pytest
from test_pdf_paint import canvas, width


def line(tmp_path, left, right, gap, *, tracking=0, rise=0, face="Helvetica"):
    path = tmp_path / "measurements.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.drawString(55, 720, "Measurements and equipment in the report.")
    page.drawString(55, 700, "An inspection of the vessel recorded this result.")
    value = page.beginText()
    value.setTextOrigin(200, 630)
    value.setFont("Helvetica", 10)
    value.setCharSpace(tracking)
    value.textOut(left)
    page.drawText(value)
    page.setFont(face, 10)
    x = 200 + width(left, 10) + tracking * len(left) + gap
    page.drawString(x, 630 + rise, right)
    page.save()
    return doctwill.load(path).content.splitlines()[-1]


@pytest.mark.parametrize(
    "left,right",
    [("287,324,62", "9"), ("2.120.5", "43"), ("9,832,16", "2"), ("1,230,908,0", "74")],
)
def test_a_repeated_group_separator_places_the_missing_final_digits(tmp_path, left, right):
    assert left + right in line(tmp_path, left, right, 1.9)


@pytest.mark.parametrize("tracking", [1.2, 1.7, 2.1])
def test_a_final_digit_in_tracked_type(tmp_path, tracking):
    assert "6721" in line(tmp_path, "672", "1", 1.0, tracking=tracking)


@pytest.mark.parametrize("left,right", [("1941", "-1952"), ("1998", "-2003")])
def test_a_tightly_set_range_does_not_acquire_a_negative_amount(tmp_path, left, right):
    assert left + right in line(tmp_path, left, right, 0.6)


@pytest.mark.parametrize(
    "left,right,gap",
    [
        ("99", "-340", 0.5),
        ("250", "54", 1.3),
        ("40.20", "3", 1.5),
        ("7,240.50", "8", 1.5),
        ("8,235,45", "1", 3.2),
        ("1941", "-1952", 3.2),
        ("4.20", "-6.40", 0.8),
    ],
)
def test_an_independent_amount_is_still_a_word(tmp_path, left, right, gap):
    assert f"{left} {right}" in line(tmp_path, left, right, gap)


def test_fully_painted_blanks_remain(tmp_path):
    assert "1998 -2003" in line(tmp_path, "1998 ", "-2003", 0)
    assert "324,431,76 2" in line(tmp_path, "324,431,76 ", "2", 0)
