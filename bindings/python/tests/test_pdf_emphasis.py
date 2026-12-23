"""Marks of bold and slanted words of a PDF stand where a reader of Markdown takes them for marks.

Many programs paint the blank between two words with the second one: "it", " must", " be taken".
A mark before a blank is none (CommonMark 6.2): `it* must* be taken` shows two stars and no
slanted word. The blank goes before the mark, `it *must* be taken`. No more is one between a letter
and a sign, `book**, Open Water**`, or behind a sign and before a letter.
"""

import doctwill
import pytest
from test_pdf_paint import canvas
from test_pdf_scripts import stream, write

PLAIN, BOLD, SLANTED, BOTH = (
    "Helvetica",
    "Helvetica-Bold",
    "Helvetica-Oblique",
    "Helvetica-BoldOblique",
)


def show(page, x, y, *parts, size=11):
    """One line of parts, each a font and a text, each behind the one before it."""
    text = page.beginText(x, y)
    for font, part in parts:
        text.setFont(font, size)
        text.textOut(part)
    page.drawText(text)


def read(tmp_path, *parts):
    path = tmp_path / "emphasis.pdf"
    page = canvas(path)
    show(page, 72, 700, *parts)
    for n in range(5):
        show(page, 72, 660 - 14 * n, (PLAIN, f"All {n + 7} members of the board met in the harbour."))
    page.save()
    return doctwill.load(path).content.split("\n\n")[0]


@pytest.mark.parametrize(
    ("parts", "wanted"),
    [
        (
            [(PLAIN, "They say that it"), (SLANTED, " must"), (PLAIN, " be taken as it is.")],
            "They say that it *must* be taken as it is.",
        ),
        (
            [(PLAIN, "The book"), (BOLD, " Open Water"), (PLAIN, " came out in May.")],
            "The book **Open Water** came out in May.",
        ),
        (
            [(PLAIN, "The name of the firm is"), (BOTH, " Lake and Sons"), (PLAIN, " since May.")],
            "The name of the firm is ***Lake and Sons*** since May.",
        ),
        (
            [(BOLD, "Chair:"), (SLANTED, " Ann Lee"), (PLAIN, " and two of the members")],
            "**Chair:** *Ann Lee* and two of the members",
        ),
        (
            [(PLAIN, "It is an un"), (SLANTED, "believ"), (PLAIN, "able story of a boat.")],
            "It is an un*believ*able story of a boat.",
        ),
        (
            [(PLAIN, "They met in"), (SLANTED, " May "), (PLAIN, "and in"), (BOLD, " June")],
            "They met in *May* and in **June**",
        ),
    ],
    ids=["slanted", "bold", "both", "two looks", "within a word", "blanks on both sides"],
)
def test_the_blank_stands_before_the_mark(tmp_path, parts, wanted):
    text = read(tmp_path, *parts)
    assert text == wanted


@pytest.mark.parametrize(
    ("parts", "wanted"),
    [
        (
            [(PLAIN, "They sold the book"), (BOLD, ", Open Water,"), (PLAIN, " in May.")],
            "They sold the book, **Open Water,** in May.",
        ),
        (
            [(BOLD, "All rights to it ("), (PLAIN, "in print) are free until May")],
            "**All rights to it** (in print) are free until May",
        ),
        (
            [(PLAIN, "The value of p"), (SLANTED, "-hat"), (PLAIN, " is known since May.")],
            "The value of p-*hat* is known since May.",
        ),
        (
            [(BOLD, "The first decisions"), (SLANTED, "."), (PLAIN, " and the path since May")],
            "**The first decisions**. and the path since May",
        ),
        (
            [(PLAIN, "They sold the book "), (BOLD, "(Open Water)"), (PLAIN, " in May.")],
            "They sold the book **(Open Water)** in May.",
        ),
        (
            [(PLAIN, "They sold the book “"), (BOLD, "(Open) Water"), (PLAIN, "” in May.")],
            "They sold the book “**(Open) Water**” in May.",
        ),
    ],
    ids=[
        "a comma before",
        "a bracket behind",
        "a hyphen",
        "a sign alone",
        "brackets around",
        "quotes around",
    ],
)
def test_a_sign_at_the_edge_stands_outside_the_mark(tmp_path, parts, wanted):
    text = read(tmp_path, *parts)
    assert text == wanted


