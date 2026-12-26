"""A title in bold type of the size of the text heads its section. Stressed words, labels and heads do not."""

from textwrap import wrap

import doctwill
import pytest
from test_pdf_order import inventory, t
from test_pdf_order import page as prepare_display
from test_pdf_paint import canvas
from test_pdf_section_numbers import BODY, headings

TEXT = [(line, False) for line in BODY]


def page_of(path, parts, *, leading=14, size=11):
    """Pages of paragraphs: a list of lines of (words, bold) for each, 11 point. Bold can be a size as well."""
    page = canvas(path)
    y = 740
    for lines in parts:
        if y < 72 + leading * len(lines):
            page.showPage()
            y = 740
        for words, bold in lines:
            large = bold if bold > 1 else size
            page.setFont("Helvetica-Bold" if bold else "Helvetica", large)
            page.drawString(72, y, words)
            y -= max(leading, large + 3)
        y -= leading
    page.save()
    return path


def levels(path):
    """The headings of a file with their levels."""
    lines = doctwill.load(path).content.split("\n")
    heads = [line.split(" ", 1) for line in lines if line.startswith("#")]
    return [(words, len(marks)) for marks, words in heads]


@pytest.mark.parametrize("apart", [True, False])
def test_a_bold_line_over_running_text_is_a_heading(tmp_path, apart):
    """With an empty line below it, and right above the text."""
    titles = [
        "Study population",
        "WHAT WE FOUND",
        "How do the boats leave the harbour?",
        "Reports of damage:",
        "Letters | Lettres",
        "Boats of the Town by James C. Poe",
    ]
    parts = []
    for title in titles:
        parts += [[(title, True)], TEXT] if apart else [[(title, True), *TEXT]]
    assert headings(page_of(tmp_path / "bold.pdf", parts)) == titles


@pytest.mark.parametrize("gap", [20, 24, 32])
@pytest.mark.parametrize("control", [False, True])
def test_two_short_calls_in_display_type_are_independent_headings(tmp_path, gap, control):
    titles = ["Talk to the crew.", "They can advise you!"]
    body = b"".join(t(72, 300 + 14 * i, line, 10) for i, line in enumerate(BODY * 3))
    lead = b"/Span <</ActualText <FEFF0007>>> BDC " + t(48, 200, " ", 10) + b" EMC\n"
    displayed = b"".join(t(72, 200 + gap * i, line, 18, b"F2") for i, line in enumerate(titles))
    path = prepare_display(tmp_path / "calls.pdf", (lead if control else b"") + displayed + body)
    assert headings(path) == titles
    assert "\x07" not in doctwill.load(path).content


@pytest.mark.parametrize("bold", [False, True])
def test_a_stanza_above_the_prose_is_not_a_series_of_headings(tmp_path, bold):
    stanza = ["Where is the light?", "Over the hill.", "Beyond the night.", "Shining still!"]
    body = b"".join(t(72, 330 + 14 * i, line, 10) for i, line in enumerate(BODY * 3))
    font = b"F2" if bold else b"F1"
    lines = b"".join(t(72, 200 + 22 * i, line, 18, font) for i, line in enumerate(stanza))
    path = prepare_display(tmp_path / "stanza.pdf", lines + body)
    assert not headings(path)
    text = doctwill.load(path).content
    assert all(line in text for line in stanza)


@pytest.mark.parametrize("size", [13, 17])
@pytest.mark.parametrize("wrapped", [False, True])
@pytest.mark.parametrize("blank", ["none", "space", "tab"])
def test_a_blank_before_the_first_words_keeps_the_heading_level(tmp_path, size, wrapped, blank):
    def body(top):
        return b"".join(t(72, top + 14 * i, line, 10) for i, line in enumerate(BODY * 2))

    title = ["Opening hours and prices"]
    if wrapped:
        title.append("for the evening classes")
    shown = b"".join(t(72, 222 + i * 1.2 * size, line, size, b"F2") for i, line in enumerate(title))
    lead = b""
    if blank == "space":
        lead = t(67, 222, " ", 10)
    elif blank == "tab":
        for x, tag in [(61, b"0007"), (67, b"0009")]:
            lead += b"/Span <</ActualText <FEFF" + tag + b">>> BDC " + t(x, 222, " ", 10) + b" EMC\n"
    path = prepare_display(tmp_path / "tab.pdf", body(61) + lead + shown + body(298))
    assert headings(path) == [" ".join(title)]
    assert "\x07" not in doctwill.load(path).content


def article(top):
    return b"".join(t(72, top + 13 * i, text, 10) for i, text in enumerate(BODY * 2))


