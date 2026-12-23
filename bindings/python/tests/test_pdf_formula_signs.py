"""The signs of a formula stay in it: none is an ornament, and a slash over a sign says "not".

TeX sets a formula with several fonts. A sum hangs from a place far above its line, the slash of "≠"
is drawn without a width just before the "=", and the "=" between two fractions has no letter on its
line. Each case has a near miss, where the sign is an ornament or stands for itself.
"""

import doctwill
import pytest
from test_pdf_characters import stream, write

H = 792
# The large signs have the widths of an extension font, by which their size is known.
SIGNS = {"\u0338": 0, "∈": 667, "≡": 778, "⊂": 778, "∞": 1000, "=": 778}
SIGNS |= {"∑": 1444, "∏": 1278, "⋃": 1111, "∫": 556, "[": 417, "]": 417, "√": 833, "−": 778}
SIGNS |= {"⇒": 1000, "⊤": 778, "τ": 500}
CODES = {sign: code for code, sign in enumerate(SIGNS, 1)}


def page(path, content):
    pairs = b"".join(b"<%02X> <%04X>\n" % (code, ord(sign)) for sign, code in CODES.items())
    cmap = (
        b"begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
        b"%d beginbfchar\n%sendbfchar\nendcmap" % (len(CODES), pairs)
    )
    widths = b" ".join(b"%d" % width for width in SIGNS.values())
    letters = b" ".join([b"500"] * 224)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 %d]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/S 6 0 R>>>>>>" % H,
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/FirstChar 32/LastChar 255/Widths[%s]"
        b"/Encoding/WinAnsiEncoding>>" % letters,
        6: b"<</Type/Font/Subtype/Type1/BaseFont/ABCDEF+CMEX10/FirstChar 1/LastChar %d"
        b"/Widths[%s]/ToUnicode 7 0 R>>" % (len(SIGNS), widths),
        7: stream(cmap),
    }
    return write(path, objects)


def t(x, top, words, size=10):
    """Words, or signs of the second font, from this place on."""
    sign = all(c in CODES for c in words)
    shown = b"".join(b"%02X" % (CODES[c] if sign else ord(c.encode("cp1252"))) for c in words)
    font = b"S" if sign else b"F"
    return b"BT /%s %.1f Tf 1 0 0 1 %.2f %.2f Tm <%s> Tj ET\n" % (font, size, x, H - top, shown)


PROSE = [
    "The nodes of the graph are numbered from the left to the right side of the page",
    "and every edge has a weight that is known before the first step of the method",
]


def read(path, content, foot=400):
    """The text of a page with prose above and below, its words one blank apart."""
    prose = b"".join(t(72, top + 14 * n, line) for top in (100, foot) for n, line in enumerate(PROSE))
    text = doctwill.load(page(path / "a.pdf", prose + content)).content
    return " ".join(text.replace("*", "").split())


@pytest.mark.parametrize("sign, struck", [("=", "≠"), ("∈", "∉"), ("≡", "≢"), ("⊂", "⊄")])
def test_a_slash_over_a_sign_says_not(tmp_path, sign, struck):
    line = t(72, 200, "so that this holds for all j ") + t(217, 200, "\u0338")
    line += t(217, 200, sign) + t(230, 200, "i in the set")
    text = read(tmp_path, line)
    assert f"for all j {struck} i in the set" in text


def test_a_slash_that_is_drawn_after_its_sign(tmp_path):
    line = t(72, 200, "so that this holds for all j ") + t(217, 200, "=") + t(217, 200, "\u0338")
    assert "for all j ≠ i in" in read(tmp_path, line + t(230, 200, "i in the set"))
    # An edited file has the two apart, and a slash elsewhere on the line strikes nothing.
    line = t(217, 200, "=") + t(72, 200, "so that this holds for all j ") + t(230, 200, "i in the set")
    assert "for all j ≠ i in" in read(tmp_path, line + t(217, 200, "\u0338"))
    assert "≠" not in read(tmp_path, line + t(224, 200, "\u0338"))


def test_a_slash_and_its_sign_in_one_run(tmp_path):
    text = read(
        tmp_path, t(72, 200, "where the value of x ") + t(177, 200, "\u0338∈") + t(188, 200, "D is zero")
    )
    assert "of x ∉ D is zero" in text


def test_a_slash_beside_a_sign_strikes_nothing(tmp_path):
    line = t(72, 200, "so that this holds for all j ") + t(217, 200, "\u0338")
    text = read(tmp_path, line + t(225, 200, "= i in the set"))
    assert "≠" not in text
    assert "= i in the set" in text


