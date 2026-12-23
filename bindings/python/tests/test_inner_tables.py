"""A table inside a cell of another table: its passages say in which row and column it stands."""

import re
import time
import zipfile
from html.parser import HTMLParser
from pathlib import Path

import doctwill
import pytest

NS = " ".join(
    f'xmlns:{n}="urn:oasis:names:tc:opendocument:xmlns:{n}:1.0"' for n in ("office", "table", "text")
)


KINDS = ["html", "odt", "rtf"]


def inner(town):
    return [["Quarter", "Coal"], *([f"{town} quarter {n}", 10 * n] for n in range(1, 5))]


# A table in a cell is one of its own. The label `North` covers two rows.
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


def rtf(rows, depth=1):
    """A row of a table in a cell has marks of its own, and its edges stand behind it."""
    text, covered = "", 0
    for row in rows:
        kept, cells = [r"\clvmrg"] * (covered > 0), [""] * (covered > 0)
        covered -= 1
        for cell in row:
            value, tall = cell if isinstance(cell, tuple) else (cell, 1)
            covered = max(covered, tall - 1)
            kept.append(r"\clvmgf" * (tall > 1))
            cells.append(value)
        edges = "".join(f"{keep}\\cellx{2400 // depth * n}" for n, keep in enumerate(kept, 1))
        end, shown = r"\cell" if depth == 1 else r"\nestcell", ""
        for value in cells:
            inner = isinstance(value, list)
            shown += rtf(value, depth + 1) if inner else ""
            shown += rf"\pard\intbl\itap{depth} {'' if inner else value}{end}" + "\n"
        nested = rf"{{\*\nesttableprops\trowd{edges}\nestrow}}{{\nonesttables\par}}"
        text += rf"\trowd{edges}{shown}\row" if depth == 1 else shown + nested
    return text


def write(path, rows):
    """A bar in a cell begins another line of it."""
    if path.suffix == ".rtf":
        table = rtf(rows).replace("|", r"\line ")
        path.write_text(rf"{{\rtf1\ansi\pard\outlinelevel0 Ports\par {table}\pard End.\par}}")
        return path
    if path.suffix == ".html":
        table = html(rows).replace("|", "<br>")
        path.write_text(f"<html><body><h1>Ports</h1>{table}<p>End.</p></body></html>")
        return path
    table = odt(rows).replace("|", "<text:line-break/>")
    body = f'<text:h text:outline-level="1">Ports</text:h>{table}<text:p>End.</text:p>'
    with zipfile.ZipFile(path, "w") as file:
        file.writestr("mimetype", "application/vnd.oasis.opendocument.text")
        content = f"<office:body><office:text>{body}</office:text></office:body>"
        file.writestr("content.xml", f"<office:document-content {NS}>{content}</office:document-content>")
    return path


def passages(path, size=4096):
    return [chunk for item in doctwill.ingest(path, chunk_size=size) for chunk in item.chunks]


@pytest.mark.parametrize("kind", KINDS)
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
    row = "".join(f"<td>Port {n}</td><td>{html([['Ton', 'Day'], [n, 4], [n, 5]])}</td>" for n in range(4000))
    path = tmp_path / "t.html"
    path.write_text(f"<html><body><table><tr>{names}</tr><tr>{row}</tr></table></body></html>")
    found = "\n".join(chunk["text"] for chunk in passages(path))
    # The labels next to a table count, together no more than a title.
    (title,) = re.findall(r"^(.*)\n\| Ton \| Day \|\n\| --- \| --- \|\n\| 3999 \|", found, re.MULTILINE)
    assert title.endswith("› Port 3998 › Port 3999") and len(title) <= 120


def test_the_cells_around_many_tables_are_found_without_reading_all_others(tmp_path):
    count, path = 16_000, tmp_path / "t.html"
    inner = "<table><tr><td>Ton<td>Day<tr><td>{0}<td>4<tr><td>{0}<td>5</table>"
    row = f"<tr><td>Port {{0}}{inner}<td>{{0}}"
    path.write_text(f"<table>{''.join(map(row.format, range(count)))}</table>")
    start = time.process_time()
    (item,) = doctwill.ingest(path)
    # Several of them share a passage.
    tables = [data for c in item.chunks for data in (c["data"], *c["data"].get("further", ()))]
    inside = [data for data in tables if data["parent_cell"]]
    assert time.process_time() - start < 6
    assert [data["parent_text"] for data in inside] == [f"Port {n}" for n in range(count)]


