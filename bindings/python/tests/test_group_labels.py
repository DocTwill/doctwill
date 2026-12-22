"""A label that is merged down beside several rows belongs to all of them, from the row in which it begins to its last one.
Its first row is no row of names, however bold it is, and a blank row between does not part the others from it."""

import doctwill
import pytest

LONG = "The gate stays closed on the days of the harvest, and all deliveries go to the yard behind the mill, where a guard shows the way"


def passages(path, rows, merges, bold=(), first=1):
    """The lines of the passages of a sheet with these rows, `|` between their cells."""
    writer = pytest.importorskip("xlsxwriter")
    with writer.Workbook(path) as book:
        sheet, strong = book.add_worksheet("Plan"), book.add_format({"bold": True})
        for row, line in enumerate(rows):
            for column, text in enumerate(line.split("|")):
                look = strong if row in bold else None
                if text.replace(".", "").isdigit():
                    sheet.write_number(first - 1 + row, column, float(text), look)
                elif text:
                    sheet.write_string(first - 1 + row, column, text, look)
        for top, left, bottom, right in merges:
            cells = rows[top].split("|")
            text = cells[left] if left < len(cells) else ""
            sheet.merge_range(first - 1 + top, left, first - 1 + bottom, right, text)
    [document] = doctwill.ingest(path)
    return [line for chunk in document.chunks for line in chunk["text"].splitlines()]


def test_the_first_row_beside_a_label_is_no_row_of_names(tmp_path):
    rows = [
        f"Autumn plan|{LONG}",
        "",
        "||Ask the miller",
        "",
        "",
        "",
        "",
        "",
        "|The scales are checked twice a day",
    ]
    lines = passages(tmp_path / "a.xlsx", rows, [(0, 0, 11, 0)], bold=[0])
    for text in (LONG, "Ask the miller", "The scales are checked twice a day"):
        [line] = [line for line in lines if text in line]
        assert line.startswith("Autumn plan") and line.endswith(text)


def test_the_first_group_of_several_is_no_header(tmp_path):
    rows = [
        "Kitchen|Clean the oven|Berg",
        "|Count the plates|Holm",
        "|Order flour|Lind",
        "Yard|Sweep the gate|Dahl",
        "|Oil the hinges|Berg",
    ]
    lines = passages(tmp_path / "a.xlsx", rows, [(0, 0, 2, 0), (3, 0, 4, 0)])
    [document] = doctwill.ingest(tmp_path / "a.xlsx")
    cells = [cell for chunk in document.chunks for cell in chunk["data"]["cells"]]
    assert len(cells) == 12 and not any("field" in cell for cell in cells)
    for label, task, name in [
        ("Kitchen", "Clean the oven", "Berg"),
        ("Kitchen", "Count the plates", "Holm"),
        ("Kitchen", "Order flour", "Lind"),
        ("Yard", "Sweep the gate", "Dahl"),
        ("Yard", "Oil the hinges", "Berg"),
    ]:
        assert f"{label} | {task} | {name}" in lines


def test_a_row_below_a_blank_one_keeps_its_label_and_its_names(tmp_path):
    names = "Area|Task|Who|Since|Until|Hours|Cost|Note"
    rows = [
        names,
        "Yard|Sweep the gate|Dahl|May|June|12|140|",
        "|Oil the hinges|Berg|May|July|3|45|twice",
        "",
        "|Paint the fence|Holm",
        "",
        "Mill|Grind the rye|Lind|June|July|30|310|",
    ]
    lines = passages(tmp_path / "a.xlsx", rows, [(1, 0, 4, 0)], bold=[0])
    [line] = [line for line in lines if "Paint the fence" in line]
    assert "Yard" in line
    # Without the label, nothing says that the names speak about a line that stands apart.
    lines = passages(tmp_path / "b.xlsx", rows, [(1, 0, 2, 0)], bold=[0])
    [line] = [line for line in lines if "Paint the fence" in line]
    assert "Yard" not in line


def test_names_beside_a_label_stay_names(tmp_path):
    rows = ["Sites|Region|Net|Gross", "|North|5|6", "|South|7.5|8", "|West|9|10"]
    lines = passages(tmp_path / "a.xlsx", rows, [(0, 0, 3, 0)], bold=[0])
    assert lines.index("Sites | Region | Net | Gross") < lines.index("Sites | North | 5 | 6")


def test_a_corner_that_reaches_down_over_the_names_is_no_label(tmp_path):
    rows = ["Item|2024||2025|", "|Net|Gross|Net|Gross", "Rod|5|6|7|8", "Bolt|1|2|3|4", "Nail|2|3|4|5"]
    lines = passages(tmp_path / "a.xlsx", rows, [(0, 0, 1, 0), (0, 1, 0, 2), (0, 3, 0, 4)], bold=[0, 1])
    assert "Item | 2024 Net | 2024 Gross | 2025 Net | 2025 Gross" in lines
    assert "Rod | 5 | 6 | 7 | 8" in lines


def test_names_that_look_like_names_stay_names_beside_a_label(tmp_path):
    rows = [
        "Parish of the Assumption|Address|Phone|Mail",
        "|Mill Lane 4|01 283 14|office@example.org",
        "|Yard Road 9|01 283 99|yard@example.org",
    ]
    lines = passages(tmp_path / "a.xlsx", rows, [(0, 0, 2, 0)], bold=[0])
    [document] = doctwill.ingest(tmp_path / "a.xlsx")
    fields = {
        cell["value"]: cell.get("field") for chunk in document.chunks for cell in chunk["data"]["cells"]
    }
    assert fields["Mill Lane 4"] == "Address" and fields["yard@example.org"] == "Mail"
    assert "Parish of the Assumption | Mill Lane 4 | 01 283 14 | office@example.org" in lines