@pytest.mark.parametrize("offset", [0, 1])
@pytest.mark.parametrize("size", [10, 13], ids=["body", "display"])
def test_a_rejected_reading_can_still_supply_the_level_of_a_display_line(tmp_path, offset, size):
    fields = [["North", "Point", "City"], ["East", "Route", "Elm"], ["West", "Cove", "Sea"]]
    # The producer returns to finish the middle row and column last.
    runs = []
    for i, row in enumerate(fields):
        x = 42
        for j, word in enumerate(row):
            runs.append((i, j, t(x, 78 + 18 * i + offset * (j % 2), word, 10)))
            x += 5 * len(word) + 9
    runs.sort(key=lambda r: (r[0] % 2, r[1] % 2, r[1], r[0]))
    upper = b"".join(run for _, _, run in runs)
    sign = b"/Span <</ActualText <FEFF0007>>> BDC " + t(50, 335, " ", 10) + b" EMC\n"
    title = "A short guide to the routes along the coast in summer"
    before = t(72, 347, "General information", 13) + t(72, 370, BODY[0], 10)
    section = t(72, 410, title, size) + article(438)
    tail = t(72, 546, "Travelling on foot", 13) + article(573)
    path = prepare_display(tmp_path / "layers.pdf", upper + sign + before + section + tail)
    text = doctwill.load(path).content
    assert (title in headings(path)) == (size == 13)
    assert text.count(title) == 1 and "\x07" not in text
    assert all(" ".join(row) in text for row in fields)


@pytest.mark.parametrize("form", ["beside", "two-lines"])
@pytest.mark.parametrize("marked", [False, True])
def test_a_reading_that_keeps_the_table_also_keeps_an_independent_title(tmp_path, form, marked):
    upper = inventory(False, ruled=False, marked=marked)
    sign = b"/Span <</ActualText <FEFF0007>>> BDC " + t(54, 355, " ", 10) + b" EMC\n"
    size = 11 if form == "beside" else 13
    before = t(72, 362, "General information", size, b"F2") + t(72, 385, BODY[0], 10)
    title = "Hours for visiting teams"
    if form == "beside":
        section = t(72, 416, title, size, b"F2") + t(490, 416, "Map 3", 9) + article(434)
    else:
        section = t(72, 416, "Hours for", size, b"F2")
        section += t(72, 432, "visiting teams", size, b"F2") + article(450)
    tail = t(72, 566, "Directions to the pier", size, b"F2") + article(596)
    path = prepare_display(tmp_path / "repairs.pdf", upper + sign + before + section + tail)
    doc = doctwill.load(path)
    assert title in headings(path)
    assert doc.content.count(title) == 1 and "\x07" not in doc.content
    assert "| Commercial aircraft programs | 67,702 | 68,106 |" in doc.content
    if form == "beside":
        assert doc.content.count("Map 3") == 1 and "Map 3" not in headings(path)


def test_the_numbers_of_articles_and_parts_belong_to_their_titles(tmp_path):
    titles = [
        "§ 3 Scope of the rules",
        "(b) Boats of other harbours",
        "ii. Pilots",
        "3-1 Fees",
        "A) Signals",
        "Appendix A. Letters of the captains",
        "Kapitel V. Der Hafen",
    ]
    parts = [part for title in titles for part in ([(title, True)], TEXT)]
    assert headings(page_of(tmp_path / "articles.pdf", parts)) == titles


def test_a_bold_title_of_two_lines_is_one_heading(tmp_path):
    title = [
        ("Correspondence between the administration of the harbour and the captains of the", True),
        ("boats in the years after 1950", True),
    ]
    path = page_of(tmp_path / "long.pdf", [TEXT, title, TEXT, TEXT])
    assert headings(path) == [" ".join(words for words, _ in title)]


def test_stressed_words_are_no_headings(tmp_path):
    parts = [
        # A stressed sentence goes on in the next line.
        [
            ("Nobody had expected that the harbour office would answer", True),
            ("within two days.", False),
            *TEXT,
        ],
        [("Please note.", True), *TEXT],
        [("The committee, its members and the people of the town,", True), *TEXT],
        [("see page 12", True), *TEXT],
        [("Table 3: Boats in the harbour", True), *TEXT],
        [("harbour@example.org", True), *TEXT],
        [("(in thousands of tons)", True), *TEXT],
        [("Jane Doe*", True), *TEXT],
        [("Jane A. B. Doe and John E. Roe", True), *TEXT],
        [("Capt. John E. Roe, Pilot", True), *TEXT],
        [("Letters | 12", True), *TEXT],
        [("The harbour office gives out these papers to all who ask for them:", True), *TEXT],
    ]
    assert headings(page_of(tmp_path / "stressed.pdf", parts)) == []


