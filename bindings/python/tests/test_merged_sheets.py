"""Passages of worksheets with merged cells: each value stands below all of its names and beside its labels."""

import re

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")


def book(path, rows, merges=(), sheet="Yard", heads=2, frozen=0):
    """Rows as texts and numbers, None for an empty cell, the first ones in bold. A merged range shows the
    value of its first cell."""
    with writer.Workbook(path) as wb:
        page = wb.add_worksheet(sheet)
        page.freeze_panes(frozen, 0)
        bold = wb.add_format({"bold": True})
        for r, row in enumerate(rows):
            page.write_row(r, 0, row, bold if r < heads else None)
        for area in merges:
            page.merge_range(area, "")
            (row, column, *_) = writer.utility.xl_cell_to_rowcol(area.partition(":")[0])
            page.write(row, column, rows[row][column], bold if row < heads else None)
    return path


def blocks(path, size=4096):
    """The passages with rows: the line of the place, the line of names, the rows."""
    (item,) = doctwill.ingest(path, chunk_size=size)
    return [p["text"].split("\n") for p in item.chunks if p["kind"] == "row"]


@pytest.mark.parametrize("size", [4096, 60])
def test_a_value_over_several_columns_stands_below_each_name(tmp_path, size):
    rows = [["Yard", "Mon", "Tue", "Wed", "Thu"]]
    for i in range(12):
        rows.append([f"Yard {i}", 11 + i, 21 + i, 31 + i, 41 + i])
    rows[3] = ["Yard 2", "closed for repairs", None, None, 43]
    path = book(tmp_path / "a.xlsx", rows, ["B4:D4"])
    found = blocks(path, size)
    lines = [line for _, _, *lines in found for line in lines]
    assert "Yard 2 | closed for repairs | closed for repairs | closed for repairs | 43" in lines
    assert all(names == "Yard | Mon | Tue | Wed | Thu" for _, names, *_ in found)


def test_one_amount_over_several_columns_does_not_look_like_several(tmp_path):
    rows = [
        ["Yard", "Mon", "Tue", "Wed", "Thu"],
        *([f"Yard {i}", 11 + i, 21 + i, 31 + i, 41 + i] for i in range(6)),
    ]
    rows[2] = ["Yard 1", 7250, None, None, 42]
    rows[5] = ["Yard 4", 2024, None, 33, 44]
    path = book(tmp_path / "a.xlsx", rows, ["B3:D4", "B6:C6"])
    ((_, _, *lines),) = blocks(path)
    assert lines[1:3] == ["Yard 1 | 7250 | ←7250 | ←7250 | 42", "Yard 2 | 7250 | ←7250 | ←7250 | 43"]
    # A year is no amount.
    assert lines[4] == "Yard 4 | 2024 | 2024 | 33 | 44"


def test_a_label_over_several_columns_leaves_no_empty_cells(tmp_path):
    rows = [["Yard", "Goods", "Year", "Tons", "Crates"]]
    rows += [[f"Yard {i}", ["Sand", "Clay"][i % 2], 2020 + i, 11 + i, 21 + i] for i in range(6)]
    rows += [["All yards", None, None, 81, 141], [None, "no more yards", None, None, None]]
    path = book(tmp_path / "a.xlsx", rows, ["A8:C8", "B9:E9"])
    ((_, _, *lines),) = blocks(path)
    # The label of a row and a text alone in its row are not repeated.
    assert lines[6:] == ["All yards | ← | ← | 81 | 141", " | no more yards | ← | ← | ←"]


def test_a_value_is_repeated_only_where_it_says_more(tmp_path):
    rows = [["Yard", "Count", None, "Price", "Seller", "Buyer"]]
    rows += [[f"Yard {i}", 11 + i, 15 + i, 21 + i, f"Ada {i}", f"Bo {i}"] for i in range(9)]
    rows[2] = ["Yard 1", 35, None, 22, "Ada 1", "Bo 1"]
    rows[3] = ["Yard 2", 7250, None, None, "the harbour", None]
    rows[5] = ["Yard 4", "closed for repairs in May", None, None, None, None]
    merges = ["B1:C1", "B3:C3", "B4:D4", "E4:F4", "B6:F6"]
    ((_, names, *lines),) = blocks(book(tmp_path / "a.xlsx", rows, merges))
    assert names == "Yard | Count | Count | Price | Seller | Buyer"
    # Two columns with one name are one to the reader.
    assert lines[1] == "Yard 1 | 35 | ← | 22 | Ada 1 | Bo 1"
    assert lines[2] == "Yard 2 | 7250 | ← | ←7250 | the harbour | the harbour"
    # What takes up the whole row beside the label is about no single column.
    assert lines[4] == "Yard 4 | closed for repairs in May | ← | ← | ← | ←"


def test_a_row_whose_values_name_their_columns_has_signs_too(tmp_path):
    long = "closed because the river has been over its banks since the first days of the month of May"
    names = ["Yard", *(f"{day} May" for day in range(1, 12))]
    rows = [names, *([f"Yard {i}", *(i * 10 + k for k in range(11))] for i in range(9))]
    for r, cells in {
        3: {0: "Yard 2", 2: long},
        4: {0: "Yard 3", 11: 38},
        6: {0: "Yard 5", 2: "repairs", 7: 57},
        8: {0: "All yards of the north", 7: 77},
    }.items():
        rows[r] = [cells.get(c) for c in range(12)]
    path = book(tmp_path / "a.xlsx", rows, ["C4:D5", "C7:D7", "A9:C9"])
    ((_, _, *lines),) = blocks(path)
    assert [lines[i] for i in (2, 3, 5, 7)] == [
        f"Yard: Yard 2 | 2 May: {long} | ←",
        "Yard: Yard 3 | 2 May: ↑ | ← | 11 May: 38",
        "Yard: Yard 5 | 2 May: repairs | 3 May: repairs | 7 May: 57",
        "All yards of the north | ← | ← | 7 May: 77",
    ]


def test_the_label_of_a_row_stands_once(tmp_path):
    rows = [["Yard", "Goods", "Seller", "Buyer", "Tons"]]
    rows += [[f"Yard {i}", f"Sand {i}", f"Ada {i}", f"Bo {i}", 11 + i] for i in range(9)]
    rows[2] = ["Checked by Berg", None, None, "yes", None]
    rows[4] = [None, "Total of the yards", None, None, 77]
    rows[6] = ["Yard 5", "the harbour", None, "Bo 5", 16]
    path = book(tmp_path / "a.xlsx", rows, ["A3:C3", "B5:D5", "B7:C7"])
    ((_, _, *lines),) = blocks(path)
    assert [lines[i] for i in (1, 3, 5)] == [
        "Checked by Berg | ← | ← | yes",
        " | Total of the yards | ← | ← | 77",
        "Yard 5 | the harbour | the harbour | Bo 5 | 16",
    ]


def test_a_place_that_a_merged_cell_covers_is_not_empty(tmp_path):
    """A row without any empty place needs no names beside its values, however few cells hold a text of their own."""
    long = "closed because the river has been over its banks since the first days of the month of May"
    names = ["Yard", *(f"{day} May" for day in range(1, 8))]
    rows = [names, *([f"Yard {i}", *(i * 10 + k for k in range(7))] for i in range(6))]
    rows[2] = ["Yard 1", long, None, None, None, None, None, 16]
    rows[3] = ["Yard 2", None, None, None, None, None, None, 26]
    path = book(tmp_path / "a.xlsx", rows, ["B3:G4"])
    ((_, _, *lines),) = blocks(path)
    assert lines[1:3] == [f"Yard 1 | {long}{' | ←' * 5} | 16", f"Yard 2{' | ↑' * 6} | 26"]


