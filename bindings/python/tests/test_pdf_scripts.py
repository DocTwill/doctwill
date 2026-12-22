"""Scripts set by position stay in their line, as drawn.

Producers lower a script by moving the pen (Td, Tm) instead of with the text
rise of ISO 32000-1, 9.3.7, some with a smaller font (LaTeX, LibreOffice,
Chromium), some with the body's own size (groff, Ghostscript). WeasyPrint sets both kinds
half an em of their own size off the line, hardly smaller than the text. Labels, marks
and icons set lower beside a word, the numbers of a scale set below each
other, a digit set lower after a number and a piece of a longer word are no
scripts. The words are compared without the marks of their height: those are
the matter of test_pdf_raised.py.
"""

import re

import doctwill
import pytest
from test_pdf_characters import scan


def stream(data):
    return b"<</Length %d>>\nstream\n%s\nendstream" % (len(data), data)


def write(path, objects):
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number, body in objects.items():
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start, size = len(out), max(objects) + 1
    out += b"xref\n0 1\n0000000000 65535 f \n"
    for number, offset in offsets.items():
        out += b"%d 1\n%010d 00000 n \n" % (number, offset)
    out += b"trailer\n<</Root 1 0 R/Size %d>>\nstartxref\n%d\n%%%%EOF\n" % (size, start)
    path.write_bytes(out)
    return path


def width(code):
    c = chr(code)
    if c == " ":
        return 278
    if c in "ijl":
        return 222
    if c in "ftr":
        return 278
    return 667 if c.isupper() else 556


WIDTHS = b" ".join(b"%d" % width(c) for c in range(32, 256))
FONT = (
    b"<</Type/Font/Subtype/Type1/BaseFont/Usual/Encoding/WinAnsiEncoding"
    b"/FirstChar 32/LastChar 255/Widths[" + WIDTHS + b"]/FontDescriptor 6 0 R>>"
)
DESCRIPTOR = (
    b"<</Type/FontDescriptor/FontName/Usual/Flags 32/FontBBox[-100 -200 1000 900]"
    b"/ItalicAngle 0/Ascent 900/Descent -200/CapHeight 700/StemV 80>>"
)


def w(text, size):
    return sum(width(b) for b in text) * size / 1000


def read(tmp_path, content, link=None):
    """The text without the marks of raised and lowered runs, which test_pdf_raised.py looks at."""
    return re.sub(r"</?su[bp]>", "", marked(tmp_path, content, link))


def marked(tmp_path, content, link=None):
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R/F2 8 0 R>>>>%s>>" % (b"/Annots[7 0 R]" if link else b""),
        4: stream(content),
        5: FONT,
        6: DESCRIPTOR,
        # the same face in a second subset, as producers split a font
        8: FONT.replace(b"/Usual", b"/Subset"),
    }
    if link:
        objects[7] = (
            b"<</Type/Annot/Subtype/Link/Rect[%.3f %.3f %.3f %.3f]/Border[0 0 0]" % link
            + b"/A<</S/URI/URI(https://example.org/person/1)>>>>"
        )
    text = doctwill.load(str(write(tmp_path / "scripts.pdf", objects))).content
    return " ".join(text.split())


def moved(script_size, shift, body=12):
    """Chemistry with both 2s lowered by Td, `shift` points, at `script_size`."""
    two = w(b"2", script_size)
    return (
        b"BT /F1 %d Tf 72 700 Td (Chemistry: CO) Tj " % body
        + b"/F1 %g Tf %.3f %.3f Td (2) Tj " % (script_size, w(b"Chemistry: CO", body), -shift)
        + b"/F1 %d Tf %.3f %.3f Td (and H) Tj " % (body, two + w(b" ", body), shift)
        + b"/F1 %g Tf %.3f %.3f Td (2) Tj " % (script_size, w(b"and H", body), -shift)
        + b"/F1 %d Tf %.3f %.3f Td (O.) Tj ET" % (body, two, shift)
    )


