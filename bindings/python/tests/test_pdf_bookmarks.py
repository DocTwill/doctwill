"""Titles that look like the text of a PDF: the bookmarks of the file name them."""

import doctwill
import pytest
from test_pdf_bold_titles import levels
from test_pdf_characters import write
from test_pdf_paint import canvas
from test_pdf_section_numbers import BODY, headings

SOIL, WATER, AIR = "Soil samples", "Water of the harbour", "Air over the town"


def report(path, marks, *, titles=(SOIL, WATER, AIR), font="Helvetica", place=None):
    """A page for each title, in the type of the text. `marks` are the bookmarks, words and page."""
    page = canvas(path)
    for number, title in enumerate(titles):
        for at, (_, to) in enumerate(marks):
            if to == number:
                page.bookmarkPage(f"mark{at}")
        y = 760
        text = [f"{line} {number}" for line in BODY]
        for line in [*text, "", title, "", *text, *text]:
            page.setFont(font if line == title else "Helvetica", 11)
            page.drawString(72, y, line)
            y -= 14
        page.showPage()
    for at, (words, _) in enumerate(marks):
        page.addOutlineEntry(words, f"mark{at}", 0)
    page.save()
    return path


def test_a_bookmark_names_a_title_in_the_type_of_the_text(tmp_path):
    assert headings(report(tmp_path / "none.pdf", [])) == []
    marks = [(SOIL, 0), (WATER, 1), (AIR, 2)]
    assert headings(report(tmp_path / "marks.pdf", marks)) == [SOIL, WATER, AIR]


@pytest.mark.parametrize("mark", ["2. Soil samples", "II. SOIL SAMPLES", "Soil samples "])
def test_number_and_capitals_of_a_bookmark_can_be_others(tmp_path, mark):
    assert headings(report(tmp_path / "marks.pdf", [(mark, 0)], titles=[SOIL])) == [SOIL]


def test_a_bookmark_names_words_of_its_page_or_of_the_next_one(tmp_path):
    path = report(tmp_path / "marks.pdf", [(SOIL, 1)], titles=[SOIL, WATER, SOIL])
    doc = doctwill.load(path)
    assert [b["source"]["page"] for b in doc.blocks if b["kind"] == "heading"] == [3]


@pytest.mark.parametrize(
    "words", ["Figure 3. Soil of the harbour", "The boats had left the harbour.", "Jane A. Doe"]
)
def test_a_bookmark_that_is_no_title_names_none(tmp_path, words):
    assert headings(report(tmp_path / "marks.pdf", [(words, 0)], titles=[words])) == []


@pytest.mark.parametrize(("below", "found"), [([], True), (["jane@example.org"], False)])
def test_a_bookmark_of_a_name_with_its_address(tmp_path, below, found):
    """The speakers of a meeting and the authors of a paper can have bookmarks. A profile stays a title."""
    page = canvas(tmp_path / "names.pdf")
    page.bookmarkPage("jane")
    page.addOutlineEntry("Jane Doe", "jane", 0)
    for i, line in enumerate([*BODY, "", "Jane Doe", *below, "", *BODY, *BODY]):
        page.setFont("Helvetica-Bold" if line == "Jane Doe" else "Helvetica", 11)
        page.drawString(72, 760 - 14 * i, line)
    page.save()
    assert headings(tmp_path / "names.pdf") == ["Jane Doe"] * found


def test_a_bookmark_of_a_name_on_a_title_page(tmp_path):
    page = canvas(tmp_path / "thesis.pdf")
    page.bookmarkPage("jane")
    page.addOutlineEntry("Jane Doe", "jane", 0)
    lines = ["Jane Doe", "", "A thesis that was given to the faculty of the graduate school of Kiel"]
    lines += ["as one of the requirements for the degree of", "MASTER OF SCIENCE"]
    page.setFont("Helvetica-Bold", 11)
    page.drawCentredString(306, 700, "The soil of old harbours")
    for i, line in enumerate(lines):
        page.drawCentredString(306, 640 - 20 * i, line)
    page.showPage()
    page.setFont("Helvetica", 11)
    for i, line in enumerate([*BODY, *BODY]):
        page.drawString(72, 760 - 14 * i, line)
    page.save()
    assert "Jane Doe" not in headings(tmp_path / "thesis.pdf")