@pytest.mark.parametrize("sign", ["∑", "∏", "⋃"])
def test_a_large_sign_is_read_on_the_line_of_its_formula(tmp_path, sign):
    """Its place is 0.95 em above the line, as an extension font has it."""
    content = t(200, 200, "y(x) = ") + t(235, 190.5, sign) + t(251, 200, "w(i) f(x)")
    content += t(238, 186, "n", 7) + t(235, 212, "i=1", 7)
    text = read(tmp_path, content)
    assert f"y(x) = {sign} w(i) f(x)" in text


def test_two_integrals_with_a_kern_between_them_are_read_on_their_line(tmp_path):
    """The kern counts to the width of the first one, which is no known width then."""
    sign = CODES["∫"]
    pair = b"BT /S 10 Tf 1 0 0 1 235 %.2f Tm [<%02X> -102 <%02X>] TJ ET\n" % (H - 186.4, sign, sign)
    text = read(tmp_path, t(200, 200, "y(x) = ") + pair + t(249, 200, "w(s) f(t) ds dt"))
    assert "y(x) = ∫∫ w(s) f(t) ds dt" in text


def test_the_sign_at_the_edge_of_a_column_is_no_ornament(tmp_path):
    """Formulas below each other are read in columns: what follows the sign in the reading is not beside it."""
    content = t(100, 200, "Tf(x) m(dx)")
    for top, sign in ((200, "="), (230, "+")):
        content += t(190, top, sign) + t(204, top - 13.6, "∫") + t(222, top - 13.6, "∫")
        content += t(250, top, "f(x, y) p(dy) m(dx)")
    text = read(tmp_path, content)
    assert text.count("=") == 1
    assert text.count("+") == 1


def named(path, words, table=None):
    """A page with a line of words and signs. A sign is given by the name of its glyph in a font of TeX
    and its number there; the table of the font, if it has one, says something for each number."""
    signs = sorted({w for w in words if isinstance(w, tuple)}, key=lambda sign: sign[1])
    differences = b" ".join(b"%d/%s" % (code, name.encode()) for name, code in signs)
    shown = {code: (table or chr)(code).encode("utf-16-be").hex().encode() for _, code in signs}
    pairs = b"".join(b"<%02X> <%s>\n" % pair for pair in shown.items())
    cmap = b"begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
    cmap += b"%d beginbfchar\n%sendbfchar\nendcmap" % (len(signs), pairs)
    line, x = b"", 72
    for word in words:
        if isinstance(word, tuple):
            line += b"BT /S 10 Tf 1 0 0 1 %.2f %d Tm <%02X> Tj ET\n" % (x, H - 200, word[1])
            x += 0 if word[0] == "negationslash" else 9
        else:
            line, x = line + t(x, 200, word), x + 5 * len(word)
    prose = b"".join(t(72, top + 14 * n, text) for top in (100, 400) for n, text in enumerate(PROSE))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 %d]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/S 6 0 R>>>>>>" % H,
        4: stream(prose + line),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/FirstChar 32/LastChar 255/Widths[%s]"
        b"/Encoding/WinAnsiEncoding>>" % b" ".join([b"500"] * 224),
        6: b"<</Type/Font/Subtype/Type1/BaseFont/ABCDEF+CMSY10/FirstChar 0/LastChar 127/Widths[%s]"
        b"/Encoding<</Type/Encoding/Differences[%s]>>%s>>"
        % (b" ".join([b"778"] * 128), differences, b"" if table is None else b"/ToUnicode 7 0 R"),
        7: stream(cmap),
    }
    text = doctwill.load(write(path / "a.pdf", objects)).content
    return " ".join(text.replace("*", "").split())


def test_signs_of_formulas_are_known_by_their_names(tmp_path):
    words = [
        "strings of ",
        ("lscript", 96),
        " bits, and A ",
        ("satisfies", 15),
        " b if M",
        ("latticetop", 62),
    ]
    assert "strings of ℓ bits, and A ⊨ b if M" in (text := named(tmp_path, words)) and "⊤" in text


