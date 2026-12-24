"""Small tables on a sheet of many: below a title that is merged over several of them, and beside the names of
another table."""

import doctwill
import pytest

xlsxwriter = pytest.importorskip("xlsxwriter")


def blocks(tmp_path, cells, merged=(), bold=()):
    """The blocks of the only sheet by their area: the titles above each one, and its rows. `cells` holds the values
    from the given places on to the right, `merged` areas with their text, `bold` the places in bold type."""
    path = tmp_path / "harbour.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Harbour")
        strong, plain = book.add_format({"bold": True}), book.add_format()
        for area, text in dict(merged).items():
            sheet.merge_range(area, text, strong if area.split(":")[0] in bold else plain)
        for place, values in cells.items():
            row, column = xlsxwriter.utility.xl_cell_to_rowcol(place)
            for n, value in enumerate(values):
                if value is not None:
                    sheet.write(row, column + n, value, strong if place in bold else plain)
    (item,) = doctwill.ingest(path)
    assert item.status == "ok", item.warnings
    found = {}
    for chunk in item.chunks:
        if chunk["kind"] == "row":
            for block in chunk["text"].split("\n\n"):
                above, *rows = block.split("\n")
                place, *titles = above.split(" › ")
                found[place.rpartition("!")[2]] = (titles, rows)
    return found


# The names of the second table stand right below the last row of the first one.
BOATS = {
    "A2": ["Boat", "Length", "Crew"],
    "A3": ["Heron", 12.5, 4],
    "A4": ["Gull", 9.5, 3],
    "A5": ["Tern", 7.25, 2],
}
BERTHS = {"A6": ["Berth", "Depth", "Fee"], "A7": ["North 1", 4.5, 310], "A8": ["North 2", 3.75, 280]}


def test_a_title_merged_over_two_tables_stands_above_both(tmp_path):
    found = blocks(tmp_path, BOATS | BERTHS, {"A1:C1": "Harbour of Whitby"}, bold={"A1", "A2", "A6"})
    assert found["A3:C5"][0] == ["Harbour of Whitby"]
    assert found["A7:C8"] == (
        ["Harbour of Whitby"],
        ["Berth | Depth | Fee", "North 1 | 4.5 | 310", "North 2 | 3.75 | 280"],
    )


def test_each_card_beside_another_one_has_its_own_title_above_all_of_its_tables(tmp_path):
    cells, merged = {}, {}
    for by, town in ((0, "Whitby"), (4, "Robin Hood's Bay")):
        merged[f"{'AE'[by // 4]}1:{'CG'[by // 4]}1"] = f"Harbour of {town}"
        cells |= {chr(ord(place[0]) + by) + place[1:]: values for place, values in (BOATS | BERTHS).items()}
    found = blocks(tmp_path, cells, merged, bold={f"{column}{row}" for column in "AE" for row in (1, 2, 6)})
    for place in ("A3:C5", "A7:C8"):
        assert found[place][0] == ["Harbour of Whitby"]
    for place in ("E3:G5", "E7:G8"):
        assert found[place][0] == ["Harbour of Robin Hood's Bay"]


def test_a_paragraph_merged_over_two_tables_is_said_once(tmp_path):
    text = "The boats of the harbour are counted each year on the first of May. " * 5
    found = blocks(tmp_path, BOATS | BERTHS, {"A1:C1": text}, bold={"A2", "A6"})
    assert found["A3:C5"][0] and found["A7:C8"][0] == []


@pytest.mark.parametrize("above, below", [(0, 0), (1, 0), (1, 1)])
def test_a_table_with_a_title_of_its_own_does_not_stand_below_the_merged_one(tmp_path, above, below):
    # The title is merged above the first table, and only written above the second one.
    title, names = 6 + above, 7 + above + below
    down = {f"A{names + n}": values for n, values in enumerate(BERTHS.values())}
    cells = BOATS | {f"A{title}": ["Table 2. Berths"]} | down
    bold = {"A1", "A2", f"A{title}", f"A{names}"}
    found = blocks(tmp_path, cells, {"A1:C1": "Table 1. Boats"}, bold=bold)
    assert found["A3:C5"][0] == ["Table 1. Boats"]
    assert found[f"A{names + 1}:C{names + 2}"][0] == ["Table 2. Berths"]


WEEK = {
    "A3": ["Monday", "Tuesday", "Wednesday"],
    "A4": [1, "Ann", "Ben"],
    "A5": [2, "Ben", "Cleo"],
    "A6": [3, "Cleo", "Ann"],
    "A7": [4, "Dora", "Emil"],
}
KEY = {"E3": [3.5, "Early"], "E4": [4.25, "Late", "Night"], "E5": [3, None, "Night"]}