def placed():
    """Chemistry as groff writes it: every run with its own Tm, the 2s half an em lower."""
    x1 = 72 + w(b"Chemistry: CO", 12)
    x2 = x1 + w(b"2", 12) + 3
    x3 = x2 + w(b"and", 12) + 3 + w(b"H", 12)
    x4 = x3 + w(b"2", 12)
    return (
        b"BT /F1 12 Tf 1 0 0 1 72 737 Tm [(Chemistry: CO)] TJ "
        b"1 0 0 1 %.3f 731 Tm [(2) -250] TJ "
        % x1
        + b"1 0 0 1 %.3f 737 Tm [(and) -250 (H)] TJ " % x2
        + b"1 0 0 1 %.3f 731 Tm (2) Tj " % x3
        + b"1 0 0 1 %.3f 737 Tm (O.) Tj ET" % x4
    )


@pytest.mark.parametrize(
    "content",
    [moved(8, 1.8), moved(12, 6), moved(10, 3), placed()],
    ids=["smaller", "same-size-half-em", "between", "tm-per-run"],
)
def test_lowered_scripts_stay_in_their_line_as_drawn(tmp_path, content):
    text = read(tmp_path, content)
    assert "CO2 and H2O." in text, text
    assert not set("₂²") & set(text), text


def test_raised_scripts_stay_in_their_line_as_drawn(tmp_path):
    content = (
        b"BT /F1 12 Tf 72 700 Td (E = mc) Tj "
        + b"/F1 8 Tf %.3f 5 Td (2) Tj " % w(b"E = mc", 12)
        + b"/F1 12 Tf %.3f -5 Td ( is energy.) Tj ET" % w(b"2", 8)
    )
    text = read(tmp_path, content)
    assert "E = mc2 is energy." in text, text


def beside(script, size, shift, colour=b"0 g", gap=0.0, base=b"Khanal"):
    """A name, a run set lower beside it with a link over that run, then the line going on."""
    x = 72 + w(b"Sameer " + base, 12) + gap
    content = (
        b"BT /F1 12 Tf 72 700 Td (Sameer %s) Tj " % base
        + b"%s /F1 %g Tf %.3f %.3f Td (%s) Tj " % (colour, size, x - 72, -shift, script)
        + b"0 g /F1 12 Tf %.3f %.3f Td (, Jane Doe) Tj ET" % (w(script, size), shift)
    )
    return content, (x, 700 - shift - 2, x + w(script, size), 700 - shift + size)


@pytest.mark.parametrize(
    ("case", "glued"),
    [
        # an icon in another colour
        (beside(b"ID", 10, 1.0, colour=b"1 0 0 rg"), "KhanalID"),
        # a label far smaller than half the name
        (beside(b"ID", 3.5, 1.0), "KhanalID"),
        # after a space, as in a list of marks
        (beside(b"36", 10, 1.0, base=b"Khanal "), "Khanal36"),
        # a gap of a tenth of an em
        (beside(b"ID", 10, 1.0, gap=1.2), "KhanalID"),
    ],
    ids=["colour", "tiny", "after-space", "gap"],
)
def test_runs_set_lower_beside_a_word_are_no_scripts(tmp_path, case, glued):
    content, link = case
    text = read(tmp_path, content, link)
    assert glued not in text, text
    assert "Sameer Khanal" in text, text


def lowered(base, pieces, tail, size=8, shift=1.8):
    """A line, runs set lower and smaller right after it, each piece in the
    next subset of the font, and the line going on."""
    content = b"BT /F1 12 Tf 72 700 Td (%s) Tj /F1 %g Tf %.3f %.3f Td " % (
        base,
        size,
        w(base, 12),
        -shift,
    )
    for k, piece in enumerate(pieces):
        move = w(pieces[k - 1], size) if k else 0
        content += b"/F%d %g Tf %.3f 0 Td (%s) Tj " % (k % 2 + 1, size, move, piece)
    content += b"/F1 12 Tf %.3f %.3f Td (%s) Tj ET" % (w(pieces[-1], size), shift, tail)
    return content


def test_a_digit_set_lower_after_a_number_joins_no_number(tmp_path):
    text = read(tmp_path, lowered(b"Gold is article 13", [b"4"], b" of the act."))
    assert "134" not in text, text
    assert "article 13" in text, text


def test_a_word_set_lower_in_pieces_stays_whole(tmp_path):
    text = read(tmp_path, lowered(b"The time RT", [b"Congr", b"uent"], b" was shorter."))
    assert "Congruent" in text, text


