"""The strings of a right-to-left line are drawn in many ways: glyph by glyph, with moves back, with the vowel signs apart, or
in the cells of a ruled table. The line is read the same way each time."""

import unicodedata

import doctwill
import pytest
from test_pdf_arabic_forms import LINE, Face, hexed, kerned
from test_pdf_mapping import composite
from test_pdf_mapping import page as pdf_page
from test_pdf_rtl_line import HEBREW, LATIN, draw, letters, read


def show(chars, text, x, y, *, font="R", size=10):
    """A string whose glyphs stand on the page as `text` has them from left to right."""
    return b"BT /%s %d Tf %.1f %d Td <%s> Tj ET" % (font.encode(), size, x, y, coded(chars, text))


def coded(chars, text):
    return bytes(chars.index(c) + 65 for c in text).hex().encode()


def right(chars, text, x, y, **options):
    """A right-to-left string that ends at `x` on its right side."""
    size = options.get("size", 10)
    return show(chars, text[::-1], x - len(text) * size * 0.6, y, **options)


def page(chars):
    return [right(chars, text, 380, 260 - 20 * row) for row, text in enumerate(HEBREW)]


def normal(text):
    return unicodedata.normalize("NFKC", text)


@pytest.mark.parametrize(
    "line",
    [
        [("L", "1"), ("S", "-"), ("R", " כותרת חדשה")],
        [("R", "טבלה "), ("L", "2"), ("S", "-"), ("R", " כותרת חדשה")],
        [("R", "גיל "), ("L", "31"), ("S", "-"), ("R", " "), ("L", "40"), ("R", " שנה")],
        [("R", "מגיל "), ("L", "18"), ("S", "+"), ("R", " בלבד")],
        [("R", "ערך "), ("L", "-0.5"), ("R", " מעלות")],
        [("R", "ערכים "), ("L", "-7"), ("R", " "), ("L", "12"), ("R", " "), ("L", "-3"), ("R", " מעלות")],
        [("R", "טלפון "), ("L", "+972-4-829"), ("R", " חיפה")],
    ],
    ids=lambda line: "".join(text for _, text in line),
)
def test_a_sign_on_the_left_of_a_number(tmp_path, line):
    """The reader of a right-to-left line meets a whole number before the sign on its left side. A value keeps its minus."""
    found = draw(tmp_path, [*([("R", text)] for text in HEBREW), line])
    assert "".join(text for _, text in line) in " ".join(found)


def test_two_brackets_that_belong_to_other_pairs_are_not_turned(tmp_path):
    line = [("L", "The word "), ("R", "שלום"), ("L", " of old) stands in 23 (and in more).")]
    lines = [[("L", text)] for text in LATIN]
    found = " ".join(draw(tmp_path, [*lines, line], base="ltr"))
    assert "of old) stands in 23 (and in more)." in found


def test_a_right_to_left_name_in_the_address_of_a_page(tmp_path):
    chars = letters([[("L", "Source: https://a.net/-001-")], *([("R", text)] for text in HEBREW)])
    draws = [
        *page(chars),
        show(chars, "Source: https://a.net/", 40, 180, font="L"),
        # From left to right as a browser paints it: the last part comes first.
        show(chars, "חברה-חדש-שלום"[::-1] + "-", 172, 180),
        show(chars, "001", 256, 180, font="L"),
        show(chars, "-" + "ילדים-בבית"[::-1], 274, 180),
    ]
    assert "Source: [https://a.net/ילדים-בבית-001-חברה-חדש-שלום](" in read(tmp_path, chars, draws)[-1]


