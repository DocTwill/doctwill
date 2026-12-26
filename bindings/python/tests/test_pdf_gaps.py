"""Contents of a PDF without leaders: only a gap stands before the number of the page."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas
from test_pdf_contents import tagged
from test_pdf_order import t
from test_pdf_table_spans import tagged as tagged_table
from test_pdf_tagged_runs import tagged_page

FONT, SIZE = "Times-Roman", 11
LEFT, RIGHT, TOP, STEP = 72, 432, 740, 16

TITLES = [
    "The Mill by the River",
    "Flour and Water",
    "The Flood",
    "Repairs in the Winter",
    "The Second Wheel",
    "Who Paid the Miller",
    "The Oven in the Cellar",
    "Bread for the Village",
    "The Railway",
    "The Last Harvest",
]
PAGES = [3, 5, 9, 9, 12, 17, 21, 26, 30, 34]


# So many letters in one field are no row of a table.
LONG = "How the Miller of the Upper Village and His Three Daughters Rebuilt the Wheel and the Dam after"


def draw(path, rows, name=None, pages=1, below=(), rule=None, size=SIZE):
    """A page with rows of fields: the last one flush right, the others at their places."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    if name:
        canvas.setFont("Times-Bold", 16)
        canvas.drawString(LEFT, TOP + 30, name)
    canvas.setFont(FONT, size)
    y = TOP
    for *fields, number in rows:
        for x, text in fields:
            canvas.drawString(LEFT + x, y, text)
        canvas.drawRightString(RIGHT, y, str(number))
        y -= STEP
    if rule:
        canvas.line(rule, TOP + SIZE, rule, y + STEP - 4)
    for text in below:
        canvas.drawString(LEFT, y - 30, text)
        y -= STEP
    for _ in range(pages):
        canvas.showPage()
    canvas.save()
    return doctwill.load(path / "a.pdf")


def rows(titles, numbers):
    return [((0, title), number) for title, number in zip(titles, numbers)]


def lines(titles, numbers):
    return [f"{title}\t{number}" for title, number in zip(titles, numbers)]


def table(doc):
    """Whether the rows are those of a table."""
    return doc.tables or "\n|" in doc.content


def blocks(doc):
    return [b.strip() for b in doc.content.split("\n\n") if b.strip()]


@pytest.mark.parametrize("name", ["Contents", "Inhaltsverzeichnis", "Table des matières"])
def test_entries_below_the_name_of_contents_are_lines(tmp_path, name):
    doc = draw(tmp_path, rows(TITLES[:4], PAGES), name)
    title, *entries = blocks(doc)
    assert title.lstrip("# ") == name
    assert entries == lines(TITLES[:4], PAGES)
    assert not table(doc)


def test_a_section_and_its_number_are_one_entry(tmp_path):
    numbers = ["1", "1.1", "1.2", "2", "2.1", "3"]
    fields = [((0, n), (36, title), page) for n, title, page in zip(numbers, TITLES, PAGES)]
    doc = draw(tmp_path, fields, "Contents")
    assert blocks(doc)[1:] == [f"{n} {line}" for n, line in zip(numbers, lines(TITLES, PAGES))]


def test_words_in_brackets_go_on_with_a_title(tmp_path):
    titles = [LONG[:63], "The Mill and the Bakery", "(and What Became of Them)", *TITLES[2:5]]
    want = lines([titles[0], " ".join(titles[1:3]), *titles[3:]], [3, 7, 9, 12, 17])
    doc = draw(tmp_path, rows(titles, [3, "", 7, 9, 12, 17]), "Contents")
    assert blocks(doc)[1:] == want


def test_a_title_of_two_lines_has_one_number(tmp_path):
    long = ["How the Miller and His Three Daughters Rebuilt the Wheel after", "the Flood of That Year"]
    fields = rows([TITLES[0], *long, *TITLES[2:5]], [3, "", 7, 9, 12, 17])
    want = lines([TITLES[0], " ".join(long), *TITLES[2:5]], [3, 7, 9, 12, 17])
    assert blocks(draw(tmp_path, fields, "Contents"))[1:] == want


