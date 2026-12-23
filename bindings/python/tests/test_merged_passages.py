"""What a merged cell holds is said of each row and column that it covers, in every passage that shows one of them."""

import re

import doctwill
import pytest
from test_heading_cells import document


def passages(path, size=4096):
    (item,) = doctwill.ingest(path, chunk_size=size)
    return [packet for packet in item.chunks if packet["kind"] == "table"]


def shown(text):
    """The names of the columns in a passage, and the rows below them."""
    lines = text.split("\n")
    rule = next(i for i, line in enumerate(lines) if re.fullmatch(r"\|( --- \|)+", line))
    return lines[rule - 1], lines[rule + 1 :]


def html(path, *lines):
    """A table of cells between bars. `!Item` is a name, `3*Net` covers three columns and `2^Pump` two rows."""
    out = []
    for line in lines:
        cells = [re.fullmatch(r"\s*(!?)(?:(\d+)\*)?(?:(\d+)\^)?(.*?)\s*", cell) for cell in line.split("|")]
        cells = [
            f'<t{"dh"[bool(name)]} colspan="{across or 1}" rowspan="{down or 1}">{text}</t{"dh"[bool(name)]}>'
            for name, across, down, text in (cell.groups() for cell in cells)
        ]
        out.append(f"<tr>{''.join(cells)}</tr>")
    path.write_text(f"<p>Stocks</p><table>{''.join(out)}</table>")
    return path


def test_a_value_over_several_columns_stands_in_each_of_them(tmp_path):
    path = html(
        tmp_path / "a.html",
        "!Item | !Width | !Height | !Weight",
        "Slab | 2*0.5 | 0.3",
        "4*Yards of the north",
        "Pipe | 0.1 | 2*see the list",
        "Rod | 3*sold out",
        "2*Nails and screws | 7 | 1.5",
    )
    (packet,) = passages(path)
    assert shown(packet["text"]) == (
        "| Item | Width | Height | Weight |",
        [
            "| Slab | 0.5 | ←0.5 | 0.3 |",
            "| Yards of the north |",
            "| Pipe | 0.1 | see the list | see the list |",
            "| Rod | sold out | sold out | sold out |",
            "| Nails and screws | Nails and screws | 7 | 1.5 |",
        ],
    )


def test_a_merged_value_on_a_slide_leaves_the_cells_behind_it_in_place(tmp_path):
    pptx = pytest.importorskip("pptx")
    show = pptx.Presentation()
    slide = show.slides.add_slide(show.slide_layouts[6])
    lines = [["Item", "Width", "Height", "Weight"], ["Slab", "0.5", "", "0.3"], ["Rod", "sold out", "", ""]]
    table = slide.shapes.add_table(len(lines), 4, 0, 0, 5_000_000, 1_000_000).table
    for r, line in enumerate(lines):
        for c, text in enumerate(line):
            table.cell(r, c).text = text
    table.cell(1, 1).merge(table.cell(1, 2))
    table.cell(2, 1).merge(table.cell(2, 3))
    show.save(tmp_path / "a.pptx")
    (packet,) = passages(tmp_path / "a.pptx")
    assert shown(packet["text"])[1] == [
        "| Slab | 0.5 | ←0.5 | 0.3 |",
        "| Rod | sold out | sold out | sold out |",
    ]


@pytest.mark.parametrize("size", [4096, 90])
def test_columns_in_which_nothing_begins_take_no_room(tmp_path, size):
    """Programs draw tables on a grid that is finer than what a reader sees."""
    path = html(
        tmp_path / "a.html",
        "!2*Item | !3*Width | !2*Weight",
        "2*Slab | 3*0.5 | 2*0.3",
        "7*Yards of the north",
        "2*Rod | 5*sold out",
        *(f"2*Pipe {n} | 3*{n}.5 | 2*{n}.7" for n in range(30)),
    )
    packets = passages(path, size)
    assert (len(packets) > 1) == (size < 100)
    names, lines = zip(*(shown(packet["text"]) for packet in packets), strict=True)
    assert set(names) == {"| Item | Width | Weight |"}
    lines = [line for part in lines for line in part]
    assert lines[:3] == ["| Slab | 0.5 | 0.3 |", "| Yards of the north |", "| Rod | sold out | sold out |"]
    assert {f"| Pipe {n} | {n}.5 | {n}.7 |" for n in range(30)} < set(lines)


