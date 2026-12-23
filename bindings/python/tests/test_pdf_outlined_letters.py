"""Letters that are bold only by an outline in their own colour. Programs paint them so where a font has no bold face, as
most Chinese, Japanese and Thai ones: Office with 1/35 of the size, LibreOffice with 1/30."""

import doctwill
import pytest
from test_pdf_characters import stream, write

TITLE = "Opening hours of the harbour"
TEXT = [
    "The harbour opens at six in the morning and closes when the last",
    "ferry has left. In winter the office is open on working days only,",
    "and the crane can be used by boats that have told the master of it.",
]


def page(tmp_path, content, resources=b"", size=0):
    """A page with Helvetica as F, and at least `size` bytes of paths in the place of %LONG%."""
    content = content.replace(b"%LONG%", b"0 0 m 5 5 l n\n" * (size // 14))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R/B 6 0 R>>%s>>>>"
        % resources,
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>",
    }
    return doctwill.load(write(tmp_path / "page.pdf", objects)).content


def show(text, y, before=b"", size=12, font=b"F"):
    return b"BT /%s %d Tf %s 72 %d Td (%s) Tj ET\n" % (font, size, before, y, text.encode())


def body(top, lines=TEXT, **more):
    return b"".join(show(line, top - 14 * n, **more) for n, line in enumerate(lines))


def around(title):
    return body(720) + title + body(630)


@pytest.mark.parametrize("width", [b"0.343", b"0.4", b"1"], ids=["Office", "LibreOffice", "no width given"])
def test_an_outline_in_the_colour_of_the_letters_makes_them_bold(tmp_path, width):
    set_width = b"" if width == b"1" else width + b" w"
    title = b"q " + show(TITLE, 660, b"2 Tr 0 0 1 rg 0 0 1 RG " + set_width) + b"Q "
    assert f"# {TITLE}\n" in page(tmp_path, around(title))


@pytest.mark.parametrize(
    "state",
    [
        b"2 Tr 0.1 w",
        b"2 Tr 0.4 w 1 0 0 RG",
        b"1 Tr 0.4 w",
        b"2 Tr 0 w",
        b"/Clear gs 2 Tr 0.4 w",
        b"0 Tr 0.4 w",
    ],
    ids=["thin", "of another colour", "nothing inside", "no width", "clear", "none"],
)
def test_other_outlines_do_not(tmp_path, state):
    title = b"q " + show(TITLE, 660, state) + b"Q "
    content = page(tmp_path, around(title), b"/ExtGState<</Clear<</CA 0>>>>")
    assert TITLE in content
    assert "**" not in content
    assert "#" not in content


@pytest.mark.parametrize("size", [0, 300_000], ids=["short", "long"])
@pytest.mark.parametrize("width", [0.4, 0.05])
@pytest.mark.parametrize("saved", [b"", b"q "], ids=["for the page", "saved"])
def test_the_width_can_be_set_before_the_text(tmp_path, size, width, saved):
    """In a long stream only the parts with text are read, each in the state that it is in there."""
    title = (
        b"%s%f w\n%%LONG%%" % (saved, width)
        + show(TITLE, 660, b"2 Tr")
        + b"0 Tr "
        + (b"Q " if saved else b"")
    )
    content = page(tmp_path, around(title), size=size)
    assert (f"# {TITLE}\n" in content) == (width > 0.2)


def test_the_width_is_that_on_the_page(tmp_path):
    """The outline grows and shrinks with the matrix, as the letters do."""
    for scale, width, bold in ((0.1, 4, True), (0.1, 0.4, False), (10, 0.04, True)):
        text = b"BT /F %f Tf 2 Tr %f w %f %f Td (%s) Tj ET" % (
            12 / scale,
            width,
            72 / scale,
            660 / scale,
            TITLE.encode(),
        )
        title = b"q %f 0 0 %f 0 0 cm " % (scale, scale) + text + b" Q\n"
        assert (f"# {TITLE}\n" in page(tmp_path, around(title))) == bold


def test_a_poem_in_outlined_letters_is_no_row_of_headings(tmp_path):
    """A title stands above plain text, and not in a row of bold lines."""
    verses = [
        "The mill stands still",
        "The river sleeps",
        "A light goes out",
        "The harbour keeps",
        "Its boats till dawn",
    ]
    outlined = b"/F 13 Tf 2 Tr 0.3714 w"
    poem = b"".join(show(verse, 660 - 24 * n, outlined) for n, verse in enumerate(verses))
    title = show("A song for the harbour", 480, outlined)
    text = page(tmp_path, body(720) + poem + title + b"BT 0 Tr ET " + body(460))
    assert [line for line in text.splitlines() if line.startswith("#")] == ["# A song for the harbour"]
    assert all(verse in text for verse in verses)


def test_an_outline_around_some_columns_tears_no_table(tmp_path):
    """The fields of a row stand apart by blanks of the same font, and only some of them are bold."""
    rows = [("900 mm", "6 - 9 mm", "41 116 22 17", "2,4"), ("1000 mm", "6 - 9 mm", "41 116 22 18", "2,7")]
    rows += [(f"{1050 + 50 * n} mm", "7 - 11 mm", f"41 116 22 {20 + n}", f"3,{n}") for n in range(6)]
    parts = []
    for n, row in enumerate(rows):
        for column, field in enumerate(row):
            x, end = 72 + 110 * column, 72 + 110 * (column + 1)
            state = b"2 Tr 0.2857 w" if column % 2 == 0 else b"0 Tr"
            # Blanks of 2.78 as far as the next field.
            blanks = b" " * int((end - x - 5.2 * len(field)) / 2.78)
            parts.append(
                b"BT /F 10 Tf %s %d %d Td (%s%s) Tj ET\n" % (state, x, 700 - 14 * n, field.encode(), blanks)
            )
    text = page(tmp_path, b"".join(parts) + b"BT 0 Tr ET " + body(500))
    lines = [
        [field.strip(" *") for field in line.strip("|").split("|")]
        for line in text.splitlines()
        if "|" in line
    ]
    assert [tuple(line) for line in lines if len(line) == 4 and "mm" in line[0]] == rows


CLAUSE = [
    " The harbour opens at six in the morning and closes",
    "when the last ferry has left. In winter the office is open on",
    "working days only, and the crane can be used by all boats.",
]


@pytest.mark.parametrize("bold", [b"/B 13 Tf", b"/F 13 Tf 2 Tr 0.37 w"], ids=["font", "outline"])
def test_a_bold_label_before_plain_text_is_no_heading(tmp_path, bold):
    """In a text of 13 points, where bold letters of its size could be a title."""
    parts = []
    for n in range(5, 9):
        first, *lines = (line.encode() for line in CLAUSE)
        parts.append(b"BT 72 %d Td 16 TL %s (Article %d) Tj 0 Tr /F 13 Tf " % (1000 - 60 * n, bold, n))
        parts.append(b"(%s) Tj %s ET\n" % (first, b" ".join(b"T* (%s) Tj" % line for line in lines)))
    content = page(tmp_path, b"".join(parts))
    assert "#" not in content
    for n in range(5, 9):
        assert f"**Article {n}**{' '.join(CLAUSE)}" in content


def test_a_bold_line_above_the_text_stays_a_heading(tmp_path):
    lines = b" ".join(b"T* (%s) Tj" % line.strip().encode() for line in CLAUSE * 3)
    content = page(
        tmp_path, b"BT 72 700 Td 16 TL /B 13 Tf (Article 5) Tj ( The harbour) Tj /F 13 Tf %s ET" % lines
    )
    assert "# Article 5 The harbour\n" in content


@pytest.mark.parametrize("bold", [b"/B 13 Tf", b"/F 13 Tf 2 Tr 0.37 w"], ids=["font", "outline"])
def test_a_title_in_two_weights_stays_a_heading(tmp_path, bold):
    """It has no text behind it that goes on, no stop and no colon."""
    title = b"BT 72 700 Td 16 TL %s (Harbour rules) Tj 0 Tr /F 13 Tf ( for all boats) Tj T* " % bold
    lines = b" ".join(b"T* (%s) Tj" % line.strip().encode() for line in CLAUSE * 3)
    assert "# Harbour rules for all boats\n" in page(tmp_path, title + lines + b" ET")
