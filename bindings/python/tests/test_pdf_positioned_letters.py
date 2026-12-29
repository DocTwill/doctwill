"""Tracking between separately positioned letters leaves the printed spaces intact."""

import doctwill
import pytest
from test_pdf_actual_text import DESCRIPTOR, USUAL, stream, usual, write


def positioned(
    tmp_path, text, *, size=12, spacing=0.25, fixed=False, line_break=False, blanks=True, more=b""
):
    step = size * spacing
    line = [b"BT /Face %g Tf 35 450 Td" % size]
    for i, c in enumerate(text.encode("cp1252")):
        if blanks or c != 32:
            line.append(b"<%02x> Tj" % c)
        width = size * usual(c) / 1000
        if line_break and i == text.index(" "):
            line.append(b"1 0 0 1 35 360 Tm")
        else:
            line.append(b"%.6f 0 Td" % ((size if fixed else width) + step))
    line.append(b"ET " + more)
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


@pytest.mark.parametrize("spacing", [0.1, 0.16, 0.2, 0.3])
@pytest.mark.parametrize("text", ["Notice to all owners", "THE MILL IS OPEN", "March to the end of May"])
def test_the_gaps_part_the_words_where_no_blank_is_drawn(tmp_path, text, spacing):
    """The gaps inside the words are all alike, and those between two words are wider by a blank."""
    assert positioned(tmp_path, text, spacing=spacing, blanks=False) == text


@pytest.mark.parametrize("text", ["ABC DEF", "AB CD EF GH", "ABCDEFGHI"])
def test_few_letters_without_a_drawn_blank_are_labels(tmp_path, text):
    assert positioned(tmp_path, text, blanks=False) == " ".join(text.replace(" ", ""))


def test_letter_cells_without_a_blank_stay_apart(tmp_path):
    # The starts have a fixed pitch, so the gaps differ as the widths of the letters do.
    text = "iWmWillWim imWilliWm"
    assert positioned(tmp_path, text, fixed=True, blanks=False) == " ".join(text.replace(" ", ""))


def test_a_line_beside_letters_set_apart_changes_none_of_them(tmp_path):
    beside = b"BT /Face 12 Tf 400 450 Td (The mill opens at nine.) Tj ET"
    for text in ("WHEN YOU LEFT.", "Fête du vélo"):
        assert positioned(tmp_path, text, more=beside).startswith(text)


@pytest.mark.parametrize("spacing", [0.2, 0.3])
@pytest.mark.parametrize(
    "other", ["Owners who cannot move their boat should call us.", "The basin will be drained."]
)
def test_no_column_begins_inside_of_a_line_whose_letters_are_set_apart(tmp_path, other, spacing):
    """Two short lines leave gaps above each other that look like gutters."""
    text = "Please move your boat before the end of February"
    more = b"BT /Face 12 Tf 35 420 Td (%s) Tj ET" % other.encode()
    assert positioned(tmp_path, text, spacing=spacing, blanks=False, more=more) == f"{text} {other}"


@pytest.mark.parametrize("spacing", [0.18, 0.25])
@pytest.mark.parametrize("text", ["call 555-0134", "Please call 555-0134", "Dates 2026 2027"])
def test_positioned_digits_follow_established_letter_spacing(tmp_path, spacing, text):
    assert positioned(tmp_path, text, spacing=spacing) == text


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


@pytest.mark.parametrize("mark, count, spacing", [("x", 7, 0.2), ("P", 6, 0.25), ("w", 8, 0.3)])
def test_groups_of_identical_positioned_marks_are_not_tracked_words(tmp_path, mark, count, spacing):
    """Two sets of the same regularly spaced tick labels have no word evidence.
    The larger gap in the middle only shows where one group ends."""
    text = f"{mark * count} {mark * count}"
    got = positioned(tmp_path, text, spacing=spacing, blanks=False)
    single = positioned(tmp_path, mark * count, spacing=spacing, blanks=False)
    assert got == f"{single} {single}"


def test_tracked_words_with_repeated_letters_and_a_gap(tmp_path):
    text = "Reserve seats"
    assert positioned(tmp_path, text, spacing=0.25, blanks=False) == text