@pytest.mark.parametrize(
    ("words", "found"), [("July 2015", False), ("Kiel, 14.05.2019", False), ("Results of 2015", True)]
)
def test_a_bookmark_of_a_date_names_no_title(tmp_path, words, found):
    path = report(tmp_path / "marks.pdf", [(words, 0)], titles=[words])
    assert headings(path) == [words] * found


@pytest.mark.parametrize(
    ("font", "before", "found"),
    [("Helvetica", 0, False), ("Times-Roman", 0, False), ("Helvetica", 2, False), ("Times-Roman", 2, True)],
)
def test_a_bookmark_of_a_line_that_heads_no_text(tmp_path, font, before, found):
    """The cover of a paper has its authors, each with a bookmark."""
    page = canvas(tmp_path / "cover.pdf")
    for number in range(before):
        page.setFont("Helvetica", 11)
        for at, line in enumerate(BODY):
            page.drawString(72, 700 - 14 * at, f"{line} {number}")
        page.showPage()
    for y, line in (
        (700, "Jane Doe"),
        (670, "University of Kiel"),
        (640, "Max Roe"),
        (610, "University of Bonn"),
    ):
        page.setFont(font if y in (700, 640) else "Helvetica", 11)
        page.drawString(72, y, line)
    page.setFont("Helvetica", 11)
    for number, line in enumerate(BODY):
        page.drawString(72, 400 - 14 * number, line)
    for words in ("Jane Doe", "Max Roe"):
        page.bookmarkPage(words)
        page.addOutlineEntry(words, words, 0)
    page.save()
    assert headings(tmp_path / "cover.pdf") == ["Jane Doe", "Max Roe"] * found


def test_the_title_of_a_part_at_the_foot_of_its_next_page_is_none(tmp_path):
    page = canvas(tmp_path / "marks.pdf")
    for number in range(2):
        page.setFont("Helvetica", 11)
        if number == 0:
            page.bookmarkPage("soil")
            page.drawString(72, 740, SOIL)
        else:
            page.drawString(72, 40, SOIL)
        for at, line in enumerate(BODY * 2):
            page.drawString(72, 712 - 14 * at, f"{line} {number}")
        page.showPage()
    page.addOutlineEntry(SOIL, "soil", 0)
    page.save()
    doc = doctwill.load(tmp_path / "marks.pdf")
    assert [b["source"]["page"] for b in doc.blocks if b["kind"] == "heading"] == [1]


def test_words_beside_others_at_the_edge_of_a_page_are_no_title(tmp_path):
    """The title of the part stands in a picture, and the next page has it in its running head."""
    page = canvas(tmp_path / "marks.pdf")
    page.bookmarkPage("soil")
    page.rect(72, 300, 400, 300)
    page.showPage()
    page.setFont("Helvetica", 11)
    page.drawString(72, 760, "7")
    page.setFont("Times-Roman", 11)
    page.drawRightString(523, 760, SOIL)
    page.setFont("Helvetica", 11)
    for at, line in enumerate(BODY * 2):
        page.drawString(72, 712 - 14 * at, line)
    page.addOutlineEntry(SOIL, "soil", 0)
    page.save()
    assert headings(tmp_path / "marks.pdf") == []


def test_a_title_at_the_top_of_a_column_stands_beside_the_other_one(tmp_path):
    page = canvas(tmp_path / "marks.pdf")
    page.bookmarkPage("soil")
    page.setFont("Helvetica", 9)
    for x, title in ((60, "went home."), (320, SOIL)):
        page.drawString(x, 760, title)
        lines = [line[at : at + 46].strip() for line in BODY * 5 for at in (0, 46)]
        for at, line in enumerate(lines):
            page.drawString(x, 738 - 12 * at, line)
    page.addOutlineEntry(SOIL, "soil", 0)
    page.save()
    assert headings(tmp_path / "marks.pdf") == [SOIL]


@pytest.mark.parametrize(("step", "found"), [(17, False), (26, True)])
def test_a_bookmark_of_a_line_in_a_list(tmp_path, step, found):
    """The style of a title can stand at a line of a list."""
    page = canvas(tmp_path / "marks.pdf")
    page.setFont("Helvetica", 11)
    for number, line in enumerate(
        ["nets and ropes", "water for the boats", SOIL.lower().capitalize(), "oil for the lamps"]
    ):
        page.drawString(72 + 9 * (number % 2), 740 - step * number, line)
    page.bookmarkPage("soil")
    page.addOutlineEntry(SOIL, "soil", 0)
    page.save()
    assert headings(tmp_path / "marks.pdf") == [SOIL] * found


