"""Tables of values without upright rules on a page that is read from the right. They begin where their rows are begun, or at
the side of the names, if the page paints every line from the left."""

import pytest
import test_pdf_rtl_tables
from test_pdf_rtl_tables import EDGES, HEAD, LATER, ROWS, fields, load

ABOVE = ["הדוח השנתי של הנמל מציג את הפעילות בשנה", "החולפת לפי רבעונים והמספרים נבדקו כולם."]
BELOW = ["המספרים נבדקו על ידי משרד הנמל ופורסמו", "בחודש פברואר של השנה החדשה בעיר."]
LATIN = [
    ["Quarter", "Ships", "Cargo", "Crew"],
    ["First", "128", "4310", "31"],
    ["Second", "164", "5275", "42"],
    ["Third", "201", "6940", "57"],
]
"""The last column has values too, so that the names tell where the rows begin."""


def rows_of(rows, *, first="right", rules=True, top=220, step=16):
    """The rules below the rows, and the texts in the order of the rows: font, right end, height."""
    count = len(EDGES) - 1
    lines, shows = [], []
    for r, row in enumerate(rows):
        y = top - step * r
        for at, text in enumerate(row):
            left = count - 1 - at if first == "right" else at
            right = EDGES[left + 1] - 4 if first == "right" else EDGES[left] + 4 + 5.4 * len(text)
            if text:
                shows.append((text, right, y))
        lines.append(b"40 %d m 380 %d l S" % (y - 5, y - 5))
    return [b"40 %d m 380 %d l S" % (top + 11, top + 11), *lines] * rules, shows


def page(tmp_path, *tables, above=ABOVE, below=BELOW, foot=None, from_left=False):
    rules = [rule for table in tables for rule in table[0]]
    shows = [(line, 376, 280 - 14 * n) for n, line in enumerate(above)]
    shows += [show for table in tables for show in table[1]]
    foot = foot or min(y for _, _, y in shows) - 40
    shows += [(line, 376, foot - 14 * n) for n, line in enumerate(below)]
    if from_left:
        shows.sort(key=lambda show: (-show[2], show[1] - 5.4 * len(show[0])))
    return load(tmp_path, (rules, shows))


def around(doc):
    """The text above and below the tables, each part as one line."""
    parts, last = [[]], False
    for line in doc.content.splitlines():
        table = line.startswith("|")
        if table and not last:
            parts.append([])
        last = table
        if not table:
            parts[-1] += line.replace("*", " ").replace("#", " ").split()
    return [" ".join(part) for part in parts]


@pytest.mark.parametrize("rules", [True, False], ids=["ruled", "bare"])
def test_the_rows_begin_at_the_right(tmp_path, rules):
    doc = page(tmp_path, rows_of([HEAD, *ROWS], rules=rules))
    assert fields(doc) == [HEAD, *ROWS], doc.content
    assert around(doc) == [" ".join(ABOVE), " ".join(BELOW)]
    assert doc.tables[0]["headers"] == HEAD


@pytest.mark.parametrize("rules", [True, False], ids=["ruled", "bare"])
@pytest.mark.parametrize("first", ["right", "left"])
@pytest.mark.parametrize("from_left", [False, True], ids=["read", "seen"])
def test_names_and_values_tell_the_first_column(tmp_path, first, rules, from_left):
    """The page can paint all lines from the left."""
    doc = page(tmp_path, rows_of(LATIN, first=first, rules=rules), from_left=from_left)
    assert fields(doc) == LATIN, doc.content
    assert around(doc) == [" ".join(ABOVE), " ".join(BELOW)]


def test_a_row_that_can_begin_at_both_sides_is_no_row_of_a_table(tmp_path):
    """Words in the first and in the last column, and every line of the page is painted from the left."""
    doc = page(tmp_path, rows_of([HEAD, *ROWS]), from_left=True)
    assert fields(doc) == []
    assert all(field in doc.content for row in ROWS for field in row)


