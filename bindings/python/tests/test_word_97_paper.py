"""White letters of Word 97 files. Those on the white paper are left out, as in DOCX files, and all others are
read: the colour alone does not tell that nobody sees them."""

import struct

import doctwill
import pytest
from test_table_titles import IN_TABLE, ROW
from test_word_binary import BODY, SPECIAL, box, boxed, note, noted, officeart, shape, style_sheet, word_97
from test_word_turns import written

BLACK, WHITE, CHOSEN = (0, 0, 0, 0), (255, 255, 255, 0), (0, 0, 0, 255)


def letters(*colour):
    return struct.pack("<H4B", 0x6870, *colour)


def shading(code, back, pattern=0, fore=CHOSEN):
    return struct.pack("<HB4B4BH", code, 10, *fore, *back, pattern)


def one(code, value):
    return struct.pack("<HB", code, value)


def two(code, value):
    return struct.pack("<HH", code, value)


PALE, OF_OLD = letters(*WHITE), one(0x2A42, 8)
BAR, OLD_BAR = shading(0xC64D, BLACK), two(0x442D, 1 << 5)


def read(file):
    doc = doctwill.load_bytes("a.doc", file)
    hidden = doc.metadata.get("hidden_content", {})
    assert not doc.warnings and set(hidden) <= {"text"}
    return " ".join(doc.content.split()), hidden.get("text", 0)


@pytest.mark.parametrize("wide", [False, True])
@pytest.mark.parametrize(
    "look",
    [
        PALE,
        OF_OLD,
        letters(245, 250, 255, 0),
        # The later one counts.
        one(0x2A42, 1) + PALE,
        letters(*BLACK) + OF_OLD,
        # Fills without a colour, and white ones.
        PALE + shading(0xCA71, CHOSEN),
        PALE + shading(0xCA71, WHITE),
        PALE + shading(0xCA71, (255, 255, 255, 255), 0xFFFF),
        PALE + two(0x4866, 0) + one(0x2A0C, 0),
        PALE + two(0x4866, 8 << 5) + one(0x2A0C, 8),
        PALE + two(0x4866, 0xFFFF),
        # Effects that are off.
        PALE + one(0x0838, 0) + one(0x0839, 0) + one(0x2859, 0) + two(0x4845, 0),
    ],
)
def test_white_letters_on_the_paper_are_left_out(wide, look):
    runs = [("SEEN", b""), ("LEAK", look), ("SEEN\r", b""), ("LEAK \x0b LEAK\r", look), ("SEEN\r", b"")]
    # They take up room, so the words beside them stay apart.
    assert read(word_97({BODY: runs}, wide=wide)) == ("SEEN SEEN SEEN", 2)


@pytest.mark.parametrize(
    "look",
    [
        letters(244, 255, 255, 0),
        letters(*CHOSEN),
        PALE + one(0x2A42, 1),
        OF_OLD + letters(255, 255, 255, 255),
        PALE + shading(0xCA71, BLACK),
        PALE + shading(0xCA71, (31, 56, 100, 0)),
        # A pattern, whose own colour is black where Word chooses it
        PALE + shading(0xCA71, WHITE, 1),
        PALE + two(0x4866, 1 << 5),
        PALE + two(0x4866, 1 << 10),
        PALE + one(0x2A0C, 1),
        # An outline, a shadow, letters that are cut in or stand out, and a light that moves around them
        *(PALE + one(code, 1) for code in (0x0838, 0x0839, 0x0854, 0x0858, 0x2859)),
        # Raised letters can stand on the fill of another line.
        PALE + two(0x4845, 12),
    ],
)
def test_white_letters_that_show_or_may_show_are_read(look):
    assert read(word_97({BODY: [("SEEN", b""), (" SEEN\r", look)]})) == ("SEEN SEEN", 0)


