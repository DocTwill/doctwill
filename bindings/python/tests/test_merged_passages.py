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
            "| Slab | 0.5 | 0.5 | 0.3 |",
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
        "| Slab | 0.5 | 0.5 | 0.3 |",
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


def test_a_long_text_over_several_columns_stands_once(tmp_path):
    long = "The stock was counted by hand and compared with the books of the year before. " * 3
    path = html(tmp_path / "a.html", "!Item | !Width | !Height", f"Slab | 2*{long}", "Rod | 2*sold out")
    (packet,) = passages(path)
    assert packet["text"].count("counted by hand") == 3
    assert shown(packet["text"])[1] == [f"| Slab | {long.strip()} |", "| Rod | sold out | sold out |"]
