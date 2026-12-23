"""Cells that OpenOffice split are rows and columns of the table around them."""

import io
import zipfile

import doctwill
import pytest

HEAD = (
    '<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"'
    ' xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"'
    ' xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"'
    ' xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"><office:automatic-styles>'
)


def odt(body, widths=()):
    """A text document with this body. A column of the style `w3.5` is 3.5 cm wide."""
    styles = "".join(
        f'<style:style style:name="w{w}" style:family="table-column">'
        f'<style:table-column-properties style:column-width="{w}cm"/></style:style>'
        for w in sorted(set(widths))
    )
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as package:
        package.writestr("mimetype", "application/vnd.oasis.opendocument.text")
        package.writestr(
            "content.xml",
            f"{HEAD}{styles}</office:automatic-styles><office:body><office:text>{body}</office:text>"
            "</office:body></office:document-content>",
        )
    return out.getvalue()


def cell(content, wide=1):
    """A cell with a text, or with the rows of a table in it, and the cells that it covers."""
    span = f' table:number-columns-spanned="{wide}"' if wide > 1 else ""
    inside = content if content.startswith("<") else f"<text:p>{content}</text:p>"
    return f"<table:table-cell{span}>{inside}</table:table-cell>" + "<table:covered-table-cell/>" * (wide - 1)


def table(*rows, widths=(), split=False, columns=0, heads=0):
    kind = ' table:is-sub-table="true"' if split else ""
    if widths:
        cols = "".join(f'<table:table-column table:style-name="w{w}"/>' for w in widths)
    else:
        cols = f'<table:table-column table:number-columns-repeated="{columns}"/>'
    lines = [f"<table:table-row>{''.join(row)}</table:table-row>" for row in rows]
    if heads:
        lines[:heads] = [f"<table:table-header-rows>{''.join(lines[:heads])}</table:table-header-rows>"]
    return f"<table:table{kind}>{cols}{''.join(lines)}</table:table>"


def read(data):
    doc = doctwill.load_bytes("notes.odt", data, include_table_cells=True)
    return doc, [
        [(c["row"], c["column"], c["rowspan"], c["colspan"], c["text"]) for c in t["cells"] if c["text"]]
        for t in doc.tables
    ]


def test_split_cells_take_their_rows_and_columns_in_the_table(tmp_path):
    # A label beside two rows and a heading over two columns, as OpenOffice 1 and 2 wrote them
    inner = {"split": True, "columns": 2}
    body = table(
        [
            cell("Region"),
            cell(table([cell("Sales", 2)], [cell("Spring"), cell("Summer")], **inner), 2),
            cell("Note"),
        ],
        [
            cell("North"),
            cell(table([cell("11"), cell("12")], [cell("21"), cell("22")], **inner), 2),
            cell("good"),
        ],
        [cell("South"), cell("31"), cell("32"), cell("poor")],
        columns=4,
        heads=1,
    )
    doc, tables = read(odt(body))
    assert tables == [
        [
            (1, 1, 2, 1, "Region"),
            (1, 2, 1, 2, "Sales"),
            (1, 4, 2, 1, "Note"),
            (2, 2, 1, 1, "Spring"),
            (2, 3, 1, 1, "Summer"),
            (3, 1, 2, 1, "North"),
            (3, 2, 1, 1, "11"),
            (3, 3, 1, 1, "12"),
            (3, 4, 2, 1, "good"),
            (4, 2, 1, 1, "21"),
            (4, 3, 1, 1, "22"),
            (5, 1, 1, 1, "South"),
            (5, 2, 1, 1, "31"),
            (5, 3, 1, 1, "32"),
            (5, 4, 1, 1, "poor"),
        ]
    ]
    assert doc.tables[0]["rows"] == 5
    (tmp_path / "notes.odt").write_bytes(odt(body))
    (item,) = doctwill.ingest(tmp_path / "notes.odt")
    text = "\n".join(packet["text"] for packet in item.chunks)
    assert "| Region | Sales / Spring | Sales / Summer | Note |" in text
    assert "| North | 21 | 22 | good |" in text


