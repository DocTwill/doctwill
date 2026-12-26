"""Signs of the symbol fonts of Office in PDF files, which name only the code of a sign in its font."""

from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode, write
from test_pdf_glyph_order import truetype
from test_pdf_mapping import composite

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
        # Triangles, circles and diamonds that Unicode has only since its version 7
        ("ABCDEF+Wingdings3", "\uf07d"),
        ("ABCDEF+Wingdings-Regular", "\uf06d"),
        ("ABCDEF+Wingdings-Regular", "\uf077"),
        # The key of the sign in place of its code
        ("Wingdings-Regular", "l"),
        ("Wingdings-Regular", "n"),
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
        ("ABCDEF+Garamond", "n", "n"),
    ],
)
def test_a_sign_between_words_is_the_one_that_the_page_shows(tmp_path: Path, font, code, sign):
    text = document(tmp_path, [[BEFORE], ["the first shelf ", 0, " the second shelf"], [BEFORE]], font, code)
    assert f"the first shelf {sign} the second shelf" in text


def by_place(path, font, places, place, told, look=b"", shown=None, widths=b""):
    """A sign between words, or in what else is `shown`, by the place of its glyph in a program with so many. `told` is the
    table of letters, and `look` how the sign is drawn."""
    name = b"/BaseFont/" + font.encode()
    glyphs = {place: (500, [[(0, 0), (0, 700), (400, 700), (400, 0)]]), places - 1: (500, [])}
    sign = composite(extra=b"/ToUnicode 7 0 R" if told else b"", descriptor=b"/FontDescriptor 8 0 R")
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/S 6 0 R>>>>>>",
        4: stream(
            shown
            or b"BT 72 700 Td /F 11 Tf (the first shelf ) Tj /S 11 Tf %s <%04x> Tj 0 Tr 0 g /F 11 Tf ( the second) Tj ET"
            % (look, place)
        ),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/Font" + sign.replace(b"/BaseFont/Orchid", name).replace(b"/DW", widths + b"/DW") + b">>",
        7: stream(to_unicode(told or b"", width=2)),
        8: b"<</Type/FontDescriptor/FontName/%s/Flags 4/FontFile2 9 0 R>>" % font.encode(),
        9: stream(truetype(glyphs)),
    }
    return doctwill.load(write(path / "a.pdf", objects))


@pytest.mark.parametrize("told", [False, True], ids=["no table", "a table with the numbers of the glyphs"])
@pytest.mark.parametrize(
    ("font", "places", "place", "sign"),
    [
        ("ABCDEF+Wingdings-Regular", 226, 198, "→"),
        ("ABCDEF+Wingdings-Regular", 226, 57, "✓"),
        ("ABCDEF+Wingdings2", 220, 51, "✓"),
        ("ABCDEF+Wingdings3", 211, 188, "→"),
        ("ABCDEF+Webdings", 227, 68, "✔"),
        ("ABCDEF+SymbolMT", 192, 116, "≥"),
        ("ABCDEF+ZapfDingbatsITC", 208, 23, "✔"),
    ],
)
def test_the_place_of_a_glyph_tells_its_sign(tmp_path: Path, font, places, place, sign, told):
    """The signs were missing, or those whose codes are the numbers of the glyphs stood there."""
    told = b"1 beginbfchar\n<%04x> <%04x>\nendbfchar" % (place, place) if told else None
    doc = by_place(tmp_path, font, places, place, told)
    assert doc.content.strip() == f"the first shelf {sign} the second"
    assert not doc.warnings


@pytest.mark.parametrize(
    ("font", "places", "place"),
    [
        # Where glyphs were left out, the others have moved.
        ("ABCDEF+Wingdings-Regular", 225, 198),
        ("ABCDEF+Garamond", 226, 198),
        # The place of the brackets in this font is not known.
        ("ABCDEF+ZapfDingbatsITC", 208, 100),
    ],
)
def test_the_place_of_a_glyph_in_another_font_tells_nothing(tmp_path: Path, font, places, place):
    doc = by_place(tmp_path, font, places, place, None)
    assert doc.content.split() == ["the", "first", "shelf", "the", "second"]
    assert any("glyph" in warning for warning in doc.warnings)


@pytest.mark.parametrize(
    ("look", "sign"),
    [
        (b"", "■"),
        (b"0.2 w 1 1 1 rg 0 0 0 RG 2 Tr", "□"),
        (b"0.2 w 1 Tr", "□"),
        # Filled in a colour, or with edges that fill it.
        (b"0.2 w 0 0 1 rg 0 0 0 RG 2 Tr", "■"),
        (b"6 w 1 Tr", "■"),
    ],
)
def test_a_filled_box_that_shows_its_edges_only_is_an_empty_one(tmp_path: Path, look, sign):
    doc = by_place(tmp_path, "ABCDEF+Wingdings-Regular", 226, 132, None, look)
    assert doc.content.strip() == f"the first shelf {sign} the second"


def test_a_blank_that_lies_under_the_text_of_an_item(tmp_path: Path):
    """The blank of a font of signs is as wide as a letter. It is drawn first, and the sign to the left of it."""
    lines = [
        "Tools for the design of the harbour",
        "Reports of the ferries in winter",
        "Letters to the master of the port",
    ]
    shown = b"BT /F 11 Tf 90 700 Td (The office keeps these papers for the public:) Tj ET " + b"".join(
        b"BT /S 14 Tf 112 %d Td <0003> Tj -7 0 Td <0084> Tj /F 11 Tf 1 0 0 1 116 %d Tm (%s) Tj ET "
        % (670 - 19 * n, 671 - 19 * n, line.encode())
        for n, line in enumerate(lines)
    )
    widths = b"/W[3[1000]132[500]]"
    doc = by_place(tmp_path, "ABCDEF+Wingdings-Regular", 226, 132, None, shown=shown, widths=widths)
    assert "\n".join(f"- {line}" for line in lines) in doc.content
    assert "■" not in doc.content


def test_a_table_of_signs_wins_over_the_place(tmp_path: Path):
    told = b"1 beginbfchar\n<00c6> <2794>\nendbfchar"
    assert "shelf ➔ the" in by_place(tmp_path, "ABCDEF+Wingdings-Regular", 226, 198, told).content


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