@pytest.mark.parametrize(
    ("styles", "mark", "look", "leaks"),
    [
        ([(0, "Pale", 0xFFF, PALE)], (0, b""), b"", True),
        ([(0, "Pale", 0xFFF, PALE), (91, "Below it", 0, b"")], (1, b""), b"", True),
        ([(0, "Normal"), (91, "Pale letters", PALE)], (0, b""), two(0x4A30, 1), True),
        ([(0, "Normal")], (0, shading(0xC64D, WHITE)), PALE, True),
        # The letters take the colour of their style back.
        ([(0, "Pale", 0xFFF, PALE)], (0, b""), letters(*CHOSEN), False),
        ([(0, "Pale", 0xFFF, PALE), (91, "Not so", 0, letters(*BLACK))], (1, b""), b"", False),
        # The fill of the paragraph, of its style or of its letters
        ([(0, "Normal")], (0, BAR), PALE, False),
        ([(0, "Normal")], (0, OLD_BAR), PALE, False),
        ([(0, "Lit", 0xFFF, one(0x2A0C, 7))], (0, b""), PALE, False),
        ([(0, "Normal"), (91, "Bar", PALE + shading(0xCA71, BLACK))], (0, b""), two(0x4A30, 1), False),
        # A frame can stand on anything.
        ([(0, "Normal")], (0, two(0x8418, 1440)), PALE, False),
        ([(0, "Normal")], (0, one(0x2423, 2)), PALE, False),
    ],
)
def test_the_colour_and_the_fill_can_come_from_a_style(styles, mark, look, leaks):
    file = word_97(
        {BODY: [("WORDS\r", look), ("SEEN\r", letters(*BLACK))]}, styles=styles, marks=[mark, (0, b"")]
    )
    assert read(file) == (("SEEN", 1) if leaks else ("WORDS SEEN", 0))


def test_white_letters_are_read_in_a_file_without_styles():
    file = word_97({BODY: [("SEEN", b""), (" SEEN\r", PALE)]}, tables=[(0xA2, b"")])
    assert doctwill.load_bytes("a.doc", file).content == "SEEN SEEN"


def sheets():
    normal, fill = style_sheet([(0, "Normal")]), one(0x2A0C, 7)
    # Fewer styles than the number that a text names, and an empty place
    yield normal, 1
    yield normal[:2] + struct.pack("<H", 2) + normal[4:] + bytes(2), 1
    # A fill that cannot be read, for its record ends too early
    yield style_sheet([(0, "Lit", 0xFFF, fill)]).replace(fill, two(0x4A30, 0)[:3]), 0


@pytest.mark.parametrize(("sheet", "style"), sheets())
@pytest.mark.parametrize("of_letters", [False, True])
def test_white_letters_are_read_where_the_file_does_not_hold_their_style(sheet, style, of_letters):
    look = PALE + two(0x4A30, style) if of_letters else PALE
    marks = [(0 if of_letters else style, b""), (0, b"")]
    runs = [("SEEN\r", look), ("SEEN\r", letters(*BLACK))]
    assert read(word_97({BODY: runs}, marks=marks, tables=[(0xA2, sheet)])) == ("SEEN SEEN", 0)


@pytest.mark.parametrize(
    ("mark", "leaks"),
    [
        (b"", True),
        # Twelve points, one line and more, a line that grows with its letters, and one without a height
        *((struct.pack("<Hhh", 0x6412, *line), True) for line in [(-240, 0), (240, 1), (120, 0), (0, 1)]),
        *((struct.pack("<Hhh", 0x6412, *line), False) for line in [(-239, 0), (239, 1)]),
        (one(0x261B, 0x50), False),
    ],
)
@pytest.mark.parametrize("bar", [BAR, OLD_BAR, b""])
def test_a_fill_counts_for_all_text_where_letters_can_leave_their_line(mark, leaks, bar):
    runs = [("SEEN\r", b""), ("Quay\r", b""), ("LEAK\r", PALE)]
    file = word_97({BODY: runs}, styles=[(0, "Normal")], marks=[(0, bar), (0, mark), (0, b"")])
    assert read(file) == (("SEEN Quay", 1) if leaks or not bar else ("SEEN Quay LEAK", 0))