def numbered(path, parts):
    """A page of parts: a number in the weight of the text with a title in bold type, or "table", or "text"."""
    page = canvas(path)
    y = 760
    for part in ["text", *parts, "text"]:
        if part == "table":
            for row in (("Boat", "Harbour", "Crew"), ("Anna", "Kiel", "12"), ("Berta", "Bremen", "7")):
                for x, words in zip((72, 220, 368), row, strict=True):
                    page.rect(x, y - 6, 148, 18)
                    page.drawString(x + 4, y, words)
                y -= 18
            y -= 30
        elif part == "text":
            for i, line in enumerate(BODY):
                page.drawString(72, y - 14 * i, line)
            y -= 14 * len(BODY) + 14
        else:
            number, words = part
            page.drawString(72, y, number)
            # A number has a wider space behind it than a word.
            end = 72 + page.stringWidth(number, "Helvetica", 11) + (8 if number[:1].isdigit() else 3)
            page.setFont("Helvetica-Bold", 11)
            page.drawString(end, y, words)
            page.setFont("Helvetica", 11)
            y -= 18
    page.save()
    return path


def test_the_number_of_a_title_can_have_the_weight_of_the_text(tmp_path):
    """Behind the number of a section bold words are a title above a table as well."""
    boats, north, people = "Boats of the town", "Harbours of the north", "Study population"
    parts = [("2.1", boats), "table", ("Chapter 3.", north), "table", ("4.", people), "text"]
    path = numbered(tmp_path / "light.pdf", parts)
    assert headings(path) == [f"2.1 {boats}", f"Chapter 3. {north}", f"4. {people}"]


@pytest.mark.parametrize("sign", ["§", "D", "IV", "B."])
def test_the_sign_before_a_title_can_have_the_weight_of_the_text(tmp_path, sign):
    words = "7 Rules of the harbour" if sign == "§" else "Rules of the harbour"
    path = numbered(tmp_path / "sign.pdf", [(sign, words), "text"])
    assert headings(path) == [f"{sign} {words}"]


@pytest.mark.parametrize(
    "parts",
    [
        # A list of contents.
        [("2.1", "Boats of the town"), ("2.2", "Harbours of the north"), ("2.3", "Crew"), "table"],
        # An item with its label.
        [("2.", "Name of the boat:"), "text"],
        # The number of a page, or of a line.
        [("14", "Boats of the town"), "text"],
        # The sign of an item.
        [("o", "Ropes and sails"), "text"],
        # The words go on in the next line.
        [("2.1", "Letters to the office of the"), ("", "Harbour"), "table"],
        [("2.1", "Letters to the office"), ("", "And its Harbour"), "table"],
    ],
)
def test_bold_words_behind_a_light_number_are_not_always_a_title(tmp_path, parts):
    assert headings(numbered(tmp_path / "light.pdf", parts)) == []


def test_a_star_of_the_page_is_not_lost(tmp_path):
    path = page_of(tmp_path / "star.pdf", [[("Weight * price of the boats", True)], TEXT])
    assert "Weight * price of the boats" in doctwill.load(path).content


def test_slanted_words_behind_bold_ones_are_not_bold(tmp_path):
    path = tmp_path / "slanted.pdf"
    page = canvas(path)
    page.setFont("Helvetica-BoldOblique", 11)
    page.drawString(72, 740, "Lead office")
    end = 72 + page.stringWidth("Lead office", "Helvetica-BoldOblique", 11)
    page.setFont("Helvetica-Oblique", 11)
    page.drawString(end, 740, ": Harbour of the north")
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY):
        page.drawString(72, 712 - 14 * i, line)
    page.save()
    assert headings(path) == []


@pytest.mark.parametrize("size", [11, 16])
def test_a_star_within_a_word_or_a_number_stays_in_its_title(tmp_path, size):
    titles = ["Splitter in a mini box (45*10)", "For all Kandidat*innen", "A box of 45*10 in one of 60*20"]
    parts = [part for words in titles for part in ([(words, size)], TEXT)]
    found = headings(page_of(tmp_path / "stars.pdf", parts))
    assert [title.replace("\\*", "*") for title in found] == titles
    # Without a backslash the two stars of the last one would be the marks of italic type.
    assert found[2] == "A box of 45\\*10 in one of 60\\*20"


def test_a_value_behind_its_label_is_no_heading(tmp_path):
    path = tmp_path / "values.pdf"
    page = canvas(path)
    for i, (label, value) in enumerate([("Length of the boat:", "313.4"), ("Year", "1988"), ("Crew:", "17")]):
        y = 740 - 80 * i
        page.setFont("Helvetica-Bold", 11)
        page.drawString(72, y, label)
        end = 72 + page.stringWidth(f"{label} ", "Helvetica-Bold", 11)
        page.setFont("Helvetica", 11)
        page.drawString(end, y, value)
        for k, line in enumerate(BODY):
            page.drawString(72, y - 14 - 14 * k, line)
    page.save()
    assert headings(path) == []