def test_a_column_in_which_nothing_ends_takes_no_room(tmp_path):
    # Every date that begins in the second column reaches into the third, which has the name of both.
    rows = [f"May {n} | 2*June {n} | {n}00" for n in range(1, 4)]
    path = html(tmp_path / "a.html", "!Start | ! | !End | !Members", *rows, "3*Sum | 600")
    (packet,) = passages(path)
    assert shown(packet["text"]) == (
        "| Start | End | Members |",
        [
            "| May 1 | June 1 | 100 |",
            "| May 2 | June 2 | 200 |",
            "| May 3 | June 3 | 300 |",
            "| Sum | Sum | 600 |",
        ],
    )
    # Beside a first column without any text, a title is still as wide as the table.
    rods = [f" | Rod {n} | {n}5 | {n}3" for n in range(3)]
    path = html(tmp_path / "d.html", " | !Item | !Tons | !Price", *rods, " | 3*Of the north", *rods)
    (packet,) = passages(path)
    names, lines = shown(packet["text"])
    assert (names, lines[2:4]) == ("| Item | Tons | Price |", ["| Rod 2 | 25 | 23 |", "| Of the north |"])
    # The names of both levels stand above such a column, also where the upper one begins further left.
    stock = [f"3*{n} rods | {n}.50" for n in range(1, 4)]
    path = html(tmp_path / "b.html", "!3*Stock | !Price", "! | !2*Count | !in euro", *stock)
    (packet,) = passages(path)
    assert shown(packet["text"])[0] == "| Stock / Count | Price / in euro |"
    # One text that ends there gives the column a place of its own.
    path = html(tmp_path / "c.html", "!Start | ! | !End | !Members", *rows, "July 1 | late | May 7 | 800")
    (packet,) = passages(path)
    lines = shown(packet["text"])[1]
    assert lines[::3] == ["| May 1 | June 1 | June 1 | 100 |", "| July 1 | late | May 7 | 800 |"]


def test_a_column_without_a_text_gives_its_name_to_no_other(tmp_path):
    """The names of the second part stand in the first one. In the second part, one column is empty."""
    path = tmp_path / "a.ods"
    rows = [["Subject", "Talks", "Work", "Work at home", "Hours"], ["Law"], ["Courts", 1, 2, 3, 6]]
    rows += [["Police", 2, 2, 4, 8], [], [], ["Arts"], ["Music", 5, 4, None, 9], ["Dance", 6, 4, None, 10]]
    rows = [row + [None] * (5 - len(row)) for row in rows]
    path.write_bytes(document("ods", rows, [(2, 1, 1, 5), (7, 1, 1, 5)]))
    # Both parts share a passage, with an empty line between them.
    (packet,) = passages(path)
    assert shown(packet["text"].rsplit("\n\n", 1)[1]) == (
        "| Subject | Talks | Work | Hours |",
        ["| Arts |", "| Music | 5 | 4 | 9 |", "| Dance | 6 | 4 | 10 |"],
    )


@pytest.mark.parametrize(
    "first, line",
    [
        ("3*Name of the yard: | ", "| Name of the yard: | ← | ← |"),
        (" | | Stock of the yards | ", "Stock of the yards"),
        ("4*Stock of the yards", "Stock of the yards"),
        ("Stock of the yards | | | ", "Stock of the yards"),
    ],
)
def test_a_text_alone_above_the_names_says_which_columns_it_is_about(tmp_path, first, line):
    """One as wide as the table or in a single cell is a title."""
    days = ["Monday | 10 | 20 | 30", "Tuesday | 11 | 21 | 31", "Friday | 13 | 2*closed"]
    path = html(tmp_path / "a.html", first, "!Day | !Morning | !Noon | !Night", *days)
    (packet,) = passages(path)
    names = "| Day | Morning | Noon | Night |"
    assert packet["text"].split("\n")[:3] == ["Stocks", line, names]
    assert not any(sign in unit["text"] for unit in packet.units for sign in "←↑")


def test_a_label_that_begins_further_right_stays_there(tmp_path):
    rows = [
        "2*Money in the bank | 90",
        " | In euro | 60",
        " | In dollars | 30",
        "2*Goods | 40",
        " | Rods | 40",
    ]
    path = html(tmp_path / "a.html", "!2*Item | !2025", *rows)
    (packet,) = passages(path)
    assert shown(packet["text"])[1] == [
        "| Money in the bank | ← | 90 |",
        "|  | In euro | 60 |",
        "|  | In dollars | 30 |",
        "| Goods | ← | 40 |",
        "|  | Rods | 40 |",
    ]


