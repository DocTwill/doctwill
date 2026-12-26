"""The text around the ruled tables of a page that cannot be read in the order of its painting, as a page in a
right-to-left script: its paragraphs, titles and lists are those of any other page."""

import doctwill
import pytest
from test_pdf_order import grid, page, t
from test_pdf_rtl_line import HEBREW, letters, read
from test_pdf_rtl_shows import right, show

WORDS = " ".join(HEBREW)
LINES = [f"{WORDS} {end}" for end in ("וגם", "ואז", "כמו")] + [HEBREW[0] + "."]
ITEMS = ["ילדים בבית ספר", "דוח שנתי חדש", "שלום עולם חברה"]
CELLS = [["שלום", "עולם"], ["חברה", "חדש"]]
ROW = "| שלום | עולם |"
"""The first row: the table begins at the right, and its cells are painted from there."""


def table(chars, top=120):
    """Two rows of two cells, 40 points high each."""
    draws = [b"%d %d m %d %d l S" % (x, top - 80, x, top) for x in (60, 220, 380)]
    draws += [b"60 %d m 380 %d l S" % (y, y) for y in (top - 80, top - 40, top)]
    for row, cells in enumerate(CELLS):
        y = top - 24 - 40 * row
        draws += [right(chars, text, x, y) for text, x in zip(cells, (372, 212), strict=True)]
    return draws


def signs(*texts):
    return letters([[("R", text)] for text in (*texts, *(text for row in CELLS for text in row))])


@pytest.mark.parametrize("rules", ["rows", "border", "grid"])
@pytest.mark.parametrize("late", [False, True])
@pytest.mark.parametrize("split", [False, True], ids=["inline", "separate"])
@pytest.mark.parametrize("count", [2, 5])
@pytest.mark.parametrize("columns", [2, 3])
def test_notes_beside_a_small_table_are_not_a_long_cell(tmp_path, rules, late, split, count, columns):
    data = [
        ["Part", "A", "B"],
        ["Door", "12", "17"],
        ["Brake", "24", "19"],
        ["Rear", "36", "20"],
        ["Glass", "8", "10"],
    ]
    rows = [row[:columns] for row in data[:count]]
    left, margin = (48, 268) if columns == 2 else (328, 52)
    width = 200 // columns
    right_edge = left + width * columns
    bottom = 660 - 18 * count
    if rules == "border":
        frame = b"%d %d %d %d re S\n" % (left, bottom, width * columns, 18 * count)
    else:
        frame = b"".join(
            b"%d %d m %d %d l S\n" % (left, y, right_edge, y) for y in range(660, bottom - 1, -18)
        )
        if rules == "grid":
            frame += b"".join(
                b"%d %d m %d 660 l S\n" % (x, bottom, x) for x in range(left, right_edge + 1, width)
            )
    fields = b"".join(
        t(left + 4 + width * j, 145 + 18 * i, text, 10, b"F1" if i else b"F2")
        for i, row in enumerate(rows)
        for j, text in enumerate(row)
    )
    sections = [
        ["Lamps", "The lamp lights up:", "when the engine starts.", "when the door opens."],
        ["Belts", "Fasten the belt:", "before starting the engine.", "after adjusting your seat."],
    ]
    headings = []
    paragraphs = []
    for i, (title, lead, *items) in enumerate(sections):
        top = 142 + 68 * i
        headings.append(t(margin, top, title, 12, b"F2"))
        body = t(margin, top + 15, lead, 10)
        for j, item in enumerate(items):
            y = top + 30 + j * 15
            body += (
                t(margin, y, "•", 10) + t(margin + 16, y, item, 10)
                if split
                else t(margin, y, "• " + item, 10)
            )
        paragraphs.append(body)
    notes = paragraphs + headings if late else [a + b for a, b in zip(headings, paragraphs, strict=True)]
    doc = doctwill.load(
        page(tmp_path / "notes.pdf", frame + fields + b"".join(notes)), include_table_cells=True
    )
    lines = doc.content.splitlines()
    for heading, lead, *items in sections:
        assert any(line.strip("#* ") == heading for line in lines)
        assert doc.content.count(lead) == 1
        assert all("- " + item in lines for item in items)
        if columns == 2 and count == 5 and rules != "grid":
            assert "\n".join("- " + item for item in items) in doc.content
    positions = [doc.content.index(text) for section in sections for text in section]
    assert positions == sorted(positions)
    assert len(doc.tables) == 1
    assert (doc.tables[0]["rows"], doc.tables[0]["columns"]) == (count, columns)
    assert [cell["text"] for cell in doc.tables[0]["cells"]] == [word for row in rows for word in row]