@pytest.mark.parametrize("bar", [BAR, b""])
@pytest.mark.parametrize("margin", [1440, -1440])
def test_a_fill_counts_for_all_text_where_a_page_begins_on_its_head(bar, margin):
    runs, place = [("SEEN\r", b""), ("LEAK\r", PALE)], 0x600
    section = struct.pack("<II", 0, 10) + struct.pack("<HIHI", 0, place, 0, 0xFFFFFFFF)
    marks = [(0, bar), (0, b"")]
    file = word_97({BODY: runs}, styles=[(0, "Normal")], marks=marks, tables=[(0xCA, section)])
    # The record of the section stands in the room between the head of the file and its text.
    at, record = file.index(b"\xec\xa5\xc1") + place, struct.pack("<HHh", 4, 0x9023, margin)
    file = file[:at] + record + file[at + len(record) :]
    assert read(file) == (("SEEN LEAK", 0) if bar and margin < 0 else ("SEEN", 1))


def cells(code, *fills):
    return struct.pack("<HB", code, sum(map(len, fills))) + b"".join(fills)


@pytest.mark.parametrize(
    ("row", "leaks"),
    [
        (b"", True),
        (cells(0xD612, shading(0, CHOSEN)[3:], shading(0, WHITE)[3:]), True),
        (cells(0xD612, shading(0, CHOSEN)[3:], shading(0, BLACK)[3:]), False),
        (cells(0xD670, shading(0, BLACK)[3:]), False),
        (cells(0xD609, struct.pack("<HH", 0, 8 << 5)), True),
        (cells(0xD609, struct.pack("<HH", 0, 1 << 5)), False),
        (cells(0xD62D, b"\0\1", shading(0, BLACK)[3:]), False),
    ],
)
def test_the_fill_of_a_cell_counts_where_letters_can_leave_their_line(row, leaks):
    runs = [("SEEN\x07", b""), ("SEEN\x07\x07", b""), ("LEAK\r", PALE), ("SEEN\r", b"")]
    marks = [(0, IN_TABLE), (0, IN_TABLE), (0, IN_TABLE + ROW + row), (0, b""), (0, two(0x8418, 1440))]
    text, hidden = read(word_97({BODY: runs}, styles=[(0, "Normal")], marks=marks))
    assert (text.count("SEEN"), "LEAK" in text, hidden) == (3, not leaks, int(leaks))


def test_white_letters_in_a_table_are_read():
    runs = [("SEEN\x07", PALE), ("SEEN\x07\x07", b""), ("LEAK\r", PALE)]
    marks = [(0, IN_TABLE), (0, IN_TABLE), (0, IN_TABLE + ROW), (0, b"")]
    text, hidden = read(word_97({BODY: runs}, styles=[(0, "Normal")], marks=marks))
    assert (text.count("SEEN"), "LEAK" in text, hidden) == (2, False, 1)


def test_white_letters_in_notes_and_heads_are_left_out_but_not_those_in_comments():
    runs = [("SEEN", b""), note("footnote", [(" LEAK", PALE), (" SEEN", b"")])]
    text, hidden = read(noted([*runs, note("endnote", [(" LEAK", PALE), (" SEEN", b"")]), (".\r", b"")]))
    assert (text.count("SEEN"), "LEAK" in text, hidden) == (3, False, 2)
    text, hidden = read(noted([("SEEN", b""), note("comment", [(" SEEN", PALE)]), (".\r", b"")], ["Ada"]))
    assert (text.count("SEEN"), hidden) == (2, 0)
    text, hidden = read(boxed([("SEEN\r", b"")], [("SEEN", b""), (" LEAK", PALE)]))
    assert (text.count("SEEN"), "LEAK" in text, hidden) == (2, False, 1)