def test_a_value_as_wide_as_its_name_stands_once(tmp_path):
    """Two rows of a timetable have other borders, so that a name and the values below it cover two columns each. Only a
    column with a name of its own says a value again."""
    rows = ["2*North | 2*8:05 | 2*9:05", "2*Mill | 2*8:20 | 2*9:20", "Runs on | 3*weekdays | 2*Saturday"]
    rows += ["Fare | 5*3 crowns"]
    (packet,) = passages(html(tmp_path / "a.html", "!2*Quay | !2*Boat 1 | !2*Boat 2", *rows))
    assert shown(packet["text"]) == (
        "| Quay | Quay | Boat 1 | Boat 2 |",
        [
            "| North | ← | 8:05 | 9:05 |",
            "| Mill | ← | 8:20 | 9:20 |",
            "| Runs on | weekdays | weekdays | Saturday |",
            "| Fare | 3 crowns | 3 crowns | 3 crowns |",
        ],
    )


def test_a_form_on_a_fine_grid_says_each_text_once(tmp_path):
    """Where the merged cells of a table would take more room than its own text, its columns only lay out the page."""
    ruler = " | ".join(f"{n}" for n in range(24))
    fields = [f"6*Name of the holder {n} | 18*Harbour office of the northern coast {n}" for n in range(9)]
    (packet,) = passages(html(tmp_path / "a.html", *fields, ruler))
    assert all(packet["text"].count(f"northern coast {n}") == 1 for n in range(9))
    assert f"| {ruler} |" in packet["text"]


def test_a_value_of_a_form_stands_once(tmp_path):
    """No names stand above the columns of a programme or a form, so that a text beside itself says nothing more. A sign
    says how far it reaches, and a unit has it once."""
    programme = [
        "09:00 | 2*Welcome by the harbour master",
        "10:00 | Ropes, room 1 | Engines, room 2",
        "11:00 | 2*Break",
        "11:30 | Weather, room 1 | Law, room 2",
    ]
    (packet,) = passages(html(tmp_path / "a.html", *programme))
    assert packet["text"].split("\n")[-4:] == [
        "| 09:00 | Welcome by the harbour master | ← |",
        "| 10:00 | Ropes, room 1 | Engines, room 2 |",
        "| 11:00 | Break | ← |",
        "| 11:30 | Weather, room 1 | Law, room 2 |",
    ]
    (unit,) = packet.units
    assert unit["text"].count("Break") == 1 and "←" not in unit["text"]
    form = [
        "Applicant | 5*Harbour board of Aldermouth",
        "2*Name of the project | 4*A new shed for the ferry",
        "Begins | in April | 2*Ends | 2*in October",
        "Street | 2*Quay road | Town | 2*Aldermouth",
    ]
    (packet,) = passages(html(tmp_path / "b.html", *form))
    assert packet["text"].split("\n")[-4:] == [
        "| Applicant | Harbour board of Aldermouth | ← | ← | ← |",
        "| Name of the project | ← | A new shed for the ferry | ← | ← |",
        "| Begins | in April | Ends | ← | in October |",
        "| Street | Quay road | ← | Town | Aldermouth |",
    ]


def test_headings_in_a_table_without_names_stand_over_each_of_their_columns(tmp_path):
    """Two boats side by side, each with a list of its own. The columns below a heading go on in the next rows."""
    rows = [
        "2*Boats of the north | 2*Boats of the south",
        "of wood | 14 | of wood | 9",
        "of steel | 3 | of steel | 8",
        "2*all of them painted | 2*none painted",
    ]
    (packet,) = passages(html(tmp_path / "a.html", *rows))
    assert packet["text"].split("\n")[-4:] == [
        "| Boats of the north | Boats of the north | Boats of the south | Boats of the south |",
        "| of wood | 14 | of wood | 9 |",
        "| of steel | 3 | of steel | 8 |",
        "| all of them painted | ← | none painted | ← |",
    ]


def test_rows_with_the_same_number_of_cells_have_no_value_under_two_names(tmp_path):
    """The borders of the values stand further to the right than those of the names. No cell is merged."""
    names = "!2*Term | !2*Low | !2*High | !3*Placebo"
    rows = ["3*Ache | 2*11 | 2*12 | 2*13", "3*Rash | 2*21 | 2*22 | 2*23"]
    (packet,) = passages(html(tmp_path / "a.html", "9*Counts by group", names, *rows))
    named, body = shown(packet["text"])
    for line, values in zip(body, (("Ache", "11", "12", "13"), ("Rash", "21", "22", "23")), strict=True):
        cells = [cell.strip() for cell in line.strip("|").split("|")]
        above = [cell.strip() for cell in named.strip("|").split("|")]
        assert tuple(cell for cell in cells if cell) == values
        assert [above[cells.index(value)] for value in values] == ["Term", "Low", "High", "Placebo"]