def test_a_bold_line_over_a_few_words_is_one_if_other_titles_look_like_it(tmp_path):
    people = [
        part
        for name, office in [("Jane Doe", "Harbour master"), ("John Roe", "Pilot"), ("Ann Poe", "Clerk")]
        for part in ([(name, True)], [(office, False)])
    ]
    assert headings(page_of(tmp_path / "people.pdf", [TEXT, *people, TEXT])) == []
    titles = [[("Study population", True)], TEXT, [("Method of work", True)], TEXT]
    short = [[("Funding", True)], [("None.", False)]]
    path = page_of(tmp_path / "titles.pdf", [*titles, *short, TEXT])
    assert headings(path) == ["Study population", "Method of work", "Funding"]


def test_a_bold_line_over_the_addresses_of_the_authors_is_a_heading(tmp_path):
    """Each of them is a short paragraph of its own. Together they are the text below the title."""
    path = tmp_path / "authors.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 8)
    for n, line in enumerate(BODY):
        page.drawString(72, 740 - 10 * n, line)
    y = 720 - 10 * len(BODY)
    page.setFont("Helvetica-Bold", 8)
    page.drawString(72, y, "Author affiliations")
    addresses = [
        "Department of Harbours and Boats, Harbour Hospital, Leeds, UK",
        "School of Boats, Leeds, UK",
        "Pilots of the Town, Institute of the Lower River, Hull, UK",
    ]
    for n, address in enumerate(addresses, 1):
        page.setFont("Helvetica", 5.3)
        page.drawString(72, y - 10 * n + 3.6, str(n))
        page.setFont("Helvetica", 8)
        page.drawString(75, y - 10 * n, address)
    page.save()
    assert headings(path) == ["Author affiliations"]


NAMES = ["Boats of the town", "Letters of the captains", "Fees and fines", "Signals at night", "Pilots"]


def test_the_lines_of_a_list_are_no_headings(tmp_path):
    """A list of contents without page numbers: the later lines with the same words are the titles."""
    contents = [[(name, True)] for name in NAMES]
    sections = [part for name in NAMES for part in ([(name, True)], TEXT)]
    parts = [[("The harbour book", 18)], TEXT, *contents, TEXT, *sections]
    path = page_of(tmp_path / "contents.pdf", parts, leading=11, size=9)
    assert headings(path) == ["The harbour book", *NAMES]
    # Two titles above each other are no list.
    path = page_of(tmp_path / "two.pdf", [*sections, [("Letters", True)], [("Answers", True)], TEXT])
    assert headings(path) == [*NAMES, "Letters", "Answers"]


def test_titles_without_text_are_headings_where_the_same_page_shows_their_look(tmp_path):
    """The points of a meeting: some of them have a text, four in a row have none."""
    names = ["Call to order", "Letters", "Public input", "Reports", "Closed meeting"]
    first, *others = [[(f"{name}", True)] for name in names]
    path = page_of(tmp_path / "points.pdf", [first, TEXT, [("Minutes", True)], TEXT, *others, TEXT])
    assert headings(path) == ["Call to order", "Minutes", *names[1:]]


def test_a_name_below_a_signature_and_the_fields_of_a_form_are_no_headings(tmp_path):
    titles = [[("Study population", True)], TEXT, [("Method of work", True)], TEXT]
    office = ["The master of the harbour", "On behalf of the town", "And of its captains"]
    signature = [[(words, True) for words in office], [("Jane Doe", True)], [("(signed)", False)]]
    path = page_of(tmp_path / "signature.pdf", [*titles, *signature, TEXT])
    assert "Jane Doe" not in headings(path)
    fields = ["Contract: unlimited", "Hours: forty", "Place: the harbour", "Begin: in May"]
    path = page_of(tmp_path / "fields.pdf", [*titles, *[[(words, True)] for words in fields], TEXT])
    assert not set(headings(path)) & set(fields[:3])


@pytest.mark.parametrize("colon", ["", ":"])
def test_a_term_with_its_text_beside_it_is_no_heading(tmp_path, colon):
    path = tmp_path / "terms.pdf"
    page = canvas(path)

    def put(x, y, words, bold=False):
        page.setFont("Helvetica-Bold" if bold else "Helvetica", 11)
        page.drawString(x, y, words)

    for name in NAMES:
        put(72, 740, name, True)
        for i, line in enumerate(BODY):
            put(72, 726 - 14 * i, line)
        page.showPage()
    for i, term in enumerate(["Owner", "Boats", "Pilots", "Town"]):
        put(72, 740 - 28 * i, term + colon, True)
    for i in range(4):
        put(200, 740 - 28 * i, "the harbour office of the town, which rents its boats")
        put(200, 726 - 28 * i, "to all who ask for them, and which writes down each")
    page.save()
    assert headings(path) == NAMES


