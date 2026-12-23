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


def test_type3_monospace_code_preserves_touching_dots_and_parens(tmp_path):
    """Chrome/Skia emits syntax-highlighted monospace code as chunked Type3
    fonts sharing a `/FontDescriptor /FontName /FiraCode-Regular` (no
    `/BaseFont`), placing `.` and `(` in separate font spans at zero gap.
    Resolving `/FontDescriptor /FontName` for Type3, recognizing `FiraCode`,
    and guarding touching `.`/`:` in `punct_boundary` keeps `bufio.NewReader(rs)`
    intact without dropping punctuation or injecting a space after `.`."""
    fd = b"<</Type/FontDescriptor/FontName/FiraCode-Regular/Flags 4/CapHeight 750/StemV 188>>"
    tu8 = stream(
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap "
        b"/CMapName /Adobe-Identity-UCS def /CMapType 2 def\n"
        b"1 begincodespacerange <00><FF> endcodespacerange\n"
        b"13 beginbfchar "
        b"<01><0062><02><0075><03><0066><04><0069><05><006F>"
        b"<06><004E><07><0065><08><0077><09><0052><0A><0061>"
        b"<0B><0064><0C><0072><0D><0073> endbfchar\n"
        b"endcmap CMapName currentdict /CMap defineresource pop end end"
    )
    tu5 = stream(
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap "
        b"/CMapName /Adobe-Identity-UCS def /CMapType 2 def\n"
        b"1 begincodespacerange <00><FF> endcodespacerange\n"
        b"4 beginbfchar <01><002E><02><0028><03><0029><04><002C> endbfchar\n"
        b"endcmap CMapName currentdict /CMap defineresource pop end end"
    )
    gproc = stream(b"600 0 d0 50 0 400 700 re f")
    f8 = (
        b"<</Type/Font/Subtype/Type3/FontMatrix[.001 0 0 .001 0 0]/FirstChar 0/LastChar 13"
        b"/FontBBox[0 -200 600 800]/ToUnicode 8 0 R/FontDescriptor 7 0 R"
        b"/Widths[600 600 600 600 600 600 600 600 600 600 600 600 600 600]"
        b"/CharProcs<</g0 10 0 R>>/Encoding<</Type/Encoding/Differences[0%s]>>>>" % (b"/g0" * 14)
    )
    f5 = (
        b"<</Type/Font/Subtype/Type3/FontMatrix[.001 0 0 .001 0 0]/FirstChar 0/LastChar 4"
        b"/FontBBox[0 -200 600 800]/ToUnicode 9 0 R/FontDescriptor 7 0 R"
        b"/Widths[600 600 600 600 600]"
        b"/CharProcs<</g0 10 0 R>>/Encoding<</Type/Encoding/Differences[0%s]>>>>" % (b"/g0" * 5)
    )
    # 10pt * 0.600 = 6.0pt per glyph (zero gap across font switches).
    content = (
        b"BT /F8 10 Tf 72 700 Td <0102030405> Tj "
        b"/F5 10 Tf 30 0 Td <01> Tj "
        b"/F8 10 Tf 6 0 Td <06070809070A0B070C> Tj "
        b"/F5 10 Tf 54 0 Td <02> Tj "
        b"/F8 10 Tf 6 0 Td <0C0D> Tj "
        b"/F5 10 Tf 12 0 Td <0304> Tj ET\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F8 5 0 R/F5 6 0 R>>>>>>"
        ),
        4: stream(content),
        5: f8,
        6: f5,
        7: fd,
        8: tu8,
        9: tu5,
        10: gproc,
    }
    out = doctwill.load(write(tmp_path / "type3_firacode.pdf", objects)).content
    assert "bufio.NewReader(rs)," in out, out
    assert "bufio. NewReader" not in out, out


