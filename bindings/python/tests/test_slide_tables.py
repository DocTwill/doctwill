"""The passages of a slide table name each value, as those of a table in any other format do."""

import doctwill
import pytest
from pptx import Presentation
from pptx.util import Pt

ROWS = 40


def deck(path):
    book = Presentation()
    slide = book.slides.add_slide(book.slide_layouts[5])
    slide.shapes.title.text = "Test plan"
    table = slide.shapes.add_table(ROWS + 2, 4, 0, 0, 9000000, 5000000).table
    for row, values in enumerate([["Vessel", "Pressure", "", "Shop"], ["", "Proof", "Burst", ""]]):
        for column, value in enumerate(values):
            table.cell(row, column).text = value
    table.cell(0, 1).merge(table.cell(0, 2))
    table.cell(0, 0).merge(table.cell(1, 0))
    table.cell(0, 3).merge(table.cell(1, 3))
    for row in range(ROWS):
        for column, value in enumerate(
            [f"Vessel {row}", f"{row}.25 bar", f"{row}.75 bar", f"Hall {row}\nand yard"]
        ):
            table.cell(row + 2, column).text = value
    book.save(path)
    return path


def test_every_passage_of_a_slide_table_names_its_columns(tmp_path):
    path = deck(tmp_path / "plan.pptx")
    (item,) = doctwill.ingest(path, chunk_size=256)
    parts = [packet for packet in item.chunks if packet["kind"] == "table"]
    assert len(parts) > 2
    names = "| Vessel | Pressure / Proof | Pressure / Burst | Shop |"
    rows = [f"| Vessel {n} | {n}.25 bar | {n}.75 bar | Hall {n}<br>and yard |" for n in range(ROWS)]
    found = []
    for packet in parts:
        lead, _, table = packet["text"].partition("\n")
        assert lead == "## Test plan" and table.splitlines()[0] == names
        found += table.splitlines()[2:]
        assert packet["evidence"][0]["slide"] == 1 and packet["evidence"][0]["bbox_pt"]
        assert packet["data"]["table"] == "table:1" and packet["data"]["shape"] == [ROWS + 2, 4]
    assert found == rows
    # Each row can be found by itself, with the names of its columns.
    units = [unit["text"] for packet in item.chunks for unit in packet.units]
    assert any("Pressure / Burst" in unit and "Vessel 7" in unit for unit in units)


def test_a_table_without_a_word_says_nothing(tmp_path):
    book = Presentation()
    for title, word in ("Grid", " "), ("Results", "Burst"):
        slide = book.slides.add_slide(book.slide_layouts[5])
        slide.shapes.title.text = title
        table = slide.shapes.add_table(2, 2, 0, 2000000, 5000000, 2000000).table
        table.cell(1, 1).text = word
    book.save(tmp_path / "grid.pptx")
    doc = doctwill.load(tmp_path / "grid.pptx")
    lines = [line for line in doc.content.splitlines() if line]
    assert lines == ["## Grid", "## Results", "|  |  |", "| --- | --- |", "|  | Burst |"]
    assert len(doc.to_dict()["tables"]) == 1
    (item,) = doctwill.ingest(tmp_path / "grid.pptx")
    assert "|  |  |" not in item.chunks[0]["text"]


def paired_tables(tmp_path, order, *, gap=200_000, same=True):
    deck = Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[5])
    slide.shapes.title.text = "Paired results"
    for shape in order:
        west = shape.isupper()
        left = 250_000 if west else 4_694_000
        if shape.lower() == "c":
            box = slide.shapes.add_textbox(left, 1_500_000, 4_200_000, 400_000)
            box.text = "West team" if west else "East team"
            font = box.text_frame.paragraphs[0].runs[0].font
            font.bold = west or same
            font.size = Pt(20)
        else:
            table = slide.shapes.add_table(3, 2, left, 1_900_000 + gap, 4_200_000, 3_000_000).table
            for row, (name, amount) in enumerate(
                [("Site", "Cost"), ("Lake" if west else "Bay", "42"), ("Hill", "21")]
            ):
                table.cell(row, 0).text = name
                table.cell(row, 1).text = amount
    path = tmp_path / "teams.pptx"
    deck.save(path)
    return path


@pytest.mark.parametrize("order", ["CcTt", "TtCc", "ctCT", "CTct"])
def test_side_by_side_tables_follow_their_own_captions(tmp_path, order):
    # Uppercase is the left column. C and T stand for the caption and the table.
    path = paired_tables(tmp_path, order)
    doc = doctwill.load(path)
    assert len(doc.to_dict()["tables"]) == 2
    (item,) = doctwill.ingest(path)
    for text in (doc.content, "\n".join(packet["text"] for packet in item.chunks)):
        assert text.index("West team") < text.index("Lake") < text.index("East team") < text.index("Bay")
        assert text.count("Lake") == text.count("Bay") == 1


