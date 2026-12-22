"""In a table with merged cells, `load()` and `convert()` mark the headings with <th>, and only those: the rows that name
the columns, and titles over the whole width right above them."""

import io
import re
import zipfile

import doctwill
import pytest

VALUES = [["Ulm", 5, 6], ["Hof", 7, 8], ["Jena", 9, 4]]
FORM = [["Name:", "Hofmann", None], ["Born:", "1971", None], ["Town:", "Ulm", None]]
# The rows, which of them name the columns, which are marked, and the merged cells: row, column, rows, columns.
TABLES = {
    "groups": (
        [["Site", "Sales", None], [None, "2023", "2024"], *VALUES],
        [1, 2],
        [1, 2],
        [(1, 1, 2, 1), (1, 2, 1, 2)],
    ),
    "title": (
        [["Sales by site", None, None], ["Site", "Spring", "Autumn"], *VALUES],
        [2],
        [1, 2],
        [(1, 1, 1, 3)],
    ),
    "titles and groups": (
        [
            ["Sales", None, None],
            ["All sites", None, None],
            ["Site", "Tons", None],
            [None, "2023", "2024"],
            *VALUES,
        ],
        [3, 4],
        [1, 2, 3, 4],
        [(1, 1, 1, 3), (2, 1, 1, 3), (3, 1, 2, 1), (3, 2, 1, 2)],
    ),
    # A title over some of the columns only
    "short title": (
        [["Sales by site", None, ""], ["Site", "Spring", "Autumn"], *VALUES],
        [2],
        [2],
        [(1, 1, 1, 2)],
    ),
    # Labels and values, and nothing that names the columns.
    "form": (FORM, [], [], [(1, 2, 1, 2)]),
}
NS = " ".join(
    f'xmlns:{n}="urn:oasis:names:tc:opendocument:xmlns:{n}:1.0"' for n in ("office", "table", "text")
)


def html(rows, merges):
    size = {(r, c): f' rowspan="{down}" colspan="{across}"' for r, c, down, across in merges}
    body = "".join(
        "<tr>"
        + "".join(f"<td{size.get((r, c), '')}>{v}</td>" for c, v in enumerate(row, 1) if v is not None)
        + "</tr>"
        for r, row in enumerate(rows, 1)
    )
    return f"<html><body><p>Report</p><table>{body}</table></body></html>".encode()


def document(kind, rows, merges):
    """A text or a sheet of OpenDocument, with the covered cells that such a file has."""
    size = {
        (r, c): f' table:number-rows-spanned="{down}" table:number-columns-spanned="{across}"'
        for r, c, down, across in merges
    }
    body = ""
    for r, row in enumerate(rows, 1):
        cells = ""
        for c, value in enumerate(row, 1):
            if value is None:
                cells += "<table:covered-table-cell/>"
                continue
            number = f'float" office:value="{value}' if isinstance(value, int) else "string"
            cells += (
                f'<table:table-cell office:value-type="{number}"{size.get((r, c), "")}>'
                f"<text:p>{value}</text:p></table:table-cell>"
            )
        body += f"<table:table-row>{cells}</table:table-row>"
    name = {"ods": "spreadsheet", "odt": "text"}[kind]
    columns = f'<table:table-column table:number-columns-repeated="{len(rows[0])}"/>'
    content = (
        f"<office:document-content {NS}><office:body><office:{name}>"
        f'<table:table table:name="Sales">{columns}{body}</table:table>'
        f"</office:{name}></office:body></office:document-content>"
    )
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as file:
        file.writestr("mimetype", f"application/vnd.oasis.opendocument.{name}")
        file.writestr("content.xml", content)
    return out.getvalue()


def marked(text):
    """The rows with <th> cells, counted from one. No row has both kinds of cells."""
    kinds = [set(re.findall("<(t[dh])", row)) for row in re.findall("<tr>(.*?)</tr>", text)]
    assert all(len(kind) == 1 for kind in kinds)
    return [n for n, kind in enumerate(kinds, 1) if kind == {"th"}]