def test_nimbus_mono_code_keeps_pointers_and_standalone_closing_braces(tmp_path):
    """URW Ghostscript / LaTeX `NimbusMonL-Regu` (Type1 Courier clone, often
    emitted with `/Flags 4` and no FixedPitch bit) must be recognized as
    monospace, and standalone closing delimiters (`}`) on their own line inside
    a monospace code block must not be dropped as noise punctuation."""
    widths = b" ".join(b"600" for _ in range(32, 127))
    fd = (
        b"<</Type/FontDescriptor/FontName/GAXYKE+NimbusMonL-Regu/Flags 4"
        b"/FontBBox[-12 -237 650 811]/ItalicAngle 0/Ascent 625/Descent -147"
        b"/CapHeight 557/StemV 41>>"
    )
    font = (
        b"<</Type/Font/Subtype/Type1/BaseFont/GAXYKE+NimbusMonL-Regu"
        b"/Encoding/WinAnsiEncoding/FirstChar 32/LastChar 126"
        b"/Widths[" + widths + b"]/FontDescriptor 6 0 R>>"
    )
    content = (
        b"BT /F1 8 Tf 72 701 Td "
        b"(type Car struct {) Tj "
        b"9.6 -13.1 Td (*) Tj 4.8 1.4 Td (DefaultPart) Tj "
        b"-14.4 -11.7 Td (}) Tj "
        b"0 -23.5 Td (func NewCar\\(\\)) Tj "
        b"67.2 -1.4 Td (*) Tj 4.8 1.4 Td (Car {) Tj "
        b"-62.4 -11.7 Td (return &Car{}) Tj "
        b"-9.6 -11.7 Td (}) Tj ET\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F1 5 0 R>>>>>>"
        ),
        4: stream(content),
        5: font,
        6: fd,
    }
    out = doctwill.load(write(tmp_path / "nimbus_mono_code.pdf", objects)).content
    assert "*DefaultPart" in out, out
    assert "func NewCar() *Car {" in out, out
    assert out.count("}") >= 3, out  # &Car{} plus both standalone closing braces


def test_touching_inline_punctuation_survives_font_and_size_switches(tmp_path):
    """A 1-character punctuation span (`.`, `,`, `-`, `(`, `)`, `'`) painted in
    a different font or size (e.g. small-caps TOC `SOCIO` + `-` + `ECONOMIQUE`
    or body `.`/`,`/`-` right after an inline code span) that physically touches
    an adjacent alphanumeric word on the same baseline must not be dropped as
    decorative noise."""
    content = (
        # Upright prose with inline font-switch touching `.` and `,`
        b"BT /F2 10 Tf 72 720 Td (Part) Tj "
        b"/F1 10 Tf 24 0 Td (.) Tj "
        b"/F2 10 Tf 8 0 Td (Car) Tj "
        b"/F1 10 Tf 18 0 Td (,) Tj "
        b"8 0 Td (then done.) Tj ET\n"
        # Small-caps hyphenated compound and parenthesized word (10pt punct touching 8pt caps)
        b"BT /F1 10 Tf 72 690 Td (I) Tj "
        b"/F1 8 Tf 2.78 0 Td (MPACTS SOCIO) Tj "
        b"/F1 10 Tf 60.5 0 Td (-) Tj "
        b"/F1 8 Tf 3.33 0 Td (ECONOMIQUE ) Tj "
        b"/F1 10 Tf 56.5 0 Td (\\() Tj "
        b"/F1 8 Tf 3.33 0 Td (VISUELS) Tj "
        b"/F1 10 Tf 33.4 0 Td (\\)) Tj ET\n"
        # VIS-A-VIS with two touching 10pt hyphens around 8pt 'A'
        b"BT /F1 8 Tf 72 665 Td (PROJET VIS) Tj "
        b"/F1 10 Tf 44.5 0 Td (-) Tj "
        b"/F1 8 Tf 3.33 0 Td (A) Tj "
        b"/F1 10 Tf 5.34 0 Td (-) Tj "
        b"/F1 8 Tf 3.33 0 Td (VIS DU SITE) Tj ET\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>"
        ),
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Courier/Encoding/WinAnsiEncoding>>",
    }
    out = doctwill.load(write(tmp_path / "touching_punct.pdf", objects)).content
    assert "Part. Car, then done." in out, out
    assert "IMPACTS SOCIO-ECONOMIQUE (VISUELS)" in out, out
    assert "PROJET VIS-A-VIS DU SITE" in out, out
