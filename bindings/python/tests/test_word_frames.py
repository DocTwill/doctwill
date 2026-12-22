"""Tables of Word files that draw a frame around text, and small lists that stand as a table in a cell."""

import doctwill
import pytest
from test_office_text import level, listed, numbering, paragraph, read, run, table, word
from test_uneven_rows import doc as word_97_table
from test_word_margins import docx, sect

TITLE = '<w:outlineLvl w:val="0"/>'
HIDDEN = "<w:vanish/>"


def cells(rows):
    """A table of texts. `/` begins a new paragraph."""
    return table(*(["".join(map(paragraph, text.split("/"))) for text in row] for row in rows))


def ruled(grid, line="single"):
    """A table with lines between its cells."""
    inside = f'<w:insideH w:val="{line}"/><w:insideV w:val="{line}"/>'
    return grid.replace("<w:tbl>", f"<w:tbl><w:tblPr><w:tblBorders>{inside}</w:tblBorders></w:tblPr>", 1)


YARDS = [["Yard", "Plan", "Actual"], ["Mainz", "4711", "4712"], ["Gdansk", "4721", "4722"]]
GRID = "| Yard | Plan | Actual |\n| --- | --- | --- |\n| Mainz | 4711 | 4712 |\n| Gdansk | 4721 | 4722 |"


def test_what_stands_in_a_frame_reads_as_if_it_had_none():
    inside = paragraph("Yards", TITLE) + paragraph("All of them.") + listed("One") + listed("Two")
    inside += cells(YARDS) + paragraph("Done.")
    shown = ["# Yards", "All of them.", "1. One\n2. Two", GRID, "Done."]
    lists = numbering(level(0, "%1."))
    for frame in (inside, table([inside]), table([table([inside]) + "<w:p/>"]), table([inside, "<w:p/>"])):
        data = word(paragraph("Before") + frame + paragraph("After"), numbering=lists)
        doc = read(data, include_table_cells=True)
        assert doc.content.split("\n\n") == ["Before", *shown, "After"]
        (grid,) = doc.tables
        assert not grid.get("parent_cell") and grid["columns"] == 3


@pytest.mark.parametrize(
    ("rows", "shown"),
    [
        (
            [["", "Anna Weber/Hall 4"], ["", ""], ["Ben Ito/Hall 5", ""]],
            "Anna Weber\n\nHall 4\n\nBen Ito\n\nHall 5",
        ),
        # A column of single lines, or two values beside each other
        ([["Guests"], ["Anna Weber"], ["Ben Ito"]], "| Guests |\n| --- |\n| Anna Weber |\n| Ben Ito |"),
        (
            [["Anna Weber/Hall 4", ""], ["Ben Ito", "Hall 5"]],
            "| Anna Weber<br>Hall 4 |  |\n| --- | --- |\n| Ben Ito | Hall 5 |",
        ),
    ],
)
def test_a_table_is_a_frame_if_it_holds_more_than_lines_and_nothing_stands_side_by_side(rows, shown):
    assert read(word(cells(rows))).content == shown


FORM = [["1./Mainz", "", ""], ["2. Gdansk", "", ""], ["3. Porto", "", ""], ["4. Turku", "", ""]]
TICKS = [["", "1. City"], ["", "2. Suburb"], ["", "3. Village"], ["", "4. Other/Please specify"]]


@pytest.mark.parametrize(
    ("grid", "tables"),
    [
        # A line in each row with an empty cell beside it: the answers belong there.
        (ruled(cells(FORM)), 1),
        (ruled(cells(TICKS)), 1),
        # Cells that nobody sees keep a distance.
        (cells(FORM), 0),
        (ruled(cells(TICKS), "nil"), 0),
        # Nothing is left to fill in where a cell takes the whole row, or where most hold more than a line.
        (ruled(cells([["Mainz/Hall 4"], ["Gdansk"], ["Porto"], ["Turku"]])), 0),
        (ruled(cells([["Mainz/Hall 4", ""], ["Gdansk/Hall 5", ""], ["Porto/Hall 6", ""], ["Turku", ""]])), 0),
    ],
)
def test_a_form_with_empty_cells_beside_its_lines_stays_a_table(grid, tables):
    doc = read(word(grid))
    assert len(doc.tables) == tables
    for text in (text for text in grid.split("<w:t>")[1:]):
        assert text.split("</w:t>")[0] in doc.content