def test_long_titles_have_their_number_on_the_second_line(tmp_path):
    figures, pages = range(10, 17), [15, 16, 17, 19, 22, 24, 27]
    titles = [line for n in figures for line in (f"Figure {n}: {LONG}", f"the Flood of 18{n}")]
    doc = draw(tmp_path, rows(titles, [n for page in pages for n in ("", page)]), pages=30, size=7.5)
    want = [f"Figure {n}: {LONG} the Flood of 18{n}\t{page}" for n, page in zip(figures, pages)]
    assert blocks(doc) == want


def test_the_last_title_can_go_on_below_its_number(tmp_path):
    fields = rows([*TITLES[:4], LONG, "the Flood of That Year"], [3, 5, 9, 12, 17, ""])
    want = [*lines(TITLES[:4], [3, 5, 9, 12]), f"{LONG} the Flood of That Year\t17"]
    assert blocks(draw(tmp_path, fields, "Contents", size=7.5))[1:] == want


def test_a_part_without_a_page_stands_by_itself(tmp_path):
    fields = rows(
        ["Before the War", *TITLES[:3], "After the War", *TITLES[4:7]], ["", 3, 5, 9, "", 12, 17, 21]
    )
    want = [
        "Before the War",
        *lines(TITLES[:3], [3, 5, 9]),
        "After the War",
        *lines(TITLES[4:7], [12, 17, 21]),
    ]
    assert blocks(draw(tmp_path, fields, "Contents"))[1:] == want


def test_contents_go_on_without_a_name(tmp_path):
    # Ten numbers that never fall, all of them pages of the file.
    doc = draw(tmp_path, rows(TITLES, PAGES), pages=40)
    assert blocks(doc) == lines(TITLES, PAGES)


def test_numbers_beyond_the_last_page_are_values(tmp_path):
    doc = draw(tmp_path, rows(TITLES, PAGES), pages=20)
    assert table(doc)


def test_a_word_above_the_numbers_names_a_column(tmp_path):
    doc = draw(tmp_path, rows(["Village", *TITLES], ["Seats", *PAGES]), pages=40)
    assert table(doc)


def test_a_count_of_the_rows_is_no_page(tmp_path):
    doc = draw(tmp_path, rows(TITLES, range(1, 11)), pages=40)
    assert table(doc)


def test_a_price_list_stays_a_table(tmp_path):
    doc = draw(
        tmp_path, rows(["Coffee", "Tea", "Cake", "Soup of the Day"], [2, 3, 4, 7]), "Our Prices", pages=40
    )
    assert table(doc)


def test_a_table_with_a_drawn_line_stays_one(tmp_path):
    assert table(draw(tmp_path, rows(TITLES, PAGES), pages=40, rule=RIGHT - 30))


def test_contents_with_a_name_can_have_a_drawn_line(tmp_path):
    doc = draw(tmp_path, rows(TITLES, PAGES), "Contents", rule=RIGHT - 30)
    assert blocks(doc)[1:] == lines(TITLES, PAGES)


def test_words_can_stand_in_the_place_of_a_number(tmp_path):
    fields = rows([*TITLES[:5], "Map of the River", "Plan of the Mill"], [*PAGES[:5], *2 * ["in the pocket"]])
    want = [
        *lines(TITLES[:5], PAGES),
        *(f"{t}\tin the pocket" for t in ("Map of the River", "Plan of the Mill")),
    ]
    assert blocks(draw(tmp_path, fields, "Contents"))[1:] == want


def test_the_head_of_a_page_above_the_numbers_is_no_name_for_them(tmp_path):
    doc = draw(tmp_path, rows(["OFFICIAL GAZETTE", *TITLES[:5]], ["No. 131", *PAGES]), "Contents")
    assert blocks(doc)[-5:] == lines(TITLES[:5], PAGES)


def test_a_long_title_can_reach_the_longest_number(tmp_path):
    """The number of a range begins further left than the first line of a title ends."""
    first = "Letters to the Baker, the Miller, the Smith, the Weaver, the Tailor, and"
    fields = [((0, t), n) for t, n in zip([*TITLES[:4], first, "to Others"], [3, 5, 9, 12, "", "155–158"])]
    want = [*lines(TITLES[:4], [3, 5, 9, 12]), f"{first} to Others\t155–158"]
    assert blocks(draw(tmp_path, fields, "Contents"))[1:] == want


