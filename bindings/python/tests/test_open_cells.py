"""Tables of web pages whose cells and rows have no end tags, as HTML allows and old pages do."""

import doctwill
import pytest

PAGE = "<HTML><BODY><H1>Yard</H1>\n{}\n<P>After the table</BODY></HTML>"


def read(body):
    """The document, and its first table as {(row, column): (rows, columns, text)}."""
    doc = doctwill.load_bytes("page.html", PAGE.format(body).encode(), include_table_cells=True)
    cells = {(c["row"], c["column"]): (c["rowspan"], c["colspan"], c["text"]) for c in doc.tables[0]["cells"]}
    return doc, cells


@pytest.mark.parametrize(
    ("before", "after"),
    [("", ""), ("<P>", ""), ("<DIV><P>", ""), ("<DIV><B>", "</B>"), ("<UL><LI>", "")],
    ids=["text", "paragraph", "block", "bold", "list"],
)
def test_a_long_table_without_end_tags_keeps_its_rows(before, after):
    rows = ["<TR><TD>Region<TD>Port<TD>Score"]
    for n in range(300):
        label = f"<TD ROWSPAN=10>Region {n // 10}" if n % 10 == 0 else ""
        rows.append(f"<TR>{label}<TD>{before}Port {n}{after}<TD>{before}{n * 7}{after}")
    doc, cells = read("<TABLE>" + "\n".join(rows) + "</TABLE>")
    assert doc.warnings == []
    assert (doc.tables[0]["rows"], doc.tables[0]["columns"]) == (301, 3)
    assert cells[292, 1] == (10, 1, "Region 29")
    assert [cells[301, column][2].strip("- ") for column in (2, 3)] == ["Port 299", "2093"]
    assert all("After" not in text for _, _, text in cells.values())


def test_groups_of_rows_without_end_tags_end_each_other():
    groups = "".join(f"<TBODY><TR><TD>Port {n}<TD>{n * 7}<TR><TD>Quay {n}<TD>{n * 9}" for n in range(150))
    doc, cells = read(f"<TABLE><THEAD><TR><TH>Place<TH>Score{groups}<TFOOT><TR><TD>Sum<TD>9</TABLE>")
    assert doc.warnings == []
    assert (doc.tables[0]["rows"], doc.tables[0]["columns"]) == (302, 2)
    assert [cells[row, 2][2] for row in (300, 301, 302)] == ["1043", "1341", "9"]


def test_the_rows_of_an_inner_table_end_no_cell_of_the_outer_one():
    inner = "".join(f"<TR><TD>Berth {n}<TD>{n * 7}" for n in range(200))
    doc, cells = read(
        f"<TABLE><TR><TD>Harbour<TD>Berths<TR><TD>North<TD><TABLE>{inner}</TABLE><TR><TD>South<TD>none</TABLE>"
    )
    assert doc.warnings == []
    assert [cells[row, 1][2] for row in (1, 2, 3)] == ["Harbour", "North", "South"]
    assert cells[3, 2][2] == "none"
    assert "1393" in doc.content