def test_columns_of_a_split_cell_are_told_by_their_widths():
    # The second cell of the last row is split at other places than the columns of the table.
    # What rounding makes of the same edge, 3 cm or 3.01 cm, is one edge.
    widths, inner = (4, 3, 5), (3.01, 1, 3.99)
    body = table(
        [cell("Name"), cell("Size"), cell("Remark")],
        [cell("Anchor"), cell(table([cell("7"), cell("a"), cell("b")], widths=inner, split=True), 2)],
        widths=widths,
    )
    _, tables = read(odt(body, widths + inner))
    assert tables == [
        [
            (1, 1, 1, 1, "Name"),
            (1, 2, 1, 1, "Size"),
            (1, 3, 1, 2, "Remark"),
            (2, 1, 1, 1, "Anchor"),
            (2, 2, 1, 1, "7"),
            (2, 3, 1, 1, "a"),
            (2, 4, 1, 1, "b"),
        ]
    ]


def test_split_cells_in_split_cells_and_beside_each_other():
    deep = table([cell("x1")], [cell("x2")], split=True, columns=1)
    left = table([cell("a1")], [cell(deep)], split=True, columns=1)
    right = table(*([cell(f"b{n}")] for n in range(1, 7)), split=True, columns=1)
    _, tables = read(odt(table([cell("P"), cell("Q")], [cell(left), cell(right)], columns=2)))
    # Three rows stand beside six, so each of them is as high as two.
    assert tables == [
        [
            (1, 1, 1, 1, "P"),
            (1, 2, 1, 1, "Q"),
            (2, 1, 2, 1, "a1"),
            (2, 2, 1, 1, "b1"),
            (3, 2, 1, 1, "b2"),
            (4, 1, 2, 1, "x1"),
            (4, 2, 1, 1, "b3"),
            (5, 2, 1, 1, "b4"),
            (6, 1, 2, 1, "x2"),
            (6, 2, 1, 1, "b5"),
            (7, 2, 1, 1, "b6"),
        ]
    ]


@pytest.mark.parametrize("kind", ["own", "beside"])
def test_a_table_in_a_cell_stays_a_table(kind):
    # One of its own, or one that shares its cell with a text
    rows = [cell("Coal"), cell("Ore")], [cell("11"), cell("12")]
    inner = table(*rows, split=kind == "beside", columns=2)
    content = inner if kind == "own" else f"{inner}<text:p>Text</text:p>"
    doc, tables = read(odt(table([cell("Region"), cell(content)], columns=2)))
    assert [[text for *_, text in cells] for cells in tables] == [
        ["Region"] if kind == "own" else ["Region", "Text"],
        ["Coal", "Ore", "11", "12"],
    ]
    assert doc.tables[1]["parent_cell"] == {"table_index": 0, "row": 1, "column": 2}


@pytest.mark.parametrize("much", ["deep", "wide"])
def test_split_cells_that_make_no_grid_stay_tables(much):
    # Cells split in three 40 times over leave columns without any width. 60 cells that are split
    # into 300 columns, all at other places, ask for more columns than a table can have.
    if much == "deep":
        inner = cell("end")
        for n in range(40):
            inner = cell(table([cell(f"x{n}"), cell(f"y{n}"), inner], split=True, columns=3))
        rows, texts = [[cell("a"), inner]], 82
        data = odt(table(*rows, columns=2))
    else:
        rows, texts = [], 60 * 301
        for n in range(60):
            inner = table([cell(f"t{n}-{k}") for k in range(300)], widths=(n + 1, *[7] * 299), split=True)
            rows.append([cell(f"r{n}"), cell(inner)])
        data = odt(table(*rows, columns=2), range(1, 61))
    _, tables = read(data)
    found = [text for cells in tables for *_, text in cells]
    assert len(found) == texts and len(set(found)) == texts


def test_a_large_table_with_split_cells_is_read_in_proportion_to_its_file():
    # 400 split cells, each with an edge of its own: the grid gets no more columns than there are edges.
    rows = []
    for n in range(1, 401):
        inner = table([cell(f"a{n}"), cell(f"b{n}")], widths=(n, 401 - n), split=True)
        rows.append([cell(f"r{n}"), cell(inner)])
    doc, tables = read(odt(table(*rows, widths=(10, 401)), (10, *range(1, 402))))
    assert doc.tables[0]["rows"] == 400
    assert doc.tables[0]["columns"] <= 402
    assert len(tables) == 1 and len(tables[0]) == 1200
