"""Headings that no style names: lines that their author set apart by hand, above the text that they name. The files are
made here."""

import struct

import doctwill
import pytest
from test_office_text import level, listed, numbering, paragraph, read, run, word
from test_word_binary import BODY, plain, word_97

TEXT = "The quay was measured in spring, and two of its piles were found to be broken."
MORE = "The harbour master closes the road to the quay on the day before the new piles come in."
BOLD, LARGE, CAPITALS = "<w:b/>", '<w:sz w:val="32"/>', "<w:caps/>"
UNDERLINED, ITALIC, BLUE = '<w:u w:val="single"/>', "<w:i/>", '<w:color w:val="1F4E79"/>'
CENTRED = '<w:jc w:val="center"/>'


def body(rows):
    """Rows are texts, or texts with the look of their run and that of their paragraph."""
    rows = [(row,) if isinstance(row, str) else row for row in rows]
    return "".join(paragraph(run(text, "".join(look[:1])), "".join(look[1:])) for text, *look in rows)


def lines(*rows, **parts):
    return read(word(body(rows), **parts)).content.split("\n\n")


def headings(*rows):
    return [line for line in lines(*rows) if line.startswith("#")]


def test_a_title_and_headings_set_apart_by_hand(tmp_path):
    rows = [
        ("Repair of the quay", BOLD + LARGE, CENTRED),
        ("Survey", BOLD),
        TEXT,
        "Both of them are made of wood.",
        ("Roads", BOLD),
        MORE,
    ]
    path = tmp_path / "quay.docx"
    path.write_bytes(word(body(rows)))
    marks = ["# ", "## ", "", "", "## ", ""]
    assert doctwill.load(path).content.split("\n\n") == [
        mark + (row if isinstance(row, str) else row[0]) for mark, row in zip(marks, rows, strict=True)
    ]
    passages = [passage["text"] for passage in doctwill.convert(path, to="chunks")]
    (roads,) = [text for text in passages if MORE in text]
    assert roads.index("Repair of the quay") < roads.index("Roads") < roads.index(MORE)


@pytest.mark.parametrize(
    ("look", "needed"),
    [(BOLD, 1), (LARGE, 1), (CAPITALS, 1), (UNDERLINED, 1), (ITALIC, 3), (BLUE, 3), (("", CENTRED), 3)],
)
def test_a_faint_look_is_one_of_headings_only_if_it_comes_back(look, needed):
    look = look if isinstance(look, tuple) else (look,)
    for times in {needed, max(needed - 1, 1)}:
        rows = [row for name in ("Piles", "Cranes", "Roads")[:times] for row in ((name, *look), TEXT)]
        assert len(headings(MORE, *rows)) == (times if times == needed else 0)


def test_numbers_give_the_levels():
    names = ["1. Quay", "1.1 Piles", "1.1.1 Wood", "1.2 Cranes", "2. Roads", "2.1 Gates"]
    marks = ["# ", "## ", "### ", "## ", "# ", "## "]
    rows = [row for name in names for row in ((name, BOLD), TEXT)]
    assert headings(MORE, *rows) == [mark + name for mark, name in zip(marks, names, strict=True)]
    # A number of several levels is a sign of its own, and so is the number above it.
    assert headings(MORE, "3. Piles", "3.1 Wood", TEXT, "3.2 Iron", TEXT) == [
        "# 3. Piles",
        "## 3.1 Wood",
        "## 3.2 Iron",
    ]
    # Points of a list, dates and sums have numbers too.
    assert not headings(MORE, "1. Two piles", "2. A crane", "3. A gate", TEXT)
    assert not headings(MORE, "12.5 2025 to 14.5 2025", TEXT, "4.50 euros", TEXT)


def test_numbers_below_the_same_number_have_one_level():
    """Authors set one heading larger than the next one, and `1.2` still stands beside `1.1`."""
    small, larger = BOLD, BOLD + LARGE
    rows = [
        ("Quay", BOLD + '<w:sz w:val="40"/>'),
        ("1. Piles", larger),
        ("1.1 Wood", larger),
        ("1.2 Iron", small),
        ("1.2.1 Rust", small),
        ("1.3 Stone", ITALIC + BOLD),
        ("2. Cranes", larger),
        ("2.1 Ropes", small),
        ("2.2 Hooks", larger),
    ]
    found = headings(*[part for row in rows for part in (row, TEXT)])
    depths = {line.lstrip("# "): line.count("#") for line in found}
    assert len(depths) == len(rows)
    for beside in [("1.1 Wood", "1.2 Iron", "1.3 Stone"), ("2.1 Ropes", "2.2 Hooks")]:
        assert len({depths[name] for name in beside}) == 1, depths
    assert depths["1. Piles"] < depths["1.1 Wood"] < depths["1.2.1 Rust"]


def test_the_look_gives_the_levels_below_the_headings_that_a_style_names():
    styles = style("H", 0, BOLD + '<w:sz w:val="40"/>')
    rows = [
        ("Quay", "", '<w:pStyle w:val="H"/>'),
        ("Cranes", ITALIC + BOLD),
        TEXT,
        ("Piles", LARGE + BOLD),
        TEXT,
        ("Wood", ITALIC + BOLD),
        TEXT,
    ]
    assert [line for line in lines(*rows, styles=styles) if line.startswith("#")] == [
        "# Quay",
        "### Cranes",
        "## Piles",
        "### Wood",
    ]
    # A style that looks like the text says nothing about what stands above what.
    found = depths(*rows, styles=style("H", 0, ""))
    assert found == {"Quay": 1, "Cranes": 1, "Piles": 1, "Wood": 2}


def style(name, level, look, place=""):
    return (
        f'<w:style w:type="paragraph" w:styleId="{name}"><w:name w:val="{name}"/>'
        f'<w:pPr>{place}<w:outlineLvl w:val="{level}"/></w:pPr><w:rPr>{look}</w:rPr></w:style>'
    )


