"""The titles of a worksheet of Excel 97 or of OpenDocument, which has no other look of its cells in load(): each
passage of a table says the title above it, or else that of the sheet."""

import doctwill
import pytest
from test_framed_rows import ods, xls

TITLE = "Fleet of the northern depot"
YEAR = "Budget 2027, thousand crowns"
NAMES = ["Vehicle", "Driver", "Cost"]


@pytest.fixture(params=["xls", "ods"])
def passages(request, tmp_path):
    """The passages of a sheet with some rows."""

    def read(rows):
        path = tmp_path / f"fleet.{request.param}"
        width = max(map(len, rows))
        rows = [[*row, *[None] * (width - len(row))] for row in rows]
        {"xls": xls, "ods": ods}[request.param](path, rows, [[]] * width, ())
        (doc,) = doctwill.ingest(path)
        assert doc.status == "ok", doc.warnings
        return doc.chunks

    return read


def table(word, count=300):
    return [NAMES, *([f"{word} {n}", f"{word} driver {n}", 100 + n] for n in range(count))]


def about(chunks, word):
    """What stands above the first row in each passage with rows of a table. There are several."""
    found = [chunk["text"] for chunk in chunks if f"{word} driver" in chunk["text"]]
    assert len(found) > 1
    return ["\n".join(line for line in text.splitlines() if " driver " not in line) for text in found]


def test_each_part_of_a_table_says_all_titles_above_it(passages):
    chunks = passages([[TITLE], [], ["Trucks"], [YEAR], [], *table("truck")])
    for lines in about(chunks, "truck"):
        assert f"{TITLE}\nTrucks\n{YEAR}\n" in lines
    # The first passage of the table holds them. They need none of their own.
    assert all("truck driver" in chunk["text"] for chunk in chunks)


def test_a_title_can_have_five_lines(passages):
    lines = ["Republic of Atlantis", "Ministry of Transport", TITLE, YEAR, "as of 1 May"]
    chunks = passages([*([line] for line in lines), [], *table("truck")])
    assert all("\n".join(lines) in text for text in about(chunks, "truck"))


def test_a_unit_has_the_nearest_ones_of_many_titles(passages):
    lines = [
        "Republic of Atlantis, Ministry of Transport and of Public Works",
        "Survey of the year",
        TITLE,
        YEAR,
    ]
    names = [
        "Vehicle",
        "Driver",
        *(f"Cost of the {part} in the year of the survey" for part in ("fuel", "crew", "yard")),
    ]
    rows = [names, *([f"truck {n}", f"truck driver {n}", 100 + n, 7 * n, 9000 - n] for n in range(300))]
    chunks = passages([*([line] for line in lines), ["All vehicles with a line"], [], *rows])
    units = [unit["text"] for chunk in chunks for unit in chunk.units]
    assert len(units) > len(chunks) and all("truck driver" in unit for unit in units)
    assert all(f"{TITLE}\n{YEAR}\nAll vehicles with a line\n" in unit for unit in units)


def test_a_table_without_a_title_has_that_of_the_sheet(passages):
    chunks = passages([[TITLE], [YEAR], [], *table("truck"), [], *table("bus"), [], *table("van")])
    for word in "truck", "bus", "van":
        for lines in about(chunks, word):
            assert lines.count(f"{TITLE}\n{YEAR}\n") == lines.count(TITLE) == lines.count(YEAR) == 1


def test_the_outer_one_of_two_titles_goes_on_above_the_next_title(passages):
    rows = [[TITLE], [], ["Trucks"], [], *table("truck"), [], ["Buses"], [], *table("bus"), [], *table("van")]
    chunks = passages(rows)
    assert all(f"{TITLE}\nTrucks\n" in lines for lines in about(chunks, "truck"))
    for lines in about(chunks, "bus"):
        assert f"{TITLE}\nBuses\n" in lines and "Trucks" not in lines
    # Whether the last table belongs to the buses nobody can say.
    for lines in about(chunks, "van"):
        assert TITLE in lines and "Trucks" not in lines and "Buses" not in lines


