"""Signs of the symbol fonts of Office in PDF files, which name only the code of a sign in its font."""

from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write

BEFORE = "The kitchen of the lodge keeps these goods in store all year:"
GOODS = ["Flour from the mill by the river", "Butter from the farm on the hill", "Honey from the garden"]


def document(path, lines, font, codes, *, two=False):
    """One page. The words of `lines` stand in Helvetica, and a number there is the place of a sign in
    `codes`, its codes as the file names them. `two` writes the signs with codes of two bytes."""
    content = []
    for n, line in enumerate(lines):
        content.append(b"BT 72 %d Td" % (720 - 16 * n))
        for part in line:
            if isinstance(part, int):
                content.append(b"/S 11 Tf <%s> Tj" % (b"%04X" if two else b"%02X") % (part + 1))
            else:
                content.append(b"/F 11 Tf (%s) Tj" % part.encode())
        content.append(b"ET")
    size = 4 if two else 2
    pairs = b"".join(b"<%0*X> <%04X>\n" % (size, n, ord(c)) for n, c in enumerate(codes, 1))
    cmap = b"begincmap\n1 begincodespacerange\n<%s> <%s>\nendcodespacerange\n" % (b"0" * size, b"F" * size)
    cmap += b"%d beginbfchar\n%sendbfchar\nendcmap" % (len(codes), pairs)
    name = font.replace(" ", "#20").encode()
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/S 6 0 R>>>>>>",
        4: stream(b"\n".join(content)),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/Font/Subtype/TrueType/BaseFont/%s/FirstChar 1/LastChar %d/Widths[%s]/ToUnicode 7 0 R>>"
        % (name, len(codes), b" ".join([b"460"] * len(codes))),
        7: stream(cmap),
    }
    if two:
        objects[6] = (
            b"<</Type/Font/Subtype/Type0/BaseFont/%s/Encoding/Identity-H/ToUnicode 7 0 R/DescendantFonts"
            b"[<</Type/Font/Subtype/CIDFontType2/BaseFont/%s/DW 460/CIDSystemInfo"
            b"<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>" % (name, name)
        )
    return doctwill.load(write(path / "a.pdf", objects)).content


@pytest.mark.parametrize("two", [False, True], ids=["one byte", "two bytes"])
@pytest.mark.parametrize(
    ("font", "code"),
    [
        ("SymbolMT", "\uf0b7"),
        ("ABCDEF+Wingdings-Regular", "\uf0a7"),
        ("ABCDEF+Wingdings-Regular", "\uf0d8"),
        ("ABCDEF+Wingdings", "\uf0fc"),
        # The key of the sign in place of its code
        ("Wingdings-Regular", "l"),
        ("ABCDEF+ZapfDingbats", "n"),
    ],
)
def test_the_signs_of_a_symbol_font_mark_a_list(tmp_path: Path, font, code, two):
    lines = [[BEFORE], *([0, f"  {words}"] for words in GOODS)]
    text = document(tmp_path, lines, font, code, two=two)
    assert "\n".join(f"- {words}" for words in GOODS) in text


@pytest.mark.parametrize(
    ("font", "code", "sign"),
    [
        ("Symbol", "\uf0b3", "≥"),
        ("ABCDEF+SymbolMT", "\uf061", "α"),
        ("Wingdings-Regular", "\uf0e0", "→"),
        ("Wingdings-Regular", "à", "→"),
        ("Wingdings-Regular", "\uf0fe", "☑"),
        # Neither a font of signs that names a letter of Greek or a point,
        ("Symbol", "μ", "μ"),
        ("Wingdings-Regular", "·", "·"),
        # nor a letter of a font for letters.
        ("ABCDEF+Garamond", "à", "à"),
    ],
)
def test_a_sign_between_words_is_the_one_that_the_page_shows(tmp_path: Path, font, code, sign):
    text = document(tmp_path, [[BEFORE], ["the first shelf ", 0, " the second shelf"], [BEFORE]], font, code)
    assert f"the first shelf {sign} the second shelf" in text