@pytest.mark.parametrize("step", [10, 12, 16])
def test_the_text_right_below_the_last_field_is_no_part_of_it(tmp_path, step):
    rows = [HEAD, *ROWS]
    doc = page(tmp_path, rows_of(rows, rules=False, step=step), foot=220 - step * len(rows))
    assert fields(doc) == rows, doc.content
    assert around(doc) == [" ".join(ABOVE), " ".join(BELOW)]


def test_values_without_names_over_them_are_no_whole_table(tmp_path):
    doc = page(tmp_path, rows_of(ROWS))
    assert fields(doc) == [], doc.content
    assert all(field in doc.content for row in ROWS for field in row)


def test_the_title_of_the_next_table_ends_a_table(tmp_path):
    title = "טבלה 2. הפעילות בהמשך השנה"
    first, second = rows_of([HEAD, *ROWS[:3]]), rows_of([HEAD, *LATER], top=140)
    doc = page(tmp_path, first, ([], [(title, 376, 156)]), second)
    assert fields(doc) == [HEAD, *ROWS[:3], HEAD, *LATER], doc.content
    assert around(doc) == [" ".join(ABOVE), title, " ".join(BELOW)]


@pytest.mark.parametrize("side", ["right", "left"])
@pytest.mark.parametrize("order", ["lines", "margin"])
@pytest.mark.parametrize("role", [None, 110, 60], ids=["text", "beside", "over"])
def test_the_numbers_of_lines_are_no_column(tmp_path, side, order, role):
    """A judgement whose lines are numbered at the margin. Its parties stand in two columns above them."""
    lines = [ABOVE[0][:20], "", ABOVE[1][:17], *ABOVE, *BELOW, *ABOVE, *BELOW]
    text = [(line, 350, 257 - 14 * n) for n, line in enumerate(lines) if line]
    numbers = [(str(n + 1), 376 if side == "right" else 60, 257 - 14 * n) for n in range(len(lines))]
    shows = [*text, *numbers]
    if order == "lines":
        shows.sort(key=lambda show: (-show[2], -show[1]))
    if role:
        parties = [("מדינת ישראל", "המאשימה"), ("סגל אליצור", "הנאשם")]
        rows = [
            [(name, 350, 285 - 14 * n), (word, role, 285 - 14 * n)] for n, (name, word) in enumerate(parties)
        ]
        shows = [*rows[0], *rows[1], *shows]
    doc = load(tmp_path, ([], shows))
    assert fields(doc) == [], doc.content
    assert all(line in " ".join(doc.content.split()) for line in lines)


def test_years_are_no_numbers_of_lines(tmp_path):
    rows = [["שנה", "ספינות"], *([str(2015 + n), f"4,{310 + 37 * n}"] for n in range(5))]
    doc = page(tmp_path, rows_of(rows))
    assert fields(doc) == rows, doc.content


@pytest.mark.parametrize(
    ("right", "y", "text"), [(EDGES[2] - 4, 188, "5275"), (376, 188, "שני"), (376, 280, ABOVE[0])]
)
def test_no_link_is_lost(tmp_path, monkeypatch, right, y, text):
    """The rows of a table have no room for one, so that a table with a link stays as lines."""
    area = (right - 5.4 * len(text), y - 2, right, y + 8)
    link = b"<</Type/Annot/Subtype/Link/Rect[%d %d %d %d]/A<</S/URI/URI(https://port.example/2)>>>>" % area
    plain = test_pdf_rtl_tables.write

    def write(path, objects):
        objects[20] = objects[20].replace(b"/Resources", b"/Annots[" + link + b"]/Resources")
        return plain(path, objects)

    monkeypatch.setattr(test_pdf_rtl_tables, "write", write)
    doc = page(tmp_path, rows_of([HEAD, *ROWS]))
    assert f"[{text}](https://port.example/2)" in doc.content
    assert fields(doc) == ([HEAD, *ROWS] if text == ABOVE[0] else [])
