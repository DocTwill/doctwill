"""Excel tables and pivot tables end where the file says, also right beside each other."""

import zipfile

import doctwill
import pytest

xlsxwriter = pytest.importorskip("xlsxwriter")

LINKS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
BOATS = [["Harbour", "Boats"], ["Ulm", 41], ["Bonn", 52], ["Worms", 63], ["Speyer", 74]]
ROPES = [["Sort", "Ropes"], ["Hemp", 311], ["Flax", 322], ["Jute", 333], ["Sisal", 344]]


def book(path, tables, merged=()):
    """`tables`: the first cell of each one as (row, column) and its rows"""
    with xlsxwriter.Workbook(path) as wb:
        page = wb.add_worksheet("Harbours")
        bold = wb.add_format({"bold": True})
        for (top, left), rows in tables:
            for n, row in enumerate(rows):
                for c, value in enumerate(row):
                    page.write(top + n, left + c, value, bold if n == 0 else None)
        for place, text in merged:
            page.merge_range(place, text, bold)
    return path


def lists(path, places, kind):
    """Adds Excel tables or pivot tables at these places to the first sheet."""
    with zipfile.ZipFile(path) as z:
        files = {name: z.read(name).decode() for name in z.namelist()}
    links = parts = ""
    for n, (place, names) in enumerate(places, 1):
        links += f'<Relationship Id="r{n}" Type="{LINKS}/{kind}" Target="../{kind}s/{kind}{n}.xml"/>'
        parts += f'<tablePart r:id="r{n}"/>'
        if kind == "table":
            columns = "".join(f'<tableColumn id="{i}" name="{name}"/>' for i, name in enumerate(names, 1))
            columns = f'<tableColumns count="{len(names)}">{columns}</tableColumns>'
            files[f"xl/tables/table{n}.xml"] = (
                f'<table xmlns="{MAIN}" id="{n}" name="T{n}" displayName="T{n}" ref="{place}">{columns}</table>'
            )
        else:
            files[f"xl/pivotTables/pivotTable{n}.xml"] = (
                f'<pivotTableDefinition xmlns="{MAIN}" name="P{n}" cacheId="{n}"><location ref="{place}" '
                f'firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/></pivotTableDefinition>'
            )
    space = "http://schemas.openxmlformats.org/package/2006/relationships"
    files["xl/worksheets/_rels/sheet1.xml.rels"] = f'<Relationships xmlns="{space}">{links}</Relationships>'
    if kind == "table":
        sheet = files["xl/worksheets/sheet1.xml"]
        end = f'<tableParts count="{len(places)}">{parts}</tableParts></worksheet>'
        files["xl/worksheets/sheet1.xml"] = sheet.replace("</worksheet>", end)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, text in files.items():
            z.writestr(name, text)
    return path


def tables(path):
    """The tables in the passages of rows: the first line of each says where it stands."""
    (item,) = doctwill.ingest(path)
    texts = [c["text"] for c in item.chunks if c["kind"] == "row"]
    return [block.split("\n") for text in texts for block in text.split("\n\n")]


@pytest.mark.parametrize("kind", ["table", "pivotTable"])
def test_two_right_beside_each_other_are_two_tables(tmp_path, kind):
    path = book(tmp_path / "a.xlsx", [((0, 0), BOATS), ((0, 2), ROPES)])
    lists(path, [("A1:B5", BOATS[0]), ("C1:D5", ROPES[0])], kind)
    boats, ropes = tables(path)
    assert boats == [
        "Harbours!A2:B5",
        "Harbour | Boats",
        "Ulm | 41",
        "Bonn | 52",
        "Worms | 63",
        "Speyer | 74",
    ]
    assert ropes[0] == "C2:D5" and ropes[1:3] == ["Sort | Ropes", "Hemp | 311"]