def test_the_columns_of_a_worksheet_are_its_own(tmp_path):
    """Its rows can have the same number of cells and still have merged ones."""
    rows = ""
    for line in ("2*North | East | 2*South", "4 | 3*none | 6", "3*open | 8 | 9"):
        cells = [cell.strip().rpartition("*") for cell in line.split("|")]
        cells = [
            f'<Cell ss:MergeAcross="{int(across or 1) - 1}"><Data ss:Type="String">{text}</Data></Cell>'
            for across, _, text in cells
        ]
        rows += f"<Row>{''.join(cells)}</Row>"
    space = "urn:schemas-microsoft-com:office:spreadsheet"
    path = tmp_path / "a.xml"
    path.write_text(
        f'<?xml version="1.0"?><Workbook xmlns="{space}" xmlns:ss="{space}"><Worksheet ss:Name="Yards">'
        f"<Table>{rows}</Table></Worksheet></Workbook>"
    )
    (packet,) = passages(path)
    assert "| 4 | none | none | none | 6 |\n| open | ← | open | 8 | 9 |" in packet["text"]


def test_a_long_text_over_several_columns_stands_once(tmp_path):
    long = "The stock was counted by hand and compared with the books of the year before. " * 3
    path = html(tmp_path / "a.html", "!Item | !Width | !Height", f"Slab | 2*{long}", "Rod | 2*sold out")
    (packet,) = passages(path)
    assert packet["text"].count("counted by hand") == 3
    assert shown(packet["text"])[1] == [f"| Slab | {long.strip()} | ← |", "| Rod | sold out | sold out |"]


def word(path, lines, merges, header=None):
    """A Word table with merged cells as (first row, first column, last row, last column)."""
    docx = pytest.importorskip("docx")
    document = docx.Document()
    if header:
        cells = document.sections[0].header.add_table(1, len(header), docx.shared.Cm(9)).rows[0].cells
        for cell, text in zip(cells, header, strict=True):
            cell.text = text
    document.add_paragraph("Stocks")
    table = document.add_table(len(lines), len(lines[0]))
    for r, line in enumerate(lines):
        for c, text in enumerate(line):
            table.cell(r, c).text = text
    for top, left, bottom, right in merges:
        text = table.cell(top, left).text
        table.cell(top, left).merge(table.cell(bottom, right)).text = text
    document.save(path)
    return path


@pytest.mark.parametrize("size", [4096, 300, 200])
def test_each_passage_of_a_word_table_has_all_levels_of_its_names_and_the_labels_of_its_rows(tmp_path, size):
    lines = [["Yard", "Rail", "", "Road", ""], ["", "tons", "crowns", "tons", "crowns"]]
    merges = [(0, 0, 1, 0), (0, 1, 0, 2), (0, 3, 0, 4)]
    for n in range(12):
        merges.append((len(lines), 0, len(lines) + 2, 0))
        merges.append((len(lines) + 1, 1, len(lines) + 1, 2))
        lines += [[f"North {n}", f"1{n}", f"2{n}", f"3{n}", f"4{n}"], ["", "none", "", f"5{n}", f"6{n}"]]
        lines += [["", f"7{n}", f"8{n}", f"9{n}", f"0{n}"]]
    path = word(tmp_path / "a.docx", lines, merges, header=["Office", "Page"])
    # The small table of the page header has a passage of its own, or stands above the first rows.
    packets = [packet for packet in passages(path, size) if "North" in packet["text"]]
    assert (len(packets) > 1) == (size < 4096)
    found = []
    for packet in packets:
        names, body = shown(packet["text"][packet["text"].index("| Yard |") :])
        assert names == "| Yard | Rail / tons | Rail / crowns | Road / tons | Road / crowns |"
        found += body
        assert all("| Rail / tons | Rail / crowns |" in unit["excerpt"] for unit in packet.units)
        first, last = packet["data"]["rows"]
        assert last - first + 1 == len(body) + 2 * (first == 1)
    assert found == [
        f"| North {n} | {row} |"
        for n in range(12)
        for row in (f"1{n} | 2{n} | 3{n} | 4{n}", f"none | none | 5{n} | 6{n}", f"7{n} | 8{n} | 9{n} | 0{n}")
    ]