def test_a_long_run_half_an_em_off_is_no_script(tmp_path):
    # A run of the body's size that touches the end of a line half an em
    # lower, but holds words, is no index or exponent.
    content = b"BT /F1 12 Tf 72 700 Td (Heading) Tj %.3f -6 Td (and a tail of words) Tj ET" % w(
        b"Heading", 12
    )
    text = read(tmp_path, content)
    assert "Headingand" not in text, text


def half_line(before, script, after, size, shift, body=11, gap=0.0):
    """A line with a run set off by `shift` points, as WeasyPrint writes <sup> and <sub>."""
    x = w(before, body) + gap
    return (
        b"BT /F1 %g Tf 72 700 Td (%s) Tj " % (body, before)
        + b"/F1 %.4f Tf %.4f %.4f Td (%s) Tj " % (size, x, shift, script)
        + b"/F1 %g Tf %.4f %.4f Td (%s) Tj " % (body, w(script, size), -shift, after)
        + b"%.4f -14 Td (The next line of the page is as long as the first one.) Tj ET"
        % -(x + w(script, size))
    )


@pytest.mark.parametrize("size", [10.6667, 9.9, 11], ids=["smaller", "nine-tenths", "same"])
@pytest.mark.parametrize(
    ("before", "script", "after", "line"),
    [
        (b"On the 4", b"th", b" of July we met.", "On the 4th of July we met."),
        (b"An area of 40 m", b"2", b" is enough here.", "An area of 40 m2 is enough here."),
        (b"The brand", b"\xae", b" is an old one now.", "The brand\u00ae is an old one now."),
        (b"It fell by 10", b"-3", b" units in May.", "It fell by 10-3 units in May."),
    ],
    ids=["ordinal", "square", "sign", "power"],
)
def test_scripts_raised_by_half_their_size_stay_in_their_line(tmp_path, size, before, script, after, line):
    text = read(tmp_path, half_line(before, script, after, size, size / 2))
    assert line in text, text


@pytest.mark.parametrize("size", [10.6667, 9.9, 11], ids=["smaller", "nine-tenths", "same"])
def test_scripts_lowered_by_half_their_size_stay_in_their_line(tmp_path, size):
    text = read(tmp_path, half_line(b"The water is H", b"2", b"O and nothing else.", size, -size / 2))
    assert "The water is H2O and nothing else." in text, text


@pytest.mark.parametrize(
    ("content", "glued"),
    [
        # words, not a mark
        (half_line(b"Heading", b"and a tail of words", b"", 11, 5.5), "Headingand"),
        # apart from the word before it
        (half_line(b"Heading of it", b"ID", b"", 11, 5.5, gap=3), "itID"),
        # set off by another amount, as a line of a table may be
        (half_line(b"Heading of it", b"ID", b"", 11, 4.4), "itID"),
        # as long as the line that it would belong to
        (half_line(b"ab", b"cd", b"", 11, 5.5), "abcd"),
    ],
    ids=["long", "apart", "other-shift", "as-long"],
)
def test_runs_raised_beside_a_word_are_no_scripts(tmp_path, content, glued):
    text = read(tmp_path, content)
    assert glued not in text, text


def drawn(*runs):
    """Runs of (x, y, size, text), each with a matrix of its own, in the order of the list."""
    content = b"BT "
    for x, y, size, text in runs:
        text = text.replace(b"(", b"\\(").replace(b")", b"\\)")
        content += b"/F1 %g Tf 1 0 0 1 %.3f %.3f Tm (%s) Tj " % (size, x, y, text)
    return content + b"ET"


def line_of(y, *pieces):
    """A line from x = 72 on: letters of 12 pt, and scripts as (text, size, shift) after them."""
    x, runs = 72, []
    for piece in pieces:
        text, size, shift = piece if isinstance(piece, tuple) else (piece, 12, 0)
        runs.append((x, y + shift, size, text))
        x += w(text, size)
    return runs


@pytest.mark.parametrize("last", [True, False], ids=["drawn-last", "drawn-first"])
def test_a_script_in_a_gap_of_its_line_stays_with_its_word(tmp_path, last):
    # The line is one string with blanks where the exponent stands, which is
    # drawn on its own.
    line = (72, 700, 12, b"An area of 10 m   of floor is let.")
    two = (72 + w(b"An area of 10 m", 12), 705, 8, b"2")
    text = read(tmp_path, drawn(*([line, two] if last else [two, line])))
    assert "An area of 10 m2 of floor is let." in text, text


