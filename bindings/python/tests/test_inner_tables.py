"""A table inside a cell of another table: its passages say in which row and column it stands."""

import re
import time
import zipfile

import doctwill
import pytest

NS = " ".join(
    f'xmlns:{n}="urn:oasis:names:tc:opendocument:xmlns:{n}:1.0"' for n in ("office", "table", "text")
)


def inner(town):
    return [["Quarter", "Coal"], *([f"{town} quarter {n}", 10 * n] for n in range(1, 5))]


# A list in a cell is a table of its own. The label `North` covers two rows.
PORTS = [
    ["Region", "Port", "Ships", "Trade"],
    [("North", 2), "Bergen", 12, inner("Bergen")],
    ["Tromso", 7, inner("Tromso")],
    ["South", "Genoa", 31, inner("Genoa")],
]


def html(rows):
    text = "<table>"
    for row in rows:
        text += "<tr>"
        for cell in row:
            value, tall = cell if isinstance(cell, tuple) else (cell, 1)
            text += f'<td rowspan="{tall}">{html(value) if isinstance(value, list) else value}</td>'
        text += "</tr>"
    return text + "</table>"


def odt(rows):
    width = max(map(len, rows))
    text = f'<table:table><table:table-column table:number-columns-repeated="{width}"/>'
    covered = 0
    for row in rows:
        text += "<table:table-row>" + "<table:covered-table-cell/>" * (covered > 0)
        covered -= 1
        for cell in row:
            value, tall = cell if isinstance(cell, tuple) else (cell, 1)
            covered = max(covered, tall - 1)
            held = odt(value) if isinstance(value, list) else f"<text:p>{value}</text:p>"
            text += f'<table:table-cell table:number-rows-spanned="{tall}">{held}</table:table-cell>'
        text += "</table:table-row>"
    return text + "</table:table>"


def write(path, rows):
    if path.suffix == ".html":
        path.write_text(f"<html><body><h1>Ports</h1>{html(rows)}<p>End.</p></body></html>")
        return path
    body = f'<text:h text:outline-level="1">Ports</text:h>{odt(rows)}<text:p>End.</text:p>'
    with zipfile.ZipFile(path, "w") as file:
        file.writestr("mimetype", "application/vnd.oasis.opendocument.text")
        content = f"<office:body><office:text>{body}</office:text></office:body>"
        file.writestr("content.xml", f"<office:document-content {NS}>{content}</office:document-content>")
    return path


def passages(path, size=4096):
    return [chunk for item in doctwill.ingest(path, chunk_size=size) for chunk in item.chunks]


@pytest.mark.parametrize("kind", ["html", "odt"])
def test_each_passage_of_a_table_in_a_cell_names_its_row_and_column(tmp_path, kind):
    path = write(tmp_path / f"t.{kind}", PORTS)
    for size in (4096, 120):
        found = passages(path, size)
        for region, town in (("North", "Bergen"), ("North", "Tromso"), ("South", "Genoa")):
            for n in range(1, 5):
                (chunk,) = [c for c in found if f"| {town} quarter {n} | {10 * n} |" in c["text"]]
                lines = chunk["text"].split("\n")
                at = lines.index(f"| {town} quarter {n} | {10 * n} |")
                titles = [line for line in lines[:at] if "›" in line]
                # Behind the heading of the page, where the passage gives it
                assert titles[-1].removeprefix("# Ports › ") == f"{region} › {town} › Trade", chunk["text"]
    # So does each search unit.
    units = [unit["excerpt"] for chunk in passages(path, 120) for unit in chunk.units]
    assert all("Genoa › Trade" in unit for unit in units if "Genoa quarter" in unit)
    # The document itself is as before.
    assert "›" not in doctwill.load(path).content


def test_a_table_inside_of_one_inside_says_both_places(tmp_path):
    deep = [["Ship", "Load"], ["Anna", [["Crate", "Weight"], ["Tea", 7], ["Silk", 9]]]]
    path = write(tmp_path / "t.html", [["Port", "Ships"], ["Bergen", deep], ["Genoa", "none"]])
    (text,) = [c["text"] for c in passages(path) if "| Silk | 9 |" in c["text"]]
    assert "Bergen › Anna\n" in text


@pytest.mark.parametrize(
    ("rows", "title"),
    [
        # A single row lays out a page: its texts name nothing.
        ([["Menu", inner("Ulm")]], None),
        # An amount and a long text are no labels.
        (
            [["Port", "Tons", "Note", "Trade"], ["Ulm", 5, "far " * 40, inner("Ulm")], ["Hof", 6, "", ""]],
            "Ulm › Trade",
        ),
        # Nor are several amounts in one cell.
        (
            [["Port", "Tons", "Share", "Trade"], ["Ulm", "5", "1,10E+001 111,00%", inner("Ulm")], ["Hof"]],
            "Ulm › Trade",
        ),
        # The first pair is a label and its value, as the others are: the label says it all.
        ([["When", "Friday 27 May"], ["Who", inner("Ulm")], ["Where", "Oslo"]], "Who"),
        # Nothing at the left, and no names.
        ([[inner("Ulm"), "Ulm"], [inner("Hof"), "Hof"]], None),
        # Labels alone
        ([["Trade:", inner("Ulm")], ["Town:", "Ulm"], ["Since:", "1901"]], "Trade:"),
    ],
)
def test_only_short_texts_that_say_something_are_repeated(tmp_path, rows, title):
    path = write(tmp_path / "t.html", rows)
    (text,) = [c["text"] for c in passages(path) if "Ulm quarter 3" in c["text"]]
    before = text[: text.index("| Quarter | Coal |")].strip().split("\n")
    if title:
        assert before[-1].removeprefix("# Ports › ") == title, text
    else:
        assert "›" not in text and (before[-1] == "# Ports" or before[-1].startswith("|")), text


def test_a_row_full_of_tables_takes_no_longer_than_its_cells(tmp_path):
    """The labels of a row are read once for all the tables in it."""
    names = "<td>Port</td><td>Trade</td>" * 4000
    row = "".join(f"<td>Port {n}</td><td><table><tr><td>a{n}</td></tr></table></td>" for n in range(4000))
    path = tmp_path / "t.html"
    path.write_text(f"<html><body><table><tr>{names}</tr><tr>{row}</tr></table></body></html>")
    found = "\n".join(chunk["text"] for chunk in passages(path))
    # The labels next to a table count, together no more than a title.
    (title,) = re.findall(r"^(.*)\n\| a3999 \|", found, re.MULTILINE)
    assert title.endswith("› Port 3998 › Port 3999") and len(title) <= 120


def test_the_cells_around_many_tables_are_found_without_reading_all_others(tmp_path):
    count, path = 16_000, tmp_path / "t.html"
    inner = "<table><tr><td>Ton<td>Day<tr><td>{0}<td>4<tr><td>{0}<td>5</table>"
    row = f"<tr><td>Port {{0}}{inner}<td>{{0}}"
    path.write_text(f"<table>{''.join(map(row.format, range(count)))}</table>")
    start = time.process_time()
    (item,) = doctwill.ingest(path)
    inside = [c["data"] for c in item.chunks if c["data"]["parent_cell"]]
    assert time.process_time() - start < 6
    assert [data["parent_text"] for data in inside] == [f"Port {n}" for n in range(count)]
