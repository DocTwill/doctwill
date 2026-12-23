"""What a viewer skips in a content stream is not read: a comment among operands, all but the last of too many of them, words
that it does not know with what stands before them, and what a string, an array or a picture without an end takes with it."""

import re
import time
import zlib

import doctwill
import pytest
from test_pdf_hidden_text import FONT, _assert_no_leak, _form, _page, _stream, _t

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
    # Words that no viewer knows take the operands before them.
    "word": (shown("(LEAK) x! Tj"),),
    "sign": (shown("(LEAK) ; Tj"),),
    "bracket": (shown("(LEAK) } Tj"),),
    "sign before the operator": (shown("(LEAK) $Tj"),),
    "sign behind the operator": (shown("(LEAK) Tj@ (LEAK) Tj-"),),
    "value": (shown("(LEAK) null Tj"),),
    "clip and a sign": ("q 0 0 1 1 re 9 9 9 9 ! re W n " + LEAK + "Q",),
    "word in an array": (shown("[(SEEN_be) x! (fore)] TJ"),),
    # Digits that are none, in a string of them.
    "hex string with letters": (shown("<5345(LEAK)454E5F68> Tj"),),
    # Without its numbers an operator puts all at one point.
    "matrix without numbers": ("q cm " + LEAK + "Q",),
    "matrix and a word": ("q 1 0 0 1 0 0 x! cm " + LEAK + "Q",),
    "text matrix without numbers": (shown("Tm (LEAK) Tj"),),
    "width behind a dictionary without an end": (shown("<< 0 Tz (LEAK) Tj"),),
    "width behind an array without an end": (shown("[x! Tz (LEAK) Tj"),),
    "font without a size": ("BT /F1 Tf 72 600 Td (LEAK) Tj ET",),
    # What has no end takes all that follows.
    "string without an end": ("(x\\) " + LEAK,),
    "digits without an end": ("<41 " + LEAK,),
    "array without an end": ("[(x) 3 " + LEAK,),
    "string in a text": (shown("(SEEN_word) Tj (x\\) (LEAK) Tj"),),
    # A dictionary ends at a word in the place of a name.
    "font in a dictionary": ("BT <</A /F1 12 Tf 72 600 Td (LEAK) Tj ET",),
    "text in a dictionary": (shown("/Span <</A (LEAK) Tj (SEEN_word) Tj"),),
    # An array in a text ends at the first thing that is no string and no number.
    "text in an array": (shown("[(LEAK) Tj (SEEN_word) Tj"),),
    # A shading that the page does not have paints no letters.
    "shading": ("q " + shown("7 Tr (LEAK) Tj", "/Sh1 sh Q"),),
    # A mode that does not exist changes nothing, and a gray without a number is black.
    "no such mode": (shown("11 Tr (SEEN_word) Tj"),),
    "colour without a number": (shown("1 g g (SEEN_word) Tj"),),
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


WITHIN = b"\nEI Q " + LEAK.encode() + b"q\n"
SIZE = len(WITHIN)


def runs(data):
    parts = [data[i : i + 128] for i in range(0, len(data), 128)]
    return b"".join(bytes([len(part) - 1]) + part for part in parts) + b"\x80"


# A gray picture of eight points by eight, behind its first two bytes.
JPEG = bytes.fromhex(
    "ffdb004300" + "ff" * 64 + "ffc0000b080008000801011100ffc4001400010000000000000000000000000000000"
    "0ffc40014100100000000000000000000000000000000ffda0008010100003f003fffd9"
)
PICTURES = {
    # The bytes of the picture as they are, in a packing or without one.
    "plain": (b"/W %d /H 1 /BPC 8 /CS /G" % SIZE, WITHIN),
    "stored": (b"/W %d /H 1 /BPC 8 /CS /G /F /Fl" % SIZE, zlib.compress(WITHIN, 0)),
    "first of two packings": (
        b"/W %d /H 1 /BPC 8 /CS /G /F [/Fl /RL]" % SIZE,
        zlib.compress(runs(WITHIN), 0),
    ),
    "runs": (b"/W %d /H 1 /BPC 8 /CS /G /F /RL" % SIZE, runs(WITHIN)),
    "letters": (b"/W 30 /H 1 /BPC 8 /CS /G /F /A85", WITHIN + b"~>"),
    "remark": (
        b"/W 8 /H 8 /BPC 8 /CS /G /F /DCT",
        b"\xff\xd8\xff\xfe" + (SIZE + 2).to_bytes(2, "big") + WITHIN + JPEG,
    ),
    # It ends behind its last point, whatever stands before.
    "longer": (b"/W %d /H 1 /BPC 8 /CS /G" % (SIZE + 4), WITHIN + b"xxxx"),
    "junk behind it": (b"/W %d /H 1 /BPC 8 /CS /G" % SIZE, WITHIN + b"x y"),
    "comment among the entries": (b"/W %d %% ID\n/H 1 /BPC 8 /CS /G" % SIZE, WITHIN),
}