def test_bookmarks_for_each_paragraph_name_no_titles(tmp_path):
    lines = [(line, 0) for line in BODY]
    path = report(tmp_path / "marks.pdf", [(SOIL, 0), *lines], titles=[SOIL])
    assert headings(path) == []


def made(path, goal, catalog=b"", more=None):
    """Two pages with the same words and a bookmark with this goal."""
    lines = [*BODY, "", SOIL, "", *BODY]
    shown = b"BT /F 11 Tf 14 TL 72 740 Td " + b" ".join(b"(%s) '" % t.encode() for t in lines) + b" ET"
    page = b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 5 0 R/Resources<</Font<</F 6 0 R>>>>>>"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/Outlines 7 0 R%s>>" % catalog,
        2: b"<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>",
        3: page,
        4: page,
        5: b"<</Length %d>>\nstream\n%s\nendstream" % (len(shown), shown),
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        7: b"<</First 8 0 R/Last 8 0 R/Count 1>>",
        8: b"<</Title(%s)/Parent 7 0 R%s>>" % (SOIL.encode(), goal),
        **(more or {}),
    }
    return write(path, objects)


TREE = {
    9: b"<</Kids[9 0 R 10 0 R 11 0 R]>>",
    10: b"<</Limits[(a)(m)]/Names[(a)[3 0 R/Fit]]>>",
    11: b"<</Limits[(n)(z)]/Names[(soil)<</D[4 0 R/XYZ 72 700 0]>>(water)[3 0 R/Fit]]>>",
}


@pytest.mark.parametrize(
    ("goal", "catalog", "more"),
    [
        (b"/Dest[4 0 R/Fit]", b"", {}),
        (b"/Dest[1/Fit]", b"", {}),
        (b"/Dest 9 0 R", b"", {9: b"[4 0 R/XYZ 72 700 0]"}),
        (b"/A<</S/GoTo/D[4 0 R/Fit]>>", b"", {}),
        (b"/A 9 0 R", b"", {9: b"<</S/GoTo/D 10 0 R>>", 10: b"[4 0 R/Fit]"}),
        (b"/Dest/soil", b"/Dests<</soil[4 0 R/Fit]>>", {}),
        (b"/Dest(soil)", b"/Names<</Dests 9 0 R>>", TREE),
        (b"/A<</S/GoTo/D(soil)>>", b"/Names<</Dests 9 0 R>>", TREE),
    ],
)
def test_each_way_to_say_where_a_bookmark_leads(tmp_path, goal, catalog, more):
    doc = doctwill.load(made(tmp_path / "marks.pdf", goal, catalog, more))
    assert [b["source"]["page"] for b in doc.blocks if b["kind"] == "heading"] == [2]


@pytest.mark.parametrize(
    ("goal", "catalog", "more"),
    [
        (b"", b"", {}),
        (b"/Dest[7/Fit]", b"", {}),
        (b"/Dest[-1/Fit]", b"", {}),
        (b"/Dest[8 0 R/Fit]", b"", {}),
        (b"/Dest(nets)", b"/Names<</Dests 9 0 R>>", TREE),
        (b"/Dest 9 0 R", b"", {9: b"10 0 R", 10: b"9 0 R"}),
        (b"/A<</S/GoToR/F(other.pdf)/D[1/Fit]>>", b"", {}),
        (b"/A<</S/URI/URI(https://example.com)>>", b"", {}),
    ],
)
def test_a_bookmark_that_leads_to_no_page_names_none(tmp_path, goal, catalog, more):
    assert headings(made(tmp_path / "marks.pdf", goal, catalog, more)) == []


def chapters(path, parts, *, marked=True):
    """Titles in bold type over text: words, size and how deep the bookmark stands, or None without one."""
    page = canvas(path)
    y = 780
    for number, (title, size, depth) in enumerate(parts):
        if y < 200:
            page.showPage()
            y = 780
        page.setFont("Helvetica-Bold", size)
        page.drawString(72, y, title)
        if marked and depth is not None:
            page.bookmarkPage(f"mark{number}")
            page.addOutlineEntry(title, f"mark{number}", depth)
        y -= 20
        page.setFont("Helvetica", 10)
        for line in BODY:
            page.drawString(72, y, f"{line} {number}")
            y -= 13
        y -= 20
    page.save()
    return path


