"""Rows that end their cells a little apart, as word processors let them, are rows of one table."""

import io
import zipfile

import doctwill
import pytest


def rtf(rows):
    """A document with one table; a row is the places where its cells end, in points, and their texts."""
    lines = []
    for ends, texts in rows:
        edges = "".join(f"\\cellx{round(20 * end)}" for end in ends)
        cells = "".join(f"{text}\\cell " for text in texts)
        lines.append(f"\\trowd{edges}\\pard\\intbl {cells}\\row")
    return ("{\\rtf1\\ansi " + "\n".join(lines) + "\\pard End.\\par}").encode()


NAMES = " ".join(
    f'xmlns:{name}="urn:oasis:names:tc:opendocument:xmlns:{name}:1.0"'
    for name in ("office", "table", "text", "style")
)


def odt(rows):
    """The same as a text document: a column for each edge that a row has, and cells over several of them."""
    ends = sorted({end for row, _ in rows for end in row})
    styles = columns = body = ""
    for start, end in zip([0, *ends], ends, strict=False):
        styles += (
            f'<style:style style:name="w{end}" style:family="table-column">'
            f'<style:table-column-properties style:column-width="{end - start}pt"/></style:style>'
        )
        columns += f'<table:table-column table:style-name="w{end}"/>'
    for row, texts in rows:
        body += "<table:table-row>"
        for start, end, text in zip([0, *row], row, texts, strict=False):
            wide = sum(start < edge <= end for edge in ends)
            span = f' table:number-columns-spanned="{wide}"' if wide > 1 else ""
            body += f"<table:table-cell{span}><text:p>{text}</text:p></table:table-cell>"
            body += "<table:covered-table-cell/>" * (wide - 1)
        body += "</table:table-row>"
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as package:
        package.writestr("mimetype", "application/vnd.oasis.opendocument.text")
        package.writestr(
            "content.xml",
            f"<office:document-content {NAMES}><office:automatic-styles>{styles}</office:automatic-styles>"
            f"<office:body><office:text><table:table>{columns}{body}</table:table></office:text></office:body>"
            "</office:document-content>",
        )
    return out.getvalue()


WRITERS = {"rtf": rtf, "odt": odt}


@pytest.fixture(params=WRITERS)
def read(request, tmp_path):
    """Reads such a table: its cells with their row, column, height and width, and its passages."""

    def read(rows):
        file = tmp_path / f"table.{request.param}"
        file.write_bytes(WRITERS[request.param](rows))
        doc = doctwill.load(file, include_table_cells=True)
        (table,) = doc.tables
        cells = {
            c["text"]: (c["row"], c["column"], c["rowspan"], c["colspan"])
            for c in table["cells"]
            if c["text"]
        }
        passages = [packet["text"] for item in doctwill.ingest(file) for packet in item.chunks]
        return table["columns"], cells, "\n".join(passages)

    return read


def test_a_heading_with_other_widths_names_the_columns_below(read):
    columns, cells, passages = read(
        [
            ([110, 225, 340, 450], ["Yard", "Plan", "Actual", "Gap"]),
            ([150, 250, 350, 450], ["Mainz", "4711", "4712", "4713"]),
            ([150, 250, 350, 450], ["Gdansk", "4721", "4722", "4723"]),
        ]
    )
    assert columns == 4
    assert cells["Gap"] == (1, 4, 1, 1)
    assert cells["4711"] == (2, 2, 1, 1)
    assert (
        "| Yard | Plan | Actual | Gap |\n| --- | --- | --- | --- |\n| Mainz | 4711 | 4712 | 4713 |"
        in passages
    )


def test_a_group_that_ends_a_little_too_late_does_not_reach_the_next_column(read):
    columns, cells, passages = read(
        [
            ([100, 312, 500], ["", "Spring", "Autumn"]),
            ([100, 200, 300, 400, 500], ["Yard", "Rail", "Road", "Rail", "Road"]),
            ([100, 200, 300, 400, 500], ["Mainz", "4711", "4712", "4713", "4714"]),
        ]
    )
    assert columns == 5
    assert (cells["Spring"], cells["Autumn"]) == ((1, 2, 1, 2), (1, 4, 1, 2))
    assert "| Yard | Spring / Rail | Spring / Road | Autumn / Rail | Autumn / Road |" in passages


def test_a_cell_between_two_edges_keeps_its_column(read):
    # The first row has both edges, however near they are; the second lies near one of them.
    columns, cells, _ = read(
        [
            ([100, 112, 300], ["Yard", "x", "Plan"]),
            ([103, 300], ["Mainz", "4711"]),
        ]
    )
    assert columns == 3
    assert (cells["x"], cells["Plan"]) == ((1, 2, 1, 1), (1, 3, 1, 1))
    assert cells["4711"] == (2, 2, 1, 2)


def test_an_edge_in_the_middle_of_a_cell_is_an_edge_of_its_own(read):
    columns, cells, _ = read(
        [
            ([150, 300], ["Harbour", "Airfreight"]),
            ([100, 200, 300], ["4711", "4712", "4713"]),
        ]
    )
    assert columns == 4
    assert (cells["Harbour"], cells["4712"]) == ((1, 1, 1, 2), (2, 2, 1, 2))


def test_edges_on_both_sides_of_the_place_that_most_rows_have(read):
    rows = [([100, 200, 300], ["Yard", "Plan", "Actual"])]
    for n in range(12):
        moved = 100 + 30 * (n % 3 - 1) * (n % 4 == 0)
        rows.append(([moved, 200, 300], [f"Berth {n}", f"{4700 + n}", f"{5700 + n}"]))
    columns, cells, passages = read(rows)
    assert columns == 3
    assert (cells["Berth 0"], cells["4708"]) == ((2, 1, 1, 1), (10, 2, 1, 1))
    assert "| Berth 8 | 4708 | 5708 |" in passages
