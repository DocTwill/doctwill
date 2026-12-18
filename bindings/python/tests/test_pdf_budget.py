"""Bounds on page programs, including the cost of reusing a stream."""

import base64
import hashlib
import zlib

import doctwill
import pytest
from test_pdf_words import FONT, stream, text, write


def packed(data, extra=b""):
    return stream(zlib.compress(data), b"/Filter/FlateDecode" + extra)


def document(path, program, resources=b"", parts=None):
    def page(contents, names=b""):
        return (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents "
            + contents
            + b"/Resources<</Font<</F1 5 0 R>>"
            + names
            + b">>>>"
        )

    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>",
        3: page(program, resources),
        4: page(b"6 0 R"),
        5: FONT,
        6: packed(text(50, 600, b"Field notes from Narvik")),
    }
    return write(path, {**objects, **(parts or {})})


@pytest.mark.parametrize("indirect", [True, False])
def test_a_repeated_stream_costs_each_use(tmp_path, indirect):
    # A stream of only paths is expendable. The final text and the
    # following page must still be visible, with their original numbers.
    refs = b"[" + b"7 0 R " * 300 + b"8 0 R]"
    path = document(
        tmp_path / "repeat.pdf",
        b"9 0 R" if indirect else refs,
        parts={7: packed(b"0 0 m 1 1 l S\n" * 20000), 8: packed(text(20, 500, b"Original title")), 9: refs},
    )
    doc = doctwill.load(path)
    assert "Original title" in doc.content and "Narvik" in doc.content
    assert doc.metadata["page_routes"] == ["native", "native"]
    assert doc.metadata["incomplete"] and any("paths omitted" in w for w in doc.warnings)
    assert {b["source"]["page"] for b in doc.blocks} == {1, 2}


def check(path):
    doc = doctwill.load(path)
    assert doc.content.strip() == "Field notes from Narvik"
    assert doc.metadata["incomplete"]
    assert doc.metadata["unread_pages"] == [1]
    assert doc.metadata["page_routes"] == ["unread", "native"]
    assert doc.metadata["sha256"] == hashlib.sha256(path.read_bytes()).hexdigest()
    assert any("Page 1 not read" in w for w in doc.warnings)
    assert all(b["source"]["page"] == 2 for b in doc.blocks)
    (result,) = doctwill.ingest(path)
    assert result.status == "partial"
    assert "Narvik" in result.chunks[0]["text"]


def test_one_oversize_stream_cannot_reach_the_renderer(tmp_path):
    path = document(tmp_path / "long.pdf", b"7 0 R", parts={7: packed(b" " * (80 << 20))})
    check(path)


def test_a_form_is_charged_for_each_invocation_of_its_children(tmp_path):
    def form(body, names=b""):
        return packed(body, b"/Type/XObject/Subtype/Form/BBox[0 0 500 700]" + names)

    outer = b"/XObject<</outer 9 0 R>>"
    local = b"/Resources<</XObject<</child 10 0 R>>>>"
    parts = {
        7: packed(b"/outer"),
        8: packed(b" Do\n"),
        9: form(b"/child Do " * 4000, local),
        10: form(b"q Q"),
    }
    path = document(tmp_path / "forms.pdf", b"[" + b"7 0 R 8 0 R " * 100 + b"]", outer, parts)
    check(path)
    # A string or comment containing operator syntax does not draw anything.
    parts[7] = packed(text(60, 500, b"Sample /outer Do") + b"% /outer Do\n")
    ordinary = document(tmp_path / "literal.pdf", b"7 0 R", outer, parts)
    doc = doctwill.load(ordinary)
    assert "Sample /outer Do" in doc.content
    assert doc.metadata["page_routes"] == ["native", "native"]
    assert not doc.metadata.get("unread_pages")


def lzw(data):
    # Short literal runs with clear codes stay at nine bits per code.
    out = bytearray()
    bits = 0
    value = 0
    for start in range(0, len(data), 128):
        for n in [256, *data[start : start + 128]]:
            value = value << 9 | n
            bits += 9
            while bits >= 8:
                bits -= 8
                out.append(value >> bits)
                value &= (1 << bits) - 1
    return bytes(out) + ((value << 9 | 257) << (7 - bits)).to_bytes(2, "big")