@pytest.mark.parametrize("kind", ["table", "pivotTable"])
def test_one_without_labels_goes_on_with_the_rows_of_the_other(tmp_path, kind):
    """The weeks of a plan can be such lists, and so can single sums."""
    second = [["Low", "High"], [3, 311], [4, 322], [5, 333], [6, 344]]
    third = [["Low", "High"], [7, 411], [8, 422], [9, 433], [10, 444]]
    path = book(tmp_path / "a.xlsx", [((0, 0), BOATS), ((0, 2), second), ((0, 4), third)])
    lists(path, [("A1:B5", BOATS[0]), ("C1:D5", second[0]), ("E1:F5", third[0])], kind)
    first, last = tables(path)
    assert first[1:3] == ["Harbour | Boats | Low | High", "Ulm | 41 | 3 | 311"]
    # The same names begin a table of its own.
    assert last[1:3] == ["Low | High", "7 | 411"]


@pytest.mark.parametrize("kind", ["table", "pivotTable"])
def test_a_form_above_them_and_a_table_below_them_stay_whole(tmp_path, kind):
    form = [
        ["Written by:", "Ada"],
        ["Edition:", "third"],
        ["Place:", "Ulm"],
        ["Year:", 2024],
        ["Pages:", 212],
    ]
    crew = [["Sailor"], ["Ada"], ["Ben"], ["Cleo"], ["Dora"]]
    ships = [["Boat"], ["Swan"], ["Heron"], ["Gull"], ["Tern"], ["Crane"]]
    notes = [["Notes"], *([f"note {n}"] for n in range(12))]
    path = book(tmp_path / "a.xlsx", [((0, 0), form), ((6, 0), crew), ((6, 1), ships), ((0, 4), notes)])
    lists(path, [("A7:A11", crew[0]), ("B7:B12", ships[0])], kind)
    above, sailors, boats, _ = tables(path)
    assert above[1:3] == ["Written by: Ada", "Edition: third"]
    assert sailors[1:3] == ["Sailor", "Ada"] and boats[1:3] == ["Boat", "Swan"]

    ropes = [["Sort", "Ropes"], *([f"Rope {n}", n * 7] for n in range(1, 7))]
    towns = [["Town", "Low", "High", "Mid"], *([f"Town {n}", n, n + 9, n + 4] for n in range(1, 6))]
    path = book(tmp_path / "b.xlsx", [((0, 0), BOATS), ((0, 2), ropes), ((8, 0), towns)])
    lists(path, [("A1:B5", BOATS[0]), ("C1:D7", ropes[0])], kind)
    found = [block[1:3] for block in tables(path)]
    assert found[:2] == [["Harbour | Boats", "Ulm | 41"], ["Sort | Ropes", "Rope 1 | 7"]]
    assert found[2:] == [["Town | Low | High | Mid", "Town 1 | 1 | 10 | 5"]]


@pytest.mark.parametrize("kind", ["table", "pivotTable"])
def test_one_that_begins_further_down_leaves_no_names_among_the_rows_of_the_other(tmp_path, kind):
    """The title over both stands above each. A text right before the second one goes with it."""
    second = [["Sort", "Ropes"], *([f"Rope {n}", n * 7] for n in range(6))]
    notes = [["Rank"], *([n] for n in range(1, 7))]
    path = book(
        tmp_path / "a.xlsx",
        [((1, 0), BOATS), ((2, 4), second), ((2, 3), notes)],
        [("A1:F1", "All harbours in 2024")],
    )
    lists(path, [("A2:B6", BOATS[0]), ("E3:F9", second[0])], kind)
    boats, ropes = tables(path)
    assert boats[0] == "Harbours!A3:B6 › All harbours in 2024"
    assert boats[1:] == [" | ".join(map(str, row)) for row in BOATS]
    assert ropes[0] == "D4:F9 › All harbours in 2024"
    assert ropes[1:3] == ["Rank | Sort | Ropes", "1 | Rope 0 | 0"] and len(ropes) == 8


def test_notes_beside_a_list_stay_in_its_rows(tmp_path):
    notes = [["Notes"], ["old"], ["new"], ["new"], ["old"]]
    path = book(tmp_path / "a.xlsx", [((0, 0), BOATS), ((0, 2), notes)])
    lists(path, [("A1:B5", BOATS[0])], "table")
    (rows,) = tables(path)
    assert rows[1:3] == ["Harbour | Boats | Notes", "Ulm | 41 | old"]