@pytest.mark.parametrize("left", [True, False])
@pytest.mark.parametrize("draw", ["interleaved", "table", "notes"])
def test_a_table_beside_the_instructions_keeps_all_its_fields(tmp_path, left, draw):
    x, text = (45, 288) if left else (335, 58)
    rows = [["Area", "Width", "Depth"], ["Front", "24", "6"]]
    top = 130
    # A table with only horizontal rules, drawn together with the notes or separately.
    border = b"".join(b"%d %d m %d %d l S\n" % (x, y, x + 213, y) for y in [662, 644, 626])
    fields = [
        t(x + 4 + 71 * j, top + 13 + i * 18, word, 10, b"F1" if i else b"F2")
        for i, row in enumerate(rows)
        for j, word in enumerate(row)
    ]
    lines = [
        t(text, 142, "Access", 12, b"F2"),
        t(text, 157, "Open the door:", 10),
        t(text, 172, "• after the bus stops.", 10),
        t(text, 187, "• before removing the bags.", 10),
        t(text, 210, "Exit", 12, b"F2"),
        t(text, 225, "Use the steps for a safe landing.", 10),
    ]
    if draw == "interleaved":
        runs = b"".join(a + b for a, b in zip(fields, lines, strict=True))
    else:
        runs = b"".join(fields + lines if draw == "table" else lines + fields)
    doc = doctwill.load(page(tmp_path / "access.pdf", border + runs), include_table_cells=True)
    assert [(table["rows"], table["columns"]) for table in doc.tables] == [(2, 3)]
    assert [cell["text"] for cell in doc.tables[0]["cells"]] == [word for row in rows for word in row]
    for item in ["- after the bus stops.", "- before removing the bags."]:
        assert item in doc.content.splitlines()
    assert (doc.content.index("Area") < doc.content.index("Access")) == left


def test_bullets_inside_an_actual_grid_do_not_make_a_side_column(tmp_path):
    cells = [["Name", "Limit", "Note"], ["Front", "10", "• wait here"], ["Rear", "12", "• stay seated"]]
    data = grid(48, 140, [100, 100, 200], cells, 24)
    doc = doctwill.load(page(tmp_path / "inside.pdf", data))
    assert [(table["rows"], table["columns"]) for table in doc.tables] == [(3, 3)]
    assert all(word in doc.content for word in ["wait here", "stay seated"])


def test_the_lines_of_a_paragraph_stay_together(tmp_path):
    chars = signs(*LINES)
    draws = [right(chars, text, 380, 270 - 13 * n) for n, text in enumerate(LINES)]
    assert read(tmp_path, chars, [*draws, *table(chars)])[:2] == [" ".join(LINES), ROW]


def test_a_dash_that_is_painted_apart_makes_an_item(tmp_path):
    chars = signs(*LINES, "-")
    draws = [right(chars, text, 380, 270 - 13 * n) for n, text in enumerate(LINES)]
    for n, text in enumerate(ITEMS):
        draws += [show(chars, "-", 374, 210 - 13 * n), right(chars, text, 356, 210 - 13 * n)]
    found = read(tmp_path, chars, [*draws, *table(chars)])
    assert [line for line in found if line.startswith("- ")] == [f"- {text}" for text in ITEMS]


@pytest.mark.parametrize("below", [False, True])
def test_a_table_stands_between_the_paragraphs_around_it(tmp_path, below):
    """The order of painting says nothing of it: the text below the table can be painted first."""
    chars = signs(*LINES, *ITEMS)
    above = [right(chars, text, 380, 270 - 13 * n) for n, text in enumerate(LINES)]
    behind = [right(chars, text, 380, 90 - 13 * n) for n, text in enumerate([LINES[0], ITEMS[0] + "."])]
    texts = [*behind, *above] if below else [*above, *behind]
    found = " ".join(read(tmp_path, chars, [*texts, *table(chars, top=200)]))
    places = [found.index(text) for text in (LINES[1], ROW, ITEMS[0] + ".")]
    assert places == sorted(places)