def test_two_titles_take_the_place_of_the_two_above(passages):
    first = [["Schedule 1"], [], ["Trucks"], [], *table("truck")]
    chunks = passages([*first, [], ["Schedule 2"], [], ["Buses"], [], *table("bus"), [], *table("van")])
    assert all("Schedule 1\nTrucks\n" in lines for lines in about(chunks, "truck"))
    assert all("Buses\n" in lines and "Schedule 1" not in lines for lines in about(chunks, "bus"))
    assert not any("Schedule" in lines for lines in about(chunks, "van"))


def test_a_line_that_is_the_title_of_no_table_ends_that_of_the_sheet(passages):
    note = "This part lists all vehicles by the line on which they ran, and it leaves out those that were sold before "
    note += "the end of the year"
    chunks = passages([[TITLE], [], *table("truck"), [], ["Part two"], [], [note], [], *table("bus")])
    assert not any(TITLE in lines or "Part two" in lines for lines in about(chunks, "bus"))
    # A long text alone is a note. It can belong to either table.
    chunks = passages([[TITLE], [], *table("truck"), [], [note], [], *table("bus")])
    assert all(TITLE in lines for lines in about(chunks, "bus"))


def test_rows_that_go_on_below_some_notes_keep_the_title(passages):
    notes = [[f"{n}) A note on the vehicles of the depot"] for n in range(1, 7)]
    rows = table("truck", 600)
    chunks = passages([[TITLE], [YEAR], [], *rows[:300], [], [], *notes, [], *rows[300:]])
    assert all(f"{TITLE}\n{YEAR}\n| Vehicle | Driver | Cost |" in lines for lines in about(chunks, "truck"))


def test_an_approval_at_the_right_edge_is_no_outer_title(passages):
    approval = [[None, None, "Approved"], [None, None, "the mayor, A. Berg"]]
    chunks = passages([*approval, [], [TITLE], [], *table("truck"), [], ["Buses"], [], *table("bus")])
    assert all(f"{TITLE}\n" in lines and "A. Berg" not in lines for lines in about(chunks, "truck"))
    assert not any("A. Berg" in lines for lines in about(chunks, "bus"))


def test_a_single_row_further_down_has_the_title_of_the_sheet(passages):
    chunks = passages(
        [[TITLE], [], *table("truck"), [], ["Checked by", "A. Berg", "14 May"], [], *table("bus")]
    )
    (row,) = [chunk["text"] for chunk in chunks if "A. Berg" in chunk["text"]]
    assert TITLE in row
    assert all(TITLE in lines for lines in about(chunks, "bus"))


def test_a_table_with_a_title_has_no_second_one(passages):
    rows = [[TITLE], [], *table("truck"), [], ["Buses"], [], *table("bus"), [], *table("van")]
    chunks = passages(rows)
    assert all("Buses\n" in lines and TITLE not in lines for lines in about(chunks, "bus"))
    # Whether the last table belongs to the buses nobody can say.
    assert not any("Buses" in lines or TITLE in lines for lines in about(chunks, "van"))


def test_a_title_in_the_first_row_of_each_table_stands_below_that_of_the_sheet(passages):
    rows = [[TITLE], []]
    for word in "truck", "bus":
        rows += [[f"All {word} lines"], *table(word), []]
    chunks = passages(rows)
    for word in "truck", "bus":
        for lines in about(chunks, word):
            assert f"{TITLE}\nAll {word} lines\n" in lines
            assert lines.count("All ") == 1


def test_a_line_below_a_table_is_no_title_of_the_next_one(passages):
    note = "Source: the register of vehicles"
    chunks = passages([*table("truck"), [], [note], [], ["Buses"], [], *table("bus")])
    for lines in about(chunks, "bus"):
        assert "Buses\n" in lines and note not in lines
    assert sum(note in chunk["text"] for chunk in chunks) == 1


def test_a_long_title_is_repeated_in_short_and_stands_in_full_once(passages):
    long = f"{TITLE} with all vehicles, their drivers and what they cost in each year from 2020 to 2027, "
    long += "as the council approved it on 3 March in its last session before the election"
    chunks = passages([[long], [], *table("truck")])
    assert 120 < len(long) < 300
    assert all(TITLE in lines and long not in lines for lines in about(chunks, "truck"))
    assert sum(long in chunk["text"] for chunk in chunks) == 1


