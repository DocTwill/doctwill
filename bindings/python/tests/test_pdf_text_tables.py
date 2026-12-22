"""Passages of the tables that a PDF page shows only in its text: no grid of lines, no merged cells."""

import doctwill
import pytest
from test_pdf_table_spans import tagged

NAMES = [["Depot", "Coal mined", "Gas burnt", "Peat dug", "Wood cut"]]


def cells(rows):
    return [[("TD", c, text, "") for c, text in enumerate(row) if text] for row in rows]


def stock(first, count=36):
    return [[f"Site {n}", *(f"{n}{c}.5" for c in range(1, 5))] for n in range(first, first + count)]


def packets(tmp_path, *pages, **more):
    """The passages of a table that has these rows on each page. It is none of the native tables."""
    path = tagged(tmp_path / "a.pdf", [cells(rows) for rows in pages], **more)
    assert not doctwill.load(path).tables
    (item,) = doctwill.ingest(path)
    return [packet for packet in item.chunks if packet["kind"] == "table"]


def excerpts(tables):
    return [unit["excerpt"] for packet in tables for unit in packet.units]


def test_each_unit_has_the_names_of_the_columns(tmp_path):
    tables = packets(tmp_path, NAMES + stock(101))
    shown = excerpts(tables)
    assert len(shown) > 2 and all(
        "| Depot | Coal mined | Gas burnt | Peat dug | Wood cut |" in x for x in shown
    )
    assert [packet["data"]["header_rows"] for packet in tables] == [[1]] * len(tables)


def test_no_unit_repeats_a_row_where_nothing_names_the_columns(tmp_path):
    tables = packets(tmp_path, stock(101))
    shown = excerpts(tables)
    assert len(shown) > 2 and [x.count("Site 101 ") for x in shown] == [1, *[0] * (len(shown) - 1)]
    assert "".join(packet["text"] for packet in tables).count("Site 101 ") == 1
    assert [packet["data"]["header_rows"] for packet in tables] == [[]] * len(tables)


def test_two_rows_of_names_stand_in_each_unit(tmp_path):
    names = [["", "Winter", "Winter", "Summer", "Summer"], ["Depot", "Coal", "Gas", "Coal", "Gas"]]
    tables = packets(tmp_path, names + stock(101))
    shown = excerpts(tables)
    line = "| Depot | Winter / Coal | Winter / Gas | Summer / Coal | Summer / Gas |"
    assert len(shown) > 2 and all(line in x for x in shown)
    assert tables[0]["data"]["header_rows"] == [1, 2]


@pytest.mark.parametrize(
    "over", [["", "2019", "2018", "", ""], ["", "", "2019", "2018", ""], ["", "2019", "", "2018", ""]]
)
def test_names_over_equal_runs_of_names_belong_to_one_run_each(tmp_path, over):
    names = [over, ["Depot", "Coal", "Gas", "Coal", "Gas"]]
    shown = excerpts(packets(tmp_path, names + stock(101)))
    line = "| Depot | 2019 / Coal | 2019 / Gas | 2018 / Coal | 2018 / Gas |"
    assert len(shown) > 2 and all(line in x for x in shown)


@pytest.mark.parametrize("over", [["", "Mined", "Burnt", "", ""], ["", "Mined", "", "Burnt", ""]])
def test_a_name_that_can_stand_over_several_columns_names_none(tmp_path, over):
    """Only the lines or the tags of a table tell how far such a name reaches."""
    names = [over, ["Depot", "Coal", "Gas", "Peat", "Wood"]]
    tables = packets(tmp_path, names + stock(101))
    shown = excerpts(tables)
    assert len(shown) > 2 and all("| Depot | Coal | Gas | Peat | Wood |" in x for x in shown)
    assert all("Mined" in x and "Burnt" in x and " / " not in x for x in shown)
    assert tables[0]["data"]["header_rows"] == [2]


def test_a_part_on_the_next_page_has_the_names_of_the_first_part(tmp_path):
    tables = packets(tmp_path, NAMES + stock(101), stock(201))
    later = [x for x in excerpts(tables) if "Site 2" in x]
    assert len(later) > 2 and all(
        "| Depot | Coal mined | Gas burnt | Peat dug | Wood cut |" in x for x in later
    )
    assert sum(x.count("Site 201 ") for x in later) == 1


def test_each_unit_has_the_caption(tmp_path):
    caption = "Stocks of the northern depots"
    tables = packets(tmp_path, [[caption], *NAMES, *stock(101)])
    shown = excerpts(tables)
    assert len(shown) > 2 and all(caption in x for x in shown)
    assert [e["page"] for e in tables[0]["evidence"]] == [1, 1]


def test_cells_keep_their_signs(tmp_path):
    row = ["R&D <br> *a*", "a|b", "&amp; 5", "#1 _x_", "~5"]
    (table,) = packets(tmp_path, [*NAMES, *stock(101, 2), row])
    assert r"| R&D <br> *a* | a\|b | &amp; 5 | #1 _x_ | ~5 |" in table["text"]


def test_a_row_of_hyphens_is_a_row_of_the_table(tmp_path):
    """Only the second line of a table in Markdown is a rule. A cell can say `---` where nothing was measured."""
    blank = ["---"] * 5
    (table,) = packets(tmp_path, [*NAMES, blank, *stock(101, 2), blank])
    rows = table["text"].split("\n")
    assert rows[1:3] == ["| --- | --- | --- | --- | --- |"] * 2 and rows[-1] == rows[1] and len(rows) == 6
    assert table["data"]["rows"] == [1, 5]


def test_a_table_of_hyphens_alone_hides_no_other_text(tmp_path):
    path = tagged(tmp_path / "a.pdf", [cells(NAMES + stock(101)), cells([["---"] * 5] * 4)])
    (item,) = doctwill.ingest(path)
    assert item.status == "ok" and not item.warnings
    assert "Site 101 " in item.chunks[0]["text"] and item.chunks[0]["evidence"][0]["page"] == 1