@pytest.mark.parametrize("encoded", [False, True])
@pytest.mark.parametrize("nested", [False, True])
def test_lzw_page_and_form_survive_long_codes(tmp_path, encoded, nested):
    data = lzw(b"q Q\n" * 15000 + text(50, 500, b"Archive reference 2003"))
    if encoded:
        data = base64.a85encode(data) + b"~>"
    filters = b"[/ASCII85Decode /LZWDecode]" if encoded else b"/LZWDecode"
    entries = b"/Filter" + filters
    call = b"/XObject<</A 8 0 R>>"
    form = b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F1 5 0 R>>>>"
    parts = {7: stream(b"/A Do"), 8: stream(data, entries + form)} if nested else {7: stream(data, entries)}
    path = document(tmp_path / "old.pdf", b"7 0 R", call if nested else b"", parts)
    result = doctwill.load(path)
    assert "Archive reference 2003" in result.content and "Narvik" in result.content
    assert not result.metadata.get("incomplete")


def test_many_distinct_short_streams_can_print_one_page(tmp_path):
    ids = range(10, 5010)
    array = b"[" + b" ".join(b"%d 0 R" % n for n in ids) + b"]"
    parts = {n: stream(b"q Q") for n in ids}
    parts[5009] = stream(text(10, 300, b"Impression finale"))
    path = document(tmp_path / "print.pdf", array, parts=parts)
    assert "Impression finale" in doctwill.load(path).content


def test_repeating_a_small_cartographic_symbol_is_ordinary_work(tmp_path):
    marks = b"q 1 0 0 1 35 40 cm /Symbol Do Q\n" * 60000
    form = b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F1 5 0 R>>>>"
    parts = {7: packed(marks), 8: stream(text(20, 300, b"Lake"), form)}
    path = document(tmp_path / "map.pdf", b"7 0 R", b"/XObject<</Symbol 8 0 R>>", parts)
    doc = doctwill.load(path)
    assert "Lake" in doc.content and "Narvik" in doc.content
    assert not doc.metadata.get("incomplete")


def test_an_unknown_filter_leaves_the_page_available_for_ocr(tmp_path):
    path = document(tmp_path / "odd.pdf", b"7 0 R", parts={7: stream(b"?", b"/Filter/Unknown")})
    doc = doctwill.load(path)
    assert "Narvik" in doc.content
    assert any("OCR" in warning for warning in doc.warnings)
    assert not any("drawing budget" in warning for warning in doc.warnings)


def test_dense_text_is_read_with_its_font_and_source(tmp_path):
    body = b"".join(text(30 + (i % 10) * 48, 740 - i % 700, b"N%d" % i) for i in range(200000))
    path = document(tmp_path / "register.pdf", b"7 0 R", parts={7: packed(body)})
    doc = doctwill.load(path)
    assert "N0" in doc.content and "N199999" in doc.content and "Narvik" in doc.content
    assert doc.metadata["page_routes"] == ["native", "native"]
    assert any("without page layout" in w for w in doc.warnings)
    assert doc.blocks[0]["source"]["page"] == 1


def test_type_three_font_is_not_a_page_form(tmp_path):
    font = b"<</Type/Font/Subtype/Type3/Name/F1/FontBBox[0 0 500 700]/FontMatrix[.001 0 0 .001 0 0]/CharProcs<</A 8 0 R>>/Encoding<</Type/Encoding/Differences[65 /A]>>/FirstChar 65/LastChar 65/Widths[500]/Resources<<>>>>"
    parts = {5: font, 7: stream(text(50, 400, b"AAA")), 8: stream(b"500 0 d0 0 0 m 250 700 l 500 0 l S")}
    path = document(tmp_path / "letter.pdf", b"7 0 R", parts=parts)
    doc = doctwill.load(path)
    assert "AAA" in doc.content and not doc.metadata.get("incomplete")