def test_a_sign_points_to_a_cell_of_its_passage(tmp_path):
    """The columns of a wide row go into several passages. Where a long text begins in another one, no
    sign stands in place of it, because the label beside it would seem to reach there."""
    long = "closed because the river has been over its banks since the first days of the month of May"
    names = [
        "Yard",
        *(f"The count of the {day} day of the month of May in the yards" for day in range(1, 12)),
    ]
    rows = [names, *([f"Yard {i}", *(i * 100 + k for k in range(11))] for i in range(6))]
    rows[2] = ["Yard 1", 100, long, *[None] * 8, 110]
    found = blocks(book(tmp_path / "a.xlsx", rows, ["C3:K3"]), 128)
    rows = [line for _, _, *lines in found for line in lines if line.startswith("Yard 1 |")]
    assert len(rows) > 1 and long in rows[0]
    assert not any("←" in row for row in rows[1:]), rows


def test_a_unit_says_a_label_over_rows_and_columns_once(tmp_path):
    goods = "Goods {} that came down the river"
    rows = [["Yard", "Place", "Goods", "Tons"], *([None, None, goods.format(i), 100 + i] for i in range(60))]
    rows[1][0] = "River"
    path = book(tmp_path / "a.xlsx", rows, ["A2:B61"])
    (item,) = doctwill.ingest(path, chunk_size=4096)
    (packet,) = item.chunks
    assert packet["text"].count("River | ← | Goods") == 60
    texts = [unit["text"] for unit in packet.units]
    assert len(texts) > 1
    assert [text.count("River") for text in texts] == [1] * len(texts)


@pytest.mark.parametrize("words", ["", " that came down the river" * 12])
def test_each_small_passage_says_the_label_that_reaches_down_to_it(tmp_path, words):
    """As a passage of several rows, and as one of a row that is too long for it."""
    rows = [["Yard", "Goods", "Tons"], *([None, f"Goods {i}{words}", 100 + i] for i in range(30))]
    rows[1][0], rows[16][0] = "River", "Lake"
    path = book(tmp_path / "a.xlsx", rows, ["A2:A16", "A17:A31"])
    (item,) = doctwill.ingest(path, chunk_size=60)
    packets = [packet for packet in item.chunks if packet["kind"] == "row"]
    assert len(packets) > 4
    for packet in packets:
        below = {int(cell["cell"][1:]) > 16 for cell in packet["data"]["cells"]}
        assert ("River" in packet["text"], "Lake" in packet["text"]) == (False in below, True in below)
        for unit in packet.units:
            assert {"River" not in unit["text"], "Lake" in unit["text"]} <= below, unit["text"]


def test_a_text_that_is_not_about_single_columns_stands_once(tmp_path):
    names = ["Yard", "Mon", "Tue", "Wed", "Thu", "Note", None, None]
    rows = [names, *([f"Yard {i}", 11 + i, 21 + i, 31 + i, 41 + i] for i in range(9))]
    long = "closed because the river has been over its banks since the first days of the month of May"
    rows[2] = ["Yard 1", long, None, None, 42]
    rows[3] = [None, "Yards of the north", None, None, None]
    rows[4] = ["Yard 3", 14, 24, 34, 44, "see the list", None, None]
    path = book(tmp_path / "a.xlsx", rows, ["B3:D3", "B4:E4", "F1:H1", "F5:H5"])
    ((_, _, *lines),) = blocks(path)
    text = "\n".join(lines)
    assert text.count(long) == text.count("Yards of the north") == text.count("see the list") == 1


def test_a_block_without_names_repeats_only_headings_and_keeps_places_below_them(tmp_path):
    # Two boxes side by side: a value stands below the heading of its own box, also where a cell is empty.
    boxes = [["Yard by the river", None, None, None], ["Sand", 11, "Tar", 21], [None, 12, "Rope", 22]]
    boxes += [["Quay", None, None, None], ["Lamps", 31, "Buoys", 41], ["Nets", None, None, 42]]
    boxes[3][2] = "Hall"
    path = book(tmp_path / "a.xlsx", boxes, ["A4:B4", "C4:D4"])
    text = "\n".join(line for _, *lines in blocks(path) for line in lines)
    assert "Quay | Quay | Hall | Hall\nLamps | 31 | Buoys | 41\nNets | | | 42" in text
    # A form: what is merged beside a label heads nothing.
    form = [["Built in:", 2018, None, "Owner:", "Ada"], ["Paid until:", "May", None, "Place:", "Oslo"]]
    form += [["Rent:", "none", None, "Note:", "sold"]]
    path = book(tmp_path / "b.xlsx", form, ["B1:C1", "B2:C2", "B3:C3"])
    ((_, *lines),) = blocks(path)
    assert lines[-1] == "Rent: | none | Note: | sold"
    # Nobody counts the places of thirty columns.
    wide = [[None] * 30 for _ in range(33)]
    wide[0][0] = "Yard by the river"
    for r in range(1, 30):
        wide[r][r - 1 : r + 1] = f"Lamp {r}", 10 + r
    wide[30][0], wide[30][15] = "Quay", "Hall"
    wide[31][:2], wide[31][15:17] = ["Ropes", 31], ["Buoys", 41]
    wide[32][0], wide[32][16] = "Nets", 42
    path = book(tmp_path / "c.xlsx", wide, ["A31:O31", "P31:AD31"])
    text = "\n".join(line for _, *lines in blocks(path) for line in lines)
    assert "Quay | Hall\nRopes | 31 | Buoys | 41\nNets | 42" in text


