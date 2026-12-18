"""A numeric run inside visual Hebrew remains left-to-right (UAX #9 L2)."""

import pytest
from test_pdf_direction import mapped, positioned


@pytest.mark.parametrize("value", ["47,293.61", "1234", "03/11/2042", "٩٨٧٫٦٥", "۷۶۵٫۴۳"])
@pytest.mark.parametrize("leading", [True, False])
def test_a_number_and_one_hebrew_word_drawn_separately(tmp_path, value, leading):
    left, right = (value, "םוכס") if leading else ("םוכס", value)
    text = positioned(tmp_path, [(50, 200, left), (50 + 6 * len(left), 200, " " + right)])
    assert value in text
    assert "סכום" in text

    separated = mapped(tmp_path, left + " " + right, gaps=True)
    assert value in separated
    assert "סכום" in separated


def test_a_value_drawn_one_digit_at_a_time_keeps_its_order(tmp_path):
    text = positioned(tmp_path, [(40 + i * 6, 310, ch) for i, ch in enumerate("39,126.04 םולש")])
    assert "39,126.04" in text
    assert "שלום" in text
