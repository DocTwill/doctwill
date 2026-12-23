"""Letters with a negative size on a page that is turned upside down, as some programs write them."""

from __future__ import annotations

import pytest
from test_pdf_scripts import read, w


def turned(down, *pieces):
    """A line `down` points below the top: words and the points that the pen goes on behind them."""
    content = b"BT /F1 -11 Tf -100 Tz 72 %g Td " % down
    for text, way in pieces:
        content += b"(%s) Tj %.3f 0 Td " % (text, way)
    return content + b"ET\n"


PAGE = b"1 0 0 -1 0 792 cm\n"


def test_a_pair_that_is_set_closer_stays_one_word(tmp_path):
    close = w(b"RECOVER", 11) - 0.8
    text = read(tmp_path, PAGE + turned(80, (b"WASTE", w(b"WASTE ", 11)), (b"RECOVER", close), (b"Y", 0)))
    assert text == "WASTE RECOVERY"


def test_a_letter_in_another_font_stays_in_its_word(tmp_path):
    content = PAGE + turned(80, (b"Pr", w(b"Pr", 11))).replace(b"ET\n", b"")
    content += b"/F2 -11 Tf (o) Tj %.3f 0 Td /F1 -11 Tf (bka lekowa) Tj ET" % w(b"o", 11)
    assert read(tmp_path, content) == "Probka lekowa"


@pytest.mark.parametrize("size", [11, -11])
def test_both_ways_to_write_a_page_give_the_same_text(tmp_path, size):
    scale = 100 if size > 0 else -100
    up = b"1 0 0 -1 0 0 cm\n" if size > 0 else b""
    lines = [
        b"The letters of this line stand on the page",
        b"as those of any other line do,",
        b"with 12 % more.",
    ]
    content = PAGE
    for i, line in enumerate(lines):
        at = 80 + 13 * i
        content += b"q 1 0 0 1 0 %d cm %sBT /F1 %d Tf %d Tz 0.1 Tc 72 0 Td (%s) Tj ET Q\n" % (
            at,
            up,
            size,
            scale,
            line,
        )
    assert read(tmp_path, content) == b" ".join(lines).decode()


@pytest.mark.parametrize("cm", [b"", b"-1 0 0 -1 612 792 cm\n"])
def test_a_size_below_zero_alone_is_half_a_turn(tmp_path, cm):
    """The page or the matrix of the text turns such letters back, and they stand upright."""
    lines = [
        b"The clerk of the harbour writes down",
        b"every boat that leaves the pier,",
        b"and asks for 12 names.",
    ]
    # The lines of its text space count from the top.
    content = cm + b"BT /F1 -11 Tf 0.1 Tc -13 TL "
    content += b"1 0 0 1 540 80 Tm " if cm else b"-1 0 0 -1 72 712 Tm "
    content += b" T* ".join(b"(%s) Tj" % line for line in lines[:2])
    # The pen goes back to the start of the line, and to the next one.
    content += b" 0 13 Td (%s) Tj ET\n" % lines[2]
    assert read(tmp_path, content) == b" ".join(lines).decode()
