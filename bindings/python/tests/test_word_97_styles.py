"""Bold and italic letters of Word 97 files. A run says how its letters differ from their style, so what it says
means nothing without the styles of the paragraph and of the letters."""

import re
import struct
from itertools import product

import doctwill
import pytest
from test_table_titles import IN_TABLE, ROW
from test_word_binary import BODY, DELETED, HIDDEN, SUPERSCRIPT, box, boxed, note, noted, word_97
from test_word_turns import written

OFF, ON, AS_STYLE, NOT_AS_STYLE = 0, 1, 0x80, 0x81
SAID = [None, OFF, ON, AS_STYLE, NOT_AS_STYLE]
# The number of a style that is not one of Word's own.
OWN = 0xFFE
USUAL = (0, "Normal", 0xFFF, b"")


def said(code, value):
    return b"" if value is None else struct.pack("<HB", code, value)


def bold(value):
    return said(0x0835, value)


def italic(value):
    return said(0x0836, value)


def accent(number):
    """The letters have the style with this number."""
    return struct.pack("<HH", 0x4A30, number)


def lines(file):
    doc = doctwill.load_bytes("a.doc", file)
    assert not doc.warnings
    return [line for line in doc.content.split("\n") if line]


def look(below, value):
    return {None: below, OFF: False, ON: True, AS_STYLE: below, NOT_AS_STYLE: not below}[value]


def letters(parts):
    """Every letter, and whether it is marked."""
    return [(letter, marked) for words, marked in parts for letter in words if letter != " "]


@pytest.mark.parametrize("wide", [False, True])
@pytest.mark.parametrize(("code", "mark"), [(0x0835, "**"), (0x0836, "*")])
def test_letters_are_bold_or_italic_as_their_styles_say(wide, code, mark):
    for below, own, fine in product(SAID, repeat=3):
        styles = [
            USUAL,
            (OWN, "Low", 0, said(code, below)),
            (OWN, "High", 1, said(code, own)),
            (OWN, "Fine", said(code, fine)),
        ]
        paragraph = look(look(False, below), own)
        runs, drawn = [], []
        for value in SAID:
            runs += [("Some words ", b""), ("sign", accent(3) + said(code, value)), (" and ", b"")]
            sign = look(look(paragraph, fine), value)
            drawn += [("Some words ", paragraph), ("sign", sign), (" and ", paragraph)]
        file = word_97({BODY: [*runs, ("so on.\r", b"")]}, wide=wide, styles=styles, marks=[(2, b"")])
        [line] = lines(file)
        marked = [(words, i % 2 == 1) for i, words in enumerate(line.split(mark))]
        assert letters(marked) == letters([*drawn, ("so on.", paragraph)]), (below, own, fine)


LEAD, QUOTE = (OWN, "Lead", 0, bold(ON)), (OWN, "Quote", 0, italic(ON))
# It makes a line too long for a heading.
REST = "of the four that stand here, and it goes on for longer than any heading does, to the end of the line."


@pytest.mark.parametrize("wide", [False, True])
def test_a_run_over_several_paragraphs_looks_in_each_as_its_style_says(wide):
    one, two, three, four = (f"{number} {REST}" for number in ("One", "Two", "Three", "Four"))
    text = f"{one}\r{two}\r\r{three}\r{four}\r"
    marks = [(0, b""), (1, b""), (1, b""), (2, b""), (0, b"")]
    more = {"wide": wide, "styles": [USUAL, LEAD, QUOTE], "marks": marks}
    assert lines(word_97({BODY: [(text, b"")]}, **more)) == [one, f"**{two}**", f"*{three}*", four]
    # The run begins and ends inside of a paragraph.
    runs = [(text[:4], b""), (text[4:-10], bold(NOT_AS_STYLE)), (text[-10:], b"")]
    assert lines(word_97({BODY: runs}, **more)) == [
        f"One **{REST}**",
        two,
        f"***{three}***",
        f"**Four {REST[:-10]}** {REST[-9:]}",
    ]


