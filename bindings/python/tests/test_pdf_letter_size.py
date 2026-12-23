"""Type 3 fonts whose letters are far larger than the size that Tf sets: bitmaps in the dots of a printer."""

from __future__ import annotations

import doctwill
import pytest
from test_pdf_scripts import stream, write

WIDE = {
    "a": 42,
    "b": 46,
    "c": 37,
    "e": 37,
    "f": 25,
    "k": 44,
    "n": 46,
    "o": 42,
    "p": 46,
    "r": 33,
    "s": 33,
    "t": 32,
}


def type3(tmp_path, content, unit):
    """The text of a page in a font of 600 dots to the inch. One dot is `unit` of the size that Tf sets."""
    known = {ord(letter): width for letter, width in WIDE.items()}
    font = b"<</Type/Font/Subtype/Type3/FontMatrix[%g 0 0 %g 0 0]/FontBBox[0 -16 78 51]" % (unit, unit)
    font += b"/CharProcs<<%s>>" % b"".join(b"/%s 9 0 R" % letter.encode() for letter in WIDE)
    font += b"/Encoding<</Type/Encoding/Differences[%s]>>" % b" ".join(
        b"%d/%c" % (code, code) for code in known
    )
    font += b"/FirstChar 97/LastChar 122/Widths[%s]>>" % b" ".join(
        b"%d" % known.get(c, 0) for c in range(97, 123)
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        4: stream(content),
        5: font,
        9: stream(b"40 0 0 0 38 40 d1 2 0 34 38 re f"),
    }
    return doctwill.load(str(write(tmp_path / "dots.pdf", objects))).content.strip()


def shown(pieces, unit):
    """An array whose moves are given in dots. One of its numbers is a thousandth of the size that is set."""
    return b"[%s] TJ" % b"".join(
        b"(%s)" % x if isinstance(x, bytes) else b"%g" % (-1000 * x * unit) for x in pieces
    )


@pytest.mark.parametrize("unit, size", [(1, 1), (0.02, 50), (0.012, 10)])
def test_a_kern_of_two_dots_parts_no_word(tmp_path, unit, size):
    line = [b"pap", 2, b"er", 21, b"st", -1, b"o", 1, b"c", 1, b"k", 24, b"boo", 2, b"k"]
    dot = 0.12 / unit / size
    content = b"BT /F1 %g Tf %g 0 0 %g 72 700 Tm %s ET" % (size, dot, dot, shown(line, unit))
    assert type3(tmp_path, content, unit) == "paper stock book"


def test_a_line_that_goes_on_in_strings_stays_whole(tmp_path):
    # As dvips and Ghostscript write it: each word where it stands.
    words, at, content = [b"a", b"stop", b"for", b"faster", b"boats"], 72, b""
    for word in words:
        content += b"1 0 0 1 %g 700 Tm (%s) Tj " % (at, word)
        at += 0.12 * (sum(WIDE[chr(c)] for c in word) + 25)
    content = b"q 1 0 0 1 0 0 cm BT /F1 0.12 Tf %s ET Q" % content
    assert type3(tmp_path, content, 1) == b" ".join(words).decode()