@pytest.mark.parametrize("name", PICTURES)
def test_commands_in_the_data_of_a_picture_are_none(tmp_path, name):
    entries, data = PICTURES[name]
    picture = b"q 90 0 0 90 72 300 cm BI %s ID %s\nEI Q\n" % (entries, data)
    content = BODY.encode() + picture + _t(72, 200, "SEEN_last").encode()
    path = _page(tmp_path / "page.pdf", "", more={4: _stream(content)})
    _assert_no_leak(path, ["SEEN_first", "SEEN_last"])


@pytest.mark.parametrize(
    "picture, text",
    [
        # As many points as it says are not there: it takes all that follows.
        ("BI /W 900 /H 90 /BPC 8 /CS /G ID xx\nEI ", None),
        ("BI /W 9 /H 9 /BPC 8 /CS /G ID xx ", None),
        # A viewer that cannot unpack it looks for its end from the beginning.
        ("BI /W 9 /H 9 /F /Fl ID xx\nEI ", "SEEN_last"),
        # One viewer takes these two letters for the end within a word too.
        ("BI /W 1 /H 1 /BPC 8 /CS /G ID xWEIGHT ", "SEEN_last"),
        # No picture at all.
        ("BI /W 9 /H 9 x! ", "SEEN_last"),
    ],
)
def test_text_behind_a_picture_without_an_end(tmp_path, picture, text):
    last = _t(72, 200, text or "LEAK")
    path = _page(tmp_path / "page.pdf", BODY + picture + last)
    _assert_no_leak(path, ["SEEN_first", *filter(None, [text])])
    assert doctwill.load(path).metadata.get("hidden_content") == (None if text else {"text": 1})


def test_a_picture_that_is_none_has_no_text_layer(tmp_path):
    entries = "/W 90 /H 90 /BPC 8 /CS /G "
    layer = "q 90 0 0 90 72 560 cm BI %sID %s\nEI Q BT 3 Tr /F1 12 Tf 72 600 Td (%s) Tj ET"
    points = "x" * 8100
    path = _page(tmp_path / "page.pdf", BODY + layer % (entries, points, "SEEN_word"))
    _assert_no_leak(path, ["SEEN_first", "SEEN_word"])
    path = _page(tmp_path / "none.pdf", BODY + layer % (entries + "x! ", points, "LEAK"))
    _assert_no_leak(path, ["SEEN_first"])


@pytest.mark.parametrize("contents", ["[6 0 R 7 0 R]", "[6 0 R 8 0 R 7 0 R]"])
@pytest.mark.parametrize("end", ["% x", "(x"])
def test_the_end_of_a_stream_ends_no_comment_and_no_string(tmp_path, end, contents):
    more = {
        4: contents,
        6: _stream((BODY + end).encode()),
        7: _stream((_t(72, 600, "LEAK") + _t(72, 500, "SEEN_last") * (end == "% x")).encode()),
        8: _stream(b"1 w"),
    }
    path = _page(tmp_path / "page.pdf", "", more=more)
    _assert_no_leak(path, ["SEEN_first", *["SEEN_last"] * (end == "% x")])


@pytest.mark.parametrize("opening", ["(x", "<41 ", "[(x) ", "BT [(x) "])
def test_an_operand_without_an_end_is_told(tmp_path, opening):
    path = _page(tmp_path / "page.pdf", BODY + opening + _t(72, 600, "x"))
    doc = doctwill.load(path)
    assert doc.metadata["incomplete"]
    assert any("operand" in note for note in doc.warnings)


@pytest.mark.parametrize(
    "piece",
    [
        "% (x)\n1 w ",
        "(x) x! ",
        "1 null ",
        "} ",
        "<</A /B 7 ",
        "BT [(x) 3 q ET ",
        "BT [(x) x! (y)] TJ ET ",
        "BI /W 9 /H 9 ID xEIx ",
        "BI /W 9 /H 9 /F /Fl ID x\x01 EI ",
        "BI /W 9 /H 9 /BPC 8 /CS /G ID xEIx ",
        "BI /W 1 (x) ",
        "3 cm ",
        "/G1 gs ",
        "BT /F1 12 Tf 72 600 Td (x) (y) Tj ET ",
    ],
)
def test_odd_syntax_takes_no_longer_than_its_length(tmp_path, piece):
    def spent(count):
        path = _page(tmp_path / f"{count}.pdf", BODY + piece * count, "/ExtGState<</G1<</Font[5 0 R 12]>>>>")
        seconds = []
        for _ in range(3):
            start = time.process_time()
            assert "SEEN_first" in doctwill.load(path).content
            seconds.append(time.process_time() - start)
        return min(seconds)

    # Four times as many take about four times as long, and not sixteen times.
    assert spent(100_000) < 10 * spent(25_000) + 0.01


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
