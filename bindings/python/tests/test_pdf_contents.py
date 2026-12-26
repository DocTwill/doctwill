"""Tables of contents of a PDF: each entry stands by itself, with its title and the number of its page."""

import re

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas
from test_pdf_characters import stream, write

FONT, SIZE = "Times-Roman", 11
LEFT, RIGHT = 72, 432

TITLES = ["The Mill by the River", "The Flood", "The Second Wheel", "The Oven in the Cellar"]


def blocks(path):
    return [b.strip() for b in doctwill.load(path / "a.pdf").content.split("\n\n") if b.strip()]


def entry(title, number, room=RIGHT - LEFT):
    """An entry whose leaders fill its line."""
    width = Canvas("").stringWidth
    room -= width(f"{title}  {number}", FONT, SIZE)
    return f"{title} {'.' * int(room / width('.', FONT, SIZE))} {number}"


def brief(lines):
    """The entries as they are read, with a tab for their leaders."""
    return [re.sub(r" \.{5,} ", "\t", line) for line in lines]


def page(path, lines, step=14.0):
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    for i, line in enumerate(lines):
        canvas.drawString(LEFT, 760 - step * i, line)
    canvas.save()
    return blocks(path)


def test_the_number_of_a_page_can_have_two_parts(tmp_path):
    lines = [entry(title, number) for title, number in zip(TITLES, ("S-1", "S-4", "S-12", "S-45"))]
    assert page(tmp_path, lines) == brief(lines)


def test_an_entry_can_begin_with_a_small_letter(tmp_path):
    lines = [entry(title, 10 * i) for i, title in enumerate(["set_mill.cgi", "wheel.cgi", "flood.cgi"], 1)]
    assert page(tmp_path, lines) == brief(lines)


def test_a_text_goes_on_below_a_row_of_points(tmp_path):
    # The number of a form stands in its sentence, and the next line goes on with that.
    lines = [entry("The miller, who was born in Oldenbruck, paid the sum of", 40), "for the wheel."]
    assert page(tmp_path, lines) == [" ".join(lines)]


@pytest.mark.parametrize("numbers", [(3, 7, 12, 15), ("v", "xviii", 1, 4), ("4-1", "4-3", "4-10", "5-2")])
def test_words_below_each_other_are_no_columns_of_contents(tmp_path, numbers):
    # "The" stands at the beginning of each entry, and so do the second words.
    lines = [entry(title, number) for title, number in zip(TITLES, numbers)]
    assert page(tmp_path, lines) == brief(lines)


SECTIONS = [
    "Mills",
    "Dams",
    "Floods",
    "Ovens",
    "Bread",
    "Boats",
    "Nets",
    "Roofs",
    "Barns",
    "Wells",
    "Roads",
    "Tolls",
]


