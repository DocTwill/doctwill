"""The title of a worksheet stands above its first table. A passage further down says it as well."""

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")

TITLE = "Fleet of the northern depot"
YEAR = "Budget 2027, thousand crowns"
NAMES = ["Vehicle", "Driver", "Cost"]


def book(path, rows, sizes=None):
    """A workbook with these rows. `sizes` gives the size of the type of some rows, counted from 1."""
    with writer.Workbook(path) as workbook:
        sheet = workbook.add_worksheet("Sheet1")
        looks = {size: workbook.add_format({"font_size": size}) for size in {11, *(sizes or {}).values()}}
        for at, row in enumerate(rows):
            sheet.write_row(at, 0, row, looks[(sizes or {}).get(at + 1, 11)])
    return path


def table(word, count=2):
    return [NAMES, *([f"{word} {n}", f"{word} driver {n}", 100 + n] for n in range(count))]


def passages(path):
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    return [chunk for chunk in doc.chunks if chunk["kind"] == "row"]


def about(chunks, text):
    """What the only passage with a text begins with, and what stands on the lines above that text."""
    (chunk,) = [chunk for chunk in chunks if text in chunk["text"]]
    return chunk["text"][: chunk["text"].index(text)]


def units(chunks, text):
    return [unit for chunk in chunks for unit in chunk.units if text in unit["text"]]


@pytest.fixture
def path(tmp_path):
    return tmp_path / "fleet.xlsx"


def test_a_table_without_a_title_has_that_of_the_sheet(path):
    rows = [[TITLE], [YEAR], [], *table("truck", 400), [], *table("bus", 400)]
    chunks = passages(book(path, rows))
    found = [chunk for chunk in chunks if "bus driver" in chunk["text"]]
    assert len(found) > 1
    for chunk in found:
        first, names = chunk["text"].splitlines()[:2]
        assert first.startswith("Sheet1!A") and first.endswith(f" › {TITLE} › {YEAR}")
        assert names == "Vehicle | Driver | Cost"
        assert chunk["context"][:3] == ["Sheet1", TITLE, YEAR]
        assert all(unit["text"].startswith(f"Sheet1 › {TITLE} › {YEAR}\n") for unit in chunk.units)


def test_small_tables_in_one_passage_say_it_once(path):
    rows = [[TITLE], [YEAR], [], *table("truck"), [], *table("bus"), [], *table("van")]
    (chunk,) = passages(book(path, rows))
    assert chunk["text"].count(TITLE) == chunk["text"].count(YEAR) == 1
    assert "\n\nA9:C10\nVehicle | Driver | Cost\nbus 0 |" in chunk["text"]
    index = chunk.get("index_text") or chunk["text"]
    assert index.count(TITLE) == 1


def test_a_unit_below_the_first_one_of_its_passage_has_the_title(path):
    rows = [[TITLE], [], *table("truck", 30), [], *table("bus", 30), [], *table("van", 30)]
    chunks = passages(book(path, rows))
    assert sum(chunk["text"].count(TITLE) for chunk in chunks) == len(chunks) == 1
    found = units(chunks, "van driver 7")
    assert found and all(TITLE in unit["text"] for unit in found)
    # Whoever reads the stretch alone gets the title above it.
    for unit in found:
        start, end = unit["span"]
        assert TITLE not in chunks[0]["text"][start:end]
        assert TITLE in unit["excerpt"]


@pytest.mark.parametrize("size", [12, 16])
def test_a_title_in_larger_type_stands_above_the_titles_of_tables(path, size):
    rows = [
        [TITLE],
        [],
        ["Trucks"],
        *table("truck", 400),
        [],
        ["Buses"],
        *table("bus", 400),
        [],
        *table("van", 400),
    ]
    chunks = passages(book(path, rows, {1: size}))
    assert f"› {TITLE} › Buses\n" in about(chunks, "bus 7 |")
    # The last table has no title. That of the table before it is not its own.
    assert f"› {TITLE}\n" in about(chunks, "van 7 |")


def test_titles_of_one_size_stand_beside_each_other(path):
    # The first one can be that of the first table alone.
    rows = [["Trucks"], *table("truck", 400), [], ["Buses"], *table("bus", 400), [], *table("van", 400)]
    chunks = passages(book(path, rows))
    assert "Trucks" not in about(chunks, "bus 7 |") + about(chunks, "van 7 |")
    assert "Buses" not in about(chunks, "van 7 |")


def test_the_next_title_of_the_same_size_ends_the_first_one(path):
    # As with headings: what is below the second one is no longer below the first one.
    trucks, buses = [["Trucks"], *table("truck", 400), []], [["Buses"], *table("bus", 400), []]
    rows = [*trucks, *buses, ["Key"], *table("van", 400), [], *table("tram", 400)]
    chunks = passages(book(path, rows, {1: 14, 404: 14}))
    assert "› Key\n" in about(chunks, "van 7 |")
    assert "Trucks" not in about(chunks, "bus 7 |") + about(chunks, "van 7 |") + about(chunks, "tram 7 |")


def test_a_title_that_says_no_more_than_the_name_of_the_sheet_is_not_repeated(path):
    chunks = passages(book(path, [["SHEET1"], [], *table("truck", 400), [], *table("bus", 400)]))
    assert "SHEET1" in about(chunks, "truck 7 |")
    assert "SHEET1" not in about(chunks, "bus 7 |")


def test_a_title_right_on_the_first_table_is_its_own_where_another_one_stands_above(path):
    rows = [[TITLE], [], ["Trucks"], *table("truck", 400), [], *table("bus", 400)]
    chunks = passages(book(path, rows))
    assert f"› {TITLE} › Trucks\n" in about(chunks, "truck 7 |")
    assert f"› {TITLE}\n" in about(chunks, "bus 7 |")


def test_a_title_below_a_table_is_not_that_of_the_sheet(path):
    rows = [*table("truck", 400), [], ["Buses"], *table("bus", 400), [], *table("van", 400)]
    chunks = passages(book(path, rows, {403: 16}))
    assert "Buses" in about(chunks, "bus 7 |")
    assert "Buses" not in about(chunks, "truck 7 |") + about(chunks, "van 7 |")


def test_the_title_does_not_take_the_room_of_the_names(path):
    names = [f"Cost of the vehicle in the month number {n} of the year" for n in range(8)]
    long = " ".join(["Fleet of the northern depot"] * 9)
    rows = [[long], [], ["Trucks", *names], *([f"truck {n}", *range(8)] for n in range(3)), []]
    rows += [["Buses", *names], *([f"bus {n}", *range(8)] for n in range(200))]
    chunks = passages(book(path, rows))
    found = units(chunks, "bus 7\n")
    assert found
    for unit in found:
        assert doctwill._native.count_tokens(unit["text"]) <= 384
        assert all(name in unit["text"] for name in names)


def test_a_hidden_title_stays_hidden(path):
    with writer.Workbook(path) as workbook:
        sheet = workbook.add_worksheet("Sheet1")
        for at, row in enumerate([["LEAKED title"], [], *table("truck", 400), [], *table("bus", 400)]):
            sheet.write_row(at, 0, row)
        sheet.set_row(0, options={"hidden": True})
    (doc,) = doctwill.ingest(path)
    assert not any("LEAKED" in chunk["text"] + str(chunk["context"]) for chunk in doc.chunks)