@pytest.mark.parametrize("wide", [False, True])
@pytest.mark.parametrize(
    ("count", "own"),
    [
        # Runs that say so much that a page has no room for more
        (45, struct.pack("<HH", 0x486D, 0x0409)),
        # More runs than the shared reader takes from one page
        (100, b""),
    ],
)
def test_a_full_page_of_runs_in_a_bold_style(wide, count, own):
    runs = [(f"w{i} ", own + (bold(NOT_AS_STYLE) if i == 40 else b"")) for i in range(count - 1)]
    file = word_97({BODY: [*runs, ("end.\r", b"")]}, wide=wide, styles=[USUAL, LEAD], marks=[(1, b"")])
    words = [f"w{i}" for i in range(count - 1)] + ["end."]
    assert lines(file) == [f"**{' '.join(words[:40])}** w40 **{' '.join(words[41:])}**"]


def test_many_pages_of_runs_in_a_bold_style():
    runs = [(f"w{i} ", bold(NOT_AS_STYLE) if i % 40 == 7 else b"") for i in range(4000)]
    file = written(runs, [("Then all is plain.", b"")], runs, styles=[USUAL, LEAD], marks=[1, 0, 0])
    first, second, third = lines(file)
    plain = " ".join(f"w{i}" for i in range(4000))
    assert [line.replace("*", "") for line in (first, second, third)] == [plain, "Then all is plain.", plain]
    assert first.split("**")[2:-1:2] == [f" w{i} " for i in range(7, 4000, 40)]
    assert third.split("**")[1::2] == [f"w{i}" for i in range(7, 4000, 40)]


HEAD = (1, "heading 1", 0, bold(ON))


@pytest.mark.parametrize(
    ("runs", "line"),
    [
        ([("The old quay", b"")], "The old quay"),
        ([("The ", b""), ("old quay", bold(ON))], "The old quay"),
        ([("The ", b""), ("old quay", accent(2))], "The old quay"),
        ([("The ", b""), ("old", bold(NOT_AS_STYLE)), (" quay", b"")], "**The** old **quay**"),
        ([("The ", b""), ("old", italic(NOT_AS_STYLE)), (" quay", b"")], "The *old* quay"),
        ([("The old quay", bold(NOT_AS_STYLE))], "The old quay"),
    ],
)
def test_a_heading_shows_only_what_differs_from_the_rest_of_it(runs, line):
    styles = [USUAL, HEAD, (OWN, "Fine", bold(ON))]
    body = [*runs, ("\r", b""), ("It was measured in spring.\r", b"")]
    file = word_97({BODY: body}, styles=styles, marks=[(1, b""), (0, b"")])
    assert lines(file) == [f"# {line}", "It was measured in spring."]


def test_letters_that_a_style_makes_bold_read_as_those_that_say_it_themselves():
    text = [
        ("Harbour works", 1),
        ("The quay was measured in spring, and two piles were found broken.", 0),
        ("Name\x07Piles\x07\x07", 1),
        ("North quay\x07 12\x07\x07", 0),
        ("South quay\x07 40\x07\x07", 0),
        ("Costs", 1),
        ("They were mended in the same year, and the works were paid by the town.", 0),
    ]
    marks, by_style, by_hand = [], [], []
    for words, number in text:
        cells = words.count("\x07") - 1
        table = [(number, IN_TABLE)] * cells + [(0, IN_TABLE + ROW)]
        marks += table if cells > 0 else [(number, b"")]
        words += "" if cells > 0 else "\r"
        by_style += [(words, b"")]
        by_hand += [(words, bold(ON) if number else b"")]
    styled = lines(word_97({BODY: by_style}, styles=[USUAL, LEAD], marks=marks))
    stated = lines(
        word_97({BODY: by_hand}, styles=[USUAL], marks=[(0, properties) for _, properties in marks])
    )
    assert styled == stated
    assert [styled[0], styled[2], styled[-2]] == ["# Harbour works", "| Name | Piles |", "# Costs"]


