"""Headings and labels that a sheet merges stay in one passage with what they stand for: names merged over the names below
them, a label merged over some rows beside its values, and headings that empty rows part from their numbers."""

import doctwill
import pytest

NAMES = ["Day", "Visit", "Nurse", "Pulse", "Fever", "Remark", "Dose", "Hours", "Effect"]
GROUPS = {"About": (0, 2), "Findings": (3, 5), "Treatment": (6, 8)}


def workbook(folder, fill):
    writer = pytest.importorskip("xlsxwriter")
    path = folder / "ward.xlsx"
    with writer.Workbook(path) as book:
        look = book.add_format({"bold": True, "bg_color": "#DDEBF7"})
        fill(book.add_worksheet("Ward"), look)
    return path


def passages(path):
    [document] = doctwill.ingest(path)
    return [chunk["text"] for chunk in document.chunks]


def visits(first, count=8):
    """Rows of mostly words, so that only the hours tell that the names stand above values."""
    for n in range(count):
        words = [f"day {n}", f"visit {n}", f"nurse {n % 3}", f"calm {n}", f"none {n}", f"remark {n}"]
        yield first + n, [*words, f"dose {n}", 2 + n, f"rested {n}"]


@pytest.mark.parametrize("above", [0, 1], ids=["at the top", "below a title"])
def test_names_merged_over_names_are_one_header(above, tmp_path):
    def fill(sheet, look):
        if above:
            sheet.write(0, 0, "Visits of the week", look)
        # The file need not list its merged cells from top to bottom.
        sheet.merge_range(above + 10, 0, above + 10, 2, "Counted on Monday")
        for name, (left, right) in GROUPS.items():
            sheet.merge_range(above, left, above, right, name, look)
        sheet.write_row(above + 1, 0, NAMES, look)
        for row, values in visits(above + 2):
            sheet.write_row(row, 0, values)

    texts = passages(workbook(tmp_path, fill))
    wanted = [f"{group} {name}" for group, (a, b) in GROUPS.items() for name in NAMES[a : b + 1]]
    assert any(all(name in text for name in wanted) and "dose 3" in text for text in texts), texts


def test_a_table_below_another_keeps_its_names_merged_over_names(tmp_path):
    def fill(sheet, look):
        sheet.write_row(0, 0, ["Ward", "Beds", "Free"], look)
        for row in range(1, 7):
            sheet.write_row(row, 0, [f"ward {row}", 20 + row, row])
        for name, (left, right) in GROUPS.items():
            sheet.merge_range(7, left, 7, right, name, look)
        sheet.write_row(8, 0, NAMES, look)
        for row, values in visits(9):
            sheet.write_row(row, 0, values)

    texts = passages(workbook(tmp_path, fill))
    [names] = [line for text in texts for line in text.splitlines() if "Treatment Hours" in line]
    assert names.startswith("About Day | About Visit | About Nurse | Findings Pulse")
    assert "Ward | Beds | Free\nward 1 | 21 | 1" in "\n".join(texts)


def test_a_label_merged_over_rows_stays_beside_its_values(tmp_path):
    def fill(sheet, look):
        sheet.write_row(0, 0, ["Unit", "Shift"], look)
        sheet.write(0, 2, "Tasks")
        sheet.write(1, 0, 41)
        sheet.merge_range(2, 1, 4, 1, "Early shift")
        for row, task in enumerate(["Open the doors", "Wake the patients", "Bring the tea"], 2):
            sheet.write(row, 2, task)
        sheet.write_row(5, 1, ["Late shift", "Lock the doors"])

    texts = passages(workbook(tmp_path, fill))
    [table] = [text for text in texts if "Wake the patients" in text]
    line = next(line for line in table.splitlines() if "Wake the patients" in line)
    assert "Early shift" in line and "Late shift" in table and "Lock the doors" in table


@pytest.mark.parametrize("above", ["nothing", "two texts", "a merged name"])
def test_headings_reach_over_empty_rows_to_their_numbers(above, tmp_path):
    def fill(sheet, look):
        if above == "two texts":
            sheet.write(0, 6, "Draft of May")
            sheet.write(1, 1, "Costs of the wards")
        if above == "a merged name":
            sheet.merge_range(0, 2, 1, 6, "Costs of the wards")
        sheet.set_row(2, 4)
        for (left, right), name in {(2, 4): "Medicine and food", (5, 7): "Rooms and beds"}.items():
            sheet.merge_range(3, left, 6, right, name)
        sheet.write(7, 0, "In thousands")
        sheet.write_row(10, 2, [292, 619])
        sheet.write(10, 5, 807)

    pieces = "\n\n".join(passages(workbook(tmp_path, fill))).split("\n\n")
    [table] = [piece for piece in pieces if "619" in piece]
    assert "Medicine and food" in table and "Rooms and beds" in table


@pytest.mark.parametrize("hidden", [True, False], ids=["above a hidden row", "above a thin row"])
def test_the_lines_of_a_form_are_no_names_of_the_table_below(hidden, tmp_path):
    def fill(sheet, look):
        sheet.write_row(0, 2, ["Ward plan", "Second draft"], look)
        for row, line in enumerate(["House of the north", "Printed in May"], 1):
            sheet.write(row, 3, line, look)
        sheet.set_row(3, 3, None, {"hidden": hidden})
        sheet.merge_range(4, 2, 4, 4, "Findings", look)
        sheet.write_row(5, 0, NAMES, look)
        for row, values in visits(6):
            sheet.write_row(row, 0, values)
        sheet.freeze_panes(6, 1)

    texts = passages(workbook(tmp_path, fill))
    [names] = [line for text in texts for line in text.splitlines() if "Hours" in line]
    assert "Findings Nurse" in names and "Findings Fever" in names
    assert not any(
        line in names for line in ["Ward plan", "Second draft", "House of the north", "Printed in May"]
    )


def test_a_frozen_line_of_outer_names_is_not_the_whole_header(tmp_path):
    def fill(sheet, look):
        sheet.write_row(0, 0, ["In hours"])
        sheet.merge_range(0, 1, 0, 2, "Treatment", look)
        sheet.merge_range(0, 3, 0, 4, "Findings", look)
        for column in (0, 2, 4):
            sheet.merge_range(1, column, 2, column, ["Ward", "", "Rooms", "", "Nurses"][column], look)
        for column in (1, 3):
            sheet.write_column(1, column, ["May 2021", "Mai 2021"], look)
        for row, values in visits(3):
            sheet.write_row(row, 0, [values[0], *values[3:7]])
        sheet.freeze_panes(1, 0)

    [text] = passages(workbook(tmp_path, fill))
    header, first = text.splitlines()[1:3]
    assert (
        "Treatment May 2021 Mai 2021 | Treatment Rooms | Findings May 2021 Mai 2021 | Findings Nurses"
        in header
    )
    assert first.startswith(next(visits(3))[1][0])