def depths(*rows, **parts):
    """The level of each heading, by its words."""
    found = [line.split(" ", 1) for line in lines(*rows, **parts) if line.startswith("#")]
    return {text: len(marks) for marks, text in found}


BLACK = '<w:color w:val="000000"/>'
STYLES = style("Large", 0, BOLD + LARGE) + style("Blue", 1, BOLD + BLUE) + style("Plain", 2, ITALIC + BOLD)


LARGER, MIDDLE, GREEN = '<w:sz w:val="40"/>', '<w:sz w:val="28"/>', '<w:color w:val="00AA00"/>'


def test_a_chapter_that_is_set_by_hand_stands_above_the_sections_of_the_last_one():
    rows = [
        ("Quay", "", '<w:pStyle w:val="Large"/>'),
        ("Piles", "", '<w:pStyle w:val="Blue"/>'),
        ("Wood", "", '<w:pStyle w:val="Plain"/>'),
        # As loud as those of level 2, louder than they are, and louder than all
        ("Hooks", BOLD + GREEN),
        ("Cranes", BOLD + MIDDLE),
        ("Ropes", "", '<w:pStyle w:val="Plain"/>'),
        ("Roads", BOLD + LARGER),
        # Quieter than all that stand above it
        ("Gates", "", '<w:pStyle w:val="Blue"/>'),
        ("Lamps", UNDERLINED),
    ]
    found = depths(*[part for row in rows for part in (row, TEXT)], styles=STYLES)
    assert found == {
        "Quay": 1,
        "Piles": 2,
        "Wood": 3,
        "Hooks": 2,
        "Cranes": 2,
        "Ropes": 3,
        "Roads": 1,
        "Gates": 2,
        "Lamps": 3,
    }


def test_the_sections_of_a_chapter_that_is_set_by_hand_stand_below_it():
    """A style for headings that serves for a letterhead says little about the chapters."""
    office = ("Harbour office", "", '<w:pStyle w:val="Note"/>')
    rows = [("RESULTS", BOLD + LARGE), ("Piles", BOLD), ("Cranes", BOLD), ("SOURCES", BOLD + LARGE)]
    found = depths(office, *[part for row in rows for part in (row, TEXT)], styles=style("Note", 0, ""))
    assert found == {"Harbour office": 1, "RESULTS": 1, "Piles": 2, "Cranes": 2, "SOURCES": 1}


def test_what_stands_between_two_numbers_belongs_to_the_first():
    names = ["1. Quay", "Questions", "2. Piles", "Answers", "Stage 3: Cranes", "3. Roads", "Sources"]
    found = depths(*[part for name in names for part in ((name, BOLD), TEXT)])
    # The last one has no number behind it, and `Stage 3` counts by itself.
    assert found == dict.fromkeys(names, 1) | {"Questions": 2, "Answers": 2}
    deep = ["1. Quay", "1.1 Wood", "Questions", "1.2 Iron", "Answers"]
    found = depths(*[part for name in deep for part in ((name, BOLD), TEXT)])
    assert (found["1.1 Wood"], found["Questions"], found["1.2 Iron"]) == (2, 3, 2)


def test_a_line_that_looks_like_the_headings_of_a_style_has_their_level():
    """An author who does not know the style copies its look."""
    rows = [
        ("Quay", "", '<w:pStyle w:val="Large"/>'),
        ("Piles", "", '<w:pStyle w:val="Blue"/>'),
        ("Wood", "", '<w:pStyle w:val="Plain"/>'),
        ("Iron", ITALIC + BOLD + BLACK),
        ("Cranes", BOLD + BLUE),
        ("Roads", BOLD + LARGE + BLACK),
        ("Gates", BOLD),
    ]
    found = depths(*[part for row in rows for part in (row, TEXT)], styles=STYLES)
    # What looks like none of them stands beside the last one that is as loud.
    assert found == {"Quay": 1, "Piles": 2, "Wood": 3, "Iron": 3, "Cranes": 2, "Roads": 1, "Gates": 2}


@pytest.mark.parametrize("last", [("Harbour board", "", '<w:pStyle w:val="Large"/>'), None])
def test_what_looks_like_the_title_is_no_title(last):
    """The lines of a title have the style of the highest headings, and those below only its look."""
    title = [("Rules for the quay", "", '<w:pStyle w:val="Large"/>'), *([last] if last else [])]
    rows = [("Piles", BOLD + LARGE), TEXT, ("Cranes", BOLD + LARGE), MORE]
    found = depths(*title, *rows, styles=STYLES)
    assert found["Piles"] == found["Cranes"] == 2
    # With a text of its own it is one of them.
    assert set(depths(title[0], TEXT, *rows, styles=STYLES).values()) == {1}


@pytest.mark.parametrize(
    "names",
    [
        ("I. Quay", "II. Piles", "III. Cranes", "IV. Roads"),
        ("1. Quay", "2. Piles", "3. Cranes", "4. Roads"),
        # `C.`, `D.`, `I.` and `V.` are letters here, and no hundred, no five hundred, one or five.
        tuple(f"{letter}. Quay {letter.lower()}" for letter in "ABCDEFGHIJ"),
        ("Article 1", "Article 2", "Article 4", "Article 5"),
        ("Section 5 (a)", "Section 5 (b)", "Section 5 (c)", "Section 6 (a)"),
        ("ANNEX A", "ANNEX B", "ANNEX C", "ANNEX D"),
    ],
)
def test_numbers_that_follow_each_other_have_one_level(names):
    small, large = (BOLD,), (BOLD + LARGE,)
    looks = [large if at in (0, 2) or at > 4 else small for at in range(len(names))]
    rows = [part for name, look in zip(names, looks, strict=True) for part in ((name, *look), TEXT)]
    title = ("Rules", BOLD + '<w:sz w:val="48"/>')
    found = depths(title, *rows)
    assert len(found) == len(names) + 1
    assert len({found[name] for name in names}) == 1, found
    # The file states the level of one of them.
    stated = [("Rules", "", '<w:pStyle w:val="Large"/>'), TEXT, *rows]
    stated[4] = (names[1], "", '<w:pStyle w:val="Plain"/>')
    found = depths(*stated, styles=STYLES)
    assert {found[name] for name in names} == {3}, found


