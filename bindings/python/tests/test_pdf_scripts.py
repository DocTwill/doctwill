"""Scripts set by position stay in their line, as drawn.

Producers lower a script by moving the pen (Td, Tm) instead of with the text
rise of ISO 32000-1, 9.3.7, some with a smaller font (LaTeX, LibreOffice,
Chromium), some with the body's own size (groff, Ghostscript). WeasyPrint sets both kinds
half an em of their own size off the line, hardly smaller than the text. Labels, marks
and icons set lower beside a word, the numbers of a scale set below each
other, a digit set lower after a number and a piece of a longer word are no
scripts.
"""

import doctwill
import pytest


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
    return " ".join(doctwill.load(str(write(tmp_path / "scripts.pdf", objects))).content.split())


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