# Each row says by itself what it is: a single one, one line below the other, names with a value each, and
# entries behind their marks.
LISTS = [
    ([["", "Rope", "blue"]], "Rope\tblue"),
    ([["Anna"], ["Bo"]], "Anna<br>Bo"),
    ([["Size", "30 m"], ["Colour", "blue"]], "Size\t30 m<br>Colour\tblue"),
    ([["a.", "Rope", "new"], ["b.", "Chain", "old"]], "a.\tRope\tnew<br>b.\tChain\told"),
    ([["[ ]", "Rope", "new"], ["[x]", "Chain", "old"]], "[ ]\tRope\tnew<br>[x]\tChain\told"),
    # The text of an entry goes on in the next row, or in the next line.
    ([["1.", "Rope"], ["", "for the mast"]], "1.\tRope<br>for the mast"),
    ([["1.", "Rope|for the mast"], ["2.", "Chain"]], "1.\tRope<br>for the mast<br>2.\tChain"),
    # A tab would tie `new` to the last line of the text before it.
    ([["", "Rope|for the mast", "new"]], "Rope<br>for the mast<br>new"),
]


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize(("rows", "shown"), LISTS)
def test_a_small_list_in_a_cell_gives_lines_of_the_cell(tmp_path, kind, rows, shown):
    """Shops write an article so, with its picture. Behind the end of the order nobody could tell which
    article was ordered once."""
    order = [["Article", "Count", "Price"], [rows, 1, "2.52"], ["Anchor", 2, "8.10"]]
    path = write(tmp_path / f"t.{kind}", order)
    doc = doctwill.load(path)
    assert len(doc.tables) == 1
    assert f"| {shown} | 1 | 2.52 |\n| Anchor | 2 | 8.10 |" in doc.content
    (chunk,) = passages(path)
    assert f"| {shown} | 1 | 2.52 |\n| Anchor | 2 | 8.10 |" in chunk["text"]


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize(
    "rows",
    [
        # The names of the columns say what the values are.
        [["Ship", "Crew", "Load"], ["Anna", 4, 70], ["Bo", 5, 80]],
        [["Ship", "Crew"], ["Anna", 4], ["Bo", 5]],
        # The place of an amount tells it from its neighbour.
        [["a.", 12, 13], ["b.", 14, 15]],
        # A label stands beside two rows or two lines, or above an empty cell.
        [[("Crew", 2), "Anna"], ["Bo"]],
        [["Crew", "Anna|Bo"], ["Load", "Tea"]],
        [["Crew", "Anna"], ["", "Bo"], ["Load", "Tea"]],
    ],
)
def test_a_table_in_a_cell_that_needs_its_columns_stays_one(tmp_path, kind, rows):
    path = write(tmp_path / f"t.{kind}", [["Article", "Count"], [rows, 1], ["Anchor", 2]])
    (_, table) = doctwill.load(path, include_table_cells=True).tables
    assert table["parent_cell"] == {"table_index": 0, "row": 2, "column": 1}
    assert table["columns"] == len(rows[0])


@pytest.mark.parametrize("head", ["<caption>Crew</caption>", "<tr><th>Crew</th></tr>"])
def test_a_table_in_a_cell_that_the_page_names_stays_one(tmp_path, head):
    path = tmp_path / "t.html"
    crew = f"<table>{head}<tr><td>Anna</td></tr><tr><td>Bo</td></tr></table>"
    path.write_text(f"<table><tr><td>Ship</td><td>Who</td></tr><tr><td>Elbe</td><td>{crew}</td></tr></table>")
    assert len(doctwill.load(path).tables) == 2