def test_a_number_that_is_missing_in_a_row_of_headings():
    """Two lines that only stand in the middle are none by themselves."""
    row = [("I. Quay", "", CENTRED), ("II. Piles", "", CENTRED), ("III. Cranes", BOLD), ("IV. Roads", BOLD)]
    assert headings(MORE, *[part for line in row for part in (line, TEXT)]) == [
        f"# {name}" for name, *_ in row
    ]
    assert not headings(MORE, *[part for line in row[:2] for part in (line, TEXT)])
    # The file states the others.
    quay, roads = (
        ("1. Quay", "", '<w:pStyle w:val="Large"/>'),
        ("3. Roads", "", '<w:pStyle w:val="Large"/>'),
    )
    assert depths(quay, TEXT, "2. Piles", MORE, roads, TEXT, styles=STYLES)["2. Piles"] == 1
    for other in ["(2) Piles", "4. Piles", "2. Piles: all of them are made of wood"]:
        assert len(depths(quay, TEXT, other, MORE, roads, TEXT, styles=STYLES)) == 2
    # Nobody can tell which of two lines is meant.
    twice = ["2. Piles", MORE, "2. Cranes", MORE]
    assert set(depths(quay, TEXT, *twice, roads, TEXT, styles=STYLES)) == {"1. Quay", "3. Roads"}


@pytest.mark.parametrize("sign", ["{}.", "{})", "({})"])
def test_plain_lines_with_numbers_that_each_name_a_text(sign):
    names = [f"{sign.format(at)} {name}" for at, name in enumerate(["Scope", "Terms", "Fees", "Ends"], 1)]
    rows = [part for name in names for part in (name, TEXT)]
    assert headings(MORE, *rows) == ["# " + name for name in names]
    # Too few, a row that does not begin here, and steps with a text only below the last one
    assert not headings(MORE, *rows[:4])
    assert not headings(MORE, *rows[2:])
    assert not headings(MORE, *names, TEXT)
    # One of four may be a sentence.
    rows[2] = names[1] + " are what both sides have signed."
    assert headings(MORE, *rows) == ["# " + name for at, name in enumerate(names) if at != 1]
    rows[4] = names[2] + " are paid in the month after that."
    assert not headings(MORE, *rows)


def test_a_sentence_that_goes_on_in_the_next_line_is_no_title():
    rows = [
        "(1) Will change the depth of the water at",
        "the northern quay, or that of the river above the bridge, in the course of the next year;",
        "(2) Will take more than one half of the",
        "stone that the harbour office keeps for the repair of the quay and of the roads behind it;",
        "(3) Would close the road to the quay for a",
        "week or longer, whichever of the two harbours is open to large ships on the same days.",
    ]
    assert not headings(MORE, *rows)


def test_numbered_lines_are_a_kind_of_their_own():
    """Other lines in the same faint look name nothing."""
    names = [("Ann Doe", ITALIC), "Harbour master", ("Bob Roe", ITALIC), "Head of works"]
    rows = [part for name in ("3. Piles", "5. Cranes", "7. Roads") for part in ((name, ITALIC), TEXT)]
    assert headings(MORE, *rows, *names, TEXT) == ["# 3. Piles", "# 5. Cranes", "# 7. Roads"]
    plain = [(row[0].split(". ")[1], *row[1:]) if isinstance(row, tuple) else row for row in rows]
    assert not headings(MORE, *plain, *names, TEXT)


def test_two_kinds_of_numbers_do_not_share_their_levels():
    rows = [("Rules", BOLD + '<w:sz w:val="48"/>')]
    for roman in ("I.", "II.", "III."):
        rows += [(f"{roman} Part", BOLD + LARGE), TEXT]
        rows += [part for letter in "AB" for part in ((f"{letter}. Of {roman}", BOLD), TEXT)]
    found = depths(*rows)
    assert [found[f"{roman} Part"] for roman in ("I.", "II.", "III.")] == [2, 2, 2]
    assert [found[f"{letter}. Of {roman}"] for roman in ("I.", "II.", "III.") for letter in "AB"] == [3] * 6


def test_a_heading_right_above_a_row_of_numbers_names_the_row():
    def found(*rows):
        return depths(*[(row, BOLD) if row not in (TEXT, MORE) else row for row in rows])

    rows = ["Rules for the quay", "Article 1", TEXT, "Article 2", TEXT, "Entry into force", MORE]
    assert found(*rows) == {rows[0]: 1, "Article 1": 2, "Article 2": 2, "Entry into force": 1}
    # `3.` goes on with the row outside, and the letters with theirs.
    rows = ["1. Piles", TEXT, "2. Cranes", "A. Ropes", TEXT, "B. Hooks", TEXT, "3. Roads", "C. Gates", TEXT]
    numbers, letters = ("1. Piles", "2. Cranes", "3. Roads"), ("A. Ropes", "B. Hooks", "C. Gates")
    assert found(*rows) == dict.fromkeys(numbers, 1) | dict.fromkeys(letters, 2)
    # `Roads` stands below `1. Piles`, since the row goes on behind it.
    rows = ["Harbour", "1. Piles", TEXT, "Roads", TEXT, "2. Cranes", MORE]
    assert found(*rows) == {"Harbour": 1, "1. Piles": 1, "Roads": 2, "2. Cranes": 1}
    # A row that begins elsewhere, and one below a text
    assert set(found("None", "4. Piles", TEXT, "5. Cranes", MORE).values()) == {1}
    assert set(found("Survey", TEXT, "1. Piles", TEXT, "2. Cranes", MORE).values()) == {1}