@pytest.mark.parametrize(("above", "tables"), [("2. Gdansk", 1), ("2.\rGdansk", 0)])
def test_a_form_of_a_doc_file_stays_a_table_though_its_lines_are_not_known(tmp_path, above, tables):
    rows = [["1.\rMainz", ""], [above, ""], ["3. Porto", ""], ["4. Turku", ""]]
    path = tmp_path / "a.doc"
    path.write_bytes(word_97_table([([100, 400], row) for row in rows]))
    doc = doctwill.load(path)
    assert len(doc.tables) == tables
    assert all(word in doc.content for word in ("1.", "Mainz", "Gdansk", "3. Porto", "4. Turku"))


def test_a_cell_that_reaches_down_stands_beside_the_rows_below():
    first = '<w:tcPr><w:vMerge w:val="restart"/></w:tcPr>' + paragraph("Anna") + paragraph("Ben")
    body = table([first, "<w:p/>"], ["<w:tcPr><w:vMerge/></w:tcPr><w:p/>", paragraph("Hall 4")])
    (found,) = read(word(body)).tables
    assert (found["rows"], found["columns"]) == (2, 2)


@pytest.mark.parametrize(("title", "tables"), [("Table 3: Costs", 1), ("Figure 3: Costs", 0), ("Costs", 0)])
def test_what_its_title_calls_a_table_is_one(title, tables):
    typed = cells([["Hall      Costs/Mainz     4711/Gdansk    4712"]])
    doc = read(word(paragraph(title) + "<w:p/>" + typed))
    assert len(doc.tables) == tables and "Gdansk    4712" in doc.content


LISTS = [
    # The answers to a question, names with a value each, and a single row
    ([["• 1", "Yes", ""], ["• 2", "No, since", "______"]], "• 1\tYes<br>• 2\tNo, since\t______"),
    ([["a.", "Yes"], ["b.", "No"]], "a.\tYes<br>b.\tNo"),
    ([["Name", "Weber"], ["Born", "1984"]], "Name\tWeber<br>Born\t1984"),
    ([["Code:", "42", "Law:", "104-4"]], "Code:\t42\tLaw:\t104-4"),
]


@pytest.mark.parametrize(("rows", "shown"), LISTS)
def test_a_small_list_in_a_cell_is_read_in_its_cell(tmp_path, rows, shown):
    """Behind the end of the table nobody could tell which question it answers."""
    around = [["Item", "Answer"], ["Did you pay?", None], ["Date", "4 May"]]
    body = table(*([paragraph(c) if c else cells(rows) + "<w:p/>" for c in row] for row in around))
    edges = [round(200 / len(rows[0]) * (i + 1)) for i in range(len(rows[0]))]
    inner = [(edges, row) for row in rows]
    path = tmp_path / "a.doc"
    path.write_bytes(word_97_table([([100, 400], [c if c else inner for c in row]) for row in around]))
    for doc in (read(word(body)), doctwill.load(path)):
        assert len(doc.tables) == 1
        assert f"| Did you pay? | {shown} |\n| Date | 4 May |" in doc.content


AMOUNTS = [["a.", "12", "13"], ["b.", "14", "15"]]


@pytest.mark.parametrize("rows", [YARDS, AMOUNTS])
def test_a_table_with_columns_of_its_own_stays_one(tmp_path, rows):
    body = table([paragraph("Yards"), cells(rows) + "<w:p/>"], [paragraph("Date"), paragraph("4 May")])
    path = tmp_path / "a.doc"
    inner = [([60, 120, 180], row) for row in rows]
    path.write_bytes(word_97_table([([100, 400], ["Yards", inner]), ([100, 400], ["Date", "4 May"])]))
    data = word(body)
    for doc in (read(data, include_table_cells=True), doctwill.load(path, include_table_cells=True)):
        (_, inner) = doc.tables
        assert inner["columns"] == 3 and inner["parent_cell"]["row"] == 1