def test_a_script_set_glyph_by_glyph_stays_whole(tmp_path):
    index = [(b"q", 8, -1.8), (b"-", 8, -1.8), (b"1", 8, -1.8)]
    power = [(b"n", 8, 5), (b"+", 8, 5), (b"1", 8, 5)]
    text = read(tmp_path, drawn(*line_of(700, b"The sum of x", *index, b" and y", *power, b" is even.")))
    assert "The sum of xq-1 and yn+1 is even." in text, text


def test_a_sign_on_a_sign_goes_to_the_line_of_the_letter(tmp_path):
    text = read(tmp_path, drawn(*line_of(700, b"The term e", (b"x", 8, 5), (b"2", 6, 8.5), b" grows.")))
    assert "The term ex2 grows." in text, text


def test_an_index_below_an_exponent_comes_first(tmp_path):
    # Both are longer than an em and begin at the same place.
    x = 72 + w(b"The sum S", 12)
    text = read(
        tmp_path,
        drawn(
            (72, 700, 12, b"The sum S"),
            (x, 705, 8, b"n"),
            (x, 697.5, 8, b"k"),
            (x + w(b"k", 8), 697.5, 8, b"="),
            (x + w(b"k=", 8), 697.5, 8, b"1"),
            (x + w(b"k=1", 8) + 3, 700, 12, b"is finite."),
        ),
    )
    assert "The sum Sk=1n is finite." in text, text


def test_a_fraction_with_a_slash_keeps_its_order(tmp_path):
    x = 72 + w(b"Cut 2", 12)
    text = read(
        tmp_path,
        drawn(
            (72, 700, 12, b"Cut 2"),
            (x, 704.5, 7, b"5"),
            (x + 3.5, 700, 12, b"/"),
            (x + 5.8, 699, 7, b"16"),
            (x + 17, 700, 12, b"inches off the board."),
        ),
    )
    assert "Cut 25/16 inches off the board." in text, text


def test_two_numbers_above_each_other_make_no_new_number(tmp_path):
    # A fraction is set a little apart from the bracket before it.
    x = 72 + w(b"A fit of (", 12) + 1.4
    text = read(
        tmp_path,
        drawn(
            (72, 700, 12, b"A fit of ("),
            (x, 704.7, 8, b"50"),
            (x, 695.9, 8, b"55"),
            (x + w(b"50", 8) + 1.4, 700, 12, b") is good."),
        ),
    )
    assert "5055" not in text and "5550" not in text, text


def test_exponents_of_neighbouring_letters_stay_apart(tmp_path):
    text = read(
        tmp_path, drawn(*line_of(700, b"The root (w", (b"2", 8, 5), b")", (b"1/2", 8, 5), b" is real."))
    )
    assert "The root (w2)1/2 is real." in text, text


def test_a_script_behind_a_spaced_letter_stays_with_it(tmp_path):
    # The spacing (Tc) counts behind the last glyph too; the index is set
    # where the glyph ends.
    content = (
        b"BT /F1 12 Tf 72 700 Td (The value of ) Tj 2.4 Tc (x) Tj 0 Tc ET "
        + b"BT /F1 8 Tf %.3f 698.2 Td (i) Tj ET " % (72 + w(b"The value of x", 12))
        + b"BT /F1 12 Tf %.3f 700 Td (is known.) Tj ET" % (72 + w(b"The value of x", 12) + w(b"i", 8) + 4)
    )
    text = read(tmp_path, content)
    assert "The value of xi is known." in text, text


def test_the_second_line_beside_a_large_mark_is_no_index_of_it(tmp_path):
    # A quotation mark over two lines of small text: the second line touches
    # it and stands lower, but it is the next line.
    x = 72 + w(b"g", 30)
    text = read(
        tmp_path,
        drawn(
            (72, 700, 30, b"g"),
            (x, 700, 12, b"Moi, je le dis"),
            (x, 692.8, 12, b"Mais je me fixe des buts"),
            (72, 678.5, 12, b"et je les tiens."),
            (72, 640, 12, b"The next line of the page is as long as others."),
        ),
    )
    assert "Moi, je le dis Mais je me fixe des buts et je les tiens." in text, text