def test_titles_in_smaller_letters_have_the_level_of_their_bookmarks(tmp_path):
    parts = [
        ("Methods", 13, 0),
        ("Study area", 11, 1),
        ("Results", 13, 0),
        ("Soil samples", 11, 1),
        ("Discussion", 13, 0),
        ("Funding", 9, 0),
        ("Competing interests", 9, 0),
        ("Thanks", 9, None),
    ]
    names = [title for title, *_ in parts]
    assert levels(chapters(tmp_path / "none.pdf", parts, marked=False)) == list(
        zip(names, [1, 2, 1, 2, 1, 2, 2, 2], strict=True)
    )
    # "Thanks" has none, and goes with those that look like it.
    assert levels(chapters(tmp_path / "marks.pdf", parts)) == list(
        zip(names, [1, 2, 1, 2, 1, 1, 1, 1], strict=True)
    )


def test_chapters_with_sections_tell_the_level_more_than_those_without(tmp_path):
    ends = ["Funding", "Thanks", "Competing interests", "Authors", "Data", "Terms"]
    parts = [
        ("Methods", 13, 0),
        ("Study area", 11, 1),
        ("Results", 13, 0),
        ("Soil samples", 11, 1),
        *((title, 9, 0) for title in ends),
    ]
    names = [title for title, *_ in parts]
    path = chapters(tmp_path / "marks.pdf", parts)
    assert levels(path) == list(zip(names, [1, 2, 1, 2, *[1] * 6], strict=True))


def test_titles_that_look_alike_have_the_levels_of_their_bookmarks(tmp_path):
    parts = [("Methods", 11, 0), ("Study area", 11, 1), ("Results", 11, 0), ("Soil samples", 11, 1)]
    names = [title for title, *_ in parts]
    path = chapters(tmp_path / "marks.pdf", parts)
    assert levels(path) == list(zip(names, [1, 2, 1, 2], strict=True))


def test_few_bookmarks_leave_the_level_of_the_others_that_look_alike(tmp_path):
    parts = [
        ("Methods", 13, 0),
        ("Study area", 11, 1),
        ("Depth", 9, None),
        ("Colour", 9, None),
        ("Results", 13, 0),
        ("Soil samples", 11, 1),
        ("Weight", 9, None),
        ("Smell", 9, None),
        ("Funding", 9, 0),
        ("Competing interests", 9, 0),
    ]
    names = [title for title, *_ in parts]
    path = chapters(tmp_path / "marks.pdf", parts)
    assert levels(path) == list(zip(names, [1, 2, 3, 3, 1, 2, 3, 3, 1, 1], strict=True))


def test_what_stands_below_a_title_goes_down_with_it(tmp_path):
    parts = [
        ("Methods", 13, 0),
        ("Study area", 13, 1),
        ("Depth", 11, None),
        ("Results", 13, 0),
        ("Soil samples", 13, 1),
        ("Weight", 11, None),
    ]
    names = [title for title, *_ in parts]
    assert levels(chapters(tmp_path / "none.pdf", parts, marked=False)) == list(
        zip(names, [1, 1, 2, 1, 1, 2], strict=True)
    )
    path = chapters(tmp_path / "marks.pdf", parts)
    assert levels(path) == list(zip(names, [1, 2, 3, 1, 2, 3], strict=True))


def test_bookmarks_of_one_depth_leave_the_levels(tmp_path):
    parts = [("Methods", 13, 0), ("Study area", 11, 0), ("Results", 13, 0), ("Soil samples", 11, 0)]
    names = [title for title, *_ in parts]
    path = chapters(tmp_path / "marks.pdf", parts)
    assert levels(path) == list(zip(names, [1, 2, 1, 2], strict=True))


def test_bookmarks_against_the_look_of_the_titles_leave_the_levels(tmp_path):
    parts = [("Methods", 11, 0), ("Study area", 13, 1), ("Results", 11, 0), ("Soil samples", 13, 1)]
    names = [title for title, *_ in parts]
    path = chapters(tmp_path / "marks.pdf", parts)
    assert levels(path) == list(zip(names, [2, 1, 2, 1], strict=True))
