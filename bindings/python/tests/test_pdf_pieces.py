"""Lines that a program paints in pieces are read as they stand on the page.

Layout and printing programs cut a line wherever they like: into pieces of a few letters, each at
its own place, some shown as a string and some as an array of strings (ISO 32000-1, 9.4.3). The
places in the file are right, so the line is read from left to right whatever shows its pieces.
"""

import re

import doctwill
import pytest
from test_pdf_actual_text import DESCRIPTOR, USUAL, stream, usual, write

LINES = [
    "Growing tomatoes on a balcony in the city",
    "Choose a pot that holds ten litres and has a hole in the floor;",
    "water that cannot run off makes the roots rot in a few days.",
    "Tie the stem to a stick as soon as it is as long as a hand.",
]


def width(text, size):
    return sum(usual(c) for c in text.encode("cp1252")) * size / 1000


def pdf(tmp_path, body, name="pieces.pdf"):
    path = tmp_path / name
    write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 4 0 R"
            b"/Resources<</Font<</Face 5 0 R>>>>>>",
            4: stream(body.encode("cp1252")),
            5: USUAL,
            6: DESCRIPTOR,
        },
    )
    return path


def shown(piece, way):
    """A piece as a string, as an array of one string or of two with a little kerning between them."""
    if way == "string" or len(piece) < 2:
        return f"({piece}) Tj"
    return f"[({piece[0]}) 17 ({piece[1:]})] TJ"


@pytest.mark.parametrize("size", [6, 11, 18])
@pytest.mark.parametrize("lengths", [(1, 2, 3), (1, 1, 2, 1), (4, 2, 7)])
@pytest.mark.parametrize("every", [2, 3, 5])
def test_pieces_of_a_line_stand_in_their_order_however_they_are_shown(tmp_path, size, lengths, every):
    ops, y, count = [f"BT /Face {size} Tf"], 760.0, 0
    for line in LINES:
        x, rest = 50.0, line
        while rest:
            piece, rest = rest[: lengths[count % len(lengths)]], rest[lengths[count % len(lengths)] :]
            way = "string" if count % every else "array"
            ops.append(f"1 0 0 1 {x:.3f} {y:.2f} Tm {shown(piece, way)}")
            x += width(piece, size)
            count += 1
        y -= 1.6 * size
    ops.append("ET")
    content = doctwill.load(pdf(tmp_path, "\n".join(ops))).content
    assert re.sub(r"[\s#]+", " ", content).strip() == " ".join(LINES)