def test_a_table_that_was_written_from_the_numbers_of_the_glyphs(tmp_path):
    # In its font the slash has the number of "6", "∈" that of "2" and "∃" that of "9".
    words = [
        "for all J ",
        ("negationslash", 54),
        "= I there ",
        ("existential", 57),
        " c ",
        ("element", 50),
        " C",
    ]
    assert "for all J ≠ I there ∃ c ∈ C" in named(tmp_path, words, chr)
    # A Mac gives the pictures of its keys for the numbers below 32, others a control code.
    words = ["the value a ", ("multiply", 2), " b ", ("minus", 0), " c"]
    assert "the value a × b − c" in named(tmp_path, words, lambda code: {2: "⇥", 0: "\1"}[code])
    # A sign or a letter that looks like the one of the name is what the file means.
    words = ["a ", ("minus", 0), " b ", ("bardbl", 107), " c"]
    assert "a - b ∥ c" in named(tmp_path, words, lambda code: {0: "-", 107: "∥"}[code])


def test_letters_that_are_joined_are_read_by_the_name_of_their_glyph(tmp_path):
    words = ["the e", ("ff", 11), "ect of a ", ("fi", 12), "eld at ", ("T_h", 13), "e o", ("ffi", 14)]
    wrong = {11: "↵", 12: "f", 13: "5", 14: "\xa0"}
    assert "the effect of a field at The office" in named(tmp_path, [*words, "ce"], wrong.get)
    # The same letters in another form are what the file means.
    words = ["a ", ("fi", 12), "eld at the o", ("ffi", 14), "ce"]
    assert "a field at the oFFIce" in named(tmp_path, words, {12: "ﬁ", 14: "FFI"}.get)


def test_a_transpose_stands_raised(tmp_path):
    line = t(72, 200, "the matrix M") + b"BT /S 7 Tf 1 0 0 1 132 %.1f Tm <%02X> Tj ET\n" % (
        H - 196,
        CODES["⊤"],
    )
    text = read(tmp_path, line + t(140, 200, "has full rank"))
    assert "the matrix M<sup>⊤</sup> has" in text


def test_a_small_figure_is_not_raised_by_the_line_of_another_column(tmp_path):
    line = t(72, 200, "a coat of Al") + t(132, 200, "2", 7) + t(136, 200, "O on the tool")
    text = read(tmp_path, line + t(330, 202.5, "It holds for a year in the shop"))
    assert "a coat of Al2O on the tool" in text


@pytest.mark.parametrize(
    "accent, letter, both",
    [("ˆ", "n", "n\u0302"), ("˜", "K", "K\u0303"), ("¯", "d", "d\u0304"), ("ˆ", "a", "â")],
)
def test_an_accent_that_begins_behind_the_edge_of_its_letter(tmp_path, accent, letter, both):
    # The accent of a slanted letter stands to the right, and that of a tall one higher.
    top = 200 if letter in "na" else 197.6
    line = t(72, 200, "where the unit vector ") + t(182.8, top, accent) + t(182, 200, letter)
    line += t(187, 201.5, "i", 7) + t(193, 200, "is normal to the plane")
    assert f"unit vector {both}<sub>i</sub> is normal to the plane" in read(tmp_path, line)


def test_a_letter_of_another_font_under_a_bar(tmp_path):
    # The bar is drawn first, and the letter begins half a point to the left of it.
    line = t(72, 200, "The matching optical depths, ") + t(217.5, 200, "¯") + t(217, 200, "τ")
    text = read(tmp_path, line + t(222, 200, ", which depend on the gas"))
    assert "optical depths, τ\u0304, which depend on the gas" in text


def test_an_accent_with_a_place_of_its_own_is_a_sign(tmp_path):
    # One that is typed as an apostrophe, below another text that is drawn over it.
    text = read(tmp_path, t(72, 200, "that we don´t know") + t(114, 200, "s"))
    assert "ś" not in text and "don´" in text
    # One that covers two letters.
    text = read(tmp_path, t(72, 200, "the angle of ab") + t(137, 200, "ˆ", 20) + t(147, 200, " is right"))
    assert "of ab" in text and "ˆ" in text


def test_an_arrow_beside_formulas_is_no_ornament(tmp_path):
    lines = t(72, 200, "a(x) + b(x)") + t(300, 200, "⇒") + t(72, 214, "c(x) + d(x)")
    assert "⇒" in read(tmp_path, lines)
    lines = t(72, 200, "the first step") + t(300, 200, "⇒") + t(72, 214, "the second step")
    assert "⇒" not in read(tmp_path, lines)


def test_a_large_bracket_is_read_on_the_line_of_its_formula(tmp_path):
    content = t(200, 200, "T(s) = ") + t(235, 191.9, "[") + t(240, 200, "1 + m(x)")
    text = read(tmp_path, content + t(280, 191.9, "]"))
    assert "T(s) = [1 + m(x)]" in text