def test_more_looks_than_there_are_levels():
    """Each heading stands right below the one that it belongs to, so that none of them loses it."""
    sizes = [60, 56, 52, 48, 44, 40, 36, 32]
    look = {size: f'{BOLD}<w:sz w:val="{size}"/>' for size in sizes}
    rows = [row for size in [*sizes, 60, 32, 56] for row in ((f"Quay {size}", look[size]), TEXT)]
    depths = [line.count("#") for line in headings(MORE, *rows)]
    assert depths == [1, 2, 3, 4, 5, 6, 6, 6, 1, 2, 2]


def test_the_look_of_a_style_of_ones_own_counts():
    styles = (
        '<w:style w:type="paragraph" w:styleId="Mine"><w:name w:val="Mine"/><w:pPr><w:jc w:val="center"/></w:pPr>'
        "<w:rPr><w:b/></w:rPr></w:style>"
    )
    rows = [TEXT, ("Roads", "", '<w:pStyle w:val="Mine"/>'), MORE]
    assert lines(*rows, styles=styles) == [TEXT, "# Roads", MORE]


def test_the_lines_of_a_title_are_one_heading():
    look = (BOLD, CENTRED)
    rows = [("RULES FOR THE USE", *look), ("of the northern quay", *look), "", ("CHAPTER 1", *look)]
    rows += [("THE ROAD", *look), TEXT, ("CHAPTER 2", *look), ("THE CRANES", *look), MORE]
    assert headings(*rows) == [
        "# RULES FOR THE USE of the northern quay",
        "## CHAPTER 1 THE ROAD",
        "## CHAPTER 2 THE CRANES",
    ]
    # On the left, two lines of one look are two headings, unless the second one goes on with the words of the first.
    rows = [("Survey of", BOLD), ("all piles", BOLD), TEXT, ("Works", BOLD), ("Roads", BOLD), MORE]
    assert headings(TEXT, *rows) == ["# Survey of all piles", "# Works", "# Roads"]
    # A tab at the end of a line shows nothing, and the number of a version is no number of a part.
    rows = [
        ("Survey of\t", BOLD),
        ("all piles", BOLD),
        TEXT,
        ("Rules of the quay", BOLD),
        ("v0.1", BOLD),
        MORE,
    ]
    assert headings(TEXT, *rows) == ["# Survey of all piles", "# Rules of the quay v0.1"]
    rows = [("a. ROADS AND BRIDGES", BOLD), ("a1. OFFICE FOR PILES", BOLD), TEXT]
    assert "# a. ROADS AND BRIDGES a1. OFFICE FOR PILES" not in headings(TEXT, *rows)


@pytest.mark.parametrize(
    "rows",
    [
        # The head of a letter, and who signs it
        [
            ("HARBOUR BOARD", BOLD),
            ("NORTHERN DISTRICT", BOLD),
            ("QUAY STREET 7", BOLD),
            "Dear members,",
            TEXT,
        ],
        [TEXT, ("Ann B. Doe", BOLD), ("Harbour master", BOLD)],
        [TEXT, ("Ann B. Doe", BOLD), "Harbour master", "Quay Street 7"],
        # A form
        [("Name:", BOLD), "Ann Doe", ("Born on:", BOLD), "3 March", ("Place ________", BOLD), TEXT],
        [("Date: 3 March 2025", BOLD), TEXT, ("Subject: the quay", BOLD), TEXT],
        [("Friday, 9 May 2025", BOLD), TEXT],
        # Who speaks
        [row for text in (TEXT, MORE, TEXT) for row in (("ANNA:", BOLD), text)],
        # A sentence that is stressed, and the title of a table
        [MORE, (TEXT, BOLD), MORE],
        [MORE, ("Table 1. Piles of the quay", BOLD), TEXT],
        # Two columns, an address, an entry in a list of works
        [MORE, ("Pile 7\tbroken", BOLD), TEXT, ("www.quay.example/piles", BOLD), TEXT],
        [MORE, ("Doe, A. (2019). Piles", BOLD), TEXT],
        # Nothing below it that it could name
        [TEXT, ("Thank you", BOLD)],
        [TEXT, ("Piles", BOLD), ("Cranes", BOLD), ("Roads", BOLD), ("Gates", BOLD)],
        # The text looks the same
        [(TEXT, BOLD), ("Survey", BOLD), (MORE, BOLD), (TEXT, BOLD)],
    ],
)
def test_lines_that_only_look_like_headings(rows):
    texts = [row if isinstance(row, str) else row[0] for row in rows]
    found = lines(*rows)
    assert not [line for line in found if line.startswith("#")]
    assert len(found) == len(texts)


def test_a_title_that_every_page_repeats_is_one_heading():
    title = ("PROGRAMME OF WORKS", BOLD, CENTRED)
    found = headings(title, TEXT, title, MORE, title, TEXT, ("Roads", BOLD), MORE, title, TEXT)
    assert [line.strip("# ") for line in found] == ["PROGRAMME OF WORKS", "Roads", "PROGRAMME OF WORKS"]


def test_a_name_beside_its_amount_is_no_heading_and_the_one_above_it_stays():
    amount = ("Cost of all the works: 1.179,00 EUR", BOLD)
    rows = [row for name in ("Piles", "Cranes") for row in ((name, BOLD), amount, TEXT)]
    assert headings(MORE, *rows) == ["# Piles", "# Cranes"]


def test_many_lines_of_one_look_at_the_head_of_a_document_are_not_one_heading():
    names = [(f"Pile {chr(97 + at // 26)}{chr(97 + at % 26)}", BOLD) for at in range(600)]
    found = headings(*names, *(row for name in names for row in (name, TEXT)))
    assert len(found) > 600
    assert max(len(line.split()) for line in found) <= 41