@pytest.mark.parametrize("off", [(0, 0), (0.3, 0), (0.3, -0.3)], ids=["same-place", "beside", "below"])
@pytest.mark.parametrize("turns", [False, True], ids=["run-by-run", "line-by-line"])
def test_a_line_that_is_drawn_twice_is_read_once(tmp_path, off, turns):
    """Programs draw a line again, a little off, to make it bold."""
    x = 72 + w(b"The value x", 12)
    lines = [
        [
            (72, 700, 12, b"The big hall has 10 m   of floor."),
            (72 + w(b"The big hall has 10 m", 12), 705, 8, b"2"),
        ],
        [
            (72, 680, 12, b"The value x"),
            (x, 678, 8, b"i"),
            (x, 685, 8, b"24"),
            (x + 13, 680, 12, b"is even."),
        ],
        [(72, 660, 12, b"Smith"), (72 + w(b"Smith", 12), 664, 8, b"Director")],
    ]
    again = [[(run[0] + off[0], run[1] + off[1], *run[2:]) for run in line] for line in lines]
    if turns:
        runs = [run for line, copy in zip(lines, again) for run in line + copy]
    else:
        runs = [run for line, copy in zip(lines, again) for pair in zip(line, copy) for run in pair]
    text = " ".join(read(tmp_path, b"\n".join(drawn(run) for run in runs)).split())
    assert text == "The big hall has 10 m2 of floor. The value xi24 is even. Smith Director"


@pytest.mark.parametrize("blank", [b"", b" "], ids=["bare", "blank-behind"])
@pytest.mark.parametrize("rise", [0.36, 0.5, 0.6])
def test_a_digit_behind_a_number_in_a_ruled_table_keeps_its_mark(tmp_path, rise, blank):
    """The note 2 of 126 and the exponent of a power make no other number, also with a 2 behind."""
    rules = b" ".join(b"72 %d m 432 %d l S" % (y, y) for y in (700, 676, 652, 628))
    rules += b" " + b" ".join(b"%d 628 m %d 700 l S" % (x, x) for x in (72, 192, 312, 432))
    rows = [(b"Bacteria", b"Mean", b"Sample"), (b"Coliform", b"126", b"235"), (b"Cocci", b"10", b"20")]
    runs = [
        (10, 80 + 120 * column, 684 - 24 * row, text)
        for row, texts in enumerate(rows)
        for column, text in enumerate(texts)
    ]
    marks = [(b"126", 200, 660, b"2"), (b"235", 320, 660, b"3"), (b"10", 200, 636, b"7")]
    for number, x, y, mark in marks:
        runs += [(6.5, x + w(number, 10), y + 10 * rise, mark)]
        runs += [(6.5, x + w(number, 10) + w(mark, 6.5), y + 10 * rise, blank)] if blank else []
    text = b"\n".join(b"BT /F1 %.1f Tf %.2f %.2f Td (%s) Tj ET" % run for run in runs)
    content = marked(tmp_path, b"0.5 w " + rules + b"\n" + text).replace(" ", "")
    assert "|126<sup>2</sup>|235<sup>3</sup>|" in content and "|10<sup>7</sup>|20|" in content, content


@pytest.mark.parametrize("climb", [0.35, -0.35], ids=["climbs", "falls"])
def test_a_number_on_a_line_that_climbs_is_no_exponent(tmp_path, climb):
    """Each word of a scan has a baseline of its own. A year far off the first word is no exponent."""
    rules = b" ".join(b"72 %d m 432 %d l S" % (y, y) for y in (700, 670, 640))
    rules += b" " + b" ".join(b"%d 640 m %d 700 l S" % (x, x) for x in (72, 142, 432))
    runs, x = [(10, 78, 682, b"Act"), (10, 78, 652, b"Rule"), (10, 148, 652, b"None by vote")], 148.0
    line = [
        (10, b"Act"),
        (10, b"of"),
        (10, b"the"),
        (10, b"council"),
        (8.7, b"2005"),
        (9, b"by"),
        (9, b"vote"),
    ]
    for number, (size, word) in enumerate(line):
        runs += [(size, x, 682 + climb * number, word)]
        x += w(word + b" ", size)
    runs += [(6, 148 + w(b"None by vote", 10), 655.4, b"3")]
    text = b"\n".join(b"BT /F1 %.1f Tf %.2f %.2f Td (%s) Tj ET" % run for run in runs)
    content = marked(tmp_path, b"0.5 w " + rules + b"\n" + text)
    assert "Act of the council 2005 by vote |" in content and "vote<sup>3</sup>" in content, content