def test_a_long_name_over_several_columns_leaves_room_for_the_names_below_it(tmp_path):
    text = "Loss of power in percent of what the mast gave in calm weather, by the distance of the ship from the coast "
    text += "in kilometres and by the height of the waves"
    rows = [f"Mast {n} | {n}.2 | {n}.4 | {n}.7" for n in range(40)]
    path = html(tmp_path / "a.html", f"!2^Set-up | !3*{text}", "!2 km | !4 km | !8 km", *rows)
    for size in (4096, 256):
        packets = passages(path, size)
        assert len(packets) > 1 or size == 4096
        for packet in packets:
            names, _ = shown(packet["text"])
            own = [name.strip().rsplit(" / ")[-1] for name in names.strip("|").split("|")]
            assert own == ["Set-up", "2 km", "4 km", "8 km"]
            assert names.count("| Loss of power in percent of what the mast gave") == 3
            lines = [line for unit in packet.units for line in unit["text"].split("\n")]
            assert any("2 km" in line and "8 km" in line for line in lines)


def test_empty_rows_above_the_names_of_a_table_leave_no_line(tmp_path):
    docx = pytest.importorskip("docx")
    document = docx.Document()
    rows = [[""] * 4, ["Yard", "North", "", ""], [""] * 4, ["Item", "Width", "Height", "Weight"]]
    rows += [[f"Slab {n}", f"0.{n}", f"1.{n}", f"2.{n}"] for n in range(1, 6)]
    table = document.add_table(len(rows), 4)
    for r, row in enumerate(rows):
        for c, text in enumerate(row):
            table.cell(r, c).text = text
    for r, first in ((0, 0), (1, 1), (2, 0)):
        table.cell(r, first).merge(table.cell(r, 3))
    document.save(tmp_path / "a.docx")
    for size in (4096, 40):
        for packet in passages(tmp_path / "a.docx", size):
            assert all(re.search(r"\w|---", line) for line in packet["text"].split("\n")), packet["text"]


def test_amounts_in_millions_are_values_and_no_names(tmp_path):
    lines = [["Yearly report", "", "", ""], ["Yard", "First half", "Second half", "Orders"]]
    lines += [
        ["Rail", "$1.2M", "€3,4 Mio.", "12k"],
        ["", "$1.5M", "¥120億", "1,235k"],
        ["Road", "$3B", "3.5萬", "9k"],
    ]
    path = word(tmp_path / "a.docx", lines, [(0, 0, 0, 3), (2, 0, 3, 0)])
    (table,) = doctwill.load(path).tables
    assert table["headers"] == ["Yard", "First half", "Second half", "Orders"]
    (packet,) = passages(path)
    assert shown(packet["text"]) == (
        "| Yard | First half | Second half | Orders |",
        [
            "| Rail | $1.2M | €3,4 Mio. | 12k |",
            "| Rail | $1.5M | ¥120億 | 1,235k |",
            "| Road | $3B | 3.5萬 | 9k |",
        ],
    )


def test_an_amount_over_many_columns_stands_in_each_group_of_columns(tmp_path):
    # A group can begin inside the merged cell. Whoever reads only this group needs the amount too.
    kinds = ["weight", "volume", "fuel", "crew", "speed", "price", "wear", "age"]
    names = [
        f"The {kind} of the {hold} hold" for hold in ("fore", "main", "aft", "side", "low") for kind in kinds
    ]
    rows = [f"Rod {r} | {' | '.join(f'berth {r}{c}' for c in range(40))}" for r in range(9)]
    path = html(tmp_path / "a.html", f"!Item | !{' | !'.join(names)}", "Slab | 0.5 | 38*7,250 | 0.3", *rows)
    (item,) = doctwill.ingest(path)
    (packet,) = item.chunks
    tables = [part.split("\n") for part in packet["text"].split("\n\n") if "| --- |" in part]
    assert len(tables) > 1
    seen = {}
    for lines in tables:
        above = lines[next(i for i, line in enumerate(lines) if line.startswith("| --- |")) - 1]
        slab = next(line for line in lines if line.startswith("| Slab |"))
        above, slab = ([cell.strip() for cell in line.strip("|").split("|")] for line in (above, slab))
        seen |= dict(zip(above, slab, strict=True))
    one = {"Item": "Slab", names[0]: "0.5", names[1]: "7,250", names[39]: "0.3"}
    assert seen == one | dict.fromkeys(names[2:39], "←7,250")
    # It is an amount, so the text for a search is without it.
    assert all("7,250" not in unit["text"] for unit in packet.units)


# Too long to be repeated in each row and column that it covers.
LONG = "The stock was counted by hand on the last day of the year and compared with the books, line by line, before "
LONG += "the yard was closed for the holidays"