def test_a_list_of_figures_can_follow_the_contents(tmp_path):
    fields = rows([*TITLES[:4], "Figures", *TITLES[4:8]], [3, 9, 17, 30, "", 4, 8, 15, 28])
    want = [*lines(TITLES[:4], [3, 9, 17, 30]), "Figures", *lines(TITLES[4:8], [4, 8, 15, 28])]
    assert blocks(draw(tmp_path, fields, "Contents"))[1:] == want


def test_a_word_for_the_page_can_stand_above_the_numbers(tmp_path):
    doc = draw(tmp_path, rows(["Subject", *TITLES[:4]], ["Page", *PAGES]), "Contents")
    assert blocks(doc)[1:] == ["Subject\tPage", *lines(TITLES[:4], PAGES)]


@pytest.mark.parametrize("whole", [False, True], ids=["painted", "replacement"])
@pytest.mark.parametrize("separate", [False, True], ids=["rows", "one-tag"])
def test_one_replacement_dot_can_describe_a_whole_leader(tmp_path, whole, separate):
    runs = [b"/H1 <</MCID 0>> BDC " + t(62, 64, "Contents", 18, b"F2") + b" EMC"]
    titles = ["Harbour signals", "Boat insurance", "Station rules", "Annexes"]
    numbers = [8, 14, 23, 35]
    rows = []
    for i, (title, number) in enumerate(zip(titles, numbers, strict=True), start=1):
        y = 100 + 16 * i
        dots = b"".join(t(198 + j * 5, y, ".", 10) for j in range(23))
        if whole:
            dots = b"/Span <</ActualText (.)>> BDC " + dots + b" EMC\n"
        rows.append(t(62, y, f"{i}. {title}", 10) + dots + t(330, y, str(number), 10))
    if separate:
        rows = [b"".join(rows)]
    for i, row in enumerate(rows, start=1):
        runs.append(b"/P <</MCID %d>> BDC " % i + row + b" EMC")
    path = tagged_page(tmp_path / "dots.pdf", b"\n".join(runs), range(len(runs)), roles={0: b"H1"})
    lines = [line for line in doctwill.load(path).content.splitlines() if line]
    assert lines[1:] == [
        f"{i}. {title}\t{number}"
        for i, (title, number) in enumerate(zip(titles, numbers, strict=True), start=1)
    ]


@pytest.mark.parametrize("cells", [True, False], ids=["tag-per-cell", "shared-tag"])
def test_a_table_of_words_under_contents_keeps_its_fields(tmp_path, cells):
    labels = ["Harbour signals", "Boat insurance", "Station rules", "Annexes"]
    numbers = [8, 14, 23, 35]
    lines = [t(62, 64, "Contents", 16, b"F2")]
    for i, (label, number) in enumerate(zip(labels, numbers, strict=True)):
        lines.append(t(62, 112 + 15 * i, label + " " + "." * 24 + f" {number}", 10))
    rows = [
        ["Laws:", "HA: Harbour act", "PA: Pilots act"],
        ["Offices:", "CO: Customs", "MO: Main office"],
        ["Types:", "BT: Boat", "PL: Platform"],
    ]
    fields = [
        t(x, 244 + 12 * i, field, 10)
        for i, row in enumerate(rows)
        for x, field in zip([62, 165, 306], row, strict=True)
    ]
    lines.extend(fields if cells else [b"".join(fields)])
    body = b"\n".join(b"/P <</MCID %d>> BDC " % i + line + b" EMC" for i, line in enumerate(lines))
    path = tagged_page(tmp_path / "key.pdf", body, range(len(lines)), roles={0: b"H1"})
    doc = doctwill.load(path)
    assert len(doc.tables) == 1
    assert (doc.tables[0]["rows"], doc.tables[0]["columns"]) == (3, 3)
    for row in rows:
        assert doc.content.count("| " + " | ".join(row) + " |") == 1
    assert all(f"{label}\t{n}" in doc.content for label, n in zip(labels, numbers, strict=True))


