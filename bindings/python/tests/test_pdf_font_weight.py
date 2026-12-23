"""A font is bold when its name says so, or else the weight or the flag of its descriptor, or the font program.
The stem width of the descriptor is no proof, as Ghostscript and others only guess it. Where nothing states the
weight, the strokes of the letters show it."""

import re
import time
from struct import pack

import doctwill
import pytest
from test_pdf_cff_ascii import index
from test_pdf_cff_ascii import number as operand


def stream(data, entries=b""):
    return b"<<%s/Length %d>>\nstream\n%s\nendstream" % (entries, len(data), data)


def bar(stroke):
    """A simple glyph, an upright bar of that width."""
    glyph = pack(">5h", 1, 100, 0, 100 + stroke, 700) + pack(">HH", 3, 0) + bytes([1] * 4)
    return glyph + pack(">4h", 100, 0, stroke, 0) + pack(">4h", 0, 700, 0, -700)


def sfnt(weight=None, stroke=None, glyphs=8, mark=1, last=()):
    """An sfnt with a weight, and with the bold mark of 'head' that converters set at random. If a `stroke` is
    given, each glyph is an upright bar of that width, in thousandths of the em. The tables of `last` come behind
    all others."""
    head = bytearray(54)
    head[18:20] = pack(">H", 1000)
    head[44:46] = pack(">H", mark)
    tables = {b"head": bytes(head)}
    if weight:
        tables[b"OS/2"] = pack(">HhHH", 4, 500, weight, 5) + bytes(88)
    if stroke:
        size = len(bar(stroke)) // 2
        tables[b"glyf"] = bar(stroke) * glyphs
        tables[b"loca"] = pack(">H", 0) + b"".join(pack(">H", n * size) for n in range(glyphs + 1))
        tables[b"maxp"] = pack(">IH", 65536, glyphs + 1) + bytes(26)
        tables[b"hhea"] = pack(">I", 65536) + bytes(30) + pack(">H", 1)
        places = bytes(1 + code % glyphs for code in range(256))
        tables[b"cmap"] = pack(">4HI", 0, 1, 1, 0, 12) + pack(">3H", 0, 262, 0) + places
    count = len(tables) + len(last)
    directory, payload = pack(">IHHHH", 65536, count, 32, 1, 0), b""
    for tag, data in [*sorted(tables.items()), *last]:
        directory += pack(">4sIII", tag, 0, 12 + 16 * count + len(payload), len(data))
        payload += data + bytes(-len(data) % 4)
    return directory + payload


def cff(stroke, glyphs=95, subroutines=()):
    """A bare CFF program whose glyphs are upright bars. It states no weight."""
    wide, high = (b"\x1c" + pack(">h", n) for n in (stroke, 700))
    glyph = b"\xef\x8b\x15" + wide + b"\x06" + high + b"\x07" + b"\x1c" + pack(">h", -stroke) + b"\x06\x0e"
    return cff_of([b"\x0e"] + [(b"\x20\x1d" if subroutines else b"") + glyph] * glyphs, subroutines)


def cff_of(drawn, subroutines=()):
    def top(at):
        return index([operand(at) + b"\x11"])

    start = b"\x01\x00\x04\x02" + index([b"Made"])
    rest = index([]) + index(subroutines)
    return start + top(len(start) + len(top(0)) + len(rest)) + rest + index(drawn)


def type1(weight):
    return (
        b"%%!PS-AdobeFont-1.0: Own\n/FontInfo 9 dict dup begin\n/Weight (%s) readonly def\nend\ncurrentfile eexec"
        % weight
    )