def test_glyphs_that_go_to_the_left_by_moves(tmp_path):
    chars = sorted({c for text in [*HEBREW, "סי\"ל'."] for c in text})
    back = b" 1200 ".join(b"<%s>" % coded(chars, c) for c in 'סי"ל')
    signs = b" 1200 ".join(b"<%s>" % coded(chars, c) for c in "'.")
    draws = [
        *page(chars),
        right(chars, "ספר חדש ", 380, 180),
        b"BT /R 10 Tf 326 180 Td [%s] TJ ET" % back,
        b"BT /R 10 Tf 302 180 Td [%s] TJ ET" % signs,
    ]
    assert read(tmp_path, chars, draws)[-1] == "ספר חדש סי\"ל'."


@pytest.mark.parametrize("blanks", [True, False], ids=["blanks", "moves"])
@pytest.mark.parametrize("line", ["הילד הלך אל בית ספר", "ﻏﯿﺮ از رﺷﺘﻪ در ﮔﺮوه"], ids=["hebrew", "persian"])
def test_words_that_an_array_shows_from_the_right(tmp_path, line, blanks):
    """The letters of each word are painted from the left. Then the pen goes back over the word to the next one."""
    chars = letters([[("R", text)] for text in [*HEBREW, line]])
    words, parts = line.split(), []
    for word, after in zip(words, [*words[1:], ""], strict=True):
        parts.append(b"<%s>" % coded(chars, word[::-1]))
        if after and blanks:
            parts.append(b"%d <%s>" % (300 * len(word) + 300, coded(chars, " ")))
            parts.append(b"%d" % (300 + 300 * len(after)))
        elif after:
            parts.append(b"%d" % (300 * len(word) + 300 + 300 * len(after)))
    array = b"BT /S 10 Tf %d 180 Td [%s] TJ ET" % (380 - 3 * len(words[0]), b" ".join(parts))
    narrow = (
        b"<</Type/Font/Subtype/TrueType/BaseFont/Sage/FirstChar 65/LastChar %d/Widths[%s]/ToUnicode 8 0 R>>"
    )
    fonts = {7: narrow % (64 + len(chars), b"300 " * len(chars))}
    assert normal(line) in read(tmp_path, chars, [*page(chars), array], fonts)


def test_a_vowel_sign_drawn_by_itself_leaves_no_blank(tmp_path):
    chars = sorted({c for text in [*HEBREW, "\u05b9"] for c in text})
    glyphs = "חדש ם\u05b9ולש"
    # The sign takes a third of the font size for itself.
    places = [200, 206, 212, 218, 224, 230, 233.5, 239.5, 245.5]
    draws = [show(chars, c, x, 180) for c, x in zip(glyphs, places, strict=True)]
    assert read(tmp_path, chars, [*page(chars), *draws])[-1] == normal("שלו\u05b9ם שדח")


def test_the_pen_goes_out_of_its_way_for_a_vowel_sign(tmp_path):
    """The glyph of a letter with its dot stands for two characters, and its vowel is drawn before it, in its middle."""
    letter = "כ\u05bc"
    chars = [*sorted({c for text in HEBREW for c in text}), "\u05b8", letter]
    word = b"[<%s> -300 <%s> 900 <%s>] TJ" % (
        coded(chars, "דוב"),
        coded(chars, "\u05b8"),
        coded(chars, [letter]),
    )
    draws = [*page(chars), right(chars, "חברה ", 380, 180), b"BT /R 10 Tf 326 180 Td %s ET" % word]
    assert read(tmp_path, chars, draws)[-1] == normal("חברה כ\u05bc\u05b8בוד")


def test_letters_on_one_place_follow_the_other_runs_of_the_page(tmp_path):
    """The spacing of the letters takes back the whole width of the first one."""
    face = Face()
    first, second = face.visual("رأ")
    shown = kerned(face.visual(LINE)) + b" 0 -20 Td " + kerned(face.visual("س المال وحجم"))
    shown += b" 104 0 Td -2.8 Tc [" + hexed([first, second]) + b"] TJ"
    font = composite(extra=b"/ToUnicode 7 0 R", descriptor=b"/W[%d[200]]" % first)
    path = pdf_page(tmp_path / "forms.pdf", font, shown, {7: face.cmap()})
    content = doctwill.load(path).content.translate(dict.fromkeys(range(0x2066, 0x206A)))
    assert " ".join(content.split()) == LINE + " رأس المال وحجم"