@pytest.mark.parametrize("scale", [0.5, 1, 2])
@pytest.mark.parametrize(
    "size, rise, word, shown",
    [(8, 1.2, b"2015", "2015"), (8, 3.5, b"2015", "2015"), (7, 2.5, b"-", "-"), (6, 3.5, b"41", "⁴¹")],
    ids=["year", "high-year", "hyphen", "note"],
)
def test_only_a_short_number_is_raised_in_the_text_under_a_scan(tmp_path, size, rise, word, shown, scale):
    """Text recognition guesses a size and a height for each word: a year and a hyphen are no exponents."""
    rules = b" ".join(b"72 %d m 432 %d l S" % (y, y) for y in (700, 670, 640))
    rules += b" " + b" ".join(b"%d 640 m %d 700 l S" % (x, x) for x in (72, 142, 432))
    runs = [(10, 78, 682, b"Act"), (10, 148, 682, b"Rule"), (10, 78, 652, b"2"), (10, 148, 652, b"None")]
    x = 72.0
    before = [(10, 0, b"Of", 2.5), (10, 0, b"July", 2.5), (10, 0, b"7", 0), (11, 0, b",", 2.5)]
    for points, height, text, gap in [*before, (size, rise, word, 0)]:
        runs += [(points * scale, x, 600 + height * scale, text)]
        x += (w(text, points) + gap) * scale
    text = b"\n".join(b"BT 3 Tr /F1 %.1f Tf %.2f %.2f Td (%s) Tj ET" % run for run in runs)
    content = marked(tmp_path, scan(612, 792) + b"0.5 w " + rules + b"\n" + text)
    assert content.endswith(f"Of July 7, {shown}"), content


def test_the_digits_of_a_note_drawn_in_two_sizes_stay_one_number(tmp_path):
    """Text recognition gives the 2 and the 8 of note 28 boxes of their own, and so two sizes."""
    rules = b" ".join(b"72 %d m 432 %d l S" % (y, y) for y in (700, 676, 652))
    rules += b" " + b" ".join(b"%d 652 m %d 700 l S" % (x, x) for x in (72, 252, 432))
    end = 80 + w(b"minors.", 10)
    runs = [
        (10, 80, 684, b"Group"),
        (10, 260, 684, b"Number"),
        (10, 80, 660, b"minors."),
        (8.25, end, 664, b"2"),
        (6.75, end + w(b"2", 8.25), 664, b"8 "),
        (10, 260, 660, b"12"),
    ]
    text = b"\n".join(b"BT /F1 %.2f Tf %.2f %.2f Td (%s) Tj ET" % run for run in runs)
    content = read(tmp_path, b"0.5 w " + rules + b"\n" + text)
    assert "minors.28 |" in content or "minors.²⁸ |" in content, content


def test_a_numbered_heading_beside_a_ruled_table_does_not_mix_the_columns(tmp_path):
    """The page has two columns of text below its table; a heading with a wide gap stands in the second one."""
    rules = b" ".join(b"72 %d m 292 %d l S" % (y, y) for y in (700, 676, 652))
    rules += b" " + b" ".join(b"%d 652 m %d 700 l S" % (x, x) for x in (72, 182, 292))
    runs = [(10, 80, 684, b"Element"), (10, 190, 684, b"Weight")]
    runs += [(10, 80, 660, b"Iron"), (10, 190, 660, b"12")]
    runs += [(9, 72, 599 - 11 * i, b"left %02d has many words of the first column" % i) for i in range(33)]
    right = [(9, 320, 698 - 11 * i, b"right %02d says what follows in the second" % i) for i in range(42)]
    right[30:31] = [(9, 320, 368, b"2."), (9, 342, 368, b"RESULTS OF THE WORK")]
    text = b"\n".join(b"BT /F1 %.1f Tf %.2f %.2f Td (%s) Tj ET" % run for run in runs + right)
    content = read(tmp_path, b"0.5 w " + rules + b"\n" + text)
    sides = [word for word in content.split() if word in ("left", "right")]
    assert sides == ["left"] * 33 + ["right"] * 41, content
    assert "2. RESULTS OF THE WORK" in content, content