def line_in(path, name, descriptor, program=None):
    """How the middle one of three lines comes out, which stands in the font under test."""
    kind, data = program or (b"", b"")
    font = b"/Type/Font/FirstChar 32/LastChar 126/Widths[%s]/Encoding/WinAnsiEncoding" % (b"500 " * 95)
    sub = b"TrueType" if kind in (b"", b"FontFile2") else b"Type1"
    form = b"/Subtype/Type1C" if kind == b"FontFile3" else b""
    text = b"".join(
        b"BT /%s 12 Tf 72 %d Td (%s) Tj ET\n" % (f, 700 - 14 * i, words)
        for i, (f, words) in enumerate(
            [
                (b"F1", b"The first line of the page is"),
                (b"F2", b"set in the other font"),
                (b"F1", b"and then it goes on."),
            ]
        )
    )
    objects = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>",
        stream(text),
        b"<<%s/Subtype/TrueType/BaseFont/Georgia>>" % font,
        b"<<%s/Subtype/%s/BaseFont/%s/FontDescriptor 7 0 R>>" % (font, sub, name),
        b"<</Type/FontDescriptor/FontName/%s/ItalicAngle 0/Ascent 750/Descent -250%s%s>>"
        % (name, descriptor, b"/%s 8 0 R" % kind if kind else b""),
        stream(data, form),
    ]
    out, offsets = b"%PDF-1.7\n", []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    table = b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    size, start = len(objects) + 1, len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n%strailer\n<</Root 1 0 R/Size %d>>\n" % (size, table, size)
    path.write_bytes(out + b"startxref\n%d\n%%%%EOF\n" % start)
    text = doctwill.load(path).content
    marks = re.findall(r"(\**)set in the other font", text)
    return marks[0] if marks else None


@pytest.mark.parametrize(
    ("name", "descriptor", "program"),
    [
        # What Ghostscript writes for a regular Times and a regular Tahoma.
        (b"VAJEHE+Times-Roman", b"/Flags 4/StemV 129", None),
        (b"YDVZPB+Tahoma", b"/Flags 4/StemV 131", None),
        (b"ABCDEF+TT297t00", b"/Flags 4/StemV 250", None),
        # The program knows better than the stem width, and than its own bold mark.
        (b"ABCDEF+TT297t00", b"/Flags 4/StemV 250", (b"FontFile2", sfnt(400))),
        (b"ABCDEF+CMR10", b"/Flags 4/StemV 151", (b"FontFile", type1(b"Medium"))),
        # Bit 20 has no meaning. Names that only look like a word for bold.
        (b"ABCDEF+Garamond", b"/Flags 524292/StemV 80", None),
        (b"ABCDEF+Academico-Regular", b"/Flags 4/StemV 80", None),
        (b"ABCDEF+NotoSansCJKjp-DemiLight", b"/Flags 4/StemV 80", None),
        (b"ABCDEF+HiraKakuProN-W3", b"/Flags 4/StemV 80", None),
        (b"ABCDEF+Gotham-Medium", b"/Flags 4/StemV 80", None),
        (b"ABCDEF+MetaPro-Medi", b"/Flags 4/StemV 112/FontWeight 500", None),
        (b"ABCDEF+CMBR10", b"/Flags 4/StemV 80", None),
        (b"ABCDEF+OCR-B", b"/Flags 4/StemV 80", None),
        (b"ABCDEF+MuseoSans-500", b"/Flags 4/StemV 80", None),
        (b"ABCDEF+TimesNewRomanPSMT-SC700", b"/Flags 4/StemV 80", None),
        # The strokes of regular letters, where nothing else speaks.
        (b"ABCDEF+TT15o00", b"/Flags 4/StemV 270", (b"FontFile3", cff(87))),
        (b"ABCDEF+TT256t00", b"/Flags 4/StemV 137", (b"FontFile2", sfnt(400, 92))),
        (b"ABCDEF+TT2B1t00", b"/Flags 4/StemV 137", (b"FontFile2", sfnt(None, 107))),
        # A heavy face that its writer calls regular, signs, and too few glyphs.
        (b"ABCDEF+Impact", b"/Flags 4/StemV 80", (b"FontFile2", sfnt(400, 200, mark=0))),
        (b"ABCDEF+Impact", b"/Flags 4/StemV 80/FontWeight 400", (b"FontFile2", sfnt(None, 200))),
        (b"ABCDEF+FontAwesome-Regular", b"/Flags 4/StemV 80", (b"FontFile2", sfnt(None, 200))),
        (b"ABCDEF+TT31t00", b"/Flags 4/StemV 80", (b"FontFile2", sfnt(None, 200, glyphs=3))),
    ],
)
def test_a_regular_font_is_not_bold(tmp_path, name, descriptor, program):
    assert line_in(tmp_path / "a.pdf", name, descriptor, program) == ""