def test_a_tagged_table_of_contents_becomes_lines(tmp_path):
    entries = [[("TD", 0, title, ""), ("TD", 5, str(page), "")] for title, page in zip(TITLES, PAGES)]
    # The tags put the name behind the table.
    name = [[(60, 740, "Contents", 16)]]
    doc = doctwill.load(tagged_table(tmp_path / "a.pdf", [entries], attributes="", after=name))
    assert not table(doc)
    assert [b for b in blocks(doc) if "\t" in b] == lines(TITLES, PAGES)


def test_a_tagged_table_of_amounts_stays_one(tmp_path):
    amounts = [310, 85, 1204, 92, 47, 660, 15, 240, 38, 71]
    entries = [[("TD", 0, title, ""), ("TD", 5, str(sum_), "")] for title, sum_ in zip(TITLES, amounts)]
    name = [[(60, 740, "Costs of the Mill", 16)]]
    doc = doctwill.load(tagged_table(tmp_path / "a.pdf", [entries], attributes="", after=name))
    assert table(doc)


def test_the_lines_of_a_title_can_begin_further_left_than_the_first(tmp_path):
    first = "How the Miller of the Upper Village and His Three Daughters Rebuilt the"
    fields = [
        field
        for i, page in enumerate(PAGES[:6], 1)
        for field in (((20, f"{first} {TITLES[i]}"[: 74 + i]), ""), ((0, "and Dam after the Flood"), page))
    ]
    doc = draw(tmp_path, fields, "Contents", size=10)
    assert len(blocks(doc)) == 7
    assert all(line.endswith(f"and Dam after the Flood\t{n}") for line, n in zip(blocks(doc)[1:], PAGES))


