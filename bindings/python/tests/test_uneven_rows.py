"""Rows that end their cells a little apart, as word processors let them, are rows of one table."""

import io
import struct
import subprocess
import sys
import zipfile
from itertools import pairwise

import doctwill
import pytest
from test_office_text import paragraph, word
from test_word_binary import BODY, word_97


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


IN_TABLE = struct.pack("<HB", 0x2416, 1)


def row_end(ends, texts):
    """The end of a row in a Word file: its edges, and twenty bytes for each cell. In a column where a text begins with
    v, a merge down begins, and None goes on with it."""
    flags = [0x20 if text is None else 0x60 * text.startswith("v") for text in texts]
    edges = struct.pack(f"<B{len(ends) + 1}h", len(ends), 0, *(round(20 * end) for end in ends))
    return edges, b"".join(struct.pack("<H18x", flag) for flag in flags)


def doc(rows, end=row_end):
    """The same as a file of Word 97. A row of a table in a cell stands as a list before the texts of that cell, and
    \\r begins a new paragraph of a cell."""
    text, marks = "", []

    def add(ends, texts, depth):
        nonlocal text
        inner = struct.pack("<Hi", 0x6649, depth)
        for cell in texts:
            if isinstance(cell, list):
                for row in cell:
                    add(*row, depth + 1)
                cell = ""
            *above, last = (cell or "").split("\r")
            for line in above:
                text += line + "\r"
                marks.append(IN_TABLE + inner)
            text += last + "\r\x07"[depth == 1]
            marks.append(IN_TABLE + inner + struct.pack("<HB", 0x244B, depth > 1))
        edges, cells, *more = end(ends, ["" if isinstance(cell, list) else cell for cell in texts])
        size = struct.pack("<HH", 0xD608, len(edges + cells) + 1)
        text += "\r\x07"[depth == 1]
        row = struct.pack("<HB", 0x244C, depth > 1) + size + edges + cells + b"".join(more)
        marks.append(IN_TABLE + inner + row)

    for row in rows:
        add(*row, 1)
    marks = [(0, mark) for mark in [*marks, b""]]
    return word_97({BODY: [(text + "End.\r", b"")]}, styles=[(0, "Normal")], marks=marks)


def docx(rows):
    """The same as a DOCX file, with a column for each edge. None is a place that a row leaves out."""
    ends = sorted({0, *(end for row, _ in rows for end in row)})
    widths = (round(20 * (end - start)) for start, end in pairwise(ends))
    body = "<w:tblGrid>" + "".join(f'<w:gridCol w:w="{width}"/>' for width in widths) + "</w:tblGrid>"
    for row, texts in rows:
        cells = left = ""
        for i, (start, end, text) in enumerate(zip([0, *row], row, texts, strict=False)):
            wide = ends.index(end) - ends.index(start)
            if text is None:
                left += f'<w:grid{"After" if i else "Before"} w:val="{wide}"/>'
                continue
            size = f'<w:tcW w:w="{round(20 * (end - start))}" w:type="dxa"/><w:gridSpan w:val="{wide}"/>'
            cells += f"<w:tc><w:tcPr>{size}</w:tcPr>{paragraph(text)}</w:tc>"
        body += f"<w:tr><w:trPr>{left}</w:trPr>{cells}</w:tr>"
    return word(f"<w:tbl>{body}</w:tbl>{paragraph('End.')}")


WRITERS = {"rtf": rtf, "odt": odt, "doc": doc, "docx": docx}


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


def loaded(tmp_path, data, name="table.doc"):
    """The tables of a Word file: their columns, and their cells as `read` gives them."""
    (tmp_path / name).write_bytes(data)
    tables = doctwill.load(tmp_path / name, include_table_cells=True).tables
    places = ("row", "column", "rowspan", "colspan")
    return [
        (table["columns"], {c["text"]: tuple(c[at] for at in places) for c in table["cells"] if c["text"]})
        for table in tables
    ]


def test_a_label_merged_down_keeps_its_rows_in_a_word_file(tmp_path):
    rows = [
        ([110, 225, 340], ["Yard", "Plan", "Actual"]),
        ([150, 250, 350], ["vMainz", "4711", "4712"]),
        ([150, 250, 350], [None, "4721", "4722"]),
        ([140, 240, 340], ["Gdansk", "4731", "4732"]),
    ]
    ((columns, cells),) = loaded(tmp_path, doc(rows))
    assert columns == 3
    assert (cells["vMainz"], cells["4721"], cells["4732"]) == ((2, 1, 2, 1), (3, 2, 1, 1), (4, 3, 1, 1))


def test_a_table_in_a_cell_of_a_word_file_has_edges_of_its_own(tmp_path):
    inner = [([60, 120, 180], ["Crane", "Tons", "Built"]), ([75, 128, 180], ["North", "4731", "4741"])]
    rows = [([220, 400], ["Yard", "Plan"]), ([250, 400], [inner, "4711"]), ([250, 400], ["Gdansk", "4721"])]
    outer, nested = loaded(tmp_path, doc(rows))
    assert (outer[0], outer[1]["4711"], outer[1]["4721"]) == (2, (2, 2, 1, 1), (3, 2, 1, 1))
    assert (nested[0], nested[1]["Tons"], nested[1]["4731"]) == (3, (1, 2, 1, 1), (2, 2, 1, 1))