@pytest.mark.parametrize("bar", ["", "|"])
def test_the_runs_of_a_line_beside_a_bar(tmp_path, bar):
    """A page with a bar that stands alone is read without its layout."""
    line = [("B", "חברה "), ("L", "Android 12"), ("R", " שנתי ("), ("L", "Rose"), ("S", ")"), ("B", ".")]
    lines = [*([("R", text)] for text in HEBREW), line, *([[("L", bar)]] if bar else [])]
    found = [text.replace("*", "") for text in draw(tmp_path, lines)]
    assert "חברה Android 12 שנתי (Rose)." in found


def test_the_line_above_a_ruled_table_stays_whole(tmp_path):
    line = [("B", "טבלה "), ("L", "02"), ("B", ": "), ("R", "דוח שנתי ("), ("L", "Rose"), ("R", ", ילדים)")]
    rows = [["שלום", "עולם"], ["חברה", "חדש"]]
    chars = letters([line, *([("R", text)] for row in rows for text in row)])
    draws = [b"%d 160 m %d 240 l S" % (x, x) for x in (60, 220, 380)]
    draws += [b"60 %d m 380 %d l S" % (y, y) for y in (160, 200, 240)]
    for row, cells in enumerate(rows):
        draws += [right(chars, text, x, 216 - 40 * row) for text, x in zip(cells, (372, 212), strict=True)]
    x = 380
    for font, text in line:
        x -= 6 * len(text)
        draws.append(show(chars, text if font == "L" else text[::-1], x, 260, font=font))
    assert "טבלה 02: דוח שנתי (Rose, ילדים)" in read(tmp_path, chars, draws)


def test_the_number_of_an_item_in_a_cell_comes_first(tmp_path):
    chars = letters([[("R", "1. דוח שנתי חדש שלום עולם")]])
    draws = [b"%d 160 m %d 240 l S" % (x, x) for x in (60, 220, 380)]
    draws += [b"60 %d m 380 %d l S" % (y, y) for y in (160, 200, 240)]
    draws += [
        show(chars, ".1", 360, 226, font="B"),
        right(chars, " דוח שנתי", 360, 226),
        right(chars, "חדש", 372, 212),
        right(chars, "שלום", 212, 216),
        right(chars, "עולם", 372, 176),
        right(chars, "שלום", 212, 176),
    ]
    assert "1. דוח שנתי חדש" in " ".join(read(tmp_path, chars, draws)).replace("*", "")


def test_a_stop_behind_the_latin_word_of_a_heading(tmp_path):
    """The same words stand on the page a second time without a stop, so it cannot be put back from the glyphs."""
    chars = letters([[("R", text)] for text in [*HEBREW, "TOT."]])
    draws = [right(chars, text, 380, 180 - 20 * row) for row, text in enumerate(HEBREW)]
    for y in (240, 80):
        draws += [
            right(chars, "ילדים ", 380, y, size=20),
            show(chars, "TOT", 272, y, font="B", size=20),
        ]
    draws.append(show(chars, ".", 260, 240, font="S", size=20))
    assert read(tmp_path, chars, draws)[0].replace("*", "").endswith("ילדים TOT.")