def test_the_title_of_a_part_stays_apart_from_its_first_entry(tmp_path):
    """The number is painted behind both lines, so that they look like the lines of one field."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    canvas.drawString(LEFT, 760, "Contents")
    y, want = 730, []
    for i, part in enumerate(["The Village", "The Mill"]):
        canvas.setFont("Times-Bold", SIZE)
        canvas.drawString(LEFT, y, f"Part {i + 1}")
        canvas.drawString(LEFT + 60, y, part)
        canvas.setFont(FONT, SIZE)
        for title, page in zip(TITLES[4 * i : 4 * i + 4], PAGES[4 * i :]):
            y -= 14
            canvas.drawString(LEFT + 60, y, title)
            canvas.drawRightString(RIGHT, y, str(page))
        y -= 18
        want += [f"**Part {i + 1} {part}**", *lines(TITLES[4 * i : 4 * i + 4], PAGES[4 * i :])]
    canvas.save()
    assert blocks(doctwill.load(tmp_path / "a.pdf"))[1:] == want


def test_entries_without_a_number_stay_apart(tmp_path):
    """Close lines are those of a title only where they lead to its number."""
    parts, below = TITLES[:3], ["Oak and Elm", "Iron", "Water from the Brook"]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    canvas.drawString(LEFT, 760, "Contents")
    for i, (part, page) in enumerate(zip(parts, PAGES)):
        y = 730 - 90 * i
        canvas.drawString(LEFT, y, part)
        canvas.drawRightString(RIGHT, y, str(page))
        for j, line in enumerate(below):
            canvas.drawString(LEFT, y - 18 - 14 * j, line)
    canvas.save()
    want = [line for entry in lines(parts, PAGES) for line in (entry, *below)]
    assert blocks(doctwill.load(tmp_path / "a.pdf"))[1:] == want


def test_titles_go_on_below_their_numbers_where_small_letters_show_it(tmp_path):
    """The lines of a title stand closer than two entries, also a line that begins with a capital."""
    second = {0: "for the upper village", 1: "for the lower one", 3: "Wheels, Shafts and Stones"}
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    canvas.drawString(LEFT, 760, "Contents")
    y = 730
    for i, (title, page) in enumerate(zip(TITLES[:6], PAGES)):
        canvas.drawString(LEFT, y, title)
        canvas.drawRightString(RIGHT, y, str(page))
        if i in second:
            y -= 14
            canvas.drawString(LEFT + 8, y, second[i])
        y -= 20
    canvas.save()
    want = lines([f"{t} {second[i]}" if i in second else t for i, t in enumerate(TITLES[:6])], PAGES)
    assert blocks(doctwill.load(tmp_path / "a.pdf"))[1:] == want


def test_the_letter_of_an_entry_begins_no_line_that_goes_on(tmp_path):
    """Titles with the letters a), b) and c) stand below one with its number, and have their own."""
    titles = ["1. The Mill by the River", "a) The Flood of the Winter,", "the Ice and the Dam"]
    titles += ["b) The Repairs", "c) The Oven and", "the Barn", "d) The Second Wheel"]
    doc = draw(tmp_path, rows(titles, [12, "", 12, 13, "", 16, 18]), "Contents", pages=30)
    joined = [titles[0], " ".join(titles[1:3]), titles[3], " ".join(titles[4:6]), titles[6]]
    assert blocks(doc)[1:] == lines(joined, [12, 12, 13, 16, 18])


def test_titles_below_each_other_that_lead_to_no_number_stay_apart(tmp_path):
    """The widest of them has no room for the first word of the next one, and is no beginning of it."""
    parts = ["Boxes for the Shutters of Old Houses", "Boxes for New Ones", "Frames"]
    below = ["Installation-Box", "Installation-Box with a Screen of Zinc", "Installation-Box of Brick"]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    canvas.drawString(LEFT, 760, "Contents")
    y = 730
    for i, (part, page) in enumerate(zip(parts, PAGES)):
        canvas.setFont("Helvetica-Bold", SIZE)
        canvas.drawString(LEFT, y, part)
        canvas.drawRightString(RIGHT, y, str(page))
        canvas.setFont(FONT, SIZE)
        for line in below if i == 0 else []:
            y -= 20
            canvas.drawString(LEFT, y, line)
        y -= 20
    canvas.save()
    found = [line.replace("**", "") for line in blocks(doctwill.load(tmp_path / "a.pdf"))]
    entries = lines(parts, PAGES)
    assert found[1:] == [entries[0], *below, *entries[1:]]


@pytest.mark.parametrize("name", ["Contents", "Contents 2015", None])
def test_numbers_painted_as_a_column_of_their_own_go_behind_their_titles(tmp_path, name):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    if name:
        canvas.drawString(LEFT, 760, name)
    # Two lines for each title: only the first one has a number beside it.
    authors = [f"by the Miller of {title}" for title in reversed(TITLES)]
    for i, (title, author) in enumerate(zip(TITLES, authors)):
        canvas.drawString(LEFT, 730 - 36 * i, title)
        canvas.drawString(LEFT, 717 - 36 * i, author)
    for i, page in enumerate(PAGES):
        canvas.drawRightString(RIGHT, 730 - 36 * i, str(page))
    for _ in range(40):
        canvas.showPage()
    canvas.save()
    whole = [f"{title} {author}" for title, author in zip(TITLES, authors)]
    want = [name] * bool(name) + lines(whole, PAGES)
    assert blocks(doctwill.load(tmp_path / "a.pdf")) == want


def test_such_numbers_stand_beside_the_lines_of_a_field_too(tmp_path):
    """The parts of a book with their numbers, and below each of them the titles in the same field."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    canvas.drawString(LEFT + 40, 760, "Contents")
    want, places, y = [], [], 730
    for i, part in enumerate(["Letters", "Laws", "Building", "Trade"]):
        canvas.drawString(LEFT, y, f"{i + 1})")
        titles = [part, *(f"- {title}" for title in TITLES[2 * i : 2 * i + 2])]
        for j, title in enumerate(titles):
            canvas.drawString(LEFT + 30, y, title)
            places.append((y, 4 + 5 * i + j))
            want.append(f"{i + 1}) {title}\t{4 + 5 * i}" if j == 0 else f"{title}\t{4 + 5 * i + j}")
            y -= 14
        y -= 14
    canvas.drawRightString(RIGHT, 745, "Page")
    for y, number in places:
        canvas.drawRightString(RIGHT, y, str(number))
    canvas.save()
    found = [line for line in doctwill.load(tmp_path / "a.pdf").content.splitlines() if "\t" in line]
    assert found == want


