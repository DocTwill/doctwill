"""A block of a sheet begins with its titles. The lines of a list and the labels of a form are none."""

import doctwill
import pytest

xlsxwriter = pytest.importorskip("xlsxwriter")
TOWNS = [
    "Ayr",
    "Bath",
    "Cork",
    "Deal",
    "Ely",
    "Frome",
    "Goole",
    "Hull",
    "Ilkley",
    "Jarrow",
    "Kendal",
    "Leeds",
]


def blocks(tmp_path, rows, bold=(), merged=(), lines=False):
    """The blocks of the only sheet: the titles above each one, and its rows. `bold` are rows in bold type
    and `merged` those with one cell over two columns, counted from 1. With `lines` each cell has them."""
    path = tmp_path / "trips.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Trips")
        width = max(map(len, rows))
        for at, row in enumerate(rows):
            look = book.add_format({"bold": at + 1 in bold, "border": int(lines)})
            if at + 1 in merged:
                sheet.merge_range(at, 0, at, 1, row[0], look)
                continue
            for column, value in enumerate([*row, *[None] * (width - len(row))]):
                sheet.write(at, column, value, look)
    (item,) = doctwill.ingest(path)
    assert item.status == "ok", item.warnings
    found = []
    for chunk in item.chunks:
        if chunk["kind"] == "row":
            for block in chunk["text"].split("\n\n"):
                above, *rest = block.split("\n")
                found.append((above.split(" › ")[1:], rest))
    return found


@pytest.mark.parametrize("first", [8, 9, 11])
def test_the_first_lines_of_a_long_list_are_no_titles(tmp_path, first):
    # Only a few towns have a number, and the first of them stands far down.
    rows = [[town] if n < first else [town, 40 + n] for n, town in enumerate(TOWNS)]
    ((titles, lines),) = blocks(tmp_path, [["Towns of the trip"], *rows], bold={1})
    assert titles == ["Towns of the trip"]
    assert lines[:first] == TOWNS[:first] and lines[first] == f"{TOWNS[first]}: {40 + first}"


def test_a_group_in_bold_type_at_the_top_of_a_long_list_is_a_row(tmp_path):
    rows = [
        ["NORTH"],
        *([town] for town in TOWNS[:3]),
        ["SOUTH"],
        *([town] for town in TOWNS[3:9]),
        ["Leeds", 7],
    ]
    ((titles, lines),) = blocks(tmp_path, rows, bold={1, 5})
    assert titles == [] and lines[:2] == ["NORTH", "Ayr"]


def test_labels_without_a_value_above_the_first_one_with_one_are_rows(tmp_path):
    labels = ["Project name", "Applicant", "Borough", "Author", "Reviewer"]
    rows = [["About the project"], *([label] for label in labels), ["Homes", 12], ["Offices", 3]]
    ((titles, lines),) = blocks(tmp_path, rows, bold={1})
    assert titles == ["About the project"]
    assert lines == [*labels, "Homes: 12", "Offices: 3"]


def test_the_lines_of_a_title_stay_a_title(tmp_path):
    # Up to three lines in the type of the labels can be one.
    title = ["Boats in the harbour", "All piers", "Counted at noon"]
    ((titles, lines),) = blocks(tmp_path, [*([line] for line in title), ["Homes", 12], ["Offices", 3]])
    assert titles == title and lines == ["Homes: 12", "Offices: 3"]


def test_a_table_below_a_long_description_has_its_first_line(tmp_path):
    lines = ["Dependent variable: speed", "Method: least squares", "Date: 4 May", "Sample: 2019 to 2024"]
    lines += ["Periods: 5", "Boats: 234", "Observations: 648", "Weights: none", "Errors: robust"]
    table = [
        ["Variable", "Coefficient", "Error"],
        ["Sail", 1.25, 0.5],
        ["Crew", 2.5, 0.75],
        ["Wind", 3.5, 0.25],
    ]
    above, below = blocks(tmp_path, [*([line] for line in lines), *table])
    assert above == ([], lines)
    assert below == ([lines[0]], [" | ".join(map(str, row)) for row in table])


def test_a_blank_row_ends_a_list_also_between_lines(tmp_path):
    # Such lines say that a table goes on. A list and a title have no columns.
    rows = [
        ["Read this first"],
        [],
        ["The ropes are on the left."],
        ["The sails are on the right."],
        [],
        ["About the crew"],
        [],
        ["All of them can swim."],
        ["None of them sings."],
    ]
    found = blocks(tmp_path, rows, merged={1, 6}, lines=True)
    assert found == [([], [row[0] for row in rows[a:b]]) for a, b in ((0, 1), (2, 4), (5, 6), (7, 9))]