def test_a_blank_far_behind_an_item_is_no_item(tmp_path):
    """The text of a tagged item ends with a blank far to the right of it."""
    items = [
        ("The letter ", "ש", " is new;"),
        ("The letter ", "ב", " is old;"),
        ("The letter ", "ל", " is lost."),
    ]
    chars = letters([[("L", "".join(text))] for text in items])
    draws = []
    for row, (before, letter, after) in enumerate(items):
        y = 260 - 20 * row
        draws += [b"/LBody<</MCID %d>>BDC" % row, show(chars, before, 40, y, font="L")]
        draws += [show(chars, letter, 106, y), show(chars, after, 112, y, font="L"), show(chars, " ", 220, y)]
        draws.append(b"EMC")
    tree = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        11: b"<</Type/StructElem/S/L/P 10 0 R/Pg 3 0 R/K[12 0 R 13 0 R 14 0 R]>>",
    }
    for row in range(3):
        tree[12 + row] = b"<</Type/StructElem/S/LI/P 11 0 R/Pg 3 0 R/K %d 0 R>>" % (15 + row)
        tree[15 + row] = b"<</Type/StructElem/S/LBody/P %d 0 R/Pg 3 0 R/K %d>>" % (12 + row, row)
    found = [line.removeprefix("- ") for line in read(tmp_path, chars, draws, tree)]
    assert found == ["".join(text) for text in items]


@pytest.mark.parametrize(
    "base, line",
    [
        ("rtl", [("R", "שלום של "), ("L", "Rose PC"), ("R", " לילדים")]),
        ("ltr", [("L", "The name of it is "), ("R", "דוח חדש"), ("L", " in Hebrew.")]),
    ],
    ids=["rtl", "ltr"],
)
def test_no_invisible_signs_around_the_words_of_the_other_direction(tmp_path, base, line):
    """A search for the words as they are written finds them in the text and in the passages."""
    draw(tmp_path, [line, [("R", HEBREW[0])] if base == "rtl" else [("L", LATIN[0])]], base=base)
    path = tmp_path / "page.pdf"
    (document,) = doctwill.ingest(path)
    for text in (doctwill.load(path).content, "\n".join(chunk["text"] for chunk in document.chunks)):
        assert "".join(words for _, words in line) in text


def test_the_blank_behind_a_number_whose_text_is_given(tmp_path):
    """The number and its blank are one run of the line. The text that its tag gives for it holds the number alone."""
    chars = letters([[("R", text)] for text in [*HEBREW, "1.2 "]])
    draws = [
        *(b"/P<</MCID 0>>BDC", *page(chars), b"EMC"),
        *(b"/P<</MCID 1>>BDC", show(chars, "1.2", 362, 180, font="L"), show(chars, " ", 356, 180), b"EMC"),
        *(b"/P<</MCID 2>>BDC", right(chars, "ילדים בבית", 356, 180), b"EMC"),
    ]
    tree = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        10: b"<</Type/StructTreeRoot/K[11 0 R 12 0 R]>>",
        11: b"<</Type/StructElem/S/P/P 10 0 R/Pg 3 0 R/K 0>>",
        12: b"<</Type/StructElem/S/P/P 10 0 R/Pg 3 0 R/K[13 0 R 2]>>",
        13: b"<</Type/StructElem/S/Span/P 12 0 R/Pg 3 0 R/K 1/ActualText(1.2)>>",
    }
    assert read(tmp_path, chars, draws, tree)[-1].endswith("1.2 ילדים בבית")


def test_a_jump_of_the_pen_is_no_part_of_the_word_before_it(tmp_path):
    """The matrix gives the size of the letters. The pen goes to the end of the line and back to the next word."""
    chars = letters([[("R", text)] for text in [*HEBREW, "כיתה א חדשה בבית"]])
    word = b"10 0 0 10 %d 180 Tm %d 0 Td <%s> Tj"
    first, second = (coded(chars, text[::-1]) for text in ("בבית", "חדשה"))
    draws = [
        *page(chars),
        b"BT /R 1 Tf " + word % (200, 0, first) + b" " + word % (380, -15, second) + b" ET",
        *(show(chars, " ", x, 180, font="S") for x in (224, 254, 266)),
        show(chars, "א", 260, 180),
        right(chars, "כיתה", 296, 180),
    ]
    assert read(tmp_path, chars, draws)[-1] == "כיתה א חדשה בבית"