def together(titles, numbers):
    """Entries that one tag holds: a tab before each number, and the next line below."""
    width = RIGHT - LEFT
    return "".join(
        f"{title}) Tj {width} 0 Td ({page}) Tj {-width} -{STEP} Td (" for title, page in zip(titles, numbers)
    )


def test_entries_that_share_a_tag_are_lines(tmp_path):
    parts = [together(TITLES[:5], PAGES), together(TITLES[5:], PAGES[5:])]
    places = [(LEFT, 680), (LEFT, 680 - 5 * STEP)]
    page = [("H1", "Contents", LEFT, 720), *(("P", part, *place) for part, place in zip(parts, places))]
    name, *entries = tagged(tmp_path, page)
    assert name.lstrip("# ") == "Contents"
    assert entries == lines(TITLES, PAGES)


def test_tagged_contents_can_go_on_without_a_name(tmp_path):
    """Leaders show them where one tag holds two entries, and the second one begins with a blank."""
    led = [f"{title} {'.' * 60} {page}) Tj 252 0 Td ( " for title, page in zip(TITLES, PAGES)]
    below = f") Tj -252 -{STEP} Td ( ) Tj 18 0 Td ("
    tags = [("P", below.join(led[i : i + 2]), LEFT, 700 - i * STEP) for i in range(0, 10, 2)]
    assert tagged(tmp_path, tags) == lines(TITLES, PAGES)


def test_the_tags_of_a_page_with_a_few_entries_are_kept(tmp_path):
    """The order of the tags is the one to read in, and here they put the box at the side last."""
    text = [f"The {title} is the subject of this part of the letter." for title in TITLES[:6]]
    page = [("P", line, LEFT + 150, 700 - 40 * i) for i, line in enumerate(text)]
    box = [("H1", "Contents", LEFT, 700), ("P", together(TITLES[:3], PAGES), LEFT, 680)]
    assert tagged(tmp_path, [*page, *box])[:6] == text


def test_numbers_that_the_tags_set_apart_go_behind_their_titles(tmp_path):
    parts = [
        part
        for i, (title, page) in enumerate(zip(TITLES, PAGES))
        for part in (("P", title, LEFT, 680 - 24 * i), ("P", str(page), RIGHT, 680 - 24 * i))
    ]
    name, *entries = tagged(tmp_path, [("H1", "Contents"), *parts])
    assert name.lstrip("# ") == "Contents"
    assert entries == lines(TITLES, PAGES)


def test_leaders_that_the_tags_set_apart_go_behind_their_titles(tmp_path):
    parts = [
        part
        for i, (title, page) in enumerate(zip(TITLES[:4], PAGES))
        for part in (
            ("H1", f"{title} ........", LEFT, 680 - 24 * i),
            ("H1", f"............... {page}", LEFT + 200, 680 - 24 * i),
        )
    ]
    name, *entries = tagged(tmp_path, [("H1", "Contents"), *parts])
    assert name == "# Contents"
    assert entries == lines(TITLES[:4], PAGES)


def test_the_numbers_of_the_lines_of_a_letter_stay_apart(tmp_path):
    text = [
        "The Miller asks the Court to say who owns the wheel,",
        "and to order that the water of the brook",
        "runs to the mill again until the end of the winter;",
        "he has paid for the wheel and for the oven,",
        "as the letters of the last two years show,",
        "and nobody has answered them.",
        "The Village says that the brook is its own;",
        "it has built the bridge and the bank,",
    ]
    parts = [("P", part) for i, line in enumerate(text, 1) for part in (str(i), line)]
    assert not any("\t" in line for line in tagged(tmp_path, parts))


COLUMNS = [
    ("The Upper Village", ["The brook runs past the", "old church and the inn."]),
    ("The Lower Village", ["Two bridges lead to", "the market."]),
    ("The Hills", ["No road goes there", "in the winter."]),
]