def test_a_note_is_no_title(passages):
    note = "The drivers told us in May what their vehicles had cost them, and nobody checked it. " * 4
    chunks = passages([[note], [], *table("truck")])
    assert len(note) > 300
    assert not any("The drivers told us" in lines for lines in about(chunks, "truck"))
    assert any("The drivers told us" in chunk["text"] for chunk in chunks)
    letter = [[f"Line {n} of a letter"] for n in range(6)]
    assert not any("letter" in lines for lines in about(passages([*letter, [], *table("truck")]), "truck"))


def test_a_long_text_below_a_table_is_a_note(passages):
    note = "The rows below leave out all vehicles that were sold before the end of the year, and those that nobody "
    note += "has driven since the last count"
    chunks = passages([[TITLE], [], *table("truck"), [], [note], [], *table("bus")])
    assert 120 < len(note) < 300
    assert not any("leave out" in lines for lines in about(chunks, "bus"))
    assert sum(note in chunk["text"] for chunk in chunks) == 1


def test_lines_without_a_table_are_not_repeated_again_and_again(passages):
    rows = [row for n in range(12) for row in ([f"Remark {n} about the depot"], [])]
    chunks = passages(rows)
    for n in range(12):
        assert 1 <= sum(f"Remark {n} about" in chunk["text"] for chunk in chunks) <= 2


def test_several_texts_above_the_first_table_are_not_the_title_of_the_sheet(passages):
    chunks = passages([["Trucks", "Crew", "Crowns"], [], *table("truck"), [], *table("bus")])
    assert not any("Trucks" in lines for lines in about(chunks, "bus"))


def test_a_title_that_says_no_more_than_the_name_of_the_sheet_is_not_repeated(passages):
    chunks = passages([["SITE"], [], *table("truck"), [], *table("bus")])
    assert all("SITE" in lines for lines in about(chunks, "truck"))
    assert not any("SITE" in lines for lines in about(chunks, "bus"))


def test_a_title_merged_over_two_rows_is_said_once(tmp_path):
    book = pytest.importorskip("xlwt").Workbook()
    sheet = book.add_sheet("Site")
    sheet.write_merge(0, 1, 0, 2, TITLE)
    for at, row in enumerate(table("truck"), 3):
        for column, value in enumerate(row):
            sheet.write(at, column, value)
    book.save(str(tmp_path / "fleet.xls"))
    (doc,) = doctwill.ingest(tmp_path / "fleet.xls")
    assert all(lines.count(TITLE) == 1 for lines in about(doc.chunks, "truck"))


@pytest.mark.parametrize("offset", [0, 1])
@pytest.mark.parametrize(
    ("stamp", "byline"),
    [
        ("APPROVED", "by the deputy on 7 April"),
        ("Authorized", "Operations director, J. Smith"),
        ("Reviewed by committee", "on 26 May 2027"),
    ],
)
def test_approvals_left_or_in_the_middle_remain_once_as_data(passages, offset, stamp, byline):
    lines = [[None] * offset + [text] for text in (stamp, byline)]
    chunks = passages([*lines, [], [TITLE], [], *table("truck"), [], ["Buses"], [], *table("bus")])
    text = "\n".join(chunk["text"] for chunk in chunks)
    assert text.count(stamp) == text.count(byline) == 1
    for titles in about(chunks, "bus"):
        assert stamp not in titles and byline not in titles and "Buses" in titles


@pytest.mark.parametrize("label", ["Approved orders", "Authorization policy", "Workshops"])
def test_a_substantive_title_and_period_remain_an_outer_title(passages, label):
    chunks = passages([[label], ["Reporting year 2027"], [], [TITLE], [], *table("truck"), [], *table("bus")])
    assert all(label in title and "Reporting year 2027" in title for title in about(chunks, "bus"))


@pytest.mark.parametrize("gap", [[], [[]]])
def test_signatures_end_before_the_actual_title_in_the_same_small_table(passages, gap):
    rows = [["APPROVED"], *gap, ["by the foreman"], ["7 May"], ["Fleet 2022 - 2026"]]
    chunks = passages([*rows, [], *table("truck"), [], *table("bus")])
    text = "\n".join(chunk["text"] for chunk in chunks)
    assert text.count("APPROVED") == text.count("by the foreman") == text.count("7 May") == 1
    assert all("Fleet 2022 - 2026" in title for title in about(chunks, "bus"))
