"""Glyphs that no list and no name turns into a character: one that draws nothing is a blank, and looking at it has an end."""

import time
from struct import pack

import doctwill
import pytest
from test_pdf_cff_ascii import index
from test_pdf_cff_ascii import number as operand
from test_pdf_characters import stream, to_unicode
from test_pdf_glyph_order import truetype
from test_pdf_mapping import composite, page

BAR = b"\xef\x8b\x15\xef\x06\xef\x07\x27\x06\x0e"  # A move and three lines.


def program(glyph, subroutines):
    """A CFF program with one glyph, which "P" shows. Its name, g000001, tells no character."""
    start = b"\x01\x00\x04\x02" + index([b"Orchid"])
    rest = index([b"g000001"]) + index(subroutines)

    def top(at):
        return index([operand(at) + b"\x10" + operand(at + 3) + b"\x0f" + operand(at + 6) + b"\x11"])

    encoding, charset = bytes([0, 1, 80]), pack(">BH", 0, 391)
    at = len(start) + len(top(0)) + len(rest)
    return start + top(at) + rest + encoding + charset + index([b"\x0e", glyph])


def read(path, glyph, subroutines=()):
    font = b"/Subtype/Type1/BaseFont/Orchid/FirstChar 80/LastChar 80/Widths[600]/FontDescriptor 7 0 R"
    more = {
        7: b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile3 8 0 R>>",
        8: stream(program(glyph, subroutines), b"/Subtype/Type1C"),
    }
    shown = b"/Plain 12 Tf (The) Tj /Ink 12 Tf (P) Tj /Plain 12 Tf (fox) Tj"
    return doctwill.load(page(path, font, shown, more))


@pytest.mark.parametrize(
    ("glyph", "is_blank"),
    [
        (b"\x0e", True),
        (b"\xf7\x8e\x0e", True),  # its width
        (b"\xf7\x8e\x8b\x9f\x01\x8b\x9f\x03\x0e", True),  # two stems as well
        (b"\xef\x8b\x15\x0e", True),  # a move
        (BAR, False),
        (b"\x20\x1d", False),  # a subroutine that draws
        (b"\x8b\x8b\xcc\xcd\x0e", False),  # an A with a B for its accent, by their codes
        (b"\xf7\x8e", False),  # no end
        (b"\x1c", False),  # half a number
    ],
)
def test_only_a_glyph_that_draws_nothing_is_a_blank(tmp_path, glyph, is_blank):
    doc = read(tmp_path / "blank.pdf", glyph, [BAR])
    assert doc.content.strip() == "The fox"
    assert any("1 glyph" in w for w in doc.warnings) != is_blank, doc.warnings


def test_a_composite_font_counts_the_glyphs_of_a_program_without_cids(tmp_path):
    """The number of a character is then the place of its glyph (ISO 32000-1, 9.7.4.2)."""
    font = composite(descriptor=b"/FontDescriptor 7 0 R").replace(b"CIDFontType2", b"CIDFontType0")
    more = {
        7: b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile3 8 0 R>>",
        8: stream(program(b"\x0e", []), b"/Subtype/CIDFontType0C"),
    }
    shown = b"/Plain 12 Tf (The) Tj /Ink 12 Tf <0001> Tj /Plain 12 Tf (fox) Tj"
    doc = doctwill.load(page(tmp_path / "place.pdf", font, shown, more))
    assert doc.content.strip() == "The fox"
    assert not doc.warnings


def test_a_glyph_that_calls_others_without_end_does_not_stop_the_reader(tmp_path):
    """Each of nine subroutines calls the next one 16 times, and none of them draws."""
    took = []
    for depth in (1, 9):
        calls = [bytes([33 + n, 29]) * 16 + b"\x0b" for n in range(depth)] + [b"\x0b"]
        start = time.monotonic()
        doc = read(tmp_path / "calls.pdf", b"\x20\x1d\x0e", calls)
        took.append(time.monotonic() - start)
        assert doc.content.strip() == "The fox"
    # Without an end the second file has 16 to the power of eight times as many calls.
    assert took[1] < 100 * max(took[0], 0.05)


DOTS = [[(x, 600), (x, 700), (x + 80, 700), (x + 80, 600)] for x in (-400, -200)]
LETTER = [[(40, 0), (40, 528), (460, 528), (460, 0)]]


def read_marked(path, letters, codes, width=0, drawing=DOTS):
    """Read a text in a composite font. The table of the file gives glyph 1 the first of the letters, and so on;
    glyph 3 is the mark, with a width and a drawing of its own."""
    glyphs = {place: (500, LETTER if c.strip() else []) for place, c in enumerate(letters, 1)}
    glyphs[3] = (width, drawing)
    rows = b"\n".join(b"<%04x> <%04x>" % (place, ord(c)) for place, c in enumerate(letters, 1))
    font = composite(descriptor=b"/FontDescriptor 7 0 R/CIDToGIDMap/Identity/W[1[500 500 %d]]" % width)
    more = {
        7: b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile2 8 0 R>>",
        8: stream(truetype(glyphs)),
        9: stream(to_unicode(b"%d beginbfchar\n%s\nendbfchar" % (len(letters), rows), width=2)),
    }
    shown = b"<%s> Tj" % b"".join(b"%04x" % code for code in codes)
    doc = doctwill.load(page(path, font + b"/ToUnicode 9 0 R", shown, more))
    return " ".join(doc.content.removeprefix("# ").split())


@pytest.mark.parametrize(
    ("width", "drawing", "expected"),
    [
        # Word writes "ö" for the "o" and a blank for the dots on it.
        (0, DOTS, "Söke önemli"),
        # A glyph without ink is a blank, also where the program gives it no width.
        (0, [], "Sö ke ö nemli"),
        (250, DOTS, "Sö ke ö nemli"),
    ],
)
def test_an_accent_that_the_file_calls_a_blank(tmp_path, width, drawing, expected):
    codes = [1, 2, 3, 4, 5, 10, 2, 3, 6, 5, 7, 8, 9]
    assert read_marked(tmp_path / "dots.pdf", "Sö kenmli ", codes, width, drawing) == expected


def test_the_ring_of_a_thai_vowel_is_no_accent(tmp_path):
    """Word calls the ring over the consonant a blank. With the letter behind it, it is the vowel "ำ"."""
    assert read_marked(tmp_path / "ring.pdf", "ทา งน", [1, 3, 2, 4, 2, 5]) == "ทำงาน"