@pytest.mark.parametrize("below", [False, True])
def test_columns_of_text_that_stand_close_to_contents_keep_their_order(tmp_path, below):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    top = 540 if below else TOP
    for x, (title, text) in zip((72, 220, 390), COLUMNS):
        canvas.setFont("Times-Bold", 14)
        canvas.drawString(x, top, title)
        canvas.setFont(FONT, SIZE)
        for i, line in enumerate(text):
            canvas.drawString(x, top - 18 - 12 * i, line)
    y = 700 if not below else TOP
    canvas.setFont("Times-Bold", 14)
    canvas.drawString(LEFT, y, "Contents")
    canvas.setFont(FONT, SIZE)
    for i, (title, page) in enumerate(zip(TITLES, PAGES), 1):
        canvas.drawString(LEFT, y - 4 - 16 * i, title)
        canvas.drawRightString(RIGHT, y - 4 - 16 * i, str(page))
    for _ in range(max(PAGES)):
        canvas.showPage()
    canvas.save()
    found = [line.lstrip("# ") for line in blocks(doctwill.load(tmp_path / "a.pdf"))]
    contents = ["Contents", *lines(TITLES, PAGES)]
    columns = [part for title, text in COLUMNS for part in (title, " ".join(text))]
    assert found == (contents + columns if below else columns + contents)


def test_a_number_above_its_title_is_none_of_the_title_before_it(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Times-Bold", 16)
    canvas.drawString(LEFT, 740, "Contents")
    for i, (title, page) in enumerate(zip(TITLES[:6], PAGES)):
        canvas.setFont("Times-Bold", 20)
        canvas.drawString(LEFT, 700 - 60 * i, str(page))
        canvas.setFont(FONT, SIZE)
        canvas.drawString(LEFT, 674 - 60 * i, title)
    canvas.save()
    found = blocks(doctwill.load(tmp_path / "a.pdf"))
    assert found == [
        "# Contents",
        *(x for title, page in zip(TITLES[:6], PAGES) for x in (f"**{page}**", title)),
    ]


@pytest.mark.parametrize("numbers_first", [False, True])
def test_numbers_below_their_titles_are_none_of_the_column_before(tmp_path, numbers_first):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Times-Bold", 16)
    canvas.drawString(LEFT, 740, "Contents")
    canvas.setFont(FONT, 9)
    known = dict(zip([*TITLES, "The Dam", "The Brook"], (6, 9, 10, 11, 12, 14, 17, 18, 20, 22, 25, 27)))
    titles, numbers = [], []
    for i, (title, page) in enumerate(known.items()):
        # Each column begins half a step lower, so its numbers stand on the lines of other titles.
        x, y = LEFT + 170 * (i // 4), 700 - 22 * (i % 4) - 11 * (i // 4)
        titles.append((x, y, title))
        numbers.append((x, y - 11, str(page)))
    for part in (numbers, titles) if numbers_first else (titles, numbers):
        for place in part:
            canvas.drawString(*place)
    for _ in range(30):
        canvas.showPage()
    canvas.save()
    text = doctwill.load(tmp_path / "a.pdf").content
    lines = [line.split("\t") for line in text.splitlines()]
    assert not [line for line in lines if len(line) > 1 and str(known.get(line[0])) != line[1]]
    assert all(title in text for title in known)


@pytest.mark.parametrize("numbers_first", [False, True])
def test_numbers_in_front_of_titles_are_none_of_a_text_beside_them(tmp_path, numbers_first):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    text = [
        "The mill stands where the",
        "river leaves the forest and",
        "turns a wheel of oak that",
        "was built by the father of",
        "the miller. In dry summers",
        "it stands still for weeks.",
    ]
    canvas.setFont("Times-Bold", 14)
    canvas.drawString(270, 740, "Contents")
    canvas.setFont(FONT, 11)

    def numbers():
        for i, page in enumerate(PAGES[:6]):
            canvas.drawRightString(290, 700 - 12 * i, str(page))

    if numbers_first:
        numbers()
    for x, lines in ((300, TITLES[:6]), (72, text)):
        for i, line in enumerate(lines):
            canvas.drawString(x, 700 - 12 * i, line)
    if not numbers_first:
        numbers()
    canvas.save()
    content = doctwill.load(tmp_path / "a.pdf").content
    assert " ".join(text) in content
    assert "\t" not in content
