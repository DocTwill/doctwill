"""Reading-order words over a scan and narrow pieces of an Arabic glyph."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import page
from test_pdf_rtl_line import read
from test_pdf_rtl_scan import ARABIC, HEBREW, PAPER
from test_pdf_vowel_signs import Face


def logical(tmp_path, lines, gap):
    chars = sorted({c for line in lines for c in line})
    draws = [b"q 420 0 0 300 0 0 cm /Scan Do Q"]
    for row, line in enumerate(lines):
        right = 380
        for word in line.split():
            right -= 6 * len(word)
            code = bytes(chars.index(c) + 65 for c in word).hex().encode()
            draws.append(b"BT 3 Tr /R 10 Tf %.3f %d Td <%s> Tj ET" % (right, 260 - 14 * row, code))
            right -= gap
    return " ".join(read(tmp_path, chars, draws, PAPER))


@pytest.mark.parametrize("lines", [ARABIC, HEBREW])
@pytest.mark.parametrize("gap", [3, 4, 6, 9, 14])
def test_each_hidden_run_can_be_one_whole_word(tmp_path, lines, gap):
    assert logical(tmp_path, lines, gap) == " ".join(lines)


@pytest.mark.parametrize("gap", [0, 0.4, 1.0])
def test_a_tiny_rounding_difference_does_not_create_a_space(tmp_path, gap):
    lines = ["של ום לכ ם"]
    assert logical(tmp_path, lines, gap) == "שלוםלכם"


def with_gap(tmp_path, word, width):
    face = Face({"extra": " "})
    pieces = []
    for c in word:
        pieces.append(face.code("extra" if c == "_" else c, width if c == "_" else 0 if c in "ًَْ" else 0.55))
    doc = doctwill.load(face.write(tmp_path / "a.pdf", b"<%s> Tj" % b"".join(pieces)))
    return doc.content.strip()


@pytest.mark.parametrize("word", ["الفائ_ض", "شكرا_ً", "الك_تاب"])
@pytest.mark.parametrize("width", [0, 0.03, 0.30])
def test_a_narrow_component_between_joining_letters_or_before_a_vowel(tmp_path, word, width):
    expected = word.replace("_", "" if width < 0.1 else " ")
    assert with_gap(tmp_path, word, width) == expected


@pytest.mark.parametrize("width", [0, 0.03, 0.30])
def test_other_blanks_can_stand_for_a_missing_character(tmp_path, width):
    assert with_gap(tmp_path, "هنا_لديك", width) == "هنا لديك"


@pytest.mark.parametrize(
    "name,expected", [(b"fathatanarabic", "ً"), (b"shaddaarabic", "ّ"), (b"qamatshebrew", "ָ")]
)
def test_a_glyph_name_can_identify_a_private_mark(tmp_path, name, expected):
    font = (
        b"/Subtype/TrueType/BaseFont/Orchid/FirstChar 65/LastChar 67/Widths[500 0 500]"
        b"/Encoding<</Differences[66/%s]>>/ToUnicode 7 0 R"
    ) % name
    table = stream(to_unicode(b"3 beginbfchar <41><0628> <42><E152> <43><0631> endbfchar"))
    doc = doctwill.load(page(tmp_path / "marks.pdf", font, b"(ABC) Tj", {7: table}))
    assert expected in doc.content and "\ue152" not in doc.content


@pytest.mark.parametrize("name,width", [(b"unknown", 0), (b"fathatanarabic", 560), (b"Z", 0)])
def test_an_unnamed_or_wide_private_glyph_is_not_a_vowel(tmp_path, name, width):
    font = (
        b"/Subtype/TrueType/BaseFont/Orchid/FirstChar 65/LastChar 67/Widths[500 %d 500]"
        b"/Encoding<</Differences[66/%s]>>/ToUnicode 7 0 R"
    ) % (width, name)
    table = stream(to_unicode(b"3 beginbfchar <41><0628> <42><E152> <43><0631> endbfchar"))
    doc = doctwill.load(page(tmp_path / "unknown.pdf", font, b"(ABC) Tj", {7: table}))
    assert "ً" not in doc.content


@pytest.mark.parametrize("width", [0, 33, 380])
def test_a_piece_missing_from_the_font_map_keeps_its_warning(tmp_path, width):
    from test_pdf_mapping import composite

    glyphs = "الفائ_ض"
    numbers = [20 + i for i in range(len(glyphs))]
    widths = b"/W[20[" + b" ".join(str(width if c == "_" else 560).encode() for c in glyphs) + b"]]"
    entries = [b"<%04x><%04x>" % (index, ord(c)) for c, index in zip(glyphs, numbers) if c != "_"]
    table = stream(
        to_unicode(b"%d beginbfchar\n" % len(entries) + b"\n".join(entries) + b"\nendbfchar", width=2)
    )
    font = composite(extra=b"/ToUnicode 7 0 R", descriptor=widths)
    data = b"".join(b"%04x" % i for i in numbers)
    doc = doctwill.load(page(tmp_path / "piece.pdf", font, b"<%s> Tj" % data, {7: table}))
    assert doc.content == ("الفائ ض" if width > 100 else "الفائض")
    assert any("no Unicode mapping" in w for w in doc.warnings)
