"""A line of names that an empty row parts from its values, with a title or more columns between them."""

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")

NAMES = ["Group", "Theft", "Fraud", "Arson"]
VALUES = [["Adults", 1180, 675, 435], ["Children", 940, 424, 480], ["Visitors", 310, 222, 130]]


def last(tmp_path, *lines):
    """The lines of the last table of a sheet with these rows, as a passage gives them."""
    path = tmp_path / "yard.xlsx"
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet("Yard")
        for r, line in enumerate(lines):
            for c, value in enumerate(line):
                if value is not None:
                    sheet.write(r, c, value)
    (item,) = doctwill.ingest(path)
    return item.chunks[-1]["text"].split("\n\n")[-1].split("\n")


def test_a_title_between_the_names_and_their_values(tmp_path):
    place, *rows = last(tmp_path, NAMES, [], ["(a) Harbour"], [], *VALUES)
    assert place == "A5:D7 › (a) Harbour"
    assert rows == ["Group | Theft | Fraud | Arson", *(" | ".join(map(str, row)) for row in VALUES)]


@pytest.mark.parametrize(
    "above",
    [
        # Too far above the values
        [NAMES, [], ["(a) Harbour"], [], [], []],
        # A line of a form
        [["Harbour:", "Whitby", "North", "East"], [], ["(a) Boats"], []],
        # One column of values has no name
        [NAMES[:3], [], ["(a) Harbour"], []],
        # A list of its own, whose last line looks like names
        [
            NAMES,
            ["Whitby", "North", "East", "Quay"],
            ["Lund", "South", "West", "Pier"],
            [],
            ["(a) Boats"],
            [],
        ],
    ],
)
def test_lines_that_are_no_names_of_the_values_below(tmp_path, above):
    rows = last(tmp_path, *above, *VALUES)[1:]
    assert rows == [" | ".join(map(str, row)) for row in VALUES]


def test_a_label_with_its_date_names_no_single_row(tmp_path):
    rows = last(
        tmp_path, ["All data", "as at", "31 March"], [], ["(a) Boats"], [], ["Number of boats", 975, 12]
    )
    assert rows[1:] == ["Number of boats | 975 | 12"]


def test_names_go_on_to_the_next_part(tmp_path):
    parts = [["Dogs", 11, 12, 13], ["Cats", 21, 22, 23]]
    rows = last(tmp_path, NAMES, [], ["(a) Harbour"], [], *VALUES, [], [], ["(b) Pets"], [], *parts)
    assert rows[1:] == ["Group | Theft | Fraud | Arson", "Dogs | 11 | 12 | 13", "Cats | 21 | 22 | 23"]


def test_a_line_above_the_next_names_takes_none_from_further_up(tmp_path):
    prices = [["Prices since 2013", 0.39], ["Pets", "Dogs", "Cats", "Birds"]]
    rows = last(tmp_path, NAMES, [], ["(a) Harbour"], [], *VALUES, [], [], ["(b) Pets"], [], *prices)
    assert rows[1:] == ["Prices since 2013 | 0.39", "Pets | Dogs | Cats | Birds"]