def test_the_title_of_a_document_may_end_with_a_stop():
    title = "Survey of the quay and of all its piles in the spring of this year."
    assert headings((title, BOLD), "Ann Doe", TEXT, MORE) == ["# " + title]
    # Further down, a line of that length with a stop is a sentence that is stressed.
    assert headings(("Quay", BOLD), TEXT, (title, BOLD), MORE) == ["# Quay"]
    assert headings(TEXT, (title, BOLD), MORE) == []


def test_a_title_over_several_lines_may_end_with_a_stop():
    title = [("RULES", BOLD, CENTRED), ("for the use of the library and its garden.", BOLD, CENTRED)]
    found, fees = headings(("No. 248", BOLD), *title, *[TEXT, MORE] * 3, ("Fees", BOLD, CENTRED), TEXT)
    assert found.replace("<br>", " ") == "# RULES for the use of the library and its garden."
    assert fees == "# Fees"


def test_a_long_title_in_capitals_at_the_head_of_a_document_is_no_text():
    title = (
        "LIST OF THE REGULATIONS OF THE HARBOUR ADMINISTRATION THAT THE COUNCIL WITHDREW IN THE COURSE OF THE "
        "FINANCIAL YEAR"
    )
    authors = ("Ann Doe and Bob Roe", "", CENTRED)
    assert headings((title, "", CENTRED), authors, *[TEXT, MORE] * 3) == ["# " + title]
    # Further down it needs a text of its own.
    assert not headings(MORE, (title, "", CENTRED), authors, *[TEXT, MORE] * 3)


def test_a_line_that_is_louder_than_a_bold_text_names_it():
    text = ("The lender has to send these papers to the harbour office.", BOLD)
    rest = ["A plan of the quay", *[TEXT, MORE] * 3]
    for look in (BOLD + LARGE, BOLD + CAPITALS):
        assert headings(MORE, ("Papers", look), text, *rest) == ["# Papers"]
    assert not headings(MORE, ("Papers", BOLD), text, *rest)
    # The next line of a title is no text.
    assert not headings(MORE, ("Papers", BOLD + LARGE), ("The lender", BOLD), *rest)


def test_the_last_line_of_a_title_that_names_a_text():
    title, look = "A study of quays", BOLD + LARGE
    rows = [(title, look), ("Abstract", look), TEXT, ("Methods", look), MORE]
    assert headings(*rows) == [f"# {title}", "# Abstract", "# Methods"]
    # Where no other line looks so, both are the title.
    assert len(headings(*rows[:3], MORE)) == 1


def test_names_in_the_middle_below_a_title_are_not_as_loud_as_it_is():
    names = [(name, "", CENTRED) for name in ("Ann Doe", "School of the harbour", "March 2025")]
    assert headings(("A study of quays", BOLD, CENTRED), *names, TEXT, MORE) == ["# A study of quays"]


def test_the_largest_line_among_smaller_ones_is_the_title():
    title = "Piles of the northern quay"
    office, authors = ("HARBOUR BOARD", BOLD, CENTRED), ("Ann Doe and Bob Roe", BOLD)
    assert headings(office, (title, BOLD + LARGE), authors, TEXT, MORE) == ["# " + title]
    # The short name of an office, above its long one
    assert not headings(
        ("HARB", BOLD + LARGE), ("Harbour Board of the North", BOLD), authors, "3 March", TEXT
    )


def test_the_line_below_a_title_that_introduces_something_else():
    rows = [("Supplementary information", BOLD), ("Table S1:", BOLD), "Works by month and by pile", TEXT]
    assert headings(*rows) == ["# Supplementary information"]


def test_a_number_alone_above_a_text_belongs_to_it():
    rows = [TEXT, ("Rules for the road", BOLD), ("I.", "", CENTRED), MORE, ("II.", "", CENTRED), TEXT]
    assert headings(*rows) == ["# Rules for the road"]


@pytest.mark.parametrize(
    "rows",
    [
        ("Article 1", "Article 2"),
        ("Članak 1.", "Članak 2."),
        ("ANNEX I", "ANNEX II"),
        ("Додаток 1", "Додаток 2"),
        ("1. cikk", "2. cikk"),
        ("第一条", "第二条"),
    ],
)
def test_the_name_of_a_part_and_its_number_name_the_text_below_them(rows):
    """Nobody writes `Article 5` on a line of its own but to name what follows."""
    first, second = rows
    assert headings(MORE, first, TEXT, second, "The quay is open.") == ["# " + first, "# " + second]
    # At the end of a document nothing follows that it could name.
    assert headings(MORE, first, TEXT, second) == ["# " + first]


def test_an_article_stands_above_its_title_in_whatever_size():
    rows = [("Article 1", BOLD, CENTRED), ("Piles", BOLD + LARGE), TEXT]
    rows += [("Article 2", BOLD, CENTRED), ("Cranes", BOLD + LARGE), MORE]
    assert [line.lstrip("# ") for line in headings(MORE, *rows)] == [
        "Article 1",
        "Piles",
        "Article 2",
        "Cranes",
    ]
    # The place of a photograph is no number.
    rows = [(name, *look) if name != "Article 1" else ("At the quay", *look) for name, *look in rows[:2]]
    assert [line.lstrip("# ") for line in headings(MORE, *rows, TEXT)] == ["Piles"]