@pytest.mark.parametrize(
    ("name", "descriptor", "program"),
    [
        (b"ABCDEF+Garamond", b"/Flags 4/StemV 80/FontWeight 700", None),
        (b"ABCDEF+Garamond", b"/Flags 262148/StemV 80", None),  # ForceBold, bit 19
        (b"ABCDEF+Garamond-Bold", b"/Flags 4/StemV 0", None),
        (b"ABCDEF+ArialRoundedMTBold", b"/Flags 4/StemV 48/FontWeight 400", None),
        (b"ABCDEF+HelveticaNeueLTStd-BdCn", b"/Flags 4/StemV 0", None),
        (b"ABCDEF+HiraKakuProN-W6", b"/Flags 4/StemV 0", None),
        (b"ABCDEF+MuseoSans-700", b"/Flags 4/StemV 0/FontWeight 400", None),
        (b"ABCDEF+CaeciliaLTStd-B", b"/Flags 4/StemV 0", None),
        (b"ABCDEF+SFBX1200", b"/Flags 4/StemV 0", None),
        (b"ABCDEF+AvantGarde-Demi", b"/Flags 4/StemV 0", None),
        (b"ABCDEF+NimbusRomNo9L-Medi", b"/Flags 4/StemV 0", None),
        (b"ABCDEF+NimbusRomNo9L-MediItal", b"/Flags 4/StemV 0", None),
        (b"ABCDEF+CMBX12", b"/Flags 4/StemV 0", None),
        (b"ABCDEF+TT297t00", b"/Flags 4/StemV 0", (b"FontFile2", sfnt(700))),
        (b"ABCDEF+SFXC1000", b"/Flags 4/StemV 0", (b"FontFile", type1(b"Bold"))),
        # The strokes of bold letters, where nothing else speaks. Ghostscript gives
        # every program without a weight the number 400.
        (b"ABCDEF+TT16o00", b"/Flags 4/StemV 0", (b"FontFile3", cff(141))),
        (b"ABCDEF+TTFF5921B8t00", b"/Flags 4/StemV 0", (b"FontFile2", sfnt(400, 139))),
        (b"ABCDEF+TT2B0t00", b"/Flags 4/StemV 0", (b"FontFile2", sfnt(None, 113, mark=0))),
    ],
)
def test_a_bold_font_is_bold(tmp_path, name, descriptor, program):
    assert line_in(tmp_path / "a.pdf", name, descriptor, program) in ("**", "***")


def calls():
    """Ten subroutines, each of which calls the next one 200 times."""
    return cff(141, subroutines=[bytes([33 + n, 29]) * 200 + b"\x0b" for n in range(9)] + [b"\x0b"])


def accents():
    """Letters that are made of the next one twice, as an accented letter is of two others. The last one is long."""
    twice = [bytes([139, 139, 171 + n, 171 + n, 14]) for n in range(1, 11)]
    return cff_of([b"\x0e", *twice, b"\x8b\x8b\x15" + b"\x8c\x06\x8a\x07" * 300_000 + b"\x0e"])


def parts():
    """Glyphs that are made of the next one twice, in a table that hides behind one with simple glyphs."""
    twice = [pack(">5h", -1, 0, 0, 100, 700) + pack(">6H", 0x22, n, 0, 2, n, 0) for n in range(2, 32)]
    made = b"".join(glyph.ljust(len(bar(92)), b"\0") for glyph in twice)
    return sfnt(400, 92, glyphs=31, last=[(b"glyf", made + bar(92))])


def shared():
    """65,000 fonts in one program that all name the same large Private DICT."""
    fonts, size = 65_000, 200_000

    def top(at):
        return index([operand(at) + b"\x0c\x24"])

    def named(start):
        return index([operand(size) + operand(start) + b"\x12"] * fonts)

    start = b"\x01\x00\x04\x02" + index([b"Made"])
    at = len(start) + len(top(0)) + 2 * len(index([]))
    return start + top(at) + index([]) * 2 + named(at + len(named(0))) + b"\x8b" * size


@pytest.mark.parametrize(
    ("kind", "program"),
    [(b"FontFile3", calls), (b"FontFile3", accents), (b"FontFile2", parts), (b"FontFile3", shared)],
)
def test_a_font_that_refers_to_itself_without_end_does_not_stop_the_reader(tmp_path, kind, program):
    program = (kind, program())
    start = time.monotonic()
    # Its glyphs draw nothing in the end, so the line may be left out.
    assert not line_in(tmp_path / "a.pdf", b"ABCDEF+TT16o00", b"/Flags 4/StemV 0", program)
    assert time.monotonic() - start < 5