def test_a_root_is_read_before_the_number_that_it_covers(tmp_path):
    """The sign hangs from its place, which is nearer to the line above."""
    content = t(72, 200, "which is better than the known solution of the") + t(72, 212, "time O(")
    content += t(107, 203.6, "√") + t(115.3, 212, "N) that is needed")
    text = read(tmp_path, content)
    assert "the known solution of the time O(√N) that is needed" in text


@pytest.mark.parametrize("sign", ["∞", "∈"])
def test_the_limit_of_a_sum_is_no_ornament(tmp_path, sign):
    content = t(200, 200, "y(x) = ") + t(235, 190.5, "∑") + t(251, 200, "w(i) f(x)")
    text = read(tmp_path, content + t(238, 186, sign, 7) + t(235, 212, "i=1", 7))
    assert sign in text


def fraction(x, above, below):
    return (
        t(x, 193.2, above) + t(x, 206.9, below) + b"%.1f %.1f %d 0.4 re f\n" % (x, H - 197.3, 5 * len(above))
    )


def test_a_sign_between_two_fractions_is_no_ornament(tmp_path):
    content = fraction(200, "Q(s) + 1", "P(s) + 2") + t(243, 200, "=")
    content += fraction(251, "Z(s) + 3", "N(s) + 4")
    text = read(tmp_path, content)
    assert " = " in text


def test_every_sign_of_a_row_of_fractions_stays(tmp_path):
    content = t(200, 200, "I =") + fraction(218, "(1 + 4) + 5", "(2 + 8) + 3") + t(276, 200, "=")
    content += fraction(284, "110", "82") + t(302, 200, "=") + t(309, 200, "1,341.")
    text = read(tmp_path, content)
    assert text.count("=") == 3


def test_the_sign_before_a_raised_fraction_stays(tmp_path):
    """The lower number stands on the line of the letter below the exponent."""
    content = t(200, 200, "f(x) = 8 + 5e") + t(266, 192.1, "−", 6)
    content += t(271.7, 188.3, "x + 1", 6) + t(275, 200, "2", 6) + t(300, 200, "for all x")
    assert "−" in read(tmp_path, content)


@pytest.mark.parametrize("sign", ["=", "+", "()", "·", "∞", "⊂"])
def test_a_sign_alone_is_an_ornament(tmp_path, sign):
    assert read(tmp_path, t(300, 200, sign)) == " ".join(PROSE * 2)


def test_the_tick_of_a_form_stays(tmp_path):
    assert "√" in read(tmp_path, t(300, 200, "√"))


def rows(top, *lines):
    """Lines 20 points apart, each a list of fields with their places."""
    each = ((top + 20 * n, x, words) for n, line in enumerate(lines) for x, words in line)
    return b"".join(t(x, y, words) for y, x, words in each)


def test_the_text_behind_a_formula_is_no_row_of_a_table(tmp_path):
    """The fields of a formula with several cases stand below each other as those of a table do."""
    text = read(
        tmp_path,
        rows(
            160,
            [(120, "a(m) b,"), (220, "m = 0"), (320, "for s = 0"), (430, "first")],
            [(120, "c(m) d,"), (220, "m = 1"), (320, "for s = 1"), (430, "second (2.8)")],
            [(72, "The weight has this property and as a consequence of it we can say that")],
            [(72, "both of them are the same for all of the nodes.")],
            [(200, "f(a, b) = g(b, a)"), (450, "(2.9)")],
            [(72, "or, which says the same,")],
            [(200, "g(a, b) = f(b, a)"), (450, "(2.10)")],
        ),
    )
    assert "|" not in text and "<t" not in text, text
    assert "c(m) d, m = 1 for s = 1 second (2.8) The weight has this property" in text
    assert "f(a, b) = g(b, a) (2.9) or, which says the same, g(a, b) = f(b, a) (2.10)" in text


def test_a_table_of_estimates_with_errors_in_brackets_stays_a_table(tmp_path):
    text = read(
        tmp_path,
        rows(
            160,
            [(72, "Age"), (300, "Estimate"), (400, "Error")],
            [(72, "x = 65 and more"), (300, "1.21"), (400, "(0.3)")],
            [(72, "x = 75 and more"), (300, "1.43"), (400, "(0.4)")],
            [(72, "Years at school")],
            [(72, "x = 9 and more"), (300, "0.71"), (400, "(0.2)")],
            [(72, "x = 12 and more"), (300, "0.62"), (400, "(0.1)")],
        ),
    )
    assert "| x = 75 and more | 1.43 | (0.4) | | Years at school | | | | x = 9 and more |" in text