def test_two_columns_of_contents_are_read_one_after_the_other(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    entries = [entry(title, 3 * i, 200) for i, title in enumerate(SECTIONS, 1)]
    for x, column in ((60, entries[:6]), (330, entries[6:])):
        for i, line in enumerate(column):
            canvas.drawString(x, 700 - 14 * i, line)
    canvas.save()
    assert blocks(tmp_path) == brief(entries)


def test_the_fields_of_an_entry_can_be_painted_one_by_one(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    want = []
    for i, title in enumerate(SECTIONS):
        y, number, page = 740 - 16 * i, f"{i // 4 + 1}.{i % 4 + 1}", str(3 * i + 4)
        end = 110 + canvas.stringWidth(title + " ")
        points = "." * int((400 - end) / canvas.stringWidth("."))
        canvas.drawString(72, y, number)
        canvas.drawString(110, y, title)
        canvas.drawString(end, y, points)
        canvas.drawRightString(RIGHT, y, page)
        want.append(f"{number} {title} {points} {page}")
    canvas.save()
    assert blocks(tmp_path) == brief(want)


def test_a_long_row_of_points_becomes_a_tab(tmp_path):
    # The form that contents have in a Word file.
    lines = [f"{i} {title} {'.' * 60} {4 * i}" for i, title in enumerate(TITLES, 1)]
    assert page(tmp_path, lines) == [f"{i} {title}\t{4 * i}" for i, title in enumerate(TITLES, 1)]


@pytest.mark.parametrize(
    "line, wanted",
    [
        ("Service area ... 4", "Service area\t4"),
        ("Service area ________ 4", "Service area\t4"),
        ("Service area ........ supplementary map", "Service area\tsupplementary map"),
        ("Service area ... 24", "Service area ... 24"),
        ("Service area ........ 3.50", "Service area ........ 3.50"),
        ("Service area ...", "Service area ..."),
    ],
)
def test_weak_leaders_between_entries(tmp_path, line, wanted):
    before = [entry("Transactions", 1), entry("Payments", 2)]
    after = [entry("Arrivals", 7), entry("Departures", 12)]
    assert page(tmp_path, [*before, line, *after]) == [*brief(before), wanted, *brief(after)]


def test_the_last_entry_can_have_words_in_place_of_a_page(tmp_path):
    entries = [entry("Inspection", 2), entry("Repairs", 7), entry("Results", 12)]
    assert page(tmp_path, [*entries, "Drawings ........ separate sheet"]) == [
        *brief(entries),
        "Drawings\tseparate sheet",
    ]


def test_a_named_list_can_have_only_short_leaders(tmp_path):
    titles = ["Services", "Materials", "Inspection", "Tests"]
    lines = ["Contents"] + [f"{title} ... {i * 3}" for i, title in enumerate(titles, 1)]
    assert page(tmp_path, lines, step=22) == [line.replace(" ... ", "\t") for line in lines]


def test_a_field_and_an_ellipsis_outside_contents_stay(tmp_path):
    lines = ["Signed _______ 12", "A moment ... 16", "Maps ........ separate sheet"]
    assert page(tmp_path, lines, step=22) == lines


def test_the_points_of_a_price_list_stay(tmp_path):
    lines = [
        f"{title} {'.' * 40} {price}" for title, price in zip(TITLES, ("3.50", "1,204", "12.80", "0.75"))
    ]
    assert page(tmp_path, lines) == lines


def tagged(tmp_path, lines):
    """A page whose lines have tags: the tag and the text, and where it stands if not below the last line."""
    drawn = []
    for i, (tag, line, *place) in enumerate(lines):
        x, y = place or (LEFT, 700 - 14 * i)
        drawn.append(f"/{tag}<</MCID {i}>>BDC BT /F {SIZE} Tf {x} {y} Td ({line}) Tj ET EMC")
    kids = " ".join(f"{7 + i} 0 R" for i in range(len(lines)))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>/StructParents 0>>"
        ),
        4: stream("\n".join(drawn).encode()),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Times-Roman>>",
        6: f"<</Type/StructTreeRoot/K[{kids}]>>".encode(),
    }
    for i, (tag, *_) in enumerate(lines):
        objects[7 + i] = f"<</Type/StructElem/S/{tag}/P 6 0 R/Pg 3 0 R/K {i}>>".encode()
    write(tmp_path / "a.pdf", objects)
    return blocks(tmp_path)


@pytest.mark.parametrize("tag", ["H1", "H3", "P"])
def test_an_entry_is_no_heading_whatever_its_tag_says(tmp_path, tag):
    # The contents of a text processor can have the style of the titles that they name.
    lines = [entry(title, 5 * i) for i, title in enumerate(TITLES, 1)]
    title, *entries = tagged(tmp_path, [("H1", "Contents"), *zip(["P", tag, "P", tag], lines)])
    assert title == "# Contents"
    assert entries == brief(lines)


def test_the_line_of_an_entry_can_begin_with_a_blank(tmp_path):
    # One tag holds two entries, and a run that is only a blank stands before the second one.
    lines = [entry(title, 5 * i) for i, title in enumerate(TITLES, 1)]
    below = ") Tj 0 -14 Td ( ) Tj 18 0 Td ("
    assert tagged(tmp_path, [("P", below.join(lines[:2])), ("P", ""), ("P", below.join(lines[2:]))]) == brief(
        lines
    )


