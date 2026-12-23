"""Letters whose table gives the codes of a font of signs, U+F061 for "a", are read as letters.

The glyphs of a font for text are as wide as letters are: "i" is narrow and "m" wide. A font with other
widths has signs there, or letters in another order, and what the file says of them stays.

The marks of a right have codes of Adobe's own in Symbol, U+F8E8 for "®".
"""

import string

import doctwill
import pytest
from test_pdf_characters import stream, write

LETTERS = string.ascii_lowercase
WIDE = [556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833]
WIDE += [556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500]
TEXT = "certificate 4711 für the extract, with weight, humidity and colour"


def read(path, wide, text=TEXT, font=b"ABCDEF+F1", first=0xF000):
    """A line of text in a font with these widths of its letters, all codes too high by the first one."""
    widths = dict(zip(LETTERS, wide, strict=True)) | {" ": 278, ",": 278}
    codes = sorted(set(text.encode("cp1252")))
    pairs = b"".join(b"<%02X> <%04X>\n" % (code, first + code) for code in codes)
    cmap = b"begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
    cmap += b"%d beginbfchar\n%sendbfchar\nendcmap" % (len(codes), pairs)
    listed = b" ".join(b"%d" % widths.get(chr(code), 556) for code in range(32, 256))
    content = b"BT /F 11 Tf 72 700 Td <%s> Tj ET" % text.encode("cp1252").hex().encode()
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream(content),
        5: b"<</Type/Font/Subtype/TrueType/BaseFont/%s/FirstChar 32/LastChar 255/Widths[%s]"
        b"/ToUnicode 6 0 R>>" % (font, listed),
        6: stream(cmap),
    }
    return doctwill.load(write(path / "a.pdf", objects)).content


def test_letters_at_the_codes_of_signs(tmp_path):
    assert TEXT in read(tmp_path, WIDE)


def test_signs_with_other_widths_stay(tmp_path):
    for wide in (WIDE[7:] + WIDE[:7], [500] * 26):
        text = read(tmp_path, wide)
        assert "\uf063\uf065\uf072\uf074" in text and "certificate" not in text


@pytest.mark.parametrize("first", [0xF8E8, 0xF6DA])
@pytest.mark.parametrize("font", [b"Symbol", b"ABCDEF+SymbolMT", b"ABCDEF+Icons"])
def test_the_mark_of_a_right_in_symbol(tmp_path, font, first):
    text = read(tmp_path, WIDE, "1", font, first - ord("1"))
    assert text.strip() == (chr(first) if font.endswith(b"Icons") else "®")