def test_the_title_of_the_first_part_is_not_that_of_the_document():
    """The title of a document has lines of its own above it, in larger letters."""
    large, first = (BOLD + LARGE, CENTRED), ("Article 1", "", CENTRED)
    title = [("Budget of the harbour", *large), ("for the year 2025", *large)]
    part = ("I GENERAL PART", BOLD)
    assert "I GENERAL PART" in [line.lstrip("# ") for line in headings(*title, part, first, TEXT)]
    # Who wrote a text stands there too.
    author = [("Ada Lind", BOLD + BLUE, CENTRED), ("Master of the northern harbour", BOLD + BLUE, CENTRED)]
    names = ["Summary", "Piles", "Roads"]
    rows = [row for name in names for row in ((name, BOLD), TEXT)]
    assert [line.lstrip("# ") for line in headings(MORE, title[0], *author, *rows)] == names


@pytest.mark.parametrize("gap", ["\t", " ........ ", "…… "])
def test_the_title_of_a_table_of_contents_with_bold_entries(gap):
    names = ["1. Quay", "2. Piles", "3. Roads", "4. Gates"]
    entries = [(f"{name}{gap}{page}", BOLD) for page, name in enumerate(names, 3)]
    assert headings(TEXT, ("Contents", BOLD + LARGE), *entries, TEXT) == ["# Contents"]
    # The page of a long entry stands on the next line.
    entries[1:1] = [("5. Repair of the harbour", BOLD + LARGE)]
    assert headings(TEXT, *entries, TEXT) == []


def test_the_title_of_a_table_of_contents_at_the_head_of_a_document():
    title = ("Harbour plan", BOLD + LARGER, CENTRED)
    entries = ["1. Quay\t3", "2. Piles\t4", "3. Roads\t5", "4. Gates\t6"]
    contents, chapter = ("Contents", BOLD + LARGE), ("Second part", BOLD + LARGE)
    found = headings(title, "Town of Quay", contents, *entries, TEXT)
    assert [line.strip("# ") for line in found] == ["Harbour plan", "Contents"]
    # A line between the entries is one of them.
    found = headings(title, "Town of Quay", contents, *entries, chapter, *entries, TEXT)
    assert [line.strip("# ") for line in found] == ["Harbour plan", "Contents"]


def test_what_only_has_the_shape_of_the_name_of_a_part():
    # The last lines of a table of contents, with the numbers of their pages
    assert not headings(MORE, "Roads 41", "Annex 43", "Sources 44", TEXT)
    assert not headings(MORE, "Annex I", "Annex II", "Annex III", "Sources", TEXT)
    # A remark, and an address
    assert not headings(MORE, "(Article 4)", TEXT)
    assert not headings(MORE, "Unit 19", TEXT)
    assert not headings(MORE, "Article 5 applies to the quay as well.", TEXT)


def test_a_text_that_begins_with_a_short_line():
    rows = [MORE, ("Piles", BOLD), TEXT]
    assert headings(*rows, ("Cranes", BOLD), "There are two of them", MORE) == ["# Piles", "# Cranes"]
    # Who signs
    assert headings(*rows, ("Harbour master", BOLD), "Ann Doe, B.Sc.", MORE) == ["# Piles"]
    assert headings(*rows, ("Harbour master", BOLD), "Name: Doe", MORE) == ["# Piles"]


@pytest.mark.parametrize(
    ("first", "title"),
    [
        ("Care of the quay", True),
        ("Minutes of 12 March 2024", True),
        ("Dear Colleague Letter", True),
        ("Hello World", True),
        ("12 March 2024", False),
        ("Berlin, den 12. März 2024", False),
        ("New York, May 3, 2023", False),
        ("Dear Ms Doe", False),
        ("Sehr geehrte Damen und Herren", False),
        ("Hi all", False),
        ("Hello everyone!", False),
        ("會議記錄", True),
        ("令和6年度事業計画書", True),
        ("2019年度第3回議事録", True),
        ("敬啟者", False),
        ("親愛的王先生", False),
        ("お客様各位", False),
        ("中華民國113年3月12日", False),
        ("令和6年3月12日（火）", False),
        ("二〇二四年三月十二日", False),
    ],
)
def test_a_letter_has_no_title(first, title):
    assert headings(first, TEXT, MORE) == (["# " + first] if title else [])


@pytest.mark.parametrize("first", ["Dear Harbour Office:", "To whom it may concern:", "尊敬的客户："])
def test_the_opening_of_a_letter_is_no_title_however_it_is_set(first):
    assert headings((first, BOLD), TEXT, ("Gates", BOLD), MORE) == ["# Gates"]


def test_a_short_sentence_is_a_text():
    assert headings(MORE, ("Gates", BOLD), "All of the gates are closed in the winter.") == ["# Gates"]
    assert not headings(MORE, ("Gates", BOLD), "All of them are closed.")


def test_a_line_alone_above_a_list_of_names():
    rest = ["Survey 1", "Piles 3", "Cranes 7", "Roads 9", MORE]
    assert headings(TEXT, ("CONTENTS", BOLD, CENTRED), *rest) == ["# CONTENTS"]
    # A line that stands out in one way only, and one of several
    assert not headings(TEXT, ("Contents", BOLD), *rest)
    assert not headings(TEXT, ("Quay Street 7", BOLD), ("CONTENTS", BOLD, CENTRED), *rest)


def test_what_stands_in_brackets_is_a_gap_to_fill_in():
    letter = [TEXT, ("[Organization]", BOLD), ("[Street address]", BOLD), "Dear Sir or Madam,", MORE]
    assert not headings(*letter)
    assert not headings(TEXT, ("[This page is left blank]", BOLD), MORE)
    # The parts of a speech, with the slides that it shows
    rows = [TEXT, ("[Slide 1]", BOLD), MORE, ("[Slide 2]", BOLD), TEXT]
    assert headings(*rows) == ["# [Slide 1]", "# [Slide 2]"]
    assert headings(TEXT, ("§ 93.4 [Amended]", BOLD), MORE) == ["# § 93.4 [Amended]"]


def test_a_line_that_shouts_names_nothing():
    assert not headings(TEXT, ("Please turn over!!", BOLD, CENTRED), MORE)
    assert headings(TEXT, ("Welcome to the quay!", BOLD, CENTRED), MORE) == ["# Welcome to the quay!"]