@pytest.mark.parametrize("style", [LEAD, HEAD, (6, "heading 6", 0, bold(ON) + italic(ON))])
def test_a_row_in_a_bold_style_names_the_columns_also_in_a_style_for_headings(style, tmp_path):
    # All cells hold words, so that nothing but the look tells which row holds the names.
    rows = [["Quay", "Keeper"], ["North", "Anna"], ["South", "Otto"], ["West", "Ida"]]
    marks = [m for i in range(4) for m in [(int(i == 0), IN_TABLE)] * 2 + [(0, IN_TABLE + ROW)]]
    text = "".join("".join(f"{cell}\x07" for cell in row) + "\x07" for row in rows)
    text = f"It was measured in spring.\r{text}So much for it.\r"
    file = word_97({BODY: [(text, b"")]}, styles=[USUAL, style], marks=[(0, b""), *marks, (0, b"")])
    (path := tmp_path / "a.doc").write_bytes(file)
    assert re.findall("<th[ >].*?</th>", doctwill.convert(path, to="html")) == [
        "<th>Quay</th>",
        "<th>Keeper</th>",
    ]


@pytest.mark.parametrize("wide", [False, True])
def test_hidden_words_in_a_bold_style_stay_hidden(wide):
    runs = [
        ("SEEN ", b""),
        ("LEAK ", HIDDEN),
        ("SEEN ", bold(NOT_AS_STYLE)),
        ("LEAK ", HIDDEN + bold(NOT_AS_STYLE)),
        ("LEAK\rLEAK ", HIDDEN + accent(2)),
        ("SEEN.\r", accent(2)),
    ]
    styles, marks = [USUAL, LEAD, (OWN, "Fine", italic(NOT_AS_STYLE))], [(1, b""), (0, b"")]
    file = word_97({BODY: runs}, wide=wide, styles=styles, marks=marks)
    doc = doctwill.load_bytes("a.doc", file)
    assert doc.content.split() == ["**SEEN**", "SEEN", "*SEEN.*"]
    assert doc.metadata["hidden_content"] == {"text": 3}


def test_hidden_words_stay_hidden_in_a_file_that_breaks_off():
    # White words on white paper, which only the private copy of the file leaves out. The stream with the tables is
    # the last one, and its end is lost.
    white = struct.pack("<H4B", 0x6870, 255, 255, 255, 0)
    runs = [("SEEN ", b""), ("LEAK ", white), ("SEEN.\r", bold(NOT_AS_STYLE))]
    file = word_97({BODY: runs}, styles=[USUAL, LEAD], marks=[(1, b"")])
    whole, broken = (doctwill.load_bytes("a.doc", data) for data in (file, file[:-512]))
    assert whole.content.split() == ["**SEEN**", "SEEN."] and "LEAK" not in broken.content
    assert broken.metadata["hidden_content"] == whole.metadata["hidden_content"] == {"text": 1}


def test_a_file_that_has_lost_what_it_hides_says_so():
    runs = [("SEEN ", b""), ("LEAK ", HIDDEN), ("SEEN.\r", accent(2))]
    file = word_97({BODY: runs}, styles=[USUAL, LEAD, (OWN, "Fine", bold(ON))], marks=[(1, b"")])
    # On the page with three runs, it is lost where the last ones begin and where the records of all stand. The
    # records themselves are still there.
    pages = range(512, len(file), 512)
    page = next(at for at in pages if file[at + 511] == 3 and HIDDEN in file[at : at + 511])
    broken = file[: page + 8] + bytes(8 + 3) + file[page + 19 :]
    told = "Hidden DOC text could not be fully removed. The text may contain words that Word does not show."
    assert told in doctwill.load_bytes("a.doc", broken).warnings
    assert told not in doctwill.load_bytes("a.doc", file).warnings


def test_deleted_words_stay_out_in_a_file_that_calls_a_part_of_it_free():
    # So many paragraphs that the last sector of the text holds the properties of some. Only the properties of the
    # letters tell what was deleted.
    runs = [("SEEN ", b""), ("LEAK ", DELETED), ("SEEN.\r", bold(NOT_AS_STYLE))] * 14
    file = word_97({BODY: runs}, styles=[USUAL, LEAD], marks=[(1, b"")] * 14)
    # The first sector is the table of all others. The first chain in it is that of the directory.
    ends = [at for at, after in enumerate(struct.unpack_from("<128I", file, 512)) if after == 0xFFFFFFFE]
    assert len(ends) == 3
    for end in ends[1:]:
        damaged = bytearray(file)
        struct.pack_into("<I", damaged, 512 + 4 * end, 0xFFFFFFFF)
        words = doctwill.load_bytes("a.doc", bytes(damaged)).content.replace("*", "").split()
        assert words == ["SEEN", "SEEN."] * 14


