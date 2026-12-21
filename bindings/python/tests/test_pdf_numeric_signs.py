"""A separately painted separator between digits is part of a number."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode, write


def separated(tmp_path, pieces, *, tagged=True, descend=True, gap=0, positions=None):
    """Each piece is a marked item of its own, or the line is one (tagged="line"), or nothing is marked."""
    chars = sorted(set("".join(pieces)))
    cmap = [b"%d beginbfchar" % len(chars)]
    for i, char in enumerate(chars, 65):
        cmap.append(b"<%02x><%04x>" % (i, ord(char)))
    cmap.append(b"endbfchar")
    font = b"<</Type/Font/Subtype/TrueType/BaseFont/Rose/FirstChar 65/LastChar %d/Widths[" % (64 + len(chars))
    font += b"600 " * len(chars) + b"]/ToUnicode 8 0 R>>"
    x = 350 if descend else 20
    draws = []
    for n, word in enumerate(pieces):
        if descend:
            x -= 6 * len(word)
        codes = bytes(chars.index(c) + 65 for c in word).hex().encode()
        shown = b"BT /F 10 Tf %d 130 Td <%s> Tj ET" % (x, codes)
        if positions is not None:
            font_name, origin = positions[n]
            shown = b"BT /%s 10 Tf %d 130 Td <%s> Tj ET" % (font_name, origin, codes)
        if tagged is True:
            shown = b"/Span<</MCID %d>>BDC " % n + shown + b" EMC"
        draws.append(shown)
        x += -gap if descend else 6 * len(word) + gap
    if tagged == "line":
        draws = [b"/Span<</MCID 0>>BDC", *draws, b"EMC"]
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R"
        + (b"/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>" if tagged else b"")
        + b">>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 300]/Contents 4 0 R/Resources<</Font<</F 5 0 R/G 9 0 R>>>>/StructParents 0>>",
        4: stream(b"\n".join(draws)),
        5: font,
        6: b"<</Type/StructTreeRoot/K 7 0 R>>",
        7: b"<</Type/StructElem/S/P/P 6 0 R/Pg 3 0 R/K["
        + b" ".join(str(i).encode() for i in range(1 if tagged == "line" else len(pieces)))
        + b"]>>",
        8: stream(to_unicode(b"\n".join(cmap))),
        9: font.replace(b"/Rose", b"/Iris"),
    }
    return doctwill.load(write(tmp_path / "fields.pdf", objects)).content


@pytest.mark.parametrize("descend", [True, False])
@pytest.mark.parametrize("sign", ["-", "/"])
def test_separator_occupies_the_gap_between_tagged_digit_groups(tmp_path, sign, descend):
    fields = ["2042", sign, "07", sign, "29"]
    pieces = ["שלום ", *fields, " אביב"] if descend else ["Day ", *fields, " Note"]
    assert "".join(fields) in separated(tmp_path, pieces, descend=descend)


def test_a_dash_between_columns_does_not_make_a_date(tmp_path):
    assert "72-39" not in separated(tmp_path, ["72", "-", "39"], gap=24)


@pytest.mark.parametrize("value", ["2034-05-21", "٢٠٣٤-٠٥-٢١", "۲۰۳۴-۰۵-۲۱"])
def test_descending_untagged_fields_keep_the_order_of_shows(tmp_path, value):
    year, month, day = value.split("-")
    pieces = ["تقرير ", year, "-", month, "-", day, " سنوي"]
    assert value in separated(tmp_path, pieces, tagged=False)


@pytest.mark.parametrize("offset", [0, 4])
def test_separators_in_a_second_font_must_fill_the_blanks(tmp_path, offset):
    pieces = ["אב ", "41", " ", "872", " ", "39", ",", " ", "."]
    positions = [(b"F", x) for x in (20, 38, 50, 56, 74, 80)]
    positions.extend((b"G", x + offset) for x in (50, 56, 74))
    content = separated(tmp_path, pieces, tagged=False, positions=positions)
    assert ("41,872.39" in content) == (offset == 0)


def test_a_colon_from_a_second_font_keeps_the_time(tmp_path):
    pieces = ["אב ", "18", " ", "25", ":"]
    positions = [(b"F", 20), (b"F", 38), (b"F", 50), (b"F", 56), (b"G", 50)]
    assert "18:25" in separated(tmp_path, pieces, tagged=False, positions=positions)


def test_decimal_point_in_separate_font_stays_between_short_digits(tmp_path):
    """A decimal point drawn in a math font (e.g. CMMI10) touching digits on both sides
    must not be dropped as isolated punctuation, even on short 2-digit tick labels."""
    pieces = ["0", ".", "8"]
    positions = [(b"F", 20), (b"G", 26), (b"F", 32)]
    assert "0.8" in separated(tmp_path, pieces, tagged=False, positions=positions)


def test_monospace_operator_span_is_not_dropped(tmp_path):
    """A syntax-highlighted standalone operator span such as '*' inside a monospace code line
    must survive even when drawn in its own marked-content run."""
    content = (
        b"/P<</MCID 0>>BDC BT /F 11 Tf 72 700 Td (Introductory prose line.) Tj ET EMC\n"
        b"/Span<</MCID 1>>BDC BT /M 10 Tf 72 660 Td (return rpm ) Tj ET EMC\n"
        b"/Span<</MCID 2>>BDC BT /M 10 Tf 138 660 Td (*) Tj ET EMC\n"
        b"/Span<</MCID 3>>BDC BT /M 10 Tf 144 660 Td ( 0.42) Tj ET EMC\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 7 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R/M 6 0 R>>>>/StructParents 0>>"
        ),
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Courier/Encoding/WinAnsiEncoding>>",
        7: b"<</Type/StructTreeRoot/K 8 0 R>>",
        8: b"<</Type/StructElem/S/Document/P 7 0 R/K[9 0 R 10 0 R]>>",
        9: b"<</Type/StructElem/S/P/P 8 0 R/Pg 3 0 R/K 0>>",
        10: b"<</Type/StructElem/S/P/P 8 0 R/Pg 3 0 R/K[1 2 3]>>",
    }
    doc = doctwill.load(write(tmp_path / "code.pdf", objects))
    assert "return rpm * 0.42" in doc.content, doc.content


def test_decimal_point_in_italic_math_font_stays_plain_between_digits(tmp_path):
    """TeX/math PDFs frequently draw the decimal point '.' in an italic math font
    (e.g. TMMath-Italic / CMMI) between upright roman digits. It must emit '0.193'
    and '1.045', never '0*.* 193' or '1*.* 045'."""
    content = (
        b"BT /F 10 Tf 72 700 Td (Measured values: ) Tj ET\n"
        b"BT /F 10 Tf 160 700 Td (0) Tj ET\n"
        b"BT /MI 10 Tf 165.5 700 Td (.) Tj ET\n"
        b"BT /F 10 Tf 168.3 700 Td (193 and 1) Tj ET\n"
        b"BT /MI 10 Tf 207.8 700 Td (.) Tj ET\n"
        b"BT /F 10 Tf 210.3 700 Td (045) Tj ET\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R/MI 6 0 R>>>>>>"
        ),
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Times-Roman/Encoding/WinAnsiEncoding>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Times-Italic/Encoding/WinAnsiEncoding>>",
    }
    doc = doctwill.load(write(tmp_path / "math_decimal.pdf", objects))
    assert "0.193" in doc.content, doc.content
    assert "1.045" in doc.content, doc.content
    assert "*.*" not in doc.content, doc.content
