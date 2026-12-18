"""A short vertical caption can accompany a paragraph of horizontal text."""

import doctwill
import pytest
from test_pdf_characters import array, codes, stream, to_unicode
from test_pdf_mapping import composite, page


def caption(tmp_path, label, *, direction="down", unit=12):
    body = b"/Plain 11 Tf (Meeting times and places for the festival in spring) Tj "
    signs = "".join(sorted(set(label)))
    moves = {"down": (0, -unit), "right": (unit, 0), "rows": (0, -2 * unit), "close": (0, -unit / 2)}
    ops = [body, b"/Ink %g Tf 0 -40 Td" % unit]
    for char in label:
        ops.append(b"%s Tj %g %g Td" % (codes(char, signs, width=2), *moves[direction]))
    mapping = to_unicode(array(b" ", signs=signs, width=2), width=2)
    font = composite(extra=b"/ToUnicode 7 0 R").replace(b"/DW 600", b"/DW 1000")
    path = page(tmp_path / "caption.pdf", font, b" ".join(ops), {7: stream(mapping)})
    text = " ".join(doctwill.load(path).content.split())
    assert "Meeting times and places for the festival in spring" in text
    return text


@pytest.mark.parametrize("unit", [6, 12, 24])
@pytest.mark.parametrize("label", ["春の花見", "展覽時間", "ひらがなで"])
def test_the_letters_of_a_vertical_caption_are_one_line(tmp_path, unit, label):
    assert label in caption(tmp_path, label, unit=unit)


def test_words_in_rows_stay_apart(tmp_path):
    assert "月 火 水 木 金" in caption(tmp_path, "月火水木金", direction="rows")
    assert "A B C D" in caption(tmp_path, "ABCD")
    assert "秋の空" in caption(tmp_path, "秋の空", direction="right")
    assert "月 火 水 木 金" in caption(tmp_path, "月火水木金", direction="close")