def test_the_lines_of_a_list_stand_where_it_does(tmp_path):
    path = tmp_path / "t.html"
    lists = [html([[name, "4"], ["Colour", "blue"]]) for name in ("Size", "Length")]
    cell = f"<p>Rope</p>{lists[0]}<p>or</p>{lists[1]}<p>Paid.</p>"
    names = "<tr><td>Article</td><td>Count</td></tr>"
    path.write_text(f"<table>{names}<tr><td>{cell}</td><td>1</td></tr></table>")
    doc = doctwill.load(path)
    lines = "Rope<br>Size\t4<br>Colour\tblue<br>or<br>Length\t4<br>Colour\tblue<br>Paid."
    assert f"| {lines} | 1 |" in doc.content and len(doc.tables) == 1


class Grids(HTMLParser):
    """The tables of a page as rows of cells, each a list of its texts and of the tables in it."""

    def __init__(self, page):
        super().__init__()
        self.open, self.tables = [], []
        self.feed(page)

    def handle_starttag(self, tag, attrs):
        if tag == "table":
            table = []
            (self.open[-1][-1][-1] if self.open else self.tables).append(table)
            self.open.append(table)
        elif tag == "tr":
            self.open[-1].append([])
        elif tag in ("td", "th"):
            self.open[-1][-1].append([])

    def handle_endtag(self, tag):
        if tag == "table":
            self.open.pop()

    def handle_data(self, text):
        if self.open and text.strip():
            self.open[-1][-1][-1].append(text.strip())


def grid(rows):
    """The same for rows as `write` takes them."""
    texts = [[cell[0] if isinstance(cell, tuple) else cell for cell in row] for row in rows]
    return [[[grid(text) if isinstance(text, list) else str(text)] for text in row] for row in texts]


@pytest.mark.parametrize("kind", KINDS)
def test_a_page_has_the_table_in_its_cell(tmp_path, kind):
    path = write(tmp_path / f"t.{kind}", PORTS)
    assert Grids(doctwill.convert(path, to="html")).tables == [grid(PORTS)]
    # Markdown and plain text have no tables in cells: they come behind the one around them.
    lines = doctwill.convert(path, to="text").split("\n")
    assert lines.index("South\tGenoa\t31") < lines.index("Quarter\tCoal")


def test_a_text_two_tables_and_one_further_in_stand_in_one_cell(tmp_path):
    depots = [["Depot", "Tons", "Trade"], ["A", 4, "none"], ["B", 5, inner("Lucca")]]
    named = html(depots).replace("<table>", "<table><caption>Depots of Genoa</caption>", 1)
    path = write(tmp_path / "t.html", PORTS)
    text = path.read_text().replace(html(inner("Genoa")), f"Since 1901{html(inner('Genoa'))}{named}")
    path.write_text(text)
    (table,) = Grids(doctwill.convert(path, to="html")).tables
    held = ["Since 1901", grid(inner("Genoa")), "Depots of Genoa", grid(depots)]
    assert table[3] == [["South"], ["Genoa"], ["31"], held]
    etree = pytest.importorskip("lxml.etree")
    schema = etree.XMLSchema(etree.parse(str(Path(__file__).parents[3] / "docs" / "convert.xsd")))
    root = etree.fromstring(doctwill.convert(path, to="xml").encode())
    assert schema.validate(root), schema.error_log.last_error
    (outer,) = root.iterfind("section/table")
    cell = outer[3][3]
    assert (cell.text, [part.tag for part in cell]) == ("Since 1901\n", ["table", "p", "table"])
    assert cell[1].text == "Depots of Genoa" and cell[2][2][2][0][0][0].text == "Quarter"


def test_a_page_has_tables_in_each_other_to_a_limit(tmp_path):
    """The one that stands too deep comes behind the others, with those in its cells."""
    rows, towns = inner("Ulm"), [f"Town {n}" for n in range(60)]
    for town in reversed(towns):
        rows = [["Name", "Trade"], [town, rows]]
    path = write(tmp_path / "t.odt", rows)
    assert len(doctwill.load(path).tables) == 61
    page, most = doctwill.convert(path, to="html"), 0
    opened = 0
    for tag in re.findall("</?table>", page):
        opened += 1 if tag == "<table>" else -1
        most = max(most, opened)
    assert (opened, most, page.count("<table>")) == (0, 33, 61)
    assert re.findall(r"Town \d+", page) == towns