@pytest.mark.parametrize(
    ("code", "sign"),
    [
        (b"m", "❍"),
        (b"n", "■"),
        (b"o", "❏"),
        (b"r", "❒"),
        (b"s", "▲"),
        (b"v", "❖"),
        (b"~", "❞"),
        (b"\\252", "♥"),
    ],
)
def test_the_codes_of_zapf_dingbats_have_the_signs_that_adobe_gave_them(tmp_path: Path, code, sign):
    """An empty box came out as a filled one, and the suits of cards were missing."""
    line = b"BT 72 700 Td /F 11 Tf (the first shelf ) Tj /Z 11 Tf (%s) Tj /F 11 Tf ( the second shelf) Tj ET"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/Z 6 0 R>>>>>>",
        4: stream(line % code),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats>>",
    }
    text = doctwill.load(write(tmp_path / "a.pdf", objects)).content
    assert f"the first shelf {sign} the second shelf" in text


def test_a_sign_with_its_name_of_the_registry_of_ibm_marks_a_list(tmp_path: Path):
    """The fonts of the books of IBM name a sign as code page 437 does, and give no letter for it."""
    content = [b"BT /F 11 Tf 72 720 Td (%s) Tj ET" % BEFORE.encode()]
    for n, words in enumerate(GOODS, 1):
        content.append(
            b"BT /S 11 Tf 72 %d Td (\\002) Tj /F 11 Tf 16 0 Td (%s) Tj ET" % (720 - 16 * n, words.encode())
        )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/S 6 0 R>>>>>>",
        4: stream(b"\n".join(content)),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/BookMaster/FirstChar 2/LastChar 2/Widths[500]"
        b"/Encoding<</Type/Encoding/Differences[2/SM590000]>>>>",
    }
    text = doctwill.load(write(tmp_path / "a.pdf", objects)).content
    assert "\n".join(f"- {words}" for words in GOODS) in text


def nameless(path, lines):
    """One page with a font of signs that the file gives no letters for. Each part of a line has its place
    on it, or None behind the last one, its font (F for words, S for signs) and what it paints."""
    content = []
    for n, line in enumerate(lines):
        content.append(b"BT")
        for x, font, text in line:
            place = b"" if x is None else b"1 0 0 1 %.1f %d Tm " % (x, 720 - 16 * n)
            content.append(place + b"/%s 11 Tf (%s) Tj" % (font.encode(), text.encode()))
        content.append(b"ET")
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/S 6 0 R>>>>>>",
        4: stream(b"\n".join(content)),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Signs/FirstChar 2/LastChar 3/Widths[500 500]"
        b"/Encoding<</Type/Encoding/Differences[2/SV610000/SV620000]>>>>",
    }
    return doctwill.load(write(path / "a.pdf", objects))


def test_a_sign_without_a_letter_in_front_of_three_lines_marks_a_list(tmp_path: Path):
    items = [[(72, "S", r"\002"), (88, "F", words)] for words in GOODS]
    doc = nameless(tmp_path, [[(72, "F", BEFORE)], *items])
    assert "\n".join(f"- {words}" for words in GOODS) in doc.content
    assert not doc.warnings


@pytest.mark.parametrize(
    "lines",
    [
        # Two lines are too few for a list whose sign nobody can read,
        [[(72, "S", r"\002"), (88, "F", words)] for words in GOODS[:2]],
        # and different glyphs at one place tell the items apart, as boxes with and without a tick do.
        [[(72, "S", sign), (88, "F", words)] for sign, words in zip([r"\002", r"\003", r"\002"], GOODS)],
        # A minus stands before its amount,
        [[(72, "S", r"\002"), (77.5, "F", f"{n}.50 for flour from the mill")] for n in (4, 7, 9)],
        # and a letter of formulas also between the words of a sentence.
        [
            [(72, "S", r"\002"), (88, "F", f"{words} of "), (None, "S", r"\002"), (None, "F", " or ")]
            + [(None, "S", r"\002"), (None, "F", " kilos")]
            for words in GOODS
        ],
    ],
    ids=["two lines", "two signs", "minus", "formula"],
)
def test_a_glyph_without_a_letter_that_can_say_something_stays_missing(tmp_path: Path, lines):
    doc = nameless(tmp_path, [[(72, "F", BEFORE)], *lines])
    assert "•" not in doc.content and "\n- " not in doc.content
    assert any("glyph" in warning for warning in doc.warnings)