@pytest.mark.parametrize("kind", ["html", "ods", "odt"])
@pytest.mark.parametrize("name", TABLES)
def test_the_headings_are_marked_and_nothing_else(tmp_path, kind, name):
    rows, names, headings, merges = TABLES[name]
    path = tmp_path / f"t.{kind}"
    path.write_bytes(html(rows, merges) if kind == "html" else document(kind, rows, merges))
    for style in ("minimal_html", "styled_html"):
        doc = doctwill.load(path, table_style=style)
        assert doc.tables[0]["header_rows"] == names
        assert marked(doc.content) == headings
        # Each block of the table still begins and ends with its row.
        (table,) = doc.tables
        content = doc.content.encode()
        blocks = [
            content[block["start"] : block["end"]].decode()
            for block in doc.blocks[table["start_block"] : table["end_block"]]
        ]
        assert len(blocks) == len(rows)
        assert all(re.fullmatch("(<table.*>\n)?<tr>.*</tr>(\n</table>)?", block) for block in blocks)
    assert marked(doctwill.convert(path, to="html")) == headings


def test_a_title_that_the_page_calls_a_heading_stays_one():
    head = (
        '<thead><tr><th colspan="2">Sales by site</th><th>Tons</th></tr>'
        "<tr><th>Site</th><th>Spring</th><th>Autumn</th></tr></thead>"
    )
    rows = "".join("<tr>" + "".join(f"<td>{cell}</td>" for cell in row) + "</tr>" for row in VALUES)
    doc = doctwill.load_bytes("t.html", f"<html><body><table>{head}{rows}</table></body></html>".encode())
    assert marked(doc.content) == [1, 2]


def test_a_part_of_a_sheet_that_has_its_names_from_the_table_above_has_no_heading():
    rows = [
        ["Agency", "Granted", "Refused"],
        ["Farming", None, None],
        ["Seeds", 1, 2],
        ["Soil", 3, 4],
        [None, None, None],
        [None, None, None],
        ["Justice", None, None],
        ["Courts", 11, 21],
        ["Police", 12, 22],
        ["Prisons", 13, 23],
    ]
    doc = doctwill.load_bytes("t.ods", document("ods", rows, [(2, 1, 1, 3), (7, 1, 1, 3)]))
    first, second = doc.tables
    assert (first["header_rows"], second["header_rows"], second["header_table"]) == ([1], [], 0)
    one, two = re.findall("<table>.*?</table>", doc.content, re.DOTALL)
    assert (marked(one), marked(two)) == ([1], [])


def test_a_grid_of_markdown_has_no_tags():
    rows, names, _, merges = TABLES["groups"]
    doc = doctwill.load_bytes("t.html", html(rows, merges), table_style="markdown_grid")
    assert doc.tables[0]["header_rows"] == names
    assert "<th" not in doc.content and "<td" not in doc.content


@pytest.mark.parametrize(("name", "top"), [("title", 1), ("groups", 0), ("titles and groups", 2)])
def test_each_part_of_a_saved_table_has_the_names_of_its_values(name, top):
    """`split_table_text()` reads the headings from the tags. It fills its passages and says each title once in them."""
    rows, _, headings, merges = TABLES[name]
    rows = rows[: len(headings)] + [[f"Town {n}", n, n + 100] for n in range(60)]
    text = doctwill.load_bytes("t.html", html(rows, merges)).content
    parts = doctwill.split_table_text(text, max_size=600, measure=len, split_text=lambda text: [text])[1:]
    spring, autumn = {
        "title": ("Spring", "Autumn"),
        "groups": ("Sales / 2023", "Sales / 2024"),
        "titles and groups": ("Tons / 2023", "Tons / 2024"),
    }[name]
    for n in range(60):
        row = f"R{len(headings) + n + 1}C"
        line = f"Site {row}1=Town {n} | {spring} {row}2={n} | {autumn} {row}3={n + 100}"
        assert sum(line in part.split("\n") for part in parts) == 1, line
    assert all(500 < len(part) <= 600 for part in parts[:-1]) and len(parts[-1]) <= 600
    for title in [row[0] for row in rows[:top]]:
        assert all(part.count(f"={title}\n") == 1 for part in parts)
