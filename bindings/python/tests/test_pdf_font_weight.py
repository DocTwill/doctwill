"""A font is bold when its name says so, or else the weight or the flag of its descriptor, or the font program.
The stem width of the descriptor is no proof, as Ghostscript and others only guess it."""

import re
from struct import pack

import doctwill
import pytest


def stream(data, entries=b""):
    return b"<<%s/Length %d>>\nstream\n%s\nendstream" % (entries, len(data), data)


def sfnt(weight):
    """An sfnt that holds nothing but its weight, and the bold mark of 'head' that converters set at random."""
    head = bytearray(54)
    head[44:46] = pack(">H", 1)
    tables = {b"OS/2": pack(">HhHH", 4, 500, weight, 5) + bytes(88), b"head": bytes(head)}
    directory, payload = pack(">IHHHH", 65536, len(tables), 32, 1, 0), b""
    for tag, data in tables.items():
        directory += pack(">4sIII", tag, 0, 12 + 16 * len(tables) + len(payload), len(data))
        payload += data + bytes(-len(data) % 4)
    return directory + payload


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
        stream(data),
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
    (mark,) = re.findall(r"(\**)set in the other font", text)
    return mark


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
    ],
)
def test_a_bold_font_is_bold(tmp_path, name, descriptor, program):
    assert line_in(tmp_path / "a.pdf", name, descriptor, program) in ("**", "***")
