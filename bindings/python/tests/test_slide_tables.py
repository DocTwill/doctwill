"""The passages of a slide table name each value, as those of a table in any other format do."""

import doctwill
from pptx import Presentation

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