@pytest.mark.parametrize("damage", ["cells", "edges"])
def test_a_row_of_a_word_file_that_says_too_little_keeps_its_cells(tmp_path, damage):
    def end(ends, texts):
        edges, cells = row_end(ends, texts)
        if texts[0] != "Mainz":
            return edges, cells
        # Word may leave the last cells out. A row that names more edges than it has is damaged.
        return (edges, cells[:20]) if damage == "cells" else (b"\x3f" + edges[1:], b"")

    rows = [
        ([110, 225, 340], ["Yard", "Plan", "Actual"]),
        ([150, 250, 340], ["Mainz", "4711", "4712"]),
        ([150, 250, 340], ["Gdansk", "4721", "4722"]),
    ]
    ((columns, cells),) = loaded(tmp_path, doc(rows, end))
    assert set(cells) == {text for _, texts in rows for text in texts}
    if damage == "cells":
        assert (columns, cells["4711"], cells["4712"]) == (3, (2, 2, 1, 1), (2, 3, 1, 1))


def test_a_row_of_a_docx_file_may_leave_out_places(tmp_path):
    rows = [
        ([8, 110, 225, 328, 340], [None, "Yard", "Plan", "Actual", None]),
        ([100, 210, 340], ["Mainz", "4711", "4712"]),
        ([100, 210, 340], ["Gdansk", "4721", "4722"]),
        ([100, 210, 340], [None, "4731", "4732"]),
        ([100, 210, 340], ["Oslo", "4741", None]),
    ]
    ((columns, cells),) = loaded(tmp_path, docx(rows), "table.docx")
    assert columns == 3
    assert (cells["Yard"], cells["Actual"], cells["4712"]) == ((1, 1, 1, 1), (1, 3, 1, 1), (2, 3, 1, 1))
    # This one begins a whole column later.
    assert (cells["4731"], cells["4732"]) == ((4, 2, 1, 1), (4, 3, 1, 1))


@pytest.mark.parametrize("n", [600, 1500])
def test_a_docx_file_whose_rows_leave_out_many_columns(tmp_path, n):
    def row(*cells, left=0):
        gap = f'<w:trPr><w:gridBefore w:val="{left}"/></w:trPr>' if left else ""
        width = '<w:tcW w:w="900" w:type="dxa"/>'
        cells = (
            f'<w:tc><w:tcPr>{width}<w:gridSpan w:val="{wide}"/></w:tcPr>{paragraph(text)}</w:tc>'
            for wide, text in cells
        )
        return f"<w:tr>{gap}{''.join(cells)}</w:tr>"

    rows = row((n // 2, "Berth"), (n - n // 2, "Boat"), (1, "Crew")) + row((1, "4 people"), left=n) * 1000
    file = tmp_path / "table.docx"
    file.write_bytes(word(f"<w:tbl>{rows}</w:tbl>{paragraph('End.')}"))
    # On Linux `ru_maxrss` begins with the peak of the program that starts this one, which is pytest.
    read = (
        "import resource, sys, doctwill\n"
        "table = doctwill.load(sys.argv[1], include_table_cells=True, max_cells=2_000_000).tables[0]\n"
        "last = table['cells'][-1]\n"
        "print(table['rows'], last['row'], last['column'], last['text'], len(table['cells']))\n"
        # The peak of this process alone. On Linux getrusage() starts with that of the process that started it.
        "peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss // 2**10\n"
        "if sys.platform == 'linux':\n"
        "    peak = next(int(line.split()[1]) for line in open('/proc/self/status') if line.startswith('VmHWM'))\n"
        "print(peak // 2**10)\n"
    )
    run = subprocess.run([sys.executable, "-c", read, file], capture_output=True, text=True, check=True)
    places, memory = run.stdout.splitlines()
    assert places == f"1001 1001 {n + 1} 4 people 1003"
    # A cell for each column that a row leaves out took 480 MB for 600 columns, and more than one GB for 1,500.
    assert int(memory) < 250


def test_a_cell_may_be_as_wide_as_a_number_allows(tmp_path):
    """Such a width also marks the columns that a row leaves out."""
    width = f'<w:tcW w:w="{2**31 - 1}" w:type="dxa"/>'
    row = "".join(f"<w:tc><w:tcPr>{width}</w:tcPr>{paragraph(text)}</w:tc>" for text in ("Boat", "Crew"))
    file = tmp_path / "table.docx"
    file.write_bytes(word(f"<w:tbl><w:tr>{row}</w:tr><w:tr>{row}</w:tr></w:tbl>{paragraph('End.')}"))
    assert doctwill.load(file).content.count("| Boat | Crew |") == 2