@pytest.mark.parametrize("wide", [3, 6])
def test_an_empty_cell_beside_a_merged_one_is_empty(tmp_path, wide):
    """Two labels below two names stand once, however many columns these have, and a sign says how far they reach."""
    rest, count = [""] * (wide - 1), 2 * wide
    lines = [
        ["Depot north", *rest, "Depot south", *rest],
        [str(n + 10) for n in range(count)],
        ["Checked by Berg", *rest, "Checked by Lund", *rest],
        [str(n + 40) for n in range(count)],
        ["Moved", *[""] * (count - 2), "7"],
    ]
    halves = [(r, c, r, c + wide - 1) for r in (0, 2) for c in (0, wide)]
    (packet,) = passages(word(tmp_path / "a.docx", lines, halves))
    names, body = shown(packet["text"])
    assert names == f"| {' | '.join(['Depot north'] * wide + ['Depot south'] * wide)} |"
    berg, lund = ([name] + ["←"] * len(rest) for name in (lines[2][0], lines[2][wide]))
    assert body == [
        f"| {' | '.join(lines[1])} |",
        f"| {' | '.join(berg + lund)} |",
        f"| {' | '.join(lines[3])} |",
        f"| Moved |{'  |' * (count - 2)} 7 |",
    ]
    (unit,) = packet.units
    assert all(label in unit["text"] for label in ("Depot south", "Checked by Berg", "Checked by Lund"))
    assert not re.search("[←↑]", unit["text"])


def test_a_label_alone_in_its_row_says_how_far_it_reaches(tmp_path):
    lines = [
        ["Item", "Width", "Height", "Weight"],
        ["Slab", "1", "2", "3"],
        ["Yards of the north", "", "", ""],
    ]
    lines += [
        ["Rod", "4", "5", "6"],
        ["Checked by Berg", "", "", ""],
        ["Pipe", "", "8", "9"],
        ["Sold", "", "", ""],
    ]
    lines += [["Nail", "10", "11", "12"], ["", "Hours", "", ""], ["Bolt", "13", "14", "15"]]
    path = word(tmp_path / "a.docx", lines, [(2, 0, 2, 3), (4, 0, 4, 2), (8, 1, 8, 2)])
    (packet,) = passages(path)
    assert shown(packet["text"])[1] == [
        "| Slab | 1 | 2 | 3 |",
        "| Yards of the north |",
        "| Rod | 4 | 5 | 6 |",
        "| Checked by Berg | ← | ← |",
        "| Pipe |  | 8 | 9 |",
        "| Sold |  |",
        "| Nail | 10 | 11 | 12 |",
        "|  | Hours | ← |",
        "| Bolt | 13 | 14 | 15 |",
    ]


@pytest.mark.parametrize("size", [4096, 200, 120])
def test_the_rows_below_a_label_over_some_columns_have_it_in_each_passage(tmp_path, size):
    """One sign is enough where a passage says again which rows these are."""
    lines = [["Item", "Width", "Height", "Weight"], ["Yards of the north", "", "", ""]]
    lines += [["Checked by Berg", "", "", ""]]
    lines += [[f"Rod {n}", f"4{n}", f"5{n}", f"6{n}"] for n in range(40)]
    packets = passages(word(tmp_path / "a.docx", lines, [(1, 0, 1, 3), (2, 0, 2, 2)]), size)
    assert (len(packets) > 1) == (size < 4096)
    label = "| Checked by Berg | ← | ← |"
    for packet in packets:
        assert shown(packet["text"])[1][:2] == ["| Yards of the north |", label]
        for unit in packet.units:
            assert f"\n| Yards of the north |\n{label}\n" in unit["excerpt"]
            assert "Checked by Berg" in unit["text"] and "←" not in unit["text"]
            label = "| Checked by Berg | ← |"


@pytest.mark.parametrize("size", [200, 120])
def test_a_text_over_the_columns_behind_the_first_one_stays_above_them(tmp_path, size):
    rows = [[f"Rod {n}", f"4{n}", f"5{n}", f"6{n}"] for n in range(40)]
    lines = [["Item", "Width", "Height", "Weight"], *rows[:9], ["", "In the yard", "", ""], *rows[9:]]
    packets = passages(word(tmp_path / "a.docx", lines, [(10, 1, 10, 2)]), size)
    bodies = [shown(packet["text"])[1] for packet in packets]
    label = "|  | In the yard | ← |"
    first = next(n for n, body in enumerate(bodies) if label in body)
    assert len(bodies) > first + 2
    assert all(body.count(label) == 1 for body in bodies[first:])
    assert all(body[0] == label for body in bodies[first + 1 :])


