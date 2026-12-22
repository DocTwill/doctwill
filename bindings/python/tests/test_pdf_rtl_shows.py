"""The strings of a right-to-left line are drawn in many ways: glyph by glyph, with moves back, with the vowel signs apart, or
in the cells of a ruled table. The line is read the same way each time."""

import unicodedata

import doctwill
import pytest
from test_pdf_arabic_forms import LINE, Face, hexed, kerned
from test_pdf_mapping import composite
from test_pdf_mapping import page as pdf_page
from test_pdf_rtl_line import HEBREW, LATIN, draw, letters, read


def show(chars, text, x, y, *, font="R", size=10):
    """A string whose glyphs stand on the page as `text` has them from left to right."""
    return b"BT /%s %d Tf %.1f %d Td <%s> Tj ET" % (font.encode(), size, x, y, coded(chars, text))


def coded(chars, text):
    return bytes(chars.index(c) + 65 for c in text).hex().encode()


def right(chars, text, x, y, **options):
    """A right-to-left string that ends at `x` on its right side."""
    size = options.get("size", 10)
    return show(chars, text[::-1], x - len(text) * size * 0.6, y, **options)


def page(chars):
    return [right(chars, text, 380, 260 - 20 * row) for row, text in enumerate(HEBREW)]


def normal(text):
    return unicodedata.normalize("NFKC", text)


@pytest.mark.parametrize(
    "line",
    [
        [("L", "1"), ("S", "-"), ("R", " כותרת חדשה")],
        [("R", "טבלה "), ("L", "2"), ("S", "-"), ("R", " כותרת חדשה")],
        [("R", "גיל "), ("L", "31"), ("S", "-"), ("R", " "), ("L", "40"), ("R", " שנה")],
        [("R", "מגיל "), ("L", "18"), ("S", "+"), ("R", " בלבד")],
        [("R", "ערך "), ("L", "-0.5"), ("R", " מעלות")],
        [("R", "ערכים "), ("L", "-7"), ("R", " "), ("L", "12"), ("R", " "), ("L", "-3"), ("R", " מעלות")],
        [("R", "טלפון "), ("L", "+972-4-829"), ("R", " חיפה")],
    ],
    ids=lambda line: "".join(text for _, text in line),
)
def test_a_sign_on_the_left_of_a_number(tmp_path, line):
    """The reader of a right-to-left line meets a whole number before the sign on its left side. A value keeps its minus."""
    found = draw(tmp_path, [*([("R", text)] for text in HEBREW), line])
    assert "".join(text for _, text in line) in " ".join(found)


def test_two_brackets_that_belong_to_other_pairs_are_not_turned(tmp_path):
    line = [("L", "The word "), ("R", "שלום"), ("L", " of old) stands in 23 (and in more).")]
    lines = [[("L", text)] for text in LATIN]
    found = " ".join(draw(tmp_path, [*lines, line], base="ltr"))
    assert "of old) stands in 23 (and in more)." in found


def test_a_right_to_left_name_in_the_address_of_a_page(tmp_path):
    chars = letters([[("L", "Source: https://a.net/-001-")], *([("R", text)] for text in HEBREW)])
    draws = [
        *page(chars),
        show(chars, "Source: https://a.net/", 40, 180, font="L"),
        # From left to right as a browser paints it: the last part comes first.
        show(chars, "חברה-חדש-שלום"[::-1] + "-", 172, 180),
        show(chars, "001", 256, 180, font="L"),
        show(chars, "-" + "ילדים-בבית"[::-1], 274, 180),
    ]
    assert "Source: [https://a.net/ילדים-בבית-001-חברה-חדש-שלום](" in read(tmp_path, chars, draws)[-1]
