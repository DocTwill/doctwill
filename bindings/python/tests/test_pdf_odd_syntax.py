"""What a viewer skips in a content stream is not read: a comment among operands, and all but the last of too many of them."""

import re

import doctwill
import pytest
from test_pdf_hidden_text import FONT, _assert_no_leak, _form, _page, _t

BODY = _t(72, 700, "SEEN_first line of the page")
LEAK = _t(72, 600, "LEAK")
STATES = "/ExtGState<</G1<</ca 0>>/G2<</ca 1>>>>"
OTHER = FONT.replace(b"/WinAnsiEncoding", b"<</BaseEncoding/WinAnsiEncoding/Differences[65/S]>>")
FORMS = "/XObject<</X1 6 0 R/X2 7 0 R>>"


def shown(operands, after=""):
    return f"BT /F1 12 Tf 14 TL 72 600 Td {operands} ET\n{after}"


ODD = {
    # Comments. What follows the sign does not count, up to the end of the line.
    "mode": (shown("3 % 0 Tr\nTr (LEAK) Tj"),),
    "colour": ("1 % 0\ng " + LEAK,),
    "colour space": ("/DeviceGray % /DeviceRGB\ncs 1 % 0\nsc " + LEAK,),
    "state": ("/G1 % /G2\ngs " + LEAK, STATES),
    "clip": ("q 0 0 1 1 % 0 0 612 792\nre W n " + LEAK + "Q",),
    "matrix": ("q 1 0 0 1 2000 2000 % 1 0 0 1 0 0\ncm " + LEAK + "Q",),
    "size": ("BT /F1 .1 % 12\nTf 72 600 Td (LEAK) Tj ET",),
    "place": ("BT /F1 12 Tf 2000 2000 % 72 600\nTd (LEAK) Tj ET",),
    "form": ("/X2 % /X1\nDo", FORMS, "", {6: _form(LEAK), 7: _form(_t(72, 500, "SEEN_form"))}),
    "line that CR ends": (shown("3 % 0 Tr\rTr (LEAK) Tj"),),
    "sign that is part of a string": (
        shown("(SEEN_90% of all) Tj") + "% (LEAK) Tj\n" + _t(72, 500, "SEEN_last"),
    ),
    "last line": ("BT /F1 12 Tf 72 600 Td % (LEAK) Tj ET",),
    "comment with a bracket": ("% (\n" + _t(72, 600, "SEEN_word") + "% )\n",),
    # Too many operands. A viewer takes the last ones.
    "strings": (shown("(LEAK) (SEEN_word) Tj"),),
    "hex string": (shown("<4C45414B> (SEEN_word) Tj"),),
    "nine strings": (shown("(LEAK) " * 8 + "(SEEN_word) Tj"),),
    "arrays": (shown("[(LEAK)] [(SEEN_word)] TJ"),),
    "string before an array": (shown("(LEAK) [(SEEN_word)] TJ"),),
    "next line": (shown("(LEAK) (SEEN_word) '"),),
    "next line with spacing": (shown('0 0 (LEAK) (SEEN_word) "'),),
    "places": (shown("2000 2000 0 0 Td (SEEN_word) Tj"),),
    "matrices": (shown("1 0 0 1 2000 2000 1 0 0 1 72 600 Tm (SEEN_word) Tj"),),
}


@pytest.mark.parametrize("name", ODD)
def test_what_a_viewer_skips_is_not_read(tmp_path, name):
    content, *others = ODD[name]
    path = _page(tmp_path / "page.pdf", BODY + content, *others)
    _assert_no_leak(path, [word.decode() for word in re.findall(rb"SEEN_\w+", path.read_bytes())])


@pytest.mark.parametrize("end", ["\n", "\r"])
def test_a_comment_within_an_array_is_not_read(tmp_path, end):
    line = f"[(SEEN_be) -20 % (LEAK) 9000{end} (fore)] TJ"
    path = _page(tmp_path / "page.pdf", BODY + shown(line))
    _assert_no_leak(path, ["SEEN_before"])
    assert "hidden_content" not in doctwill.load(path).metadata


@pytest.mark.parametrize(
    "size, content, text",
    [
        (".2", "/G1 gs BT 72 600 Td (LEAK) Tj ET", ""),
        ("12", "BT /F1 .2 Tf /G1 gs 72 600 Td (SEEN_word) Tj ET", "SEEN_word"),
        # The letters of the other font: what is A in the first is S in it.
        ("12", "BT /F1 12 Tf /G1 gs 72 600 Td (AEEN_word) Tj ET", "SEEN_word"),
        (
            "12",
            "q /G1 gs BT 72 600 Td (AEEN_word) Tj ET Q BT 72 560 Td (SEEN_word) Tj ET",
            "SEEN_word\n\nSEEN_word",
        ),
    ],
)
def test_a_graphics_state_can_set_the_font(tmp_path, size, content, text):
    more = {6: OTHER} if "AEEN" in content else {6: FONT}
    states = f"/ExtGState<</G1<</Font[6 0 R {size}]>>>>"
    first = BODY + ("/F1 12 Tf " if "Q BT" in content else "")
    path = _page(tmp_path / "page.pdf", first + content, states, "", more)
    _assert_no_leak(path, ["SEEN_first"])
    assert doctwill.load(path).content.split("\n\n", 1)[1:] == [text][: len(text)]