@pytest.mark.parametrize("column", [0, 1, 3])
@pytest.mark.parametrize("size", [4096, 300, 200])
def test_a_long_text_over_many_rows_stands_once_and_its_start_in_each_passage(tmp_path, column, size):
    lines = [["Item", "Width", "Height", "Weight"]]
    lines += [[f"Slab {n}", f"1{n}.5", f"2{n}.5", f"3{n}.5"] for n in range(45)]
    for line in lines[1:41]:
        line[column] = ""
    lines[1][column] = LONG
    packets = passages(word(tmp_path / "a.docx", lines, [(1, column, 40, column)]), size)
    assert (len(packets) > 1) == (size < 4096)
    found = []
    for n, packet in enumerate(packets):
        body = [line.strip("| ").split(" | ") for line in shown(packet["text"])[1]]
        above = body[0][column]
        assert above == LONG if n == 0 else above == lines[len(found) + 1][column] or above.endswith("…")
        if n and above.endswith("…"):
            assert LONG.startswith(above[:-1]) and 60 < len(above) <= 120
            body[0][column] = "↑"
        found += body
        assert not re.search("[←↑]", "".join(unit["text"] for unit in packet.units))
    for line in lines[2:41]:
        line[column] = "↑"
    assert found == lines[1:]


SIDES = ["North shore ferry and barge service", "South shore ferry", "Island night boats"]


def ferries(path, rows, names=True, more=""):
    """Landings of three services with two labels over the rows of each, one at the left and one behind the landing."""
    lines = ["!Service | !Landing | !Days"] * names
    for side, days in zip(SIDES, ["daily but Sunday", "on market days", "every second night"]):
        lines += [f"{rows}^{side} | {side[:5]} landing 1{more} | {rows}^{days}"]
        lines += [f"{side[:5]} landing {n}{more}" for n in range(2, rows + 1)]
    return html(path, *lines)


def told(text):
    """For each landing in a text what a reader takes for its service and its days, going up from a sign. The last
    row of an excerpt can be cut."""
    found, above = {}, []
    for line in text.split("\n"):
        if line.startswith("| ") and line.endswith(" |") and not line.startswith("| ---"):
            cells = [cell.strip() for cell in line[1:].rstrip("|").split(" |")]
            above = [above[k] if cell == "↑" and k < len(above) else cell for k, cell in enumerate(cells)]
            found |= {above[1]: (above[0], *above[2:])} if len(cells) == 3 and " landing " in cells[1] else {}
    return found


@pytest.mark.parametrize("names", [True, False])
@pytest.mark.parametrize("size", [4096, 1000, 300, 200])
def test_labels_over_many_rows_stand_once_in_each_passage(tmp_path, size, names):
    """Where they would take more room in all of their rows than the table does."""
    packets = passages(ferries(tmp_path / "a.html", 40, names), size)
    truth = {
        f"{side[:5]} landing {n}": (side, days)
        for side, days in zip(SIDES, ["daily but Sunday", "on market days", "every second night"])
        for n in range(1, 41)
    }
    found = {}
    for packet in packets:
        rows = [line for line in packet["text"].split("\n") if " landing " in line]
        # The first row of a passage has the labels, and each other one a sign unless its group begins there.
        assert "↑" not in rows[0]
        assert all("↑" in row or " landing 1 " in row for row in rows[1:])
        found |= told(packet["text"])
        for unit in packet.units:
            assert not re.search("[←↑]", unit["text"])
            read = told(unit["excerpt"])
            assert read and all(truth[landing] == label for landing, label in read.items()), unit["excerpt"]
            sides = {truth[landing][0] for landing in truth if f"{landing} " in unit["text"] + " "}
            assert sides and all(side in unit["text"] for side in sides)
    assert found == truth
    assert sum(len(packet["text"]) for packet in packets) < 40 * 3 * 40


def test_labels_over_some_rows_stand_in_each_of_them(tmp_path):
    # Where the rows have more text of their own, or the table is small.
    for high, more in [(3, ", a wooden pier with a roof and two benches"), (6, "")]:
        (packet,) = passages(ferries(tmp_path / "a.html", high, more=more))
        assert "↑" not in packet["text"]
        assert all(packet["text"].count(side) == high for side in SIDES)
    # The signs that stand in the file are texts, also below words.
    rows = "2^Quay| good", "↑"
    (packet,) = passages(html(tmp_path / "b.html", "!Place | !Trend", *rows))
    assert shown(packet["text"])[1] == ["| Quay | good |", "| Quay | ↑ |"]