@pytest.mark.parametrize("change", [{"gap": 1_500_000}, {"same": False}])
def test_distant_or_unlike_labels_do_not_reorder_tables(tmp_path, change):
    content = doctwill.load(paired_tables(tmp_path, "CcTt", **change)).content
    assert (
        content.index("West team") < content.index("East team") < content.index("Lake") < content.index("Bay")
    )


@pytest.mark.parametrize("extend", [(0, 1), (1, 0), (1, 1)])
@pytest.mark.parametrize("stale", [False, True])
def test_values_of_merged_slide_cells_belong_to_the_origin_only(tmp_path, extend, stale):
    """An editor can leave a text body in a covered cell. Only the origin is drawn."""
    show = Presentation()
    slide = show.slides.add_slide(show.slide_layouts[6])
    table = slide.shapes.add_table(4, 4, 0, 0, 8000000, 4000000).table
    for c, name in enumerate(["District", "Early", "Late", "Total"]):
        table.cell(0, c).text = name
    for r in range(1, 4):
        table.cell(r, 0).text = f"Zone {r}"
        table.cell(r, 3).text = str(200 + r)
    table.cell(1, 1).text = "Combined"
    dr, dc = extend
    table.cell(1, 1).merge(table.cell(1 + dr, 1 + dc))
    if stale:
        table.cell(1 + dr, 1 + dc).text = "Old amount"
    table.cell(3, 1).text = "New amount"
    path = tmp_path / "results.pptx"
    show.save(path)
    doc = doctwill.load(path, include_table_cells=True)
    (found,) = doc.tables
    assert (found["rows"], found["columns"]) == (4, 4)
    assert found["merges"] == [{"row": 2, "column": 2, "rowspan": 1 + dr, "colspan": 1 + dc}]
    values = {(v["row"], v["column"]): v["text"] for v in found["cells"]}
    assert values[2, 2] == "Combined" and values[4, 2] == "New amount"
    assert [values[r + 1, 4] for r in range(1, 4)] == ["201", "202", "203"]
    (item,) = doctwill.ingest(path)
    assert "Old amount" not in doc.content + repr(doc.tables) + repr(item.chunks)


@pytest.mark.parametrize("blank", ["empty-element", "empty-body", "merged-origin"])
def test_a_blank_drawingml_cell_does_not_shift_the_next_amount(tmp_path, blank):
    """The text and property children of a DrawingML table cell are optional."""
    show = Presentation()
    slide = show.slides.add_slide(show.slide_layouts[6])
    table = slide.shapes.add_table(3, 4, 0, 0, 8000000, 4000000).table
    rows = [["Area", "Low", "High", "Total"], ["Bay", "", "45", "87"], ["Hill", "12", "20", "32"]]
    for r, row in enumerate(rows):
        for c, value in enumerate(row):
            table.cell(r, c).text = value
    if blank == "merged-origin":
        table.cell(1, 2).text = ""
        table.cell(1, 1).merge(table.cell(1, 2))
    if blank != "empty-body":
        cell = table.cell(1, 1)._tc
        for child in list(cell):
            cell.remove(child)
    path = tmp_path / "limits.pptx"
    show.save(path)
    doc = doctwill.load(path, include_table_cells=True)
    (found,) = doc.tables
    values = {(v["row"], v["column"]): v["text"] for v in found["cells"]}
    assert values.get((2, 4)) == "87" and values.get((3, 4)) == "32", values
    if blank == "merged-origin":
        assert found["merges"] == [{"row": 2, "column": 2, "rowspan": 1, "colspan": 2}]
    else:
        assert values[2, 3] == "45"
    (item,) = doctwill.ingest(path)
    (packet,) = [packet for packet in item.chunks if packet["kind"] == "table"]
    assert packet["data"]["shape"] == [3, 4]
    assert packet["evidence"][0]["slide"] == 1
    assert "| Bay |  |" in packet["text"] and "| 87 |" in packet["text"]


def test_a_hidden_table_with_empty_cells_does_not_supply_values(tmp_path):
    show = Presentation()
    slide = show.slides.add_slide(show.slide_layouts[6])
    for hidden in (True, False):
        frame = slide.shapes.add_table(2, 3, 0, 0, 7000000, 2000000)
        if hidden:
            frame._element.nvGraphicFramePr.cNvPr.set("hidden", "1")
        for c, value in enumerate(["Room", "Low", "High"]):
            frame.table.cell(0, c).text = value
        frame.table.cell(1, 0).text = "North"
        cell = frame.table.cell(1, 1)._tc
        for child in list(cell):
            cell.remove(child)
        frame.table.cell(1, 2).text = "Suppressed" if hidden else "Visible"
    path = tmp_path / "covered.pptx"
    show.save(path)
    doc = doctwill.load(path, include_table_cells=True)
    (grid,) = doc.tables
    assert "Suppressed" not in doc.content + repr(grid)
    assert "| North |  | Visible |" in doc.content
