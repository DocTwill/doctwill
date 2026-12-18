"""Tracking between separately positioned letters leaves the printed spaces intact."""

import doctwill
import pytest
from test_pdf_actual_text import DESCRIPTOR, USUAL, stream, usual, write


def positioned(tmp_path, text, *, size=12, spacing=0.25, fixed=False, line_break=False):
    step = size * spacing
    line = [b"BT /Face %g Tf 35 450 Td" % size]
    for i, c in enumerate(text.encode("cp1252")):
        line.append(b"<%02x> Tj" % c)
        width = size * usual(c) / 1000
        if line_break and i == text.index(" "):
            line.append(b"1 0 0 1 35 360 Tm")
        else:
            line.append(b"%.6f 0 Td" % ((size if fixed else width) + step))
    line.append(b"ET")
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 590 580]/Contents 4 0 R/Resources<</Font<</Face 5 0 R>>>>>>",
        4: stream(b" ".join(line)),
        5: USUAL,
        6: DESCRIPTOR,
    }
    result = doctwill.load(write(tmp_path / "positions.pdf", objects))
    return " ".join(result.content.lstrip("# ").split())


@pytest.mark.parametrize("size", [6, 12, 24])
@pytest.mark.parametrize("spacing", [0.2, 0.3])
def test_words_keep_their_printed_spaces(tmp_path, size, spacing):
    text = "Fête du vélo"
    assert positioned(tmp_path, text, size=size, spacing=spacing) == text


def test_single_letter_labels_and_numeric_columns(tmp_path):
    for values in ("ABCDEF", "123 456", "ABC 157"):
        assert positioned(tmp_path, values) == " ".join(values.replace(" ", ""))


def test_letter_cells_with_a_blank_column(tmp_path):
    # The starts have a fixed pitch even though the glyph widths differ.
    assert positioned(tmp_path, "iWmW iWmW", fixed=True) == "i W m W i W m W"


def test_tracking_needs_a_word_boundary_on_the_same_line(tmp_path):
    assert positioned(tmp_path, "ABCDE FGHIJ", line_break=True) == "A B C D E F G H I J"
