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


def test_large_positive_tj_backward_jump_preserves_digit_order(tmp_path):
    """A large positive TJ offset (backward reposition before trailing spaces and
    the next column jump) must flush the preceding run instead of folding a huge
    negative advance into its last glyph's width and scrambling digit order."""
    rows = [
        ("123.4", "567.8", "901.2", "345.6"),
        ("234.5", "678.9", "112.3", "456.7"),
        ("345.7", "789.1", "223.4", "567.9"),
        ("456.8", "891.2", "334.5", "678.1"),
    ]
    ops = [b"BT /Face 10 Tf"]
    for i, (c0, c1, c2, c3) in enumerate(rows):
        y = 500 - i * 16
        ops.append(b"1 0 0 1 100 %d Tm (%s) Tj" % (y, c0.encode()))
        ops.append(
            b"-11 0 Td [(     )-4500 (%s)3600 (     )-4500 (%s)3600 (     )-4500 (%s)3600 (     )] TJ"
            % (c1.encode(), c2.encode(), c3.encode())
        )
    ops.append(b"ET")
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 590 580]/Contents 4 0 R/Resources<</Font<</Face 5 0 R>>>>>>",
        4: stream(b"\n".join(ops)),
        5: USUAL,
        6: DESCRIPTOR,
    }
    doc = doctwill.load(write(tmp_path / "tj_backjump.pdf", objects))
    for row in rows:
        for cell in row:
            assert cell in doc.content, f"missing {cell!r} in:\n{doc.content}"
            assert doc.content.count(cell) == 1, f"duplicated {cell!r} in:\n{doc.content}"


def test_positive_tj_offset_cancelling_word_spacing_keeps_line_intact(tmp_path):
    """A large positive TJ offset that merely cancels a matching Tw word spacing
    keeps the trailing space's net advance positive and must not break the line."""
    content = b"BT /Face 14 Tf 50 500 Td 31.62 Tw [( 1. )2261.79(49 )] TJ ET"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 590 580]/Contents 4 0 R/Resources<</Font<</Face 5 0 R>>>>>>",
        4: stream(content),
        5: USUAL,
        6: DESCRIPTOR,
    }
    doc = doctwill.load(write(tmp_path / "tj_tw_cancel.pdf", objects))
    assert "1. 49" in doc.content