@pytest.mark.parametrize("words", ["C F G C", "D A D", "Œ Œ Œ Œ"])
def test_notes_are_no_heading(tmp_path, words):
    parts = [[(NAMES[0], True)], TEXT, [(words, True)], TEXT, [("Q / A", True)], TEXT]
    assert headings(page_of(tmp_path / "song.pdf", parts)) == [NAMES[0], "Q / A"]


def test_the_head_of_a_table_and_the_label_of_a_field_are_no_headings(tmp_path):
    path = tmp_path / "fields.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 11)
    for x, words in [(72, "Boat"), (220, "Harbour of departure"), (400, "Crew")]:
        page.drawString(x, 740, words)
    page.setFont("Helvetica", 11)
    for i, row in enumerate([("Anna", "Kiel", "12"), ("Berta", "Bremen", "7"), ("Clara", "Emden", "9")]):
        for x, words in zip([72, 220, 400], row, strict=True):
            page.drawString(x, 722 - 16 * i, words)
    page.setFont("Helvetica-Bold", 11)
    page.drawString(72, 600, "Name of the owner")
    page.setFont("Helvetica", 11)
    page.drawString(220, 600, "The committee of the town, which met on a quiet morning")
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 560 - 14 * i, line)
    page.save()
    assert headings(path) == []


def test_the_row_that_names_a_group_of_a_table_is_no_heading(tmp_path):
    """It stands between two rules, and from the lower one the lines between the next cells go down."""
    path = tmp_path / "groups.pdf"
    page = canvas(path)
    page.setLineWidth(0.7)
    y = 760

    def put(x, y, words, bold=False):
        page.setFont("Helvetica-Bold" if bold else "Helvetica", 11)
        page.drawString(x, y, words)

    for title in ("Study population", "Method of work"):
        put(72, y, title, True)
        for i, line in enumerate(BODY):
            put(72, y - 14 - 14 * i, line)
        y -= 40 + 14 * len(BODY)
    rules = [
        "The boats of this harbour leave",
        "in the morning and come back",
        "at night with all their nets.",
    ]
    page.line(72, y, 540, y)
    for group in ("Harbours of the north", "Harbours of the south", "Harbours of the islands"):
        put(306 - page.stringWidth(group, "Helvetica-Bold", 11) / 2, y - 14, group, True)
        y -= 20
        page.line(72, y, 540, y)
        for name in ("Kiel", "Aldby"):
            low = y - 50
            put(76, y - 28, name)
            put(450, y - 28, "26.2. to 6.3.")
            for i, line in enumerate(rules):
                put(204, y - 14 - 14 * i, line)
            page.line(200, y, 200, low)
            page.line(420, y, 420, low)
            page.line(72, low, 540, low)
            y = low
    page.save()
    assert headings(path) == ["Study population", "Method of work"]


def test_a_table_can_have_rules_that_are_parted_between_its_columns(tmp_path):
    path = tmp_path / "parted.pdf"
    page = canvas(path)
    page.setLineWidth(0.7)
    y = 760

    def put(x, y, words, bold=False):
        page.setFont("Helvetica-Bold" if bold else "Helvetica", 11)
        page.drawString(x, y, words)

    def rule(y):
        for x0, x1 in ((72, 420), (426, 480), (486, 540)):
            page.line(x0, y, x1, y)

    for title in ("Study population", "Method of work"):
        put(72, y, title, True)
        for i, line in enumerate(BODY):
            put(72, y - 14 - 14 * i, line)
        y -= 40 + 14 * len(BODY)
    rule(y)
    for group, people in (("Boats in the harbour", "town"), ("Boats of other harbours", "islands")):
        put(76, y - 14, group, True)
        y -= 20
        rule(y)
        put(76, y - 14, f"Boats that belong to the people of the {people} and leave")
        put(76, y - 28, "at night with all their nets, as the letters of the office say")
        for x, value in ((450, "37.28"), (510, "41.17")):
            put(x, y - 28, value)
        y -= 34
        rule(y)
    page.save()
    assert headings(path) == ["Study population", "Method of work"]


def test_the_words_of_a_stretched_line_belong_together(tmp_path):
    """The first of them is no title beside a column."""
    path = tmp_path / "stretched.pdf"
    page = canvas(path)
    y = 740
    for bold, plain in [
        (["Doe", "&", "Roe", "(2013)."], ["The", "Boats", "of"]),
        (["Poe", "(2016)."], ["The", "Quays", "of"]),
    ]:
        page.setFont("Helvetica", 11)
        for i, line in enumerate(BODY):
            page.drawString(72, y - 14 * i, line)
        y -= 14 * len(BODY)
        for i, word in enumerate([*bold, *plain]):
            page.setFont("Helvetica-Bold" if word in bold else "Helvetica", 11)
            page.drawString(72 + 72 * i, y, word)
        page.setFont("Helvetica", 11)
        page.drawString(72, y - 14, "Harbours in the North. The press of the town, second part of the work.")
        y -= 28
    for i, line in enumerate(BODY):
        page.drawString(72, y - 14 * i, line)
    page.save()
    assert headings(path) == []