def test_the_number_of_the_next_section_begins_an_entry(tmp_path):
    """It stands right below the entry of its chapter, and has a gap before its own title."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Helvetica", 16)
    canvas.drawString(LEFT, 760, "Contents")
    canvas.setFont(FONT, SIZE)
    want, y = [], 730
    for i in range(1, 5):
        page = 12 * i - 6
        canvas.drawString(LEFT, y, str(i))
        canvas.drawString(LEFT + 18, y, entry(TITLES[0], page, RIGHT - LEFT - 18))
        want.append(f"{i} {TITLES[0]}\t{page}")
        y -= 14
        for n, title in enumerate(TITLES[1:4], 1):
            canvas.drawString(LEFT + 12, y, f"{i}.{n}")
            canvas.drawString(LEFT + 44, y, title)
            canvas.drawRightString(RIGHT, y, str(page + n))
            want.append(f"{i}.{n} {title}\t{page + n}")
            y -= 14
    canvas.save()
    assert blocks(tmp_path)[1:] == want


def test_an_entry_in_bold_type_is_no_title(tmp_path):
    """The chapters of this file have titles that look like their entries in the contents."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    chapters = [
        ("Introduction", []),
        ("The Mill", TITLES[:3]),
        ("The Oven", TITLES[:3]),
        ("Summary", []),
        ("Index", []),
    ]
    canvas.setFont("Helvetica-Bold", 16)
    canvas.drawString(LEFT, 760, "Contents")
    want, y = [], 730
    for i, (chapter, sections) in enumerate(chapters):
        for x, font, title in [(LEFT, "Helvetica-Bold", chapter), *((86, "Helvetica", s) for s in sections)]:
            points = "." * int((420 - x - canvas.stringWidth(title, font)) / canvas.stringWidth(".", font))
            canvas.setFont(font, SIZE)
            canvas.drawString(x, y, f"{title} {points} {i + 2}")
            want.append(f"{title}\t{i + 2}")
            y -= 14 if sections else 20
        y -= 6
    for chapter, _ in chapters:
        canvas.showPage()
        canvas.setFont("Helvetica-Bold", SIZE)
        canvas.drawString(LEFT, 760, chapter)
        canvas.setFont("Helvetica", SIZE)
        for i in range(6):
            canvas.drawString(
                LEFT, 736 - 14 * i, "The miller paid the sum for the wheel and the stones at the river."
            )
    canvas.save()
    found = blocks(tmp_path)
    assert [line.strip("*") for line in found[1 : len(want) + 1]] == want
    titles = [line.lstrip("# ") for line in found if line.startswith("#")]
    assert titles == ["Contents", *(chapter for chapter, _ in chapters)]


def test_a_part_of_an_entry_is_no_heading(tmp_path):
    parts = ["..................... 5", "The Flood ..................... D"]
    # The points behind a title can also lead to nothing.
    titles = ["Repairs in the Winter", "And then...", "News from the Village ..............."]
    name, *rest = tagged(tmp_path, [("H1", line) for line in ["Contents", *parts, *titles]])
    assert name == "# Contents"
    assert rest == [parts[0], "The Flood\tD", *(f"# {title}" for title in titles)]