def test_white_letters_in_a_box_are_read():
    text, hidden = read(boxed([("SEEN", b""), box([("SEEN", PALE)]), (" LEAK", PALE), (".\r", b"")]))
    assert (text.count("SEEN"), "LEAK" in text, hidden) == (2, False, 1)


def shapes(place, *flags):
    """The places of shapes with these flags, which stand at the first characters of the text."""
    ends = struct.pack(f"<{len(flags) + 1}I", *range(len(flags)), 5)
    return place, ends + b"".join(struct.pack("<I16xHI", 1040 + i, flag, 0) for i, flag in enumerate(flags))


def paper(*fill):
    """The drawings of a file with a shape that stands for the paper."""
    look = b"".join(struct.pack("<HI", 0x1BF, value) for value in fill)
    about = officeart(0xF00A, struct.pack("<II", 1025, 0xC00), version=2)
    sheet = officeart(0xF004, about + officeart(0xF00B, look, len(fill), 3))
    page = officeart(0xF002, officeart(0xF003, shape(1024, 0, about=5)) + sheet)
    return 0x22A, officeart(0xF000, b"") + b"\0" + page


BESIDE, BEFORE, BEHIND = 2 << 5, 3 << 5, 3 << 5 | 1 << 14


@pytest.mark.parametrize(
    ("tables", "leaks"),
    [
        ([shapes(0x1DA, BESIDE, BEFORE)], True),
        ([shapes(0x1DA, BESIDE, BEHIND)], False),
        ([shapes(0x1DA, 9 << 5)], False),
        ([shapes(0x1E2, BESIDE)], False),
        ([paper(1 << 20)], True),
        ([paper(1 << 20 | 1 << 4)], False),
        ([paper()], False),
        # The drawings end in the middle.
        ([(0x22A, paper(1 << 20)[1][:-3])], False),
        ([(0x22A, b"\0\0\0\xf0")], False),
    ],
)
def test_all_white_letters_are_read_where_something_can_lie_behind_the_text(tables, leaks):
    file = word_97({BODY: [("SEEN\r", b""), ("LEAK\r", PALE)]}, tables=tables)
    text = " ".join(doctwill.load_bytes("a.doc", file).content.split())
    assert text == ("SEEN" if leaks else "SEEN LEAK")


@pytest.mark.parametrize(
    ("look", "leaks"),
    [
        (0x62 << 1 | 8 << 8, True),
        (0x62 << 1 | 1 << 8, False),
        # Raised letters, which stay in their line
        (0x68 << 1 | 1 << 8, False),
    ],
)
def test_a_piece_of_the_text_can_have_the_colour_itself(look, leaks):
    # Each paragraph is a piece of its own.
    pieces = [(2048, 0), (2053, look)]
    record = struct.pack("<BIIII", 2, 28, 0, 5, 11)
    record += b"".join(struct.pack("<HIH", 0, 2 * at | 0x40000000, prm) for at, prm in pieces)
    file = word_97({BODY: [("SEEN\r", b""), ("WORDS\r", b"")]}, tables=[(0x1A2, record)])
    assert read(file) == (("SEEN", 1) if leaks else ("SEEN WORDS", 0))


def test_white_letters_whose_bytes_show_elsewhere_are_read():
    # A fast save can use the same bytes twice, once with a look of its own. The file has to be no small one.
    quay = [("Quay " * 200, b"")]
    text, hidden = read(written(quay, [("SEEN", b""), (" LEAK", PALE)]))
    assert (text.count("SEEN"), text.count("LEAK"), hidden) == (1, 0, 1)
    text, hidden = read(written(quay, [("SEEN", b""), (" LEAK", PALE)], times=2))
    assert (text.count("SEEN"), text.count("LEAK"), hidden) == (2, 2, 0)


def test_what_is_no_letter_stays_where_the_letters_are_white():
    runs = [("SEEN", b""), ("\x02", SPECIAL + PALE), ("LEAK", PALE), ("\x0c", PALE), ("SEEN\r", b"")]
    assert read(word_97({BODY: runs})) == ("SEEN SEEN", 1)