def test_the_columns_of_a_page_have_their_own_titles(tmp_path):
    path = tmp_path / "columns.pdf"
    page = canvas(path)

    def paragraph(number):
        """The lines of a paragraph that no other one has."""
        lines = [""]
        for word in " ".join(f"{line[:-1]} {number} {line[:9]}." for line in BODY * 2).split():
            if page.stringWidth(f"{lines[-1]} {word}", "Helvetica", 10) > 230:
                lines.append("")
            lines[-1] = f"{lines[-1]} {word}".strip()
        return lines

    left = ["Study population", *paragraph(31), "Method of work", *paragraph(47)]
    right = [*paragraph(53), *paragraph(68), "What we found", *paragraph(74)]
    for x, column in [(60, left), (320, right)]:
        for i, line in enumerate(column):
            title = line in ("Study population", "Method of work", "What we found")
            page.setFont("Helvetica-Bold" if title else "Helvetica", 10)
            page.drawString(x, 740 - 13 * i, line)
    page.save()
    assert headings(path) == ["Study population", "Method of work", "What we found"]


@pytest.mark.parametrize("size", [9.5, 11])
@pytest.mark.parametrize("gap", [17, 26])
def test_aligned_bold_titles_stay_in_their_own_columns(tmp_path, size, gap):
    path = tmp_path / "aligned.pdf"
    page = canvas(path, size=(600, 800))
    titles = [["Safety precautions", "Metal shavings"], ["Materials issued", "Routine visits"]]
    expected = []
    for col, side in enumerate(["West", "East"]):
        x, y = 60 + col * (230 + gap), 740
        for part in range(3):
            start = f"{side}{part}"
            expected.append(start)
            words = f"{start} division received all the written comments. " + " ".join(BODY * 2)
            lines = [""]
            for word in words.split():
                if page.stringWidth(f"{lines[-1]} {word}".strip(), "Helvetica", 9.5) > 230:
                    if len(lines) == 6:
                        break
                    lines.append("")
                lines[-1] = f"{lines[-1]} {word}".strip()
            lines[-1] = " ".join(lines[-1].split()[:3]) + "."
            page.setFont("Helvetica", 9.5)
            for line in lines:
                page.drawString(x, y, line)
                y -= 12
            if part < 2:
                y -= 12
                page.setFont("Helvetica-Bold", size)
                page.drawString(x, y, titles[col][part])
                expected.append(titles[col][part])
                y -= 23
    page.save()
    assert headings(path) == titles[0] + titles[1]
    doc = doctwill.load(path)
    assert all(doc.content.count(word) == 1 for word in expected)
    assert sorted(expected, key=doc.content.index) == expected
    assert not doc.tables


def test_a_running_head_and_a_bold_page_have_no_headings(tmp_path):
    path = tmp_path / "running.pdf"
    page = canvas(path)
    for n in range(4):
        page.setFont("Helvetica-Bold", 11)
        page.drawString(72, 660, f"Report of the Harbour Committee {n + 7}")
        page.setFont("Helvetica", 11)
        for i, line in enumerate(BODY * 6):
            page.drawString(72, 630 - 14 * i, f"{line} {n}")
        page.showPage()
    page.setFont("Helvetica-Bold", 11)
    page.drawString(72, 740, "Notice to all")
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 712 - 14 * i, line)
    page.save()
    assert headings(path) == []


def test_a_bold_title_is_one_step_below_the_title_above_it(tmp_path):
    parts = []
    for chapter in ("The Harbour", "The Town"):
        parts.append([(chapter, 18)])
        for title in ("Study population", "Method of work"):
            parts += [[(title, True)], TEXT]
    assert levels(page_of(tmp_path / "levels.pdf", parts)) == [
        ("The Harbour", 1),
        ("Study population", 2),
        ("Method of work", 2),
        ("The Town", 1),
        ("Study population", 2),
        ("Method of work", 2),
    ]


def test_the_number_of_a_bold_title_gives_its_level(tmp_path):
    titles = ["1. Introduction", "1.1 Background", "1.2 Aims", "2. Methods", "2.1 Boats", "3. Results"]
    parts = [part for title in titles for part in ([(title, True)], TEXT)]
    found = levels(page_of(tmp_path / "numbers.pdf", parts))
    assert found == [(title, 1 if title[1:3] == ". " else 2) for title in titles]


def test_numbered_titles_with_or_without_a_space_share_their_levels(tmp_path):
    titles = ["1.Design", "1.1. Soil", "1.2.Water", "1.2.1.Depth", "2.Observations", "2.1.Salinity"]
    parts = [part for title in titles for part in ([(title, True)], TEXT)]
    found = levels(page_of(tmp_path / "sections.pdf", parts))
    assert found == list(zip(titles, [1, 2, 2, 3, 1, 2], strict=True))