def test_a_list_in_frames_that_stand_in_each_other_stays_a_table():
    """Nothing stands beside it, so it needs no cell to say what it belongs to."""
    pairs = cells([["Name", "Weber"], ["Born", "1984"]])
    column = [[paragraph("Hall 4") + paragraph("Mainz")], [pairs + "<w:p/>"]]
    single = cells([["Code:", "42"]])
    body = table([table(*column) + "<w:p/>"], [paragraph("End.")], [single + "<w:p/>"])
    doc = read(word(body), include_table_cells=True)
    shown = ["Hall 4", "Mainz", "| Name | Weber |\n| --- | --- |\n| Born | 1984 |", "End.", "Code:\t42"]
    assert doc.content.split("\n\n") == shown
    assert not doc.tables[0].get("parent_cell")
    # In a table with columns it would stand far from its row.
    body = table([paragraph("Guest"), table(*column) + "<w:p/>"], [paragraph("Date"), paragraph("4 May")])
    assert "| Guest | Hall 4<br>Mainz<br>Name\tWeber<br>Born\t1984 |" in read(word(body)).content


def test_frames_in_margins_boxes_and_notes_are_opened_too(tmp_path):
    frame = table([paragraph("Hall 4") + paragraph("Mainz")])
    path = tmp_path / "a.docx"
    ends = sect(("header", "default", "h1"), ("footer", "default", "f1"), last=True)
    docx(path, paragraph("Body") + ends, {"h1": ("header", frame), "f1": ("footer", frame.replace("4", "5"))})
    doc = doctwill.load(path)
    assert not doc.tables
    assert doc.content.split("\n\n") == ["Hall 4", "Mainz", "Body", "Hall 5", "Mainz"]
    texts = {}
    for name, held in (("frame", frame), ("plain", paragraph("Hall 4") + paragraph("Mainz"))):
        box = f'<w:r><w:pict><v:textbox xmlns:v="urn:schemas-microsoft-com:vml"><w:txbxContent>{held}'
        box += "</w:txbxContent></v:textbox></w:pict></w:r>"
        mark = '<w:r><w:footnoteReference w:id="2"/></w:r>'
        note = f'<w:footnote w:id="2">{held.replace("4", "6")}</w:footnote>'
        doc = read(word(paragraph(run("Body") + box + mark), footnotes=note))
        assert not doc.tables and "Hall 6" in doc.content
        texts[name] = doc.content
    assert texts["frame"] == texts["plain"]


def test_hidden_words_in_frames_and_lists_stay_out():
    def mixed(*parts):
        return paragraph("".join(run(part, HIDDEN * ("LEAK" in part)) for part in parts))

    frame = table([mixed("SEEN one", " LEAK a") + mixed("LEAK b") + mixed("SEEN two")])
    inner = table([mixed("a."), mixed("LEAK c", "SEEN three")], [mixed("LEAK d"), mixed("LEAK e")])
    body = frame + table([mixed("LEAK f")]) + table([mixed("SEEN four"), inner + "<w:p/>"])
    doc = read(word(body))
    assert doc.content.split("\n\n") == [
        "SEEN one",
        "SEEN two",
        "| SEEN four | a.\tSEEN three |\n| --- | --- |",
    ]
    assert doc.metadata["hidden_content"]["text"] == 6


@pytest.mark.parametrize("levels", [5, 100, 3000])
def test_frames_in_each_other_keep_every_paragraph_in_order(levels):
    opened = "".join(f"<w:tbl><w:tr><w:tc>{paragraph(f'level {n}.')}" for n in range(levels))
    doc = read(word(opened + "<w:p/></w:tc></w:tr></w:tbl>" * levels + paragraph("after")))
    lines = [f"level {n}." for n in range(levels)] + ["after"]
    assert doc.content.split("\n\n") == lines and not doc.tables