@pytest.mark.parametrize("table", [False, True], ids=["text", "beside-a-table"])
def test_the_raised_number_of_a_note_keeps_a_blank_before_its_text(tmp_path, table):
    """The number of a note touches its text; that of an isotope belongs to the letter behind it."""
    lines = [b"many words of a paragraph stand on this line %02d." % i for i in range(20)]
    runs = [(11, 72, 600 - 14 * i, line) for i, line in enumerate(lines)]
    for y, number, text in ((290, b"13", b"for an equal number of pages."), (276, b"13", b"C is a tracer.")):
        runs += [(6, 72, y + 4, number), (9, 72 + w(number, 6), y, text)]
    rules = b""
    if table:
        rules = b" ".join(b"72 %d m 292 %d l S" % (y, y) for y in (700, 676, 652))
        rules += b" " + b" ".join(b"%d 652 m %d 700 l S" % (x, x) for x in (72, 182, 292))
        runs += [
            (10, 80, 684, b"Element"),
            (10, 190, 684, b"Weight"),
            (10, 80, 660, b"Iron"),
            (10, 190, 660, b"12"),
        ]
    text = b"\n".join(b"BT /F1 %.1f Tf %.2f %.2f Td (%s) Tj ET" % run for run in runs)
    content = read(tmp_path, b"0.5 w " + rules + b"\n" + text)
    assert any(number + " for an equal" in content for number in ("13", "¹³")), content
    assert any(number + "C is a tracer" in content for number in ("13", "¹³")), content


@pytest.mark.parametrize("size,rise", [(8, 3), (8, -3), (7, 5)])
def test_a_word_set_higher_or_lower_beside_a_word_keeps_a_blank(tmp_path, size, rise):
    def beside(base, script):
        x = 72 + w(base, 12)
        return drawn((72, 700, 12, base), (x, 700 + rise, size, script))

    assert "Smith Director" in read(tmp_path, beside(b"Smith", b"Director"))
    # An index, a sign and an ending belong to the letters before them.
    for base, script in ((b"Vm", b"max"), (b"Smith", b"TM"), (b"Smith", b"12,13"), (b"XVI", b"eme")):
        assert (base + script).decode() in read(tmp_path, beside(base, script))


def test_the_slant_of_a_letter_is_no_blank_where_the_font_changes(tmp_path):
    """TeX adds the slant of f behind it, and half a point behind an index. Beside a word it is a blank."""
    pieces = [  # the gap before a run, its font and size, how high it stands, its text
        (0, b"F1", 10, 0, b"The map "),
        (0, b"F2", 10, 0, b"f"),
        (1.1, b"F1", 10, 0, b"["),
        (0, b"F2", 10, 0, b"x"),
        (0, b"F2", 7, -1.5, b"i"),
        (0.9, b"F1", 10, 0, b", 0] is k"),
        (0.3, b"F2", 7, -1.5, b"j"),
        (-w(b"j", 7), b"F1", 7, 3.6, b"n"),
        (0.9, b"F1", 10, 0, b"; the sin"),
        (1.2, b"F2", 10, 0, b"mu"),
        (2.5, b"F1", 10, 0, b"is odd"),
    ]
    content, x = b"", 72.0
    # A bar in a cell of a table calls for the plain text of the page.
    for i, row in enumerate(
        ((b"Name", b"Age"), (b"Ann", b"|"), (b"Bert", b"14"), (b"Carl", b"15"), (b"Dora", b"16"))
    ):
        for at, text in zip((100, 220), row, strict=True):
            content += b"\nBT /F1 10 Tf %d %d Td (%s) Tj ET" % (at, 640 - 14 * i, text)
    for gap, font, size, rise, text in pieces:
        x += gap
        content += b"\nBT /%s %g Tf %.2f %.2f Td (%s) Tj ET" % (font, size, x, 700 + rise, text)
        x += w(text, size)
    assert "The map f[xi, 0] is kjn; the sin mu is odd" in read(tmp_path, content)