def test_a_heading_does_not_look_like_the_text_below_it():
    # The questions of a list, in larger type than the text of the file, as one heading is
    larger = '<w:sz w:val="28"/>'
    asked = ["Who looks after the quay?", "What did the last survey of the piles say about the wood? Why?"]
    asked += [
        "Who closes the road to the quay on the day before the new piles come, and who opens it again after that?"
    ]
    rows = body([TEXT, MORE, ("Survey", larger), TEXT, MORE])
    rows += "".join(listed(run(text, larger)) for text in asked)
    doc = read(word(rows, numbering=numbering(level(0, "%1."))))
    assert [line for line in doc.content.split("\n") if line.startswith("#")] == ["# Survey"]


def test_lines_that_look_like_the_title_are_headings_too():
    look = BOLD + LARGE
    first = [
        ("First meeting", look),
        "Meeting day: January 12, 2027.",
        "Come back to this day with the list.",
    ]
    second = [("Survey of the piles", look), "Choose the piles and write a note to each of them."]
    third = [
        ("New piles", look),
        "Delivery day: May 30, 2027.",
        "Go to the last page with the other list.",
    ]
    marks = ["# First meeting", "## Survey of the piles", "## New piles"]
    assert headings(*first, *second, *third) == marks
    # Another look says nothing of them.
    third[0] = ("New piles", BOLD)
    assert headings(*first, *second, *third) == marks[:2]


def test_a_stamp_above_a_title_is_none():
    rows = [
        ("APPROVED", BOLD),
        "by the board on 3 March",
        ("RULES FOR THE ROAD", BOLD, CENTRED),
        TEXT,
        ("Gates", BOLD),
        MORE,
    ]
    assert headings(*rows) == ["# RULES FOR THE ROAD", "## Gates"]


def test_a_heading_below_the_name_of_a_journal_stands_beside_those_of_the_file():
    styles = '<w:style w:type="paragraph" w:styleId="H5"><w:name w:val="heading 5"/></w:style>'
    rows = [
        ("QUAYS", BOLD + LARGE),
        ("A STUDY OF THE NORTHERN QUAY AND ITS PILES", BOLD, CENTRED),
        ("Ann Doe and Bob Roe", BOLD),
        ("ABSTRACT", BOLD, CENTRED),
        TEXT,
        ("INTRODUCTION", BOLD, '<w:pStyle w:val="H5"/>'),
        MORE,
    ]
    found = [line for line in lines(*rows, styles=styles) if line.startswith("#")]
    assert found == ["##### ABSTRACT", "##### INTRODUCTION"]


def test_an_entry_of_a_list_that_names_the_text_below_it():
    numbers = numbering(level(0, "%1."), level(1, "%2)", "lowerLetter"))
    rows = listed("A plan of the quay") + listed(run("Piles", BOLD)) + listed(TEXT, 1) + listed(MORE, 1)
    rows += listed(run("Roads", BOLD)) + listed(MORE, 1) + listed("A gate") + listed("A crane")
    doc = read(word(rows, numbering=numbers))
    assert [line for line in doc.content.split("\n") if line.strip()] == [
        "1. A plan of the quay",
        "# 2. Piles",
        f"- a) {TEXT}",
        f"- b) {MORE}",
        "# 3. Roads",
        f"a) {MORE}",
        "4. A gate",
        "5. A crane",
    ]


def test_the_points_of_a_list_are_no_headings_whatever_follows_the_last_one():
    rows = body([MORE]) + "".join(listed(run(name, BOLD)) for name in ("Wood", "Iron", "Stone"))
    doc = read(word(rows + body([TEXT, ("Roads", BOLD), MORE]), numbering=numbering(level(0, "%1."))))
    assert [line for line in doc.content.split("\n") if line.startswith("#")] == ["# Roads"]


def test_a_name_in_capitals_that_ends_with_a_stop_is_no_text():
    rows = [
        "HARBOUR BOARD",
        "COURT REPORTERS",
        "Quay Street 7",
        "REPORTED BY ROE AND DOE, SONS AND BROTHERS, INC.",
    ]
    rows += ["Ann Roe", "Bob Doe", "PROCEEDINGS", "(9:00 A.M.)"]
    assert headings(*rows, *[TEXT, MORE] * 3) == ["# PROCEEDINGS"]


def test_a_script_without_capitals():
    chinese = "春天時測量了碼頭，發現其中兩根木樁已經斷裂，港務長在新的木樁運到之前封閉了通往碼頭的道路。" * 2
    # A short name in capitals does not make capitals of the line round it.
    assert not headings(chinese, "關於碼頭的 ICAO 說明", chinese)
    assert headings(chinese, ("關於碼頭的 ICAO 說明", BOLD), chinese) == ["# 關於碼頭的 ICAO 說明"]


def test_hidden_lines_are_not_there():
    hidden = "<w:vanish/>"
    rows = [MORE, ("LEAK", BOLD + hidden), ("Survey", BOLD), ("LEAK", hidden), TEXT]
    rows += [
        ("LEAK is a line that would be text if it were shown to a reader of the page.", hidden),
        ("Roads", BOLD),
    ]
    doc = read(word(body(rows)))
    assert "LEAK" not in doc.content
    assert doc.content.split("\n\n") == [MORE, "# Survey", TEXT, "**Roads**"]


@pytest.mark.parametrize("wide", [False, True])
def test_lines_of_a_word_97_file_that_are_set_apart(tmp_path, wide):
    bold, large = struct.pack("<HB", 0x0835, 1), struct.pack("<HH", 0x4A43, 32)
    rows = [("Repair of the quay", bold + large), ("Survey", bold), (TEXT, b""), ("Roads", bold), (MORE, b"")]
    path = tmp_path / "quay.doc"
    runs = [(text + "\r", look) for text, look in rows]
    path.write_bytes(word_97({BODY: runs}, wide=wide, **plain(len(rows))))
    assert doctwill.load(path).content.split("\n\n") == [
        "# Repair of the quay",
        "## Survey",
        TEXT,
        "## Roads",
        MORE,
    ]