def test_wrong_page_count_preserves_every_available_page(tmp_path):
    path = document(
        tmp_path / "miscount.pdf",
        b"7 0 R",
        parts={
            2: b"<</Type/Pages/Kids[3 0 R 4 0 R]/Count 3>>",
            7: stream(b"?", b"/Filter/Unknown"),
        },
    )
    doc = doctwill.load(path)
    assert "Narvik" in doc.content
    assert doc.metadata["unread_pages"] == [3]
    assert doc.metadata["page_routes"][1] == "native"


def test_keep_a_label_when_a_graphic_form_is_too_expensive(tmp_path):
    top = b"/XObject<</Draw 8 0 R/Label 9 0 R>>"
    form = b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]"
    names = b"/Resources<</XObject<</Draw 8 0 R>>>>"
    font = b"/Resources<</Font<</F1 5 0 R>>>>"
    parts = {
        7: stream(b"/Draw Do /Label Do"),
        8: stream(b"/Draw Do /Draw Do", form + names),
        9: stream(text(50, 500, b"Seaside"), form + font),
    }
    doc = doctwill.load(document(tmp_path / "mixed.pdf", b"7 0 R", top, parts))
    assert "Seaside" in doc.content and "Narvik" in doc.content
    assert any("forms omitted" in warning for warning in doc.warnings)


def test_a_large_drawing_can_keep_its_lines_and_labels(tmp_path):
    import random

    # Keep a sizeable stored representation, as in a plot with distinct
    # coordinates. A long page alone is not a reason to give up its words.
    rng = random.Random(87)
    lines = b"".join(
        b"%d %d m %d %d l S\n" % (rng.randrange(600), i % 750, i % 500, rng.randrange(750))
        for i in range(50000)
    )
    drawing = text(10, 760, b"Contours") + lines * 20 + text(10, 20, b"Scale")
    assert len(drawing) > 17 << 20
    doc = doctwill.load(document(tmp_path / "plot.pdf", b"7 0 R", parts={7: packed(drawing)}))
    assert "Contours" in doc.content and "Scale" in doc.content
    assert not doc.metadata.get("incomplete")


@pytest.mark.parametrize("depth", [10, 33, 66])
def test_empty_wrappers_cannot_hide_their_final_label(tmp_path, depth):
    form = b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]"
    parts = {7: packed(b"q /Head Do Q")}
    for i in range(8, 8 + depth - 1):
        parts[i] = stream(b"q /Next Do Q", form + b"/Resources<</XObject<</Next %d 0 R>>>>" % (i + 1))
    parts[7 + depth] = stream(
        text(50, 500, b"Cartographic legend"), form + b"/Resources<</Font<</F1 5 0 R>>>>"
    )
    path = document(tmp_path / "nested.pdf", b"7 0 R", b"/XObject<</Head 8 0 R>>", parts)
    doc = doctwill.load(path)
    assert "Cartographic legend" in doc.content and "Narvik" in doc.content
    assert not doc.metadata.get("incomplete")
    if depth > 10:
        # A transform or another clip is not a redundant wrapper.
        parts[8] = parts[8].replace(b"/Type/XObject", b"/Type/XObject/Matrix[1 0 0 1 10000 0]")
        changed = document(tmp_path / "different.pdf", b"7 0 R", b"/XObject<</Head 8 0 R>>", parts)
        assert "Cartographic legend" not in doctwill.load(changed).content


def test_running_print_with_a_text_object_per_glyph_keeps_layout(tmp_path):
    # Give each glyph its own text object but keep its ordinary baseline.
    body = b"".join(
        b"BT /F1 3 Tf %.3f %.3f Td (%c) Tj ET\n"
        % (30 + (i % 240) * 1.8, 730 - (i // 240) * 5, b"PRINT"[i % 5])
        for i in range(24000)
    )
    path = document(
        tmp_path / "print.pdf", b"7 0 R", parts={5: FONT.replace(b"Helvetica", b"Courier"), 7: packed(body)}
    )
    doc = doctwill.load(path)
    assert not any("without page layout" in w for w in doc.warnings)
    assert "PRINT" in doc.content