def headed(path, *pages):
    """Pages of contents: a line in larger type is a string, an entry has its title and its number."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    for lines in pages:
        y = 760
        for line in lines:
            canvas.setFont(*(FONT, SIZE) if isinstance(line, tuple) else ("Times-Bold", 15))
            canvas.drawString(LEFT, y, entry(*line) if isinstance(line, tuple) else line)
            y -= 14 if isinstance(line, tuple) else 24
        canvas.showPage()
    canvas.save()
    return blocks(path)


def test_the_title_of_a_part_between_entries_is_no_heading(tmp_path):
    # It is one where the part begins.
    first, second = list(zip(TITLES, (2, 5, 9))), list(zip(TITLES, (14, 20, 21)))
    found = headed(tmp_path, ["Contents", "Part I", *first, "Part II", *second], ["Part I", ("The Mill", 2)])
    want = [[f"{title}\t{number}" for title, number in part] for part in (first, second)]
    assert found[:9] == ["# Contents", "**Part I**", *want[0], "**Part II**", *want[1]]
    assert found[9].lstrip("# ") == "Part I" and found[9].startswith("#")


def test_a_heading_between_prices_stays(tmp_path):
    bread, cakes = list(zip(TITLES, (14, 9, 21))), list(zip(TITLES, (5, 17, 8)))
    found = headed(tmp_path, ["Bread", *bread, "Cakes", *cakes])
    assert [line.lstrip("# ") for line in found if line.startswith("#")] == ["Bread", "Cakes"]


def test_a_number_can_stand_right_behind_a_long_title(tmp_path):
    long = "The Repairs in the Winter after the Flood and What the Village Paid for Them"
    lines = [*zip(TITLES[:2], (4, 9)), (long, 12), *zip(TITLES[2:], (15, 30))]
    name, *found = page(tmp_path, ["Contents", *(entry(*line) for line in lines)], step=26)
    assert name == "Contents"
    assert found == [f"{title}\t{n}" for title, n in lines]


def test_an_entry_can_lead_to_several_pages(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    pages = ["3", "18 – 19", "78, 181", "12", "47 + 103", "104"]
    lines = [entry(title, page) for title, page in zip(TITLES * 2, pages)]
    for i, line in enumerate(lines):
        canvas.drawRightString(RIGHT, 760 - 14 * i, line)
    canvas.save()
    assert blocks(tmp_path) == [f"{title}\t{page}" for title, page in zip(TITLES * 2, pages)]


@pytest.mark.parametrize("inset", [0, 14])
def test_an_entry_goes_on_by_its_words(tmp_path, inset):
    """All lines are equally far apart, and the first line of an entry leaves room for more."""
    lines = [
        (TITLES[0], 3),
        ("The Repairs in the Winter,", None),
        ("the dam and the wheel", 7),
        (TITLES[1], 9),
        ("What the Village", None),
        ("paid for the flour", 12),
        (TITLES[2], 15),
        (TITLES[3], 21),
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    canvas.drawRightString(RIGHT, 790, "pages")
    want = []
    for i, (title, number) in enumerate(lines):
        small = title[0].islower()
        x = LEFT + (inset if small else 0)
        canvas.drawString(x, 760 - 14 * i, entry(title, number, RIGHT - x) if number else title)
        want += [title] if not small else []
        want[-1] += f" {title}" if small else ""
        want[-1] += f"\t{number}" if number else ""
    canvas.save()
    assert blocks(tmp_path) == ["pages", *want]


INDEX = [
    ("Abbey, 3", 0),
    ("Bakery, 12, 14–16", 0),
    ("oven of the, 13", 1),
    ("Dam", 0),
    ("before the flood, 7", 1),
    ("repairs, 9, 31", 1),
    ("Families of the millers in the", 0),
    ("years after the flood, 40", 2),
    ("Flood, 7, 8", 0),
    ("Mill, 2, 5, 11, 17, 23, 29, 37,", 0),
    ("41, 43", 2),
    ("wheel of the, 19", 1),
    ("Railway, 21", 0),
    ("School, 33", 0),
]


@pytest.mark.parametrize("columns", [1, 2])
def test_each_entry_of_an_index_is_a_line(tmp_path, columns):
    """The entries below another one stand further in, and so do the lines that go on."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Helvetica", 9)
    for column in range(columns):
        for i, (text, depth) in enumerate(INDEX):
            canvas.drawString(72 + 240 * column + 10 * depth, 700 - 11 * i, text)
    canvas.save()
    want = []
    for text, depth in INDEX:
        if depth == 2:
            want[-1] += f" {text}"
        else:
            want.append(text)
    assert blocks(tmp_path) == want * columns