def test_capitals_stand_above_small_letters(tmp_path):
    titles = ["WHAT WE DID", "Study population", "Method of work", "WHAT WE FOUND", "Boats", "Letters"]
    parts = [part for title in titles for part in ([(title, True)], TEXT)]
    found = levels(page_of(tmp_path / "capitals.pdf", parts))
    assert found == [(title, 1 if title.isupper() else 2) for title in titles]


def test_the_same_look_has_the_same_level_through_the_file(tmp_path):
    """Its level says what stands above it, not how large its letters are."""
    parts = [[("Letters of the Harbour", 24)]]
    want = [("Letters of the Harbour", 1)]
    for part in ("The boats", "The people"):
        parts.append([(part, 14)])
        want.append((part, 2))
        for title in ("How they came", "How they left"):
            parts += [[(title, 12)], TEXT]
            want.append((title, 3))
    assert levels(page_of(tmp_path / "sizes.pdf", parts)) == want
    # The first part has one step less.
    parts, want = [*parts[:1], parts[2], TEXT, *parts[1:]], [want[0], want[2], *want[1:]]
    assert levels(page_of(tmp_path / "steps.pdf", parts)) == want


def test_a_single_line_in_large_letters_heads_no_others(tmp_path):
    titles = ["The boats", "The people", "The nets"]
    parts = [[("Letters of the Harbour", 24)]]
    parts += [part for title in titles for part in ([(title, 14)], TEXT)]
    parts[3:3] = [[("Order now", 18)], TEXT]
    found = dict(levels(page_of(tmp_path / "single.pdf", parts)))
    assert found == {"Letters of the Harbour": 1, "Order now": 2} | dict.fromkeys(titles, 2)


def test_a_small_line_above_the_title_of_the_file_is_one_step_below_it(tmp_path):
    parts = [[("Original Article", 12)], [("Letters of the Harbour", 24)]]
    for title in ("The boats", "The people"):
        parts += [[(title, 14)], TEXT]
    found = dict(levels(page_of(tmp_path / "kind.pdf", parts)))
    assert found == {"Original Article": 2, "Letters of the Harbour": 1, "The boats": 2, "The people": 2}


@pytest.mark.parametrize("kind", ["in one place", "in several places", "numbered"])
def test_a_word_above_every_page_heads_no_others(tmp_path, kind):
    """In one place its copies leave the text, elsewhere they stay as text. With a number it is the title
    of a part."""
    path = tmp_path / "article.pdf"
    page = canvas(path)
    want = []
    for titles in (["The boats"], ["Nets", "Crews"], ["Quays", "Fees"], ["The people"], ["Letters", "Songs"]):
        n = page.getPageNumber()
        head = f"Part {n}" if kind == "numbered" else "Article"
        page.setFont("Helvetica-Bold", 28)
        page.drawString(72 + 40 * n * (kind == "in several places"), 735, head)
        if n == 1 or kind == "numbered":
            want.append((head, 1))
        y = 690
        for words in titles:
            size = 18 if words.startswith("The") else 12
            want.append((words, 2 if kind == "numbered" or size == 12 else 1))
            page.setFont("Helvetica-Bold", size)
            page.drawString(72, y, words)
            page.setFont("Helvetica", 10)
            for line in BODY * 2:
                y -= 14
                page.drawString(72, y, line)
            y -= 40
        page.showPage()
    page.save()
    assert levels(path) == want


def test_a_heading_in_turned_type_heads_no_others(tmp_path):
    path = tmp_path / "turned.pdf"
    page = canvas(path)
    for part, sections in (("The Boats", ("Nets", "Crews")), ("The People", ("Letters", "Fees"))):
        page.saveState()
        page.translate(40, 300)
        page.rotate(90)
        page.setFont("Helvetica-Bold", 20)
        page.drawString(0, 0, "Research")
        page.restoreState()
        y = 740
        for words, size in [(part, 14), *((f"{part[4:]} and {title}", 12) for title in sections)]:
            page.setFont("Helvetica-Bold", size)
            page.drawString(72, y, words)
            page.setFont("Helvetica", 10)
            for line in BODY * 2:
                y -= 14
                page.drawString(72, y, line)
            y -= 40
        page.showPage()
    page.save()
    found = [(words, level) for words, level in levels(path) if words != "Research"]
    assert ("Research" in dict(levels(path))) and found == [
        ("The Boats", 1),
        ("Boats and Nets", 2),
        ("Boats and Crews", 2),
        ("The People", 1),
        ("People and Letters", 2),
        ("People and Fees", 2),
    ]


