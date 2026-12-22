"""What a merged cell holds is said of each row and column that it covers, in every passage that shows one of them."""

import re

import doctwill
import pytest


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


def test_a_form_on_a_fine_grid_says_each_text_once(tmp_path):
    """Where the merged cells of a table would take more room than its own text, its columns only lay out the page."""
    ruler = " | ".join(f"{n}" for n in range(24))
    fields = [f"6*Name of the holder {n} | 18*Harbour office of the northern coast {n}" for n in range(9)]
    (packet,) = passages(html(tmp_path / "a.html", *fields, ruler))
    assert all(packet["text"].count(f"northern coast {n}") == 1 for n in range(9))
    assert f"| {ruler} |" in packet["text"]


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
    assert "| 4 | none | none | none | 6 |\n| open | open | open | 8 | 9 |" in packet["text"]


def test_a_long_text_over_several_columns_stands_once(tmp_path):
    long = "The stock was counted by hand and compared with the books of the year before. " * 3
    path = html(tmp_path / "a.html", "!Item | !Width | !Height", f"Slab | 2*{long}", "Rod | 2*sold out")
    (packet,) = passages(path)
    assert packet["text"].count("counted by hand") == 3
    assert shown(packet["text"])[1] == [f"| Slab | {long.strip()} |", "| Rod | sold out | sold out |"]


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