def test_the_style_of_a_paragraph_is_one_for_paragraphs_and_its_properties_can_name_it():
    named = [struct.pack("<HH", 0x4600, number) for number in range(3)]
    # The second style is one for letters.
    styles = [USUAL, (OWN, "Fine", bold(ON)), LEAD]
    marks = [(1, b""), (0, named[2]), (2, named[0]), (2, named[1]), (2, b"")]
    text = [f"{number} {REST}" for number in ("One", "Two", "Three", "Four", "Five")]
    file = word_97({BODY: [("".join(f"{line}\r" for line in text), b"")]}, styles=styles, marks=marks)
    bolds = (False, True, False, False, True)
    assert lines(file) == [
        f"**{line}**" if marked else line for line, marked in zip(text, bolds, strict=True)
    ]


def test_styles_that_the_file_does_not_hold_change_nothing():
    # Two styles that are based on each other, one based on itself, and numbers without a style
    styles = [USUAL, (OWN, "Low", 2, bold(NOT_AS_STYLE)), (OWN, "High", 1, b""), (OWN, "Same", 3, italic(ON))]
    runs = [("One, ", b""), ("two, ", accent(77)), (f"three {REST}\r", accent(1) + bold(ON))] * 5
    file = word_97({BODY: runs}, styles=styles, marks=[(number, b"") for number in (0, 1, 3, 88, 4095)])
    found = doctwill.load_bytes("a.doc", file).content.split("\n\n")
    assert [line.replace("*", "") for line in found] == [f"One, two, three {REST}"] * 5
    assert [found[0], *found[3:]] == [f"One, two, **three {REST}**"] * 3


@pytest.mark.parametrize("wide", [False, True])
def test_bold_and_italic_letters_in_notes_and_comments(wide):
    see = [(" ", b""), ("See", italic(ON)), (" First Report at 7, and ", b""), ("not", bold(ON))]
    area = [
        (" 5 km", bold(ON)),
        ("2", bold(ON) + SUPERSCRIPT),
        (" of ", bold(ON)),
        ("land", bold(ON) + italic(ON)),
    ]
    body = [
        ("The mill stands since 1870", b""),
        note("footnote", [*see, (" the last.", b"")]),
        (" and grinds rye", b""),
        # Blanks say nothing.
        note(
            "comment",
            [("All", italic(ON)), (" of ", b""), ("it ", italic(ON)), ("is good.", italic(ON))],
            by=1,
        ),
        (" for all", b""),
        note("comment", [("Not ", b""), ("one", said(0x0837, ON)), (" two", said(0x2A53, ON)), (".", b"")]),
        (" with two stones", b""),
        note("endnote", area),
        (".\r", b""),
    ]
    text = doctwill.load_bytes("a.doc", noted(body, authors=["Ada", "Bob"], wide=wide)).content
    assert "[^1]: *See* First Report at 7, and **not** the last." in text
    assert "**Comment (Bob):** *All* of *it is good.*" in text
    assert "**Comment (Ada):** Not ~~one two.~~" in text
    assert "[^i]: **5 km<sup>2</sup> of *land***" in text


@pytest.mark.parametrize("wide", [False, True])
def test_bold_and_italic_letters_in_boxes_and_margins(wide):
    inside = [
        [("Updated", bold(ON)), (" events of the year", b"")],
        # Of two lines with the same words, nobody can tell later which is which.
        [("Notes", italic(ON)), (" of the board", b"")],
        [("Notes of the board", b"")],
        [("Hidden: ", b""), ("LEAK ", bold(ON) + HIDDEN), ("seen", bold(ON))],
    ]
    boxes = [box(runs) for runs in inside]
    head = [("The ", b""), ("quay", bold(ON)), (" of 1870\r", b"")]
    file = boxed([("Text", b""), *boxes, (".\r", b"")], head, wide=wide)
    lines = doctwill.load_bytes("a.doc", file).content.split("\n\n")
    shown = ["**Updated** events of the year", "Notes of the board", "Notes of the board", "Hidden: **seen**"]
    assert sorted(lines) == sorted([*shown, "The **quay** of 1870", "Text."])