def test_a_bold_number_right_before_its_words_begins_an_item(tmp_path):
    path = tmp_path / "items.pdf"
    page = canvas(path)
    for n, words in enumerate(("The boats leave in May.", "The crews come back in June.")):
        show(page, 72, 700 - 40 * n, (BOLD, f"{n + 1}."), (PLAIN, words))
    page.save()
    text = doctwill.load(path).content
    assert "1. The boats leave in May." in text and "2. The crews come back in June." in text, text


def test_a_bold_number_of_a_note_is_raised_with_its_brackets(tmp_path):
    path = tmp_path / "note.pdf"
    page = canvas(path)
    for n in range(4):
        text = page.beginText(72, 700 - 14 * n)
        for font, size, rise, part in (
            (PLAIN, 11, 0, f"The boats of lake {n + 3} came back in May"),
            (BOLD, 7, 4, f"[{n + 12}]"),
            (PLAIN, 11, 0, " and some of them in June."),
        ):
            text.setFont(font, size)
            text.setRise(rise)
            text.textOut(part)
        page.drawText(text)
    page.save()
    text = doctwill.load(path).content
    for n in range(4):
        assert f"in May<sup>**[{n + 12}]**</sup> and some" in text, text


def tagged(path, rows):
    """A table of two columns with tags. A cell is one line of parts, each a font and a text."""
    fonts = {font: b"F%d" % n for n, font in enumerate((PLAIN, BOLD, SLANTED, BOTH))}
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        5: b"<<%s>>"
        % b"".join(
            b"/%s<</Type/Font/Subtype/Type1/BaseFont/%s/Encoding/WinAnsiEncoding>>" % (name, font.encode())
            for font, name in fonts.items()
        ),
        6: b"<</Type/StructTreeRoot/K 7 0 R>>",
    }
    content, kids, number = [], [], 10
    for r, row in enumerate(rows):
        cells = []
        for c, parts in enumerate(row):
            words = b" ".join(b"/%s 10 Tf (%s) Tj" % (fonts[font], part.encode()) for font, part in parts)
            content.append(
                b"/TD<</MCID %d>>BDC BT %d %d Td %s ET EMC" % (2 * r + c, 72 + 200 * c, 700 - 20 * r, words)
            )
            kind = b"TD" if r else b"TH"
            objects[number] = b"<</Type/StructElem/S/%s/P 7 0 R/Pg 3 0 R/K %d>>" % (kind, 2 * r + c)
            cells.append(b"%d 0 R" % number)
            number += 1
        objects[number] = b"<</Type/StructElem/S/TR/P 7 0 R/K[%s]>>" % b" ".join(cells)
        kids.append(b"%d 0 R" % number)
        number += 1
    objects[3] = (
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/StructParents 0"
        b"/Resources<</Font 5 0 R>>>>"
    )
    objects[4] = stream(b"\n".join(content))
    objects[7] = b"<</Type/StructElem/S/Table/P 6 0 R/K[%s]>>" % b" ".join(kids)
    return write(path, objects)


def test_the_blanks_of_a_cell_stand_outside_the_marks(tmp_path):
    """They were lost before a mark, `Soup**Lyon** for two`, and stood before one that ends."""
    rows = [
        [[(PLAIN, "Dish")], [(PLAIN, "Price")]],
        [[(BOLD, "Farcito "), (PLAIN, "\\(ricotta, zola\\)")], [(PLAIN, "7,00")]],
        [[(PLAIN, "Soup"), (BOLD, " Lyon"), (PLAIN, " for two")], [(PLAIN, "9,50")]],
        [[(PLAIN, "Soup"), (SLANTED, " Metz "), (BOLD, " new")], [(PLAIN, "8,00")]],
        [[(PLAIN, "Tea"), (SLANTED, " "), (PLAIN, "or coffee")], [(PLAIN, "2,00")]],
        [[(BOLD, "Open"), (PLAIN, " "), (BOLD, "Water")], [(PLAIN, "3,00")]],
        [[(PLAIN, "Soup"), (BOLD, ", Caen")], [(BOLD, "-")]],
        [[(BOLD, "Soup \\("), (PLAIN, "hot\\)")], [(PLAIN, "4,00")]],
    ]
    content = doctwill.load(tagged(tmp_path / "cells.pdf", rows)).content
    for row in (
        "| **Farcito** (ricotta, zola) | 7,00 |",
        "| Soup **Lyon** for two | 9,50 |",
        "| Soup *Metz* **new** | 8,00 |",
        "| Tea or coffee | 2,00 |",
        "| **Open Water** | 3,00 |",
        "| Soup, **Caen** | - |",
        "| **Soup** (hot) | 4,00 |",
    ):
        assert row in content, content