def test_values_with_words_beside_the_names_of_a_table_are_a_table_of_their_own(tmp_path):
    found = blocks(tmp_path, WEEK | KEY, bold={"A3"})
    assert "A4:C7" in found and "E3:G5" in found
    assert found["E3:G5"][1][0] == "3.5 | Early"
    assert not any("Early" in line for line in found["A4:C7"][1])


def test_years_beside_years_go_on_with_the_names(tmp_path):
    # Marks stand beside the values at the right, and an empty column parts the years from the quarters.
    goods = ["Bricks", "Tiles", "Slates", "Sand", "Gravel", "Lime", "Glass", "Paint"]
    cells = {"A3": [None, 2022, 2023, None, 2024], "A4": [None, None, None, None, "Q1", None, "Q2"]}
    cells |= {
        f"A{n}": [name, 90 * n, 95 * n, None, 21 * n, "r", 23 * n, "r"] for n, name in enumerate(goods, 5)
    }
    found = blocks(tmp_path, cells, bold={"A3", "A4"})
    assert len(found) == 1
    ((_, rows),) = found.values()
    assert any(row.startswith("Tiles") and "126" in row for row in rows)


@pytest.mark.parametrize(
    ("last", "value", "shared"), [(7, "North dock", True), (6, "North dock", False), (7, 35, False)]
)
def test_a_label_at_the_left_reaches_each_table_it_spans(tmp_path, last, value, shared):
    cells = {
        "B1": ["Boat", "Tonnage"],
        "B2": ["Gull", 23],
        "B3": ["Tern", 25],
        "B5": ["Crew", "Age"],
        "B6": ["Emma", 41],
        "B7": ["Sam", 29],
    }
    found = blocks(tmp_path, cells, {f"A1:A{last}": value}, bold={"B1", "B5"})
    ((titles, rows),) = [entry for entry in found.values() if any("Sam" in line for line in entry[1])]
    assert titles == ([value] if shared else [])
    if shared:
        assert rows == ["Crew | Age", "Emma | 41", "Sam | 29"]


def cards(titles, second=("Crew", "Age")):
    cells = {}
    for n, title in enumerate(titles):
        start = n * 9 + 1
        cells[f"A{start}"] = [title]
        cells[f"A{start + 1}"] = ["Gear", "Length"]
        cells[f"A{start + 2}"] = ["Mast", 8 + n]
        cells[f"A{start + 3}"] = ["Line", 25 + n]
        cells[f"A{start + 5}"] = ["Crew", "Age"] if not n else list(second)
        cells[f"A{start + 6}"] = ["Clare", 34 + n]
        cells[f"A{start + 7}"] = ["Jules", 42 + n]
    return cells


@pytest.mark.parametrize("merged", [True, False])
@pytest.mark.parametrize("styled", [True, False])
def test_a_repeating_layout_gives_each_table_the_title_of_its_own_card(tmp_path, merged, styled):
    titles = ["Ada", "Barca", "Cove"]
    cells = cards(titles)
    areas = {f"A{n}:B{n}": cells.pop(f"A{n}")[0] for n in (1, 10, 19)} if merged else {}
    bold = {"A2", "A6", "A11", "A15", "A20", "A24"} if styled else set()
    found = blocks(tmp_path, cells, areas, bold=bold)
    for n, title in enumerate(titles):
        for top in (3 + n * 9, 7 + n * 9):
            assert found[f"A{top if styled else top - 1}:B{top + 1}"][0] == [title]


def test_an_unrelated_table_below_the_cards_does_not_inherit_their_titles(tmp_path):
    cells = cards(["Ada", "Barca"])
    cells |= {"A19": ["Dues", "Rate"], "A20": ["Winter", 41], "A21": ["Summer", 65]}
    found = blocks(tmp_path, cells, bold={"A2", "A6", "A11", "A15", "A19"})
    assert found["A16:B17"][0] == ["Barca"]
    assert found["A20:B21"][0] == []


def test_titles_of_tables_do_not_become_card_titles_by_position_alone(tmp_path):
    cells = cards(["Ada", "Barca"], second=("Dues", "Rate"))
    assert blocks(tmp_path, cells)["A15:B17"][0] == []
    assert blocks(tmp_path, cards(["Ada", "Barca"]), bold={"A10"})["A15:B17"][0] == []