@pytest.mark.parametrize("long", [False, True])
def test_each_unit_says_the_texts_that_reach_down_to_its_first_row(tmp_path, long):
    """Its labels, also where long names of the columns leave the titles no room, and what stands behind them."""
    names = ["Shore", "Yard", "Buoy", "Weight", "Keeper of the yard", "Price"]
    if long:
        names = [
            f"{name}, as the harbour office wrote it down in the book of the year before the flood"
            for name in names
        ]
        names += [f"Reading number {n} of the gauge at the old bridge below the weir" for n in range(12)]
    shores, yards = ["North shore", "South shore"], ["Rope yard", "Weigh yard", "Lantern yard"]
    rows, merges = [names], []
    for n in range(360):
        shore, yard = shores[n // 180], yards[n // 60 % 3]
        keeper = f"{shore[:5]} {yard.split()[0]} keeper {n // 60}"
        rows.append([shore, yard, f"Buoy {n}", n + 0.5, keeper, n + 0.25] + [n + k for k in range(12)] * long)
        if n % 180 == 0:
            merges.append(f"A{n + 2}:A{n + 181}")
        if n % 60 == 0:
            merges += [f"B{n + 2}:B{n + 61}", f"E{n + 2}:E{n + 61}"]
    (item,) = doctwill.ingest(book(tmp_path / "a.xlsx", rows, merges, heads=1))
    seen = set()
    for packet in item.chunks:
        for unit in packet.units:
            found = [int(n) for n in re.findall(r"Buoy (\d+)\b", unit["text"])]
            for n in found[:1]:
                for text in (rows[n + 1][0], rows[n + 1][1], rows[n + 1][4]):
                    assert text in unit["text"].partition(f"Buoy {n + 1}")[0], unit["text"][:300]
            seen.update(found)
    assert seen == set(range(360))


def test_labels_that_reach_down_fill_the_places_of_a_block_without_names(tmp_path):
    rows = [
        ["Coast", None, "Harbour", None, "West", "open"],
        [None] * 5 + ["shut"],
        [None] * 4 + ["East", None],
    ]
    rows += [[None] * 5 + ["sold"]]
    path = book(tmp_path / "a.xlsx", rows, ["A1:B4", "C1:D4"])
    ((_, *lines),) = blocks(path)
    left = "Coast | Harbour"
    assert lines == [f"{left} | West | open", f"{left} | | shut", f"{left} | East", f"{left} | | sold"]


def test_a_sign_says_how_far_a_text_reaches_that_is_not_repeated(tmp_path):
    long = "closed because the river has been over its banks since the first days of the month of May"
    rows = [
        ["Yard", "Mon", "Tue", "Wed", "Thu"],
        *([f"Yard {i}", 11 + i, 21 + i, 31 + i, 41 + i] for i in range(6)),
    ]
    rows[2] = ["Yard 1", long, None, None, 42]
    rows[3] = ["Yard 2", None, None, None, 43]
    rows[4] = ["Yard 3", 14, None, None, 44]
    path = book(tmp_path / "a.xlsx", rows, ["B3:D4"])
    ((_, _, *lines),) = blocks(path)
    # An empty cell that nothing covers stays empty.
    assert lines[1:4] == [f"Yard 1 | {long} | ← | ← | 42", "Yard 2 | ↑ | ↑ | ↑ | 43", "Yard 3 | 14 | | | 44"]
    (item,) = doctwill.ingest(path)
    assert not any(sign in unit["text"] for packet in item.chunks for unit in packet.units for sign in "←↑")


def test_a_heading_inside_a_table_says_how_far_it_reaches(tmp_path):
    long = (
        "The stock was counted by hand on the last day of the year and compared with the books, line by line"
    )
    rows = [
        ["Yard", "Mon", "Tue", "Wed", "Thu"],
        *([f"Yard {i}", 11 + i, 21 + i, 31 + i, 41 + i] for i in range(8)),
    ]
    for r, (column, text) in {
        2: (0, "Yards of the north"),
        4: (0, "Moved"),
        5: (1, "Fair"),
        6: (0, long),
    }.items():
        rows[r] = [text if c == column else None for c in range(5)]
    path = book(tmp_path / "a.xlsx", rows, ["A3:E3", "A5:C5", "B6:D6", "A7:D7"])
    ((_, _, *lines),) = blocks(path)
    assert [lines[i] for i in (1, 3, 4, 5)] == [
        "Yards of the north",
        "Moved | ← | ←",
        " | Fair | ← | ←",
        long,
    ]


def test_a_heading_over_most_columns_is_no_value_of_the_first_one(tmp_path):
    rows = [["Rank", "Country", "Rate", "Share"], [None, "High income", None, None]]
    rows += [
        [1, "Norway", 97.1, 3.5],
        [2, "Japan", 95.2, 4.5],
        [None, "Low income", None, None],
        [3, "Chad", 40.9, 1.2],
    ]
    ((_, names, *lines),) = blocks(book(tmp_path / "a.xlsx", rows, ["B2:D2", "B5:D5"], heads=1))
    assert names == "Rank | Country | Rate | Share"
    assert [line for line in lines if "income" in line] == [" | High income | ← | ←", " | Low income | ← | ←"]
    # Over fewer columns it is a value like others. Where rows keep no places, an arrow says nothing.
    names = ["No", "Goods", "Goods", "Unit", "Shed", "Quay", "Yard", "Date", "Note"]
    rows = [names, *([n, f"Goods {n}", f"Brand {n}", "box", n + 1, n + 2, n + 3] for n in range(6))]
    rows.insert(3, [None, "Syrups"])
    ((_, _, *lines),) = blocks(book(tmp_path / "b.xlsx", rows, ["B1:C1", "B4:C4"], heads=1))
    assert "Goods: Syrups" in lines
    # Nor does a wide table name such a heading.
    rows = [
        ["Yard", *(f"Day {n}" for n in range(1, 31))],
        *([f"Yard {n}", *range(n, n + 30)] for n in range(5)),
    ]
    rows.insert(3, [None, "Closed from here on"])
    ((_, _, *lines),) = blocks(book(tmp_path / "c.xlsx", rows, ["B4:AE4"], heads=1))
    assert "Closed from here on" in lines


@pytest.mark.parametrize(
    "heads, merges, words",
    [
        ([["No", "Goods", None, "Unit", "Shed"]], ["B1:C1"], "BCD"),
        ([["Goods", None, "Unit", "Shed", "Quay"]], ["A1:B1"], "ABC"),
        ([["Yard", "Stock", None, "Note"], [None, "Shed", "Quay"]], ["A1:A2", "B1:C1", "D1:D2"], "AD"),
        (
            [["Yard", "Stock", None, "Buyer", None, "Paid"], [None, "Shed", "Quay"]],
            ["A1:A2", "B1:C1", "D1:E2", "F1:F2"],
            "ADE",
        ),
        (
            [
                ["Yard", "Stock", None, None, None, "Note"],
                [None, "Now", None, "Then"],
                [None, *["In", "Out"] * 2],
            ],
            ["A1:A3", "B1:E1", "B2:C2", "D2:E2", "F1:F3"],
            "AF",
        ),
    ],
)
def test_a_merged_name_leaves_no_gap_before_the_next_one(tmp_path, heads, merges, words):
    """The columns that a name covers belong to it, so that no other table begins behind them."""
    columns = "ABCDEF"[: len(heads[0])]
    rows = [
        [f"{c.lower()}{n}" if c in words else 100 * k + n for k, c in enumerate(columns)] for n in range(6)
    ]
    path = book(tmp_path / "a.xlsx", heads + rows, merges, heads=len(heads))
    for size in (4096, 60):
        lines = [line for _, _, *lines in blocks(path, size) for line in lines]
        assert lines == [" | ".join(map(str, row)) for row in rows]


def test_a_table_begins_behind_a_column_without_a_name(tmp_path):
    rows = [["Yard", "Tons", None, None, "Buyer", "Paid"]]
    rows += [[f"Yard {n}", n, n + 20, None, f"Buyer {n}", n + 40] for n in range(6)]
    ((_, names, *lines),) = blocks(book(tmp_path / "a.xlsx", rows, ["B1:C1"], heads=1))
    assert (names, lines[0], lines[-7]) == ("Yard | Tons | Tons", "Yard 0 | 0 | 20", "Buyer | Paid")


RULES = ["The gate is shut", "The lamp is lit", "The rope is dry", "The boat is tied", "The shed is locked"]


@pytest.mark.parametrize("numbered", [False, True])
def test_a_name_one_line_above_the_others_keeps_its_column(tmp_path, numbered):
    """The name of the first column stands beside the heading of the others, where nothing ties it to them. That
    the rows go on says a line that numbers all columns, or cells that are merged over the same rows."""
    rows = [["Form", None, None, "What the law says", None], [None, "No", "Rule", "Law", "Fine"]]
    merges = ["D1:E1"]
    if numbered:
        rows.append([1, 2, 3, 4, 5])
    for n, rule in enumerate(RULES, 1):
        rows.append([f"NB {n}", f"{n}.01", rule, f"Article {n}7", n * 100])
        if not numbered:
            merges += [f"{column}{len(rows)}:{column}{len(rows) + 1}" for column in "ABCD"]
            rows.append([None, None, None, None, n * 200])
    (block,) = blocks(book(tmp_path / "a.xlsx", rows, merges))
    assert block[1] == "Form | No | Rule | What the law says Law | What the law says Fine"
    for n, rule in enumerate(RULES, 1):
        assert f"NB {n} | {n}.01 | {rule} | Article {n}7 | {n}00" in block
        assert numbered or f"NB {n} | {n}.01 | {rule} | Article {n}7 | {n * 2}00" in block


def test_a_list_right_beside_a_table_stays_apart(tmp_path):
    """One pair of merged cells side by side, or a line of other numbers, ties no rows together."""
    path = tmp_path / "a.xlsx"
    with writer.Workbook(path) as wb:
        page, bold = wb.add_worksheet("Yard"), wb.add_format({"bold": True})
        page.write_column(0, 0, ["Ferries", "Alder", "Birch", None, "Cedar", "Dogwood", "Elm"])
        page.write_row(1, 1, ["Gate", "State", "Tons"], bold)
        for r, row in enumerate(
            [[3, 7, 9], ["North", "open", 20], ["South", "shut", 30], ["West", "open", 40]], 2
        ):
            page.write_row(r, 1, row)
        page.merge_range("A3:A4", "Birch")
        page.merge_range("B3:B4", "North")
    (block,) = blocks(path)
    assert "Dogwood" in block and "West | open | 40" in block


YARDS = ["Alder", "Birch", "Cedar", "Dogwood", "Elm", "Fir"]


def below(names, labels=1):
    """The rows below so many names: words in the first columns, numbers in the others."""
    words = [[f"{yard} {n}" for n in range(labels)] for yard in YARDS]
    return [[*word, *(7 * r + 3 * c for c in range(names - labels))] for r, word in enumerate(words)]


@pytest.mark.parametrize(
    ("head", "merges", "title", "names", "header"),
    [
        # The sum of each group stands beside its name.
        (
            [
                [None, "Boats", None, 1250, "Ropes", None, 980],
                ["No", "Sign", "Set", "Price", "Sign", "Set", "Price"],
            ],
            ["B1:C1", "E1:F1"],
            "",
            "No | Boats Sign | Boats Set | 1250 Price | Ropes Sign | Ropes Set | 980 Price",
            [1, 2],
        ),
        # A field of a form tells about the whole table.
        (
            [["Year:", 26, "Boats", None, "Ropes", None], ["No", "Owner", "Sign", "Price", "Sign", "Price"]],
            ["C1:D1", "E1:F1"],
            " › Year: 26",
            "No | Owner | Boats Sign | Boats Price | Ropes Sign | Ropes Price",
            [1, 2],
        ),
        (
            [
                ["District", 14, "Boats", None, "Ropes", None],
                ["No", "Owner", "Sign", "Price", "Sign", "Price"],
            ],
            ["C1:D1", "E1:F1"],
            " › District: 14",
            "No | Owner | Boats Sign | Boats Price | Ropes Sign | Ropes Price",
            [1, 2],
        ),
        # Numbers name the groups.
        (
            [["Pier", 8, None, 9, None], [None, "Low", "High", "Low", "High"]],
            ["A1:A2", "B1:C1", "D1:E1"],
            "",
            "Pier | 8 Low | 8 High | 9 Low | 9 High",
            [1, 2],
        ),
        # The number of a table is a part of its title.
        (
            [["Imports", 1, None, None, None], ["Hour", "Dawn", "Noon", "Dusk", "Night"]],
            ["B1:E1"],
            " › Imports: 1",
            "Hour | Dawn | Noon | Dusk | Night",
            [2],
        ),
        # Numbers of columns, or of events, stand between the groups and the names.
        (
            [
                ["Boats", None, None, "Cargo", None, None],
                [1, 2, 3, 4, 5, 6],
                ["No", "Name", "Kind", "Load", "Crew", "Built"],
            ],
            ["A1:C1", "D1:F1"],
            "",
            "Boats 1 No | Boats 2 Name | Boats 3 Kind | Cargo 4 Load | Cargo 5 Crew | Cargo 6 Built",
            [1, 2, 3],
        ),
        (
            [
                ["Race", None, 1, 2, 3],
                [None, None, "50 m", "100 m", "200 m"],
                ["Swimmer", "Age", "Time", "Time", "Time"],
            ],
            ["A1:B2"],
            "",
            "Race Swimmer | Race Age | 1 50 m Time | 2 100 m Time | 3 200 m Time",
            [1, 2, 3],
        ),
        # An empty row stands between the groups and the names.
        (
            [
                [None, None, "First half", None, "Second half", None],
                [],
                ["No", "Name", "Low", "Mid", "High", "Top"],
            ],
            ["C1:D1", "E1:F1"],
            "",
            "No | Name | First half Low | First half Mid | Second half High | Second half Top",
            [1, 3],
        ),
    ],
)
def test_groups_keep_their_names_beside_numbers(tmp_path, head, merges, title, names, header):
    rows = head + below(len(head[-1]), labels=1 + ("Owner" in head[-1]))
    path = book(tmp_path / "a.xlsx", rows, merges, heads=len(head))
    (block,) = blocks(path)
    first = len(head) + 1
    assert block[:2] == [f"Yard!A{first}:{chr(64 + len(head[-1]))}{len(rows)}{title}", names]
    assert block[2] == " | ".join(str(cell) for cell in rows[len(head)])
    assert len(block) == 2 + len(YARDS)
    (table,) = doctwill.load(path).tables
    assert table["header_rows"] == header
    assert " | ".join(name.replace(" / ", " ") for name in table["headers"]) == names


@pytest.mark.parametrize(
    ("head", "merges"),
    [
        # Two merged amounts above other values, which are no names of theirs.
        (
            [["Piles driven", 4, None, None, 6, None, None], ["State", *["open", "shut", "wet"] * 2]],
            ["B1:D1", "E1:G1"],
        ),
        # Two texts over the whole width in front of a table.
        (
            [["Harbour office", None, None, "Report of the year", None, None], [], ["No", "Name", *"LMHT"]],
            ["A1:C1", "D1:F1"],
        ),
    ],
)
def test_other_merged_cells_above_a_table_are_no_part_of_its_names(tmp_path, head, merges):
    rows = head + below(len(head[-1]))
    path = book(tmp_path / "a.xlsx", rows, merges, heads=0)
    text = "\n".join("\n".join(block) for block in blocks(path))
    assert "4 open" not in text and "Harbour office No" not in text
    names = [name for table in doctwill.load(path).tables for name in table["headers"]]
    assert not any(name.startswith(("4 / ", "Harbour office / ")) for name in names)


def test_a_label_keeps_a_row_of_a_form_with_merged_names(tmp_path):
    """Names above a number open a table of their own, but not beside a label that reaches down to them."""
    rows = [
        ["Group", "Choice", "Answers", "Place", None, "Now"],
        ["Font", "Type", "Arial, Courier"],
        [None, "Style", "Bold, Italic"],
        [None, "Underline", "Single, Double"],
        [None, "Colour", "any", "Column", None, "M"],
        [None, "Effects", "none", "Row", None, 22],
        [None, "Weight", "any", "First", None, "Cell A"],
        [None, "Slant", "any", "Last", None, "Cell B"],
    ]
    merges = ["A2:A8", *(f"D{row}:E{row}" for row in (1, 5, 6, 7, 8))]
    ((_, _, *lines),) = blocks(book(tmp_path / "a.xlsx", rows, merges, heads=5))
    assert len(lines) == 7 and all("Font" in line for line in lines)


def test_notes_beside_a_table_stay_in_their_rows(tmp_path):
    """Right behind the last name a column can hold notes to the rows without a name of its own, or with one
    in another look."""
    words = ["salary", "pension", "loan", "taxes paid", "other costs"]

    def lines(rows, last=4):
        path = tmp_path / "a.xlsx"
        with writer.Workbook(path) as wb:
            page = wb.add_worksheet("Yard")
            bold = wb.add_format({"bold": True})
            for r, row in enumerate(rows):
                for c, value in enumerate(row):
                    if value is not None:
                        page.write(r, c, value, bold if row[0] == "Goods" and c < last else None)
        return [line for _, *lines in blocks(path) for line in lines]

    names = ["Goods", "Unit", "Price", "Amount"]
    plain = [[f"Goods {n}", "box", n + 20, n + 100] for n in range(9)]
    first = "Goods 0 | box | 20 | 100 | salary"
    rows = [names, *(row + [words[n % 5]] for n, row in enumerate(plain))]
    assert lines(rows)[:2] == ["Goods | Unit | Price | Amount", first]
    # Every second row has one.
    assert lines([names, *(row + [words[n % 5]] * (n % 2 == 0) for n, row in enumerate(plain))])[1] == first
    # A check number behind one of them changes nothing.
    assert lines([names, rows[1] + [7], *rows[2:]])[1:3] == [f"{first} | 7", " | ".join(map(str, rows[2]))]
    # The names go on in another look, over two columns.
    more = [row + [f"Buyer {n}"] for n, row in enumerate(rows[1:])]
    assert lines([[*names, "For", "Buyer"], *more])[:2] == [
        f"{' | '.join(names)} | For | Buyer",
        f"{first} | Buyer 0",
    ]
    # A list with its own heading above that line stands beside the table, and so do two columns without names.
    apart = "Goods 0 | box | 20 | 100"
    assert apart in lines([["Yard 1", None, None, None, "Paid in May"], *rows])
    assert apart in lines([names, *more])


def test_words_below_merged_headings_are_names(tmp_path):
    rows = [
        ["Crew", None, "Days off", None, None, None],
        ["Name", "Yard", "From", "To", "Reason", "Signed"],
    ]
    for i, name in enumerate(["Ada", "Ben", "Cleo", "Dan", "Eva", "Finn"]):
        rows.append([name, "Quay", ["May", "June"][i % 2], "July", ["trip", "rest"][i % 2], "yes"])
    path = book(tmp_path / "a.xlsx", rows, ["A1:B1", "C1:F1"], heads=0)
    found = blocks(path, 96)
    names = "Crew Name | Crew Yard | Days off From | Days off To | Days off Reason | Days off Signed"
    assert len(found) > 1 and all(block[1] == names for block in found)
    # The corner above the labels can be empty, and so can cells of the last rows.
    rows = [[None, "Monday", None, "Tuesday", None], ["Hour", "Room", "Teacher", "Room", "Teacher"]]
    rows += [[f"Lesson {i}", *["Lab", "Ms Rossi", "Hall", "Mr Osei"][: 4 - i % 3]] for i in range(9)]
    found = blocks(book(tmp_path / "b.xlsx", rows, ["B1:C1", "D1:E1"], heads=0), 96)
    names = "Hour | Monday Room | Monday Teacher | Tuesday Room | Tuesday Teacher"
    assert len(found) > 1 and all(block[1] == names for block in found)


def test_a_heading_in_each_of_its_cells_names_the_columns(tmp_path):
    """Where a workbook has no merged cells, a heading can stand in each cell that it is about."""
    rows = [["Quay", "Open", "Price an hour", "Price an hour ", "Price a day"]]
    rows += [[None, None, "Mon - Fri", "Sat - Sun"]]
    rows += [[f"Quay {n}", "9 to 5", f"{n} crowns", f"{n + 1} crowns", f"{n + 5} crowns"] for n in range(20)]
    found = blocks(book(tmp_path / "a.xlsx", rows, heads=0), 96)
    names = "Quay | Open | Price an hour | Price an hour | Price a day"
    assert len(found) > 1 and all(block[1] == names for block in found)
    assert found[0][2] == " | | Mon - Fri | Sat - Sun"
    # The first row of a list says a word twice as well, and one word in every cell is no name.
    rows = [[f"Quay {n}", "open", "open" if n % 2 == 0 else "shut", f"Berth {n}"] for n in range(9)]
    ((_, *lines),) = blocks(book(tmp_path / "b.xlsx", rows, heads=0))
    assert len(lines) == 9
    rows = [["Tool off"] * 4, *([None, f"T{n}", f"G{n}"] for n in range(5))]
    ((_, *lines),) = blocks(book(tmp_path / "c.xlsx", rows, heads=0))
    assert not any(":" in line for line in lines)


def test_amounts_that_are_stored_as_texts_are_no_names(tmp_path):
    """A program that writes its report into a workbook often stores all of it as texts. Merged cells tie its
    first sums to the names above them."""
    rows = [["Code and name", None, "Paid in 2024", None, "Plan 2025", None, "Share"]]
    rows += [["1", None, "2", None, "3", None, "3/2"]]
    for code, name in [("6", "Income"), ("61", "Taxes"), ("611", "Tax on boats"), ("612", "Tax on yards")]:
        n = len(rows)
        rows.append([code, name, f"1.{n}57.507,79", None, f"2.{n}22.390,39", None, f"10{n},76%"])
    rows += [
        [f"62{n}", f"Fee {n}", f"3{n}.458,80", None, f"3{n}.732,06", None, f"9{n},83%"] for n in range(6)
    ]
    merges = ["A1:B1", "A2:B2", *(f"{a}{r}:{b}{r}" for r in range(1, len(rows) + 1) for a, b in ("CD", "EF"))]
    ((_, names, *lines),) = blocks(book(tmp_path / "a.xlsx", rows, merges, heads=5))
    assert "Paid in 2024" in names and not any(word in names for word in ("Income", "507,79", "61"))
    assert any(line.startswith("6 | Income | 1.257.507,79") for line in lines)
    assert any(line.startswith("611 | Tax on boats | 1.457.507,79") for line in lines)
    # A share above all columns and a dash in place of a unit belong to the names.
    rows = [
        ["Blend", None, None, None],
        ["0,5 %", None, None, None],
        ["Food", "Share", "Rate", "Price"],
        ["", "kg", "-", "-"],
    ]
    rows += [[f"Food {n}", n + 0.5, n + 0.25, n + 0.75] for n in range(6)]
    ((_, names, *lines),) = blocks(book(tmp_path / "b.xlsx", rows, ["A1:D1", "A2:D2", "A3:A4"], heads=4))
    assert "Share kg" in names and "Price -" in names and lines[0].startswith("Food 0 | 0.5")
    # Numbers that go up one by one count the columns.
    rows = [["Yard", "Tons in month", None, None, None], [None, "202411", "202412", "202501", "202502"]]
    rows += [[f"Yard {n}", *(n + k + 0.5 for k in range(4))] for n in range(6)]
    ((_, names, *lines),) = blocks(book(tmp_path / "c.xlsx", rows, ["A1:A2", "B1:E1"]))
    assert "Tons in month 202412" in names and lines[0].startswith("Yard 0 | 0.5")


def test_people_below_merged_headings_are_no_names(tmp_path):
    # Two lists side by side: what stands below their headings is of the same kind as the rest.
    towns = [["Ada", "Oslo", "Eva", "Rome"], ["Ben", "Rome", "Finn", "Oslo"], ["Cleo", "Oslo", "Gus", "Rome"]]
    rows = [["Team A", None, "Team B", None], *towns, ["Dan", "Bergen", "Ida", "Turin"]]
    ((_, *lines),) = blocks(book(tmp_path / "a.xlsx", rows, ["A1:B1", "C1:D1"], heads=0))
    assert "Ada | Oslo | Eva | Rome" in lines


def test_long_questions_above_answers_are_names(tmp_path):
    names = [
        "Which office did you visit in the last twelve months, and on which day of the week was that?",
        "How did you like the service of our staff?",
        "Any other remarks",
    ]
    answers = [
        ["The one at the quay", "So so", "Open longer"],
        ["Hill", "Very much", None],
        [None, "Not at all", "More seats"],
    ]
    rows = [names, *([text and f"{text} ({i})" for text in answers[i % 3]] for i in range(12))]
    found = blocks(book(tmp_path / "a.xlsx", rows, heads=0), 128)
    assert len(found) > 1 and all(block[1] == " | ".join(names) for block in found)
    # In a list of questions the first one names nothing.
    rows = [
        [*names[:2], f"Remark {i}"] if i % 4 == 0 else [f"Who has {i}?", f"Why {i}?", "me"] for i in range(9)
    ]
    ((_, *lines),) = blocks(book(tmp_path / "b.xlsx", rows, heads=0))
    assert len(lines) == 9


def test_a_name_that_comes_again_behind_each_group_belongs_to_it(tmp_path):
    groups = ["Yard", "Year 2023", None, None, "Year 2024", None, None, None]
    names = [None, "Boats", "Ropes", "Total", "Boats", "Ropes", "Total", "Price"]
    path = book(tmp_path / "a.xlsx", [groups, names, *below(8)], ["A1:A2", "B1:C1", "E1:F1"])
    (block,) = blocks(path)
    years = [[f"Year {year} {name}" for name in ("Boats", "Ropes", "Total")] for year in (2023, 2024)]
    assert block[1] == " | ".join(["Yard", *years[0], *years[1], "Price"])
    # Behind groups that divide in other ways it is a name of its own.
    names = [None, "Low", "High", "Total", "Boats", "Ropes", "Total", "Price"]
    path = book(tmp_path / "b.xlsx", [groups, names, *below(8)], ["A1:A2", "B1:C1", "E1:F1"])
    ((_, names, *_),) = blocks(path)
    assert names.split(" | ")[3:] == ["Total", *years[1][:2], "Total", "Price"]
    # One cell has one name, also where it reaches further than the group.
    groups, names = (
        ["Yard", "Boats", None, None, "Ropes", None],
        [None, "Sign", "Price", None, "Length", "Price"],
    )
    path = book(tmp_path / "c.xlsx", [groups, names, *below(6)], ["A1:A2", "B1:C1", "C2:D2", "E1:F1"])
    ((_, names, *_),) = blocks(path)
    assert names == "Yard | Boats Sign | Boats Price | Boats Price | Ropes Length | Ropes Price"


@pytest.mark.parametrize("frozen", [0, 1])
def test_a_label_over_rows_without_values_makes_no_names_of_them(tmp_path, frozen):
    rows = [["Goals 1 and 2", "Metric", "Overall", "Small yards", "New yards"]]
    rows += [[None, metric, None, None, None] for metric in ("Bidders", "Winners", "Visitors")]
    rows += [["Goal 3", "Spend", 900, 300, 80], ["Goal 3", "Loans", 70, 40, 20]]
    (block,) = blocks(book(tmp_path / "a.xlsx", rows, ["A1:A4"], heads=1, frozen=frozen))
    assert block[1] == "Goals 1 and 2 | Metric | Overall | Small yards | New yards"
    assert [line.split(" | ")[1] for line in block[2:5]] == ["Bidders", "Winners", "Visitors"]
    # One name over three lines, beside others that are merged down as far.
    rows = [["Yard", "Loss at a", "Price"], [None, "distance of", None], [None, "10 km", None]]
    path = book(tmp_path / "b.xlsx", rows + below(3), ["A1:A3", "C1:C3"], heads=3, frozen=3 * frozen)
    ((_, names, *_),) = blocks(path)
    assert names == "Yard | Loss at a distance of 10 km | Price"


GOODS = ["Code", "Goods", "Brand", "Lot", "Count", "Price"]


@pytest.mark.parametrize(
    ("above", "merges", "names"),
    [
        (
            ["Address: 4 Quay Road", None, None, "The paper mill", None, None],
            ["A1:C1", "D1:F1"],
            [
                *(f"Address: 4 Quay Road {name}" for name in GOODS[:3]),
                *(f"The paper mill {name}" for name in GOODS[3:]),
            ],
        ),
        # One name alone
        ([*[None] * 4, "Seen in May", None], [], [*GOODS[:4], "Seen in May Count", "Price"]),
        (
            [*[None] * 3, "Kept in: tons", None, None],
            ["D1:F1"],
            [*GOODS[:3], *(f"Kept in: tons {name}" for name in GOODS[3:])],
        ),
    ],
)
def test_a_text_over_some_of_the_columns_stands_at_each_of_their_names(tmp_path, above, merges, names):
    """Each passage of a long table says it, for it tells about these columns alone."""
    rows = [[f"C{n}", f"rope {n}", f"brand {n}", n, n * 3, n * 7] for n in range(60)]
    path = book(tmp_path / "a.xlsx", [above, GOODS, *rows], merges, heads=2, frozen=2)
    found = blocks(path, 300)
    assert len(found) > 1
    assert {line for _, line, *_ in found} == {" | ".join(names)}


@pytest.mark.parametrize("bold", [0, 4])
@pytest.mark.parametrize("wide", [False, True])
def test_a_form_of_merged_cells_above_names_in_two_lines_does_not_join_them(tmp_path, bold, wide):
    """Its cells end where no name does. A name can cover two columns itself, on both sides of such an end."""
    form = [["Harbour", None, "Aldermouth", *[None] * 3, "Inspector", None, "Ada Lund", None]]
    form += [["Carrier", None, "The paper mill", *[None] * 3, "Office", None, "Dock Street 4", None]]
    names = ["No.", "Loads of the day", None, None, "Results", None, None, None, "Remark", "Kind"]
    parts = [None, "Berth", None if wide else "Day", "Tons", "Strength", "Needed", "Found", "Seen by"]
    merges = [f"{left}{row}:{right}{row}" for row in (1, 2) for left, right in ("AB", "CF", "GH", "IJ")]
    merges += ["A3:A4", "B3:D3", "E3:H3", "I3:I4", "J3:J4"]
    merges += [f"B{row}:C{row}" for row in range(4, 12) if wide]
    rows = [[n, f"Berth {n}", f"{n} May", 30 + n, 21, 20 + n, 25, "Bo", "dry", "Sand"] for n in range(1, 8)]
    found = blocks(book(tmp_path / "a.xlsx", [*form, names, parts, *rows], merges, heads=bold))
    loads = [f"Loads of the day {name}" for name in parts[1:4] if name]
    line = " | ".join(["No.", *loads, *(f"Results {name}" for name in parts[4:]), "Remark", "Kind"])
    (block,) = (block for block in found if line in block)
    assert sum(row.endswith("| 25 | Bo | dry | Sand") for row in block) == 7
    texts = "\n".join(line for block in found for line in block)
    assert all(texts.count(text) == 1 for text in ("Aldermouth", "Ada Lund", "The paper mill", "Dock Street"))


def test_a_line_that_tells_equal_names_apart_stays_above_them(tmp_path):
    """The numbers in this line make it look like one of a form."""
    above = [None, 1250, "Sum", None, "Boats", None, None, "Ropes", None, None]
    names = ["Yard", "Sign", "Sort", "Size", *["2022", "2023", "2024"] * 2]
    rows = [[f"Yard {n}", f"S{n}", f"T{n}", f"U{n}", *(n * 10 + c for c in range(6))] for n in range(1, 8)]
    path = book(tmp_path / "a.xlsx", [above, names, *rows], [], heads=2, frozen=2)
    ((_, line, *_),) = blocks(path)
    assert "Boats 2022" in line and "Ropes 2022" in line


def test_a_note_over_groups_of_columns_stays_above_them(tmp_path):
    note = ["Day", "Set against: Ulm", *[None] * 3, "Set against: Bonn", *[None] * 3]
    groups = [None, "Boats", None, "Ropes", None, "Nets", None, "Sails", None]
    names = [
        None,
        "Boats low",
        "Boats high",
        "Ropes low",
        "Ropes high",
        "Nets low",
        "Nets high",
        "Sails low",
        "Sails high",
    ]
    merges = ["A1:A3", "B1:E1", "F1:I1", "B2:C2", "D2:E2", "F2:G2", "H2:I2"]
    rows = [note, groups, names, *([f"May {n}", *(n * 10 + c for c in range(8))] for n in range(1, 6))]
    ((_, line, *_),) = blocks(book(tmp_path / "a.xlsx", rows, merges, heads=3, frozen=3))
    found = line.split(" | ")
    assert "Ulm" in found[1] and "Ulm" in found[4] and "Bonn" in found[5] and "Bonn" in found[8]


def test_the_titles_of_lists_beside_each_other_stay_with_their_names(tmp_path):
    rows = [["Kinds of yards", None, "Kinds of boats", None], ["Code", "Kind", "Code", "Kind"]]
    rows += [[f"Y{n}", f"yard {n}", f"B{n}", f"boat {n}"] for n in range(5)]
    path = book(tmp_path / "a.xlsx", rows, ["A1:B1", "C1:D1"], frozen=2)
    (block,) = blocks(path)
    names = ("Kinds of yards Code", "Kinds of yards Kind", "Kinds of boats Code", "Kinds of boats Kind")
    assert block[1] == " | ".join(names)


@pytest.mark.parametrize("titles", [0, 2])
@pytest.mark.parametrize("tall", [False, True])
def test_a_heading_with_a_colon_stays_with_the_years_below_it(tmp_path, titles, tall):
    """The usual form of a table of statistics. The table begins in column B, below two titles or none."""
    years = [2019, 2020, 2021, 2022, 2023, 2024]
    above = [[None, "Table 1. Income by region, 2019-2024"], [None, "(current prices)"]][:titles]
    names = [[None, "Region", "Measure: average monthly income"], [None, None, *years]]
    towns = ["North", "South", "West", "East", "Coast", "Hills"]
    rows = [[None, town, *(1000 + 37 * r + 11 * c for c in range(6))] for r, town in enumerate(towns)]
    at = titles + 2
    merges = [f"B{r}:H{r}" for r in range(2, at)] + [f"C{at}:H{at}"] + [f"B{at}:B{at + 1}"] * tall
    path = book(tmp_path / "a.xlsx", [[None], *above, *names, *rows], merges, heads=at + 1)
    ((_, line, first, *_),) = blocks(path)
    assert line == " | ".join(["Region", *(f"Measure: average monthly income {year}" for year in years)])
    assert first == "North | 1000 | 1011 | 1022 | 1033 | 1044 | 1055"


PLATE = [["Place on the plate", None, None, "First look", *[None] * 14, "Second look", *[None] * 14]]
PLATE += [["Row", "Column", "Field", *(f"{volt / 100:.2f} V" for volt in range(120, 90, -1))]]


@pytest.mark.parametrize("title", [False, True])
@pytest.mark.parametrize("size", [4096, 256])
def test_a_table_that_nobody_has_filled_in_says_the_groups_at_its_names(tmp_path, title, size):
    """With empty cells behind each group nobody could tell in a wide sheet where the next one begins."""
    rows, merges = PLATE, ["A1:C1", "D1:R1", "S1:AG1"]
    if title:
        rows, merges = [["Plates of June"], *rows], ["A2:C2", "D2:R2", "S2:AG2"]
    (item,) = doctwill.ingest(book(tmp_path / "a.xlsx", rows, merges, heads=len(rows)), chunk_size=size)
    texts = [text for p in item.chunks if p["kind"] == "row" for text in p["text"].split("\n\n")]
    places, names = zip(*(text.split("\n") for text in texts), strict=True)
    assert all(("Plates of June" in place) == title for place in places)
    groups = ["Place on the plate"] * 3 + ["First look"] * 15 + ["Second look"] * 15
    # A small passage has a part of the columns, and the first one again.
    said = dict.fromkeys(name for line in names for name in line.split(" | "))
    assert list(said) == [f"{group} {name}" for group, name in zip(groups, PLATE[1], strict=True)]
    assert (len(texts) > 1) == (size < 512)
    evidence = [e for p in item.chunks if p["kind"] == "row" for e in p["evidence"] if "role" not in e]
    ranges = [e["range"] for e in evidence]
    assert all(e["header_rows"] == [1 + title, 2 + title] for e in evidence)
    assert ranges == [place.partition(" ")[0].rpartition("!")[2] for place in places]
    assert ranges[0].startswith(f"A{1 + title}:")


@pytest.mark.parametrize(
    ("rows", "merges"),
    [
        # A title above the fields of a filter
        (
            [
                [None, "Loads by the time they took", None, None, None],
                ["Berth", None, "From", "To", "Clear it"],
            ],
            ["B1:E1"],
        ),
        # The labels of a form
        (
            [
                ["Sender (name and address)", None, "Receiver (name and address)", None],
                ["Name:", "Phone:"] * 2,
            ],
            ["A1:B1", "C1:D1"],
        ),
        # Fields with their values above the names
        (
            [
                [None, None, None, "Kind of bill", None, None, "Due on"],
                [None, None, None, "Credit", None, None, "22 Dec"],
                ["Goods", "Count", "Unit", "Price", "Sum", "Discount", "To pay"],
            ],
            ["D1:F1", "D2:F2"],
        ),
    ],
)
def test_a_form_that_nobody_has_filled_in_keeps_its_lines(tmp_path, rows, merges):
    """What stands above does not belong to what stands below."""
    found = blocks(book(tmp_path / "a.xlsx", rows, merges, heads=0))
    lines = [line for block in found for line in block]
    texts = [text for row in rows[:-1] for text in row if text]
    assert not any(f"{text} {name}" in line for line in lines for text in texts for name in rows[-1] if name)


@pytest.mark.parametrize("frozen", [0, 2])
@pytest.mark.parametrize("colon", [":", "："])
def test_form_fields_are_not_merged_into_the_names_of_frozen_columns(tmp_path, frozen, colon):
    names = ["Code", "Stock", "Price", "Count", "Total"]
    top = [f"Site{colon} East", None, f"Amount{colon}", None, 9430]
    rows = [top, names, ["CB", "Cable", 10, 5, 50], ["KT", "Kit", 15, 4, 60]]
    path = book(tmp_path / "stock.xlsx", rows, ["A1:B1", "C1:D1"], frozen=frozen)
    assert doctwill.load(path).tables[0]["headers"] == names
    text = "\n".join(line for block in blocks(path) for line in block)
    assert "\nCode | Stock | Price | Count | Total\nCB | Cable | 10 | 5 | 50" in text
    for field in [top[0], top[2], "9430"]:
        assert text.count(field) == 1 and text.index(field) < text.index("Code")


def test_repeated_names_still_keep_the_groups_that_distinguish_them(tmp_path):
    rows = [
        ["Site: North", None, "Site: South", None],
        ["Amount", "Count", "Amount", "Count"],
        [4, 8, 2, 6],
        [17, 19, 21, 28],
    ]
    path = book(tmp_path / "groups.xlsx", rows, ["A1:B1", "C1:D1"], frozen=2)
    text = "\n".join(line for block in blocks(path) for line in block)
    assert "Site: North Amount | Site: North Count | Site: South Amount | Site: South Count" in text


def test_an_unfilled_field_cannot_take_another_label_as_its_value(tmp_path):
    rows = [
        ["Department:", None, "Unit:", None, 17],
        ["Code", "Stock", "Price", "Count", "Total"],
        ["CB", "Cable", 10, 5, 50],
        ["KT", "Kit", 15, 4, 60],
    ]
    path = book(tmp_path / "stock.xlsx", rows, ["A1:B1", "C1:D1"], frozen=2)
    text = "\n".join(line for block in blocks(path) for line in block)
    assert "Department:" in text and "Unit:" in text and "17" in text
    assert "Department: Unit:" not in text
    assert "Code | Stock | Price | Count | Total" in text


GROUP = "Maximum rated load of a suspended cable in metric tonnes"


def cable_table(tmp_path, *, groups=(GROUP,), columns=26, empty=False, text=False):
    labels = ["Material"]
    names = [None]
    spans = ["A1:A2"]
    for i, group in enumerate(groups):
        start = 1 + i * columns
        labels += [group] + [None] * (columns - 1)
        names += [f"{k + 10} m" for k in range(columns)]
        spans.append(writer.utility.xl_range(0, start, 0, start + columns - 1))
    rows = [labels, names]
    for i in range(10):
        values = [1000 * (i + 1) + n for n in range(len(names) - 1)]
        if text:
            values = [f"Reading {v}" for v in values]
        if empty:
            values[:i] = [None] * i
        rows.append([f"Wire {i}", *values])
    return book(tmp_path / "rating.xlsx", rows, spans, frozen=2)


@pytest.mark.parametrize("empty", [True, False])
def test_only_the_shared_part_of_a_name_is_shortened_in_a_wide_row(tmp_path, empty):
    path = cable_table(tmp_path, empty=empty)
    (item,) = doctwill.ingest(path)
    rows = [c for c in item.chunks if c["kind"] == "row"]
    lines = [line for c in rows for line in c["text"].splitlines() if line.startswith("Material: Wire ")]
    assert len(lines) == 10
    for i, line in enumerate(lines):
        assert line.count(GROUP) == 1
        start = i if empty else 0
        for k in range(start, 26):
            assert f"{10 + k} m: {1000 * (i + 1) + k}" in line
        assert f"{GROUP} {start + 10} m: " in line
    # The original, complete column name stays on each cited value.
    cells = [cell for c in rows for cell in c["data"]["cells"]]
    fields = [cell["field"] for cell in cells if cell.get("cell", "").startswith("AA") and "field" in cell]
    assert fields == [f"{GROUP} 35 m"] * 10


def test_similar_group_names_keep_the_distinction_before_every_value(tmp_path):
    groups = (GROUP + " dry", GROUP + " wet")
    path = cable_table(tmp_path, groups=groups, columns=13)
    lines = [line for section in blocks(path) for line in section if line.startswith("Material: Wire ")]
    assert lines
    for n, line in enumerate(lines):
        for j, group in enumerate(groups):
            assert f"{group} 18 m: {1000 * (n + 1) + 13 * j + 8}" in line


@pytest.mark.parametrize("size", [384, 4096])
def test_a_search_excerpt_starting_inside_a_group_keeps_the_whole_heading(tmp_path, size):
    path = cable_table(tmp_path, columns=60, text=True)
    (item,) = doctwill.ingest(path, chunk_size=size)
    units = [u for c in item.chunks if c["kind"] == "row" for u in c.units if "Reading " in u["excerpt"]]
    assert len(units) > 10
    assert all(GROUP in u["excerpt"] for u in units)


def test_a_separate_multilevel_header_supplies_all_names_below_the_section_title(tmp_path):
    rows = [
        ["Site", "Volume", None, "Cost", None],
        [None, "Plan", "Actual", "Plan", "Actual"],
        [],
        ["Northern region"],
        [],
        ["South", 55, 67, 70, 80],
        ["East", 53, 74, 40, 66],
    ]
    path = book(tmp_path / "plans.xlsx", rows, ["A1:A2", "B1:C1", "D1:E1"], frozen=2)
    first, _, last = doctwill.load(path).tables
    assert last["header_table"] == 0 and last["headers"] == first["headers"]
    (item,) = doctwill.ingest(path)
    (data,) = [p for p in item.chunks if "South" in p["text"]]
    assert (
        "Site | Volume Plan | Volume Actual | Cost Plan | Cost Actual\nSouth | 55 | 67 | 70 | 80"
        in data["text"]
    )
    (target,) = [e for e in data["evidence"] if e.get("table") == "A6:E7"]
    assert target["header_rows"] == [1, 2]
    fields = {cell["cell"]: cell.get("field") for cell in data["data"]["cells"]}
    assert fields["C6"] == "Volume Actual" and fields["E6"] == "Cost Actual"