@pytest.mark.parametrize("gap", [" ∙∙∙∙∙ ", " · · · · ", " •••• ", " ․․․․․ "])
def test_a_gap_of_middle_dots_before_a_page_number_is_a_contents_entry(gap):
    title = ("Contents", BOLD + LARGE)
    entries = [(f"{n}. Section{gap}{n + 2}", BOLD) for n in range(1, 5)]
    assert headings(TEXT, title, *entries, TEXT) == ["# Contents"]
    assert [x for x in lines(*entries, styles=STYLES) if x.startswith("#")] == []
    assert headings(TEXT, ("Loads · distance", BOLD), MORE) == ["# Loads · distance"]


def test_a_signature_above_a_new_section_does_not_name_it():
    signature = ("Head of repairs A.L.Jensen", BOLD)
    annex = ("Appendix B. Prices", BOLD + LARGE)
    rows = [("Terms", BOLD), MORE, ("Duties", BOLD), TEXT, signature, annex, MORE]
    assert [line.strip("# ") for line in headings(*rows)] == ["Terms", "Duties", annex[0]]
    assert "**Head of repairs A.L.Jensen**" in lines(*rows)


def test_an_explicit_heading_above_a_signers_role():
    styled = ("Elise R. Reed", "", '<w:pStyle w:val="Large"/>')
    contents = ("4. Expenses ···· 7", "", '<w:pStyle w:val="Plain"/>')
    annex = ("Annex C. Repairs", "", '<w:pStyle w:val="Blue"/>')
    code = ("Part 7, U.S. Code", "", '<w:pStyle w:val="Large"/>')
    rows = [MORE, styled, "Assistant director", contents, annex, "Admin fees", TEXT, code, MORE]
    assert depths(*rows, styles=STYLES) == {annex[0]: 2, code[0]: 1}
    assert "Elise R. Reed" in " ".join(lines(*rows, styles=STYLES))


def test_signature_and_contents_styles_in_doc_rtf_and_odt(tmp_path):
    import test_odt_headings as odt
    import test_rtf_headings as rtf
    from test_word_headings import old

    name, job, entry, annex = "Bea R. Hayes", "Assistant director", "5.2 Work ..... 6", "Annex C. Rates"
    rows = [(name, 1), (job, 0), (entry, 1), (annex, 1), (MORE, 0)]
    assert [s for s in old(tmp_path, *rows) if s.startswith("#")] == ["# " + annex]
    assert odt.headings(odt.h(name), job, odt.h(entry), odt.h(annex), MORE) == ["# " + annex]
    assert rtf.headings(*[(rf"\s{n}", val) for val, n in rows], head=rtf.STYLES) == ["# " + annex]


def test_a_large_unstyled_subheading_stays_inside_its_numbered_section(tmp_path):
    styles = style("Chapter", 0, BOLD + '<w:sz w:val="22"/>')
    styled = '<w:pStyle w:val="Chapter"/>'
    rows = [
        ("1 Survey", "", styled),
        TEXT,
        ("2 Methods", "", styled),
        ("Samples", BOLD + '<w:sz w:val="26"/>'),
        MORE,
        ("ANALYSIS", BOLD),
        TEXT,
        ("3 Findings", "", styled),
        TEXT,
    ]
    found = depths(*rows, styles=styles)
    assert found["Samples"] == 2 and found["ANALYSIS"] >= 2
    assert found["1 Survey"] == found["2 Methods"] == found["3 Findings"] == 1
    path = tmp_path / "chapters.docx"
    path.write_bytes(word(body(rows), styles=styles))
    (result,) = doctwill.ingest(path, chunk_size=64)
    (passage,) = [part for part in result.chunks if MORE in part["text"]]
    # Neighboring sections may share a short packet. Only the local path belongs to Samples.
    assert "## 2 Methods › Samples" in passage["text"].splitlines()


@pytest.mark.parametrize("look", [BOLD + '<w:sz w:val="26"/>', BOLD + CAPITALS])
def test_hand_set_heading_immediately_follows_a_numbered_heading(look):
    styles = style("Chapter", 1, BOLD + '<w:sz w:val="22"/>')
    rows = [MORE, ("4 Collection", "", '<w:pStyle w:val="Chapter"/>'), ("Site selection", look), TEXT]
    assert depths(*rows, styles=styles) == {"4 Collection": 2, "Site selection": 3}


def test_named_provisions_belong_to_the_roman_division_above_them():
    styles = style("Lead", 0, "")
    rows = [
        ("Bylaws", "", '<w:pStyle w:val="Lead"/>'),
        MORE,
        ("I. GENERAL RULES", BOLD),
        "Article 1",
        TEXT,
        "Article 2",
        MORE,
        ("II. INSPECTIONS", BOLD),
        "Article 3",
        TEXT,
    ]
    found = depths(*rows, styles=styles)
    assert found["Article 1"] == found["Article 2"] == found["Article 3"]
    assert found["I. GENERAL RULES"] == found["II. INSPECTIONS"] < found["Article 1"]


def test_a_run_of_roman_numbers_can_cross_fifty_or_one_hundred():
    for sequence in (("XLIX", "L", "LI"), ("XCIX", "C", "CI"), ("CDXCIX", "D", "DI")):
        entries = [f"{roman}. Provision" for roman in sequence]
        rows = [
            part for i, text in enumerate(entries) for part in ((text, BOLD if i else BOLD + LARGE), TEXT)
        ]
        levels = depths(MORE, *rows)
        assert set(levels) == set(entries)
        assert len(set(levels.values())) == 1