def test_a_unit_below_a_long_label_begins_with_its_start(tmp_path):
    lines = [["Yard", "Item", "Width"], [LONG, "Slab", "1"], *[["", f"Rod {n}", f"{n}.5"] for n in range(90)]]
    lines += [["Harbour", "Pipe", "7"], ["", "8", "9"]]
    (packet,) = passages(word(tmp_path / "a.docx", lines, [(1, 0, 91, 0)]))
    first, *rest = packet.units
    assert LONG in first["excerpt"] and len(rest) > 1
    for unit in rest:
        assert f"| {LONG[:60]}" in unit["excerpt"] and LONG[:60] in unit["text"]
        assert not re.search("[←↑]", unit["text"])


def test_a_long_text_over_rows_and_columns_says_what_it_covers(tmp_path):
    lines = [
        ["Item", "Width", "Height", "Weight"],
        ["Slab", LONG, "", "1"],
        ["Rod", "", "", "2"],
        ["Pipe", "", "", "3"],
    ]
    lines += [["Nail", "4", "", "5"]]
    (packet,) = passages(word(tmp_path / "a.docx", lines, [(1, 1, 3, 2)]))
    assert shown(packet["text"])[1] == [
        f"| Slab | {LONG} | ← | 1 |",
        "| Rod | ↑ | ↑ | 2 |",
        "| Pipe | ↑ | ↑ | 3 |",
        "| Nail | 4 |  | 5 |",
    ]


def test_a_sign_is_no_name(tmp_path):
    """A name that is too long to be repeated stands above the first rows as the table has it."""
    lines = [["Item", LONG, "", "Weight"], ["Slab", "1", "2", "3"], ["Rod", LONG, "", "4"]]
    path = word(tmp_path / "a.docx", lines, [(0, 1, 0, 2), (2, 1, 2, 2)])
    (packet,) = passages(path)
    names, body = shown(packet["text"])
    assert names == f"| Item | {LONG} | ← | Weight |"
    assert body == ["| Slab | 1 | 2 | 3 |", f"| Rod | {LONG} | ← | 4 |"]
    assert not any("←" in unit["text"] for unit in packet.units)
    # Markdown wants as many cells above the line of dashes as this has, also where the long name ends the row.
    lines = [["Item", LONG, "", ""], *([f"Slab {i}", f"{i}1", f"{i}2", f"{i}3"] for i in range(4))]
    (packet,) = passages(word(tmp_path / "b.docx", lines, [(0, 1, 0, 3)]))
    assert packet["text"].split("\n")[1:3] == [f"| Item | {LONG} | ← | ← |", "| --- | --- | --- | --- |"]


def test_borders_at_other_places_are_no_merged_cells(tmp_path):
    """Each row has three cells, and only their borders stand at other places. No sign says that one of them reaches
    further, until a cell of the table is really merged."""
    lines = [
        ["Item", "Width", "", "Height"],
        ["Slab", "1", "2", ""],
        ["Rod", "", "3", "4"],
        ["Pipe", "5", "", "6"],
    ]
    borders = [(0, 1, 0, 2), (1, 2, 1, 3), (2, 0, 2, 1), (3, 1, 3, 2)]
    (packet,) = passages(word(tmp_path / "a.docx", lines, borders))
    assert shown(packet["text"])[1] == ["| Slab | 1 | 2 |", "| Rod |  | 3 | 4 |", "| Pipe | 5 |  | 6 |"]
    lines += [["Checked by Berg", "", "", ""], ["Nail", LONG, "", ""], ["Bolt", "", "7", "8"]]
    (packet,) = passages(word(tmp_path / "b.docx", lines, [*borders, (4, 0, 4, 2), (5, 1, 5, 3)]))
    assert shown(packet["text"])[1] == [
        "| Slab | 1 | 2 | ←2 |",
        "| Rod | Rod | 3 | 4 |",
        "| Pipe | 5 | ← | 6 |",
        "| Checked by Berg | ← | ← |",
        f"| Nail | {LONG} | ← | ← |",
        "| Bolt |  | 7 | 8 |",
    ]


def test_a_row_above_the_names_reads_in_the_search_text_like_the_others(tmp_path):
    """Units repeat a row that is too long to be a name: an excerpt as the table has it, the search text without its
    bars and signs."""
    rows = (f"Rod {n} | 4{n} mm | 5{n} mm | 6{n} kg" for n in range(60))
    path = html(tmp_path / "a.html", f"!2^Item | !3*{LONG}", "!Width | !Height | !Weight", *rows)
    (packet,) = passages(path)
    above = f"| Item | {LONG} | ← | ← |"
    assert above in packet["text"]
    assert len(packet.units) > 2
    assert any(above in unit["excerpt"] for unit in packet.units[1:])
    for unit in packet.units:
        assert f"Item  {LONG}\n" in unit["text"]
        assert not re.search("[←|]", unit["text"])