def test_two_numbers_of_a_plan_are_not_joined_by_a_point(tmp_path):
    chars = signs(*LINES, "38.9")
    draws = [right(chars, text, 380, 270 - 13 * n) for n, text in enumerate(LINES)]
    draws += [show(chars, text, 60 + 17 * n, 180) for n, text in enumerate(["38", "39"])]
    found = read(tmp_path, chars, [*draws, *table(chars)])
    assert [line for line in found if "3" in line] == ["38 39"]


def test_a_table_parts_the_items_around_it(tmp_path):
    """The items of a list are the titles of tables: each stands above its own."""
    chars = signs(*ITEMS, "-")
    draws = []
    for text, y in zip(ITEMS, (284, 270, 146), strict=True):
        draws += [show(chars, "-", 374, y), right(chars, text, 356, y)]
    found = "\n".join(read(tmp_path, chars, [*draws, *table(chars, top=250), *table(chars, top=120)]))
    first = found.index(ROW)
    places = [
        found.index(f"- {ITEMS[0]}\n- {ITEMS[1]}"),
        first,
        found.index(f"- {ITEMS[2]}"),
        found.rindex(ROW),
    ]
    assert places == sorted(places) and first < places[-1]


STATEMENT = {
    "Supervisor Fees": ("400.00", "533.33"),
    "Trustee Services": ("3,717.38", "2,480.00"),
    "Field Management": ("17,600.00", "12,800.00"),
    "Dissemination Agent": ("5,000.00", "3,333.33"),
}


def test_no_number_stands_beside_the_name_of_another_row(tmp_path):
    """All names of a table can be painted first, and then one column of its values after the other."""
    chars = signs(*STATEMENT, *(value for values in STATEMENT.values() for value in values))
    rows = [(270 - 13 * n, *row) for n, row in enumerate(STATEMENT.items())]
    draws = [show(chars, name, 40, y) for y, name, _ in rows]
    for n, end in enumerate((290, 380)):
        draws += [show(chars, values[n], end - 6 * len(values[n]), y) for y, _, values in rows]
    found = read(tmp_path, chars, [*draws, *table(chars)])
    assert ROW in found
    for name, values in STATEMENT.items():
        line = next(line for line in found if name in line)
        assert set(line.partition(name)[2].replace("|", " ").split()) <= {*values}, found


BUDGET = {
    "Growth Factors": ("2.50%", "2.75%", "3.00%"),
    "Estimated Hours": ("4,529.00", "4,630.00", "7,020.00"),
    "Cost per Hour": ("97.50", "104.00", "113.69"),
    "Estimated Operating Cost": ("441,577.50", "471,016.00", "798,100.00"),
    "Subtotal: Bus Operations": ("441,578.50", "471,017.00", "798,101.00"),
}


def budget(chars, x=40, top=270):
    """The values of each row are painted first, then the signs of money at the left of their cells with blanks
    behind them, and the names of all rows at last."""
    draws = []
    for n, (name, values) in enumerate(BUDGET.items()):
        y = top - 11 * n
        for column, value in enumerate(values):
            left = x + 145 + 65 * column
            draws.append(show(chars, value, left + 58 - 5 * len(value), y))
            if "Cost" in name or "Bus" in name:
                draws.append(show(chars, "$ ", left, y))
    return draws + [show(chars, name, x, top - 11 * n) for n, name in enumerate(BUDGET)]


def test_the_rows_of_a_budget_keep_their_names(tmp_path):
    chars = signs("$ ", *BUDGET, *(value for values in BUDGET.values() for value in values))
    found = read(tmp_path, chars, [*budget(chars), *table(chars)])
    assert ROW in found
    text = " ".join(found)
    for name, values in BUDGET.items():
        behind = text.partition(name)[2]
        places = [behind.index(value) for value in values]
        others = [text for row, texts in BUDGET.items() if row != name for text in (row, *texts)]
        assert places == sorted(places) and not any(other in behind[: places[-1]] for other in others), found