def test_the_number_of_a_part_names_its_sections(tmp_path):
    titles = ["Section 1: Boats", "1.1 Nets", "1.2 Crews", "Section 2: Harbours", "2.1 Quays", "2.2 Fees"]
    parts = [part for title in titles for part in ([(title, True)], TEXT)]
    found = levels(page_of(tmp_path / "sections.pdf", parts))
    assert found == [(title, 1 if title.startswith("Section") else 2) for title in titles]


def test_each_passage_knows_the_bold_title_above_it(tmp_path):
    titles = ["Study population", "Method of work", "What we found"]
    parts = []
    for title in titles:
        parts.append([(title, True)])
        parts += [[(f"{line[:70]} {n}.", False) for line in BODY] for n in range(90)]
    (doc,) = doctwill.ingest(page_of(tmp_path / "sections.pdf", parts))
    texts = [text for text, _ in doc.records()]
    assert len(texts) > len(titles)
    assert all(any(title in text for title in titles) for text in texts)


def test_a_bar_can_part_the_number_of_a_section_from_its_title(tmp_path):
    """One number before a bar can be that of the page."""
    titles = ["2.1 | Study population", "2.2 | Boats and captains"]
    parts = [part for title in titles for part in ([(title, True)], TEXT)]
    assert headings(page_of(tmp_path / "bars.pdf", parts)) == titles
    parts = [[("12 | Yearbook of boats", True)], TEXT]
    assert headings(page_of(tmp_path / "page.pdf", parts)) == []


@pytest.mark.parametrize(
    "titles",
    [
        ["1. Submission of tenders.", "2. Duties of the captain."],
        ["5.3 Letters of the harbour office.", "5.4 Fees for boats and nets."],
        ["SEC. 1201. FEES OF THE HARBOUR FOR BOATS THAT STAY.", "SEC. 1202. LETTERS TO CAPTAINS."],
        ["1.Vehicles in the harbour", "2.Boats and nets"],
        ["1) Vehicles in the harbour", "2) Boats and nets"],
        ["(1) Vehicles in the harbour", "(2) Boats and nets"],
    ],
    ids=["one", "two", "law", "tight", "round", "both"],
)
def test_the_signs_behind_a_number_can_be_others(tmp_path, titles):
    parts = [part for title in titles for part in ([(title, True)], TEXT)]
    assert headings(page_of(tmp_path / "signs.pdf", parts)) == titles


@pytest.mark.parametrize(
    "line",
    [
        "The harbour is closed.",
        "1.1 The captain shall pay the fees of the harbour before the boat leaves.",
        "(2021) Yearbook of the harbour",
        "2) 14 boats",
    ],
)
def test_a_bold_sentence_or_value_is_no_title(tmp_path, line):
    assert headings(page_of(tmp_path / "sentence.pdf", [[(line, True)], TEXT])) == []


def test_a_roman_number_can_stand_apart_from_its_title(tmp_path):
    """Papers of physics leave a wide space there: "II.", "IV." and "A." alike."""
    path = tmp_path / "roman.pdf"
    page = canvas(path)
    y = 740
    for number, words in (("I.", "BOATS"), ("II.", "NETS AND ROPES"), ("IV.", "LETTERS"), ("A.", "Answers")):
        page.setFont("Helvetica-Bold", 11)
        page.drawString(72, y, number)
        page.drawString(100, y, words)
        page.setFont("Helvetica", 11)
        for n, (line, _) in enumerate(TEXT):
            page.drawString(72, y - 28 - 14 * n, line)
        y -= 56 + 14 * len(TEXT)
    page.save()
    assert headings(path) == ["I. BOATS", "II. NETS AND ROPES", "IV. LETTERS", "A. Answers"]


def test_a_reference_can_stand_beside_a_title(tmp_path):
    """The number of a reference stands apart from its words, as the cell of a table does."""
    path = tmp_path / "references.pdf"
    page = canvas(path)
    titles = ["Competing interests", "Thanks to the harbour"]
    text = [(words, False) for words in wrap(" ".join(BODY), 52)]
    lines = [*text, ("", False), (titles[0], True), *text, ("", False), (titles[1], True), *text]
    for n, (words, bold) in enumerate(lines):
        page.setFont("Helvetica-Bold" if bold else "Helvetica", 9)
        page.drawString(54, 700 - 12 * n, words)
    page.setFont("Helvetica", 9)
    # The titles stand level with the numbers of two references.
    first = lines.index((titles[0], True)) % 2
    for n in range(first, len(lines), 2):
        y = 700 - 12 * n
        page.drawString(306, y, f"{n // 2 + 1}.")
        page.drawString(326, y, "Doe J, Roe A. The boats of the harbour and the")
        page.drawString(326, y - 12, f"people of the town. Town Letters 20{10 + n}; {n + 3}: 27.")
    page.save()
    assert lines.index((titles[1], True)) % 2 == first
    assert headings(path) == titles
