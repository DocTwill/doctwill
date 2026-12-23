"""The charts of old workbooks in the text and in the passages, on files made here.

They come as those of later workbooks: a heading, a line with the place, the axes and the sources, and the values in a
table. Excel draws a chart from the cells that it names. So these count, and the values that the chart keeps itself
only where the workbook does not hold the cells.
"""

import io
import json
import re
import struct

import doctwill
import pytest
from test_old_workbooks import BOF, DAY, STOCK, book, cell, drawn, placed, places, rows, series, stands, text
from test_raised_text import FONTS
from test_xls_shapes import box

RULE = "| --- | --- | --- |"


def lying(sheet, top, bottom, column):
    """Cells of a column, by the place of their sheet in the list of those that formulas name."""
    return b"\x3b" + struct.pack("<5H", sheet, top, bottom, column, column)


def prices(sheet=0, last=2, trends=(), **options):
    """A chart of the prices and counts of the stock, and the lines through its points."""
    names = (2, lying(sheet, 1, last, 0))
    lines = [
        series(name, (1, lying(sheet, 1, last, c)), names, order=c - 1, number=c - 1, count=last)
        for c, name in enumerate(STOCK[0][1:], 1)
    ]
    return drawn(*lines, *trends, **options)


def trend(parent, kind, order=1, *, name=None, shows=(0, 0)):
    """A line through the points of a series, which is counted from one. In the file it is a series of its own.
    `shows` says whether its equation stands beside it, and how well it fits."""
    return [
        (0x1003, struct.pack("<6H", 3, 1, 0, 0, 1, 0)),
        (0x1033, b""),
        (0x1051, struct.pack("<BBHHH", 0, 1, 0, 0, 0)),
        *([(0x100D, b"\0\0" + text(name, "<B"))] if name else []),
        (0x104A, struct.pack("<H", parent)),
        (0x104B, struct.pack("<BBd2B2d", kind, order, 0, *shows, 0, 0)),
        (0x1034, b""),
    ]


def words(about, said, number=0, *, flags=0, font=None, runs=()):
    """A text of a chart: its title (1), that of an axis (2, 3) or what stands beside a series (4), which is counted
    from zero. 0x10 among the flags says that Excel writes it itself."""
    looks = [(0x1026, struct.pack("<H", font))] if font is not None else []
    if runs:
        own = b"".join(struct.pack("<HH", *run) for run in runs)
        looks.append((0x1050, struct.pack("<H", len(runs)) + own))
    return [
        (0x1025, bytes(24) + struct.pack("<H", flags) + bytes(6)),
        (0x1033, b""),
        *looks,
        (0x100D, b"\0\0" + text(said, "<B")),
        (0x1027, struct.pack("<3H", about, number, 0xFFFF)),
        (0x1034, b""),
    ]


def kept(kind, *columns):
    """What a chart keeps itself: the values (1) or the names of the categories (2) of its series."""
    values = [cell(r, c, value) for c, column in enumerate(columns) for r, value in enumerate(column)]
    return [(0x1065, struct.pack("<H", kind)), *values]


def hidden_row(row):
    return (0x0208, struct.pack("<8H", row, 0, 4, 255, 0, 0, 0x20, 15))


def hidden_column(column):
    return (0x007D, struct.pack("<6H", column, column, 0, 0, 1, 0))


def ingest(tmp_path, data, name="lager.xls"):
    path = tmp_path / name
    path.write_bytes(data)
    (given,) = doctwill.ingest(path)
    return given


def told(tmp_path, data):
    """Everything that somebody gets of a file: the text with what it says about it, and the passages."""
    doc, given = doctwill.load_bytes("lager.xls", data), ingest(tmp_path, data)
    return json.dumps([doc.to_dict(), [dict(chunk) for chunk in given.chunks]], ensure_ascii=False)


def test_a_chart_is_a_table_of_the_values_that_it_shows(tmp_path):
    data = book(("Lager", 0, [*rows(STOCK), *placed(prices(title="Stock in May"))]), tail=places(0))
    doc = doctwill.load_bytes("lager.xls", data, include_table_cells=True)
    chart = f"""## Column chart: Stock in May

Chart, Lager!G2:J10. Categories: Lager!$A$2:$A$3. Values: Price Lager!$B$2:$B$3; Count Lager!$C$2:$C$3.

| Category | Price | Count |
{RULE}
| Bolt | 2.5 | 4 |
| Nut | 0.5 | 30 |"""
    assert (
        doc.content
        == f"# Lager\n\n| Part | Price | Count |\n{RULE}\n| Bolt | 2.5 | 4 |\n| Nut | 0.5 | 30 |\n\n{chart}"
    )
    (record,) = doc.metadata["charts"]
    assert (record["kind"], record["title"]) == ("column", "Stock in May")
    assert record["source"] == {"type": "sheet", "sheet": "Lager", "row": 2}
    assert [(line["name"], line["values"], line["points"]) for line in record["series"]] == [
        ("Price", "Lager!$B$2:$B$3", 2),
        ("Count", "Lager!$C$2:$C$3", 2),
    ]
    (number,) = record["tables"]
    assert doc.tables[number]["headers"] == ["Category", "Price", "Count"]
    # The passage of a chart holds all of it, and an index gets it as one text.
    given = ingest(tmp_path, data)
    (passage,) = [chunk for chunk in given.chunks if chunk["kind"] == "chart"]
    assert (passage["category"], passage["context"]) == ("media", ["Lager", "Column chart: Stock in May"])
    assert passage["text"].endswith(chart.split("\n\n", 1)[1].replace("\n\n", "\n"))
    assert {place["sheet"] for place in passage["evidence"]} == {"Lager"}
    (unit,) = [unit for unit, _ in given.records() if "Stock in May" in unit]
    assert all(word in unit for word in ("Lager!G2:J10", "Bolt", "Nut", "Price", "Count"))


@pytest.mark.parametrize("visible", [True, False])
def test_a_chart_reads_as_in_a_later_workbook(tmp_path, visible):
    """The same cells, hidden rows and columns and series, once written by another program for Excel 2007."""
    writer = pytest.importorskip("xlsxwriter")
    table = [
        ["Town", "2023", "2024", "2025"],
        ["Oslo", 1, 7, 5],
        ["Secret", 2, 1, 2],
        ["Rome", 3, None, 6.25],
        ["Turku", 4, 9, 8],
    ]
    with writer.Workbook(tmp_path / "new.xlsx") as out:
        sheet = out.add_worksheet("My towns")
        for r, line in enumerate(table):
            sheet.write_row(r, 0, line)
        sheet.set_row(2, None, None, {"hidden": True})
        sheet.set_column("B:B", None, None, {"hidden": True})
        chart = out.add_chart({"type": "column"})
        for c in (1, 2, 3):
            areas = {"categories": ["My towns", 1, 0, 4, 0], "values": ["My towns", 1, c, 4, c]}
            chart.add_series({"name": table[0][c], **areas})
        chart.set_title({"name": "People * by town"})
        if not visible:
            chart.show_hidden_data()
        sheet.insert_chart("G2", chart)
    lines = [
        series(table[0][c], (1, lying(0, 1, 4, c)), (2, lying(0, 1, 4, 0)), order=c, number=c, count=4)
        for c in (1, 2, 3)
    ]
    chart = drawn(*lines, title="People * by town", visible=visible)
    sheet = [hidden_row(2), hidden_column(1), *rows(table), *placed(chart)]
    old = book(("My towns", 0, sheet), tail=places(0))

    def same(words):
        return re.sub(r"Chart( 1)?, 'My towns'!\w+:\w+\.", "Chart.", words)

    new = doctwill.load(tmp_path / "new.xlsx")
    assert same(doctwill.load_bytes("old.xls", old).content) == same(new.content)
    assert ("Secret" in new.content) is not visible and "| Rome |" in new.content
    (new,) = doctwill.ingest(tmp_path / "new.xlsx")
    # In a passage only the signs around the cells differ, as they do for the cells of a sheet.
    passages = [
        [same(re.sub(r"[ |]+", " ", unit["text"])) for unit in chunk.units]
        for given in (ingest(tmp_path, old), new)
        for chunk in given.chunks
        if chunk["kind"] == "chart"
    ]
    assert len(passages) == 2 and passages[0] == passages[1] and "People * by town" in passages[0][0]


@pytest.mark.parametrize("own", [True, False])
def test_the_cells_count_and_not_older_copies(tmp_path, own):
    """A program that changes a cell does not always change the copy of it in a chart."""
    copies = [*kept(1, [0, 0], [0, 0]), *kept(2, ["old bolt", "old nut"], ["old bolt", "old nut"])]
    chart = prices(title="Stock", kept=copies)
    sheets = (
        [("Lager", 0, [*rows(STOCK), *placed(chart)])]
        if own
        else [("Lager", 0, rows(STOCK)), ("Bild", 0, chart)]
    )
    data = book(*sheets, tail=places(0))
    drawing = doctwill.load_bytes("lager.xls", data).content.split("## ")[1]
    assert drawing.endswith("| Bolt | 2.5 | 4 |\n| Nut | 0.5 | 30 |") and "old" not in drawing
    with doctwill.read_workbook(data, filename="lager.xls") as opened:
        (found,) = opened.sheets[-1].charts
        assert [line.values for line in found.series] == [(2.5, 0.5), (4, 30)]
        assert found.series[0].categories == ("Bolt", "Nut")


def test_copies_count_where_the_workbook_has_no_cells():
    """Of cells in another file a chart shows what it has kept."""
    copies = [*kept(1, [7, 8.5], [5, 6]), *kept(2, *[["North", "South"]] * 2)]
    links = [
        (0x01AE, struct.pack("<H", 1) + text("\1\1C\3prices.xls") + text("List")),
        (0x0017, struct.pack("<H", 1) + struct.pack("<Hhh", 0, 0, 0)),
    ]
    lines = placed(prices(title="Stock", kept=copies))
    doc = doctwill.load_bytes("lager.xls", book(("Lager", 0, lines), tail=links))
    assert doc.content.endswith("| North | 7 | 5 |\n| South | 8.5 | 6 |"), doc.content
    assert "Values: Price [prices.xls]List!$B$2:$B$3; Count [prices.xls]List!$C$2:$C$3." in doc.content
    assert not doc.warnings


@pytest.mark.parametrize("known", [0, 361])
def test_the_format_of_the_cells_counts_and_not_that_in_the_chart(known):
    """A chart names a format for each list. That can be an old one, or none that the workbook has."""
    days = [cell(r, 0, 45000 + r, DAY) for r in (1, 2)]
    line = series("Price", (1, lying(0, 1, 2, 1)), (2, lying(0, 1, 2, 0)))
    line = [
        (tag, body[:4] + struct.pack("<H", known) + body[6:]) if tag == 0x1051 else (tag, body)
        for tag, body in line
    ]
    # Those of a scatter chart are x values.
    chart = [
        (0x101B, struct.pack("<3H", 100, 1, 0)) if tag == 0x1017 else (tag, body) for tag, body in drawn(line)
    ]
    lines = [*rows([["Day", "Price"], [None, 2.5], [None, 0.5]]), *days, *placed(chart)]
    doc = doctwill.load_bytes("lager.xls", book(("Lager", 0, lines), tail=places(0)))
    drawing = doc.content.split("## ")[1]
    assert drawing.startswith("Scatter chart")
    assert drawing.endswith("| X | Price |\n| --- | --- |\n| 2023-03-16 | 2.5 |\n| 2023-03-17 | 0.5 |")


def test_the_title_of_an_axis_stays_without_the_axis():
    """Somebody can remove the line of an axis with its numbers, and leave its title."""
    title = [(0x1025, bytes(32)), (0x1033, b""), (0x100D, b"\0\0" + text("Euro", "<B"))]
    title += [(0x1027, struct.pack("<3H", 2, 0, 0)), (0x1034, b"")]
    chart = []
    for tag, body in prices():
        chart.append((tag, body))
        if tag == 0x101D and body[0] == 1:
            # An axis without a line, whose record says so
            chart += [(0x1033, b""), (0x1021, bytes(2)), (0x1007, bytes(12)), (0x1034, b"")]
    first = next(at for at, (tag, _) in enumerate(chart) if tag == 0x1014)
    chart[first:first] = title
    doc = doctwill.load_bytes("lager.xls", book(("Lager", 0, [*rows(STOCK), *placed(chart)]), tail=places(0)))
    assert "Chart, Lager!G2:J10. Value axis: Euro." in doc.content


def hidden_shape(chart):
    return [*box(7, None, kind=5, row=1, col=6, last=(10, 9), props=[(0x3BF, 0x20002)]), *chart]


def under_hidden_rows(chart):
    return [*[hidden_row(r) for r in range(20, 30)], *placed(chart, 21, 27)]


@pytest.mark.parametrize("put", [hidden_shape, under_hidden_rows])
def test_a_chart_that_does_not_show_is_not_told(tmp_path, put):
    chart = prices(title="secret chart")
    assert "secret chart" in told(
        tmp_path, book(("Lager", 0, [*rows(STOCK), *placed(chart)]), tail=places(0))
    )
    data = book(("Lager", 0, [*rows(STOCK), *put(chart)]), tail=places(0))
    assert "secret" not in told(tmp_path, data) and "Bolt" in told(tmp_path, data)


def test_a_chart_shows_neither_with_its_sheet_nor_with_its_workbook(tmp_path):
    chart = prices(title="secret chart")
    sheets = [("Lager", 0, rows(STOCK)), ("Zu", 1, [*rows(STOCK), *placed(chart)]), ("Bild", 2, chart)]
    words = told(tmp_path, book(*sheets, tail=places(0)))
    assert "secret" not in words and '"sheets": 2' in words
    # 2 hides every object of the workbook.
    more = [(0x008D, struct.pack("<H", 2))]
    data = book(("Lager", 0, [*rows(STOCK), *placed(chart)]), more=more, tail=places(0))
    assert "secret" not in told(tmp_path, data)


def test_a_chart_leaves_out_what_its_sheet_hides(tmp_path):
    """Also the copies of it, which an earlier program may have written with the hidden cells."""
    table = [["Part", "Price", "Count"], ["Bolt", 2.5, 4], ["secret part", 777123, 888456], ["Nut", 0.5, 30]]
    copies = [*kept(1, [2.5, 777123, 0.5], [4, 888456, 30]), *kept(2, *[["Bolt", "secret part", "Nut"]] * 2)]
    for more in ((), copies):
        chart = prices(last=3, title="Stock", kept=more)
        for sheets in (
            [("Lager", 0, [hidden_row(2), *rows(table), *placed(chart)])],
            [("Lager", 0, [hidden_row(2), *rows(table)]), ("Bild", 0, chart)],
        ):
            words = told(tmp_path, book(*sheets, tail=places(0)))
            assert "| Nut | 0.5 | 30 |" in words
            assert not any(secret in words for secret in ("secret", "777123", "888456"))
    # A series from a hidden column is not drawn, and its name is told nowhere.
    lines = [hidden_column(2), *rows([["Part", "Price", "x"], *STOCK[1:]]), *placed(prices(title="Stock"))]
    words = told(tmp_path, book(("Lager", 0, lines), tail=places(0)))
    assert "| Nut | 0.5 |" in words and "Count" not in words


def test_a_chart_shows_the_cells_of_a_hidden_sheet():
    """Excel draws them. Many workbooks keep the numbers of a chart on a sheet that they hide."""
    sheets = [
        ("Zahlen", 1, rows(STOCK)),
        ("Bericht", 0, [*rows([["Report"]]), *placed(prices(title="Stock"))]),
    ]
    doc = doctwill.load_bytes("lager.xls", book(*sheets, tail=places(0)))
    assert "| Nut | 0.5 | 30 |" in doc.content and doc.metadata["hidden_content"] == {"sheets": 1}


def test_a_sheet_that_is_a_chart(tmp_path):
    """Its text boxes stand with it. It has no cells to name."""
    chart = prices(title="Stock", kept=[])
    note = box(1, "Bolts sell best")
    chart[-1:] = [*note, chart[-1]]
    data = book(("Lager", 0, rows(STOCK)), ("Bild", 0, chart), tail=places(0))
    doc = doctwill.load_bytes("lager.xls", data)
    own = doc.content.split("# Bild\n\n")[1]
    assert (
        "Bolts sell best" in own
        and "## Column chart: Stock\n\nChart, Bild. Categories: Lager!$A$2:$A$3." in own
    )
    assert doc.metadata["charts"][0]["source"] == {"type": "sheet", "sheet": "Bild", "row": None}
    (passage,) = [chunk for chunk in ingest(tmp_path, data).chunks if chunk["context"][:1] == ["Bild"]]
    assert (
        passage["kind"] == "chart"
        and "Bolts sell best" in passage["text"]
        and "| Nut | 0.5 | 30 |" in passage["text"]
    )


def test_a_chart_tells_its_trend_lines_below_the_table(tmp_path):
    """With the name that somebody gave to one, its kind, and the text beside it. The file does not hold an equation
    that Excel writes itself."""
    lines = [
        trend(1, 0, shows=(1, 1)),
        trend(2, 4, 2, name="Two months"),
        trend(2, 0, 3, shows=(1, 0)),
        trend(1, 2, name="Price"),
    ]
    beside = [
        *words(4, "y = 2x + 1\nR2 = 0.97", 2, runs=[(12, 5), (13, 0)]),
        *words(4, "not shown", 3),
        *words(4, "y = 9x", 4, flags=0x10),
    ]
    sheet = ("Lager", 0, [*rows(STOCK), *placed(prices(trends=lines, kept=beside))])
    data = book(sheet, more=FONTS, tail=places(0))
    told = (
        "| Nut | 0.5 | 30 |\n\n"
        "Trend lines of Price: linear, y = 2x + 1 R<sup>2</sup> = 0.97; logarithmic\n\n"
        "Trend lines of Count: Two months, moving average of 2 points; polynomial of order 3"
    )
    doc = doctwill.load_bytes("lager.xls", data)
    assert doc.content.endswith(told), doc.content
    assert [line["name"] for line in doc.metadata["charts"][0]["series"]] == ["Price", "Count"]
    (passage,) = [chunk for chunk in ingest(tmp_path, data).chunks if chunk["kind"] == "chart"]
    assert passage["text"].endswith(told.replace("\n\n", "\n"))


def test_a_trend_line_does_not_show_without_its_series(tmp_path):
    lines = [trend(2, 0, name="secret line", shows=(1, 1)), trend(9, 0, name="secret too")]
    chart = prices(trends=lines, kept=words(4, "y = 777123x", 2))
    sheet = [hidden_column(2), *rows([["Part", "Price", "x"], *STOCK[1:]]), *placed(chart)]
    said = told(tmp_path, book(("Lager", 0, sheet), tail=places(0)))
    assert "| Nut | 0.5 |" in said and "Trend" not in said and "secret" not in said and "777123" not in said


def test_the_texts_of_a_chart_show_the_signs_of_their_fonts():
    """Letters in the font Symbol are Greek letters and signs."""
    fonts = [
        (0x0031, struct.pack("<5H4x", 200, 0, 0x7FFF, 400, look) + text(name, "<B"))
        for look, name in ((0, "Arial"), (0, "Symbol"), (2, "Arial"))
    ]
    titles = [
        *words(1, "Loss by DI (Amps)", runs=[(0, 0), (8, 1), (9, 0)]),
        *words(2, "\xf2B3dl (T/m)", runs=[(0, 1), (1, 0), (2, 2), (3, 0)]),
        *words(3, "m", font=1),
    ]
    data = book(("Lager", 0, [*rows(STOCK), *placed(prices(kept=titles))]), more=fonts, tail=places(0))
    drawing = doctwill.load_bytes("lager.xls", data).content.split("## ")[1]
    assert drawing.startswith("Column chart: Loss by ΔI (Amps)\n\n")
    assert "Value axis: ∫B<sub>3</sub>dl (T/m)." in drawing and "| μ | Price | Count |" in drawing


def test_charts_of_a_sheet_come_from_the_top_to_the_bottom():
    lines = [*rows(STOCK), *placed(prices(title="Second"), 20, 30), *placed(prices(title="First"), 2, 12)]
    doc = doctwill.load_bytes("lager.xls", book(("Lager", 0, lines), tail=places(0)))
    assert re.findall(r"## Column chart: (\w+)", doc.content) == ["First", "Second"]


def test_many_charts_stand_on_their_sheets_and_in_their_order():
    """They are read several at a time, and some of them before it is known that they are not told."""
    many = {"North": 40, "Secret": 9, "East": 90, "Empty": 0, "South": 3}
    long = [(at, lying(len(many), 0, 31_999, column)) for at, column in ((1, 1), (2, 0))]
    sheets = []
    for number, (name, count) in enumerate(many.items()):
        table = [["Town", name], *[[f"{name} {n}", 100 * number + n] for n in range(4)]]
        lines = rows(table)
        for n in range(count):
            # The rows below the first one make each chart another one. The last one of the file stands first.
            last = 2 + n % 3
            line = series(name, (1, lying(number, 1, last, 1)), (2, lying(number, 1, last, 0)), count=last)
            if name == "East" and n == 50:
                # More points than Excel draws
                chart = drawn(*[series(name, *long, count=32_000)] * 24, title="wide")
            else:
                chart = drawn(line, title=f"{name} no {n}")
            top = 20 * (count - n)
            lines += placed(chart, top, top + 10)
        sheets.append((name, name == "Secret", lines))
    sheets.append(("Long", 0, rows([[n, n * 1.5] for n in range(32_000)])))
    data = book(*sheets, tail=places(*range(len(sheets))))
    doc = doctwill.load_bytes("towns.xls", data)
    told = [(name, n) for name, count in many.items() for n in reversed(range(count)) if name != "Secret"]
    told.remove(("East", 50))
    assert re.findall(r"## Column chart: (\w+) no (\d+)", doc.content) == [(a, str(b)) for a, b in told]
    assert doc.warnings == ["Left out a chart of sheet East with more points than Excel draws."]
    for (name, n), chart in zip(told, doc.content.split("## Column chart: ")[1:], strict=True):
        number = list(many).index(name)
        lines = [f"| {name} {row} | {100 * number + row} |" for row in range(2 + n % 3)]
        table = chart.split("\n\n")[2]
        assert table.split("\n") == [f"| Category | {name} |", "| --- | --- |", *lines]
        assert f"{name}!G{20 * (many[name] - n) + 1}:" in chart


def test_a_chart_without_values_says_so():
    lines = [*rows([["Part", "Price", "Count"], ["Bolt"], ["Nut"]]), *placed(prices())]
    data = book(("Lager", 0, lines), tail=places(0))
    doc = doctwill.load_bytes("lager.xls", data)
    # The names of the categories stand in the cells. Beside no values they say nothing more.
    said = "Chart, Lager!G2:J10. Series: Price, Count. The file stores no values for this chart."
    where = "Categories: Lager!$A$2:$A$3. Values: Price Lager!$B$2:$B$3; Count Lager!$C$2:$C$3."
    assert doc.content.split("## ")[1] == f"Column chart\n\n{said} {where}"
    with doctwill.read_workbook(data, filename="lager.xls") as opened:
        assert opened.sheets[0].charts[0].series[0].categories == ("Bolt", "Nut")


@pytest.mark.parametrize("kind", ["xls", "pptx"])
def test_a_long_chart_is_cut_between_its_rows(tmp_path, kind):
    """Each part tells what it is about and has the names of the columns."""
    count = 900
    towns = [f"Town {n}" for n in range(count)]
    people = [[n * 1000 + 7 for n in range(count)], [n * 1000 + 8 for n in range(count)]]
    if kind == "pptx":
        pptx = pytest.importorskip("pptx")
        from pptx.chart.data import CategoryChartData
        from pptx.enum.chart import XL_CHART_TYPE

        deck, values, made = pptx.Presentation(), CategoryChartData(), io.BytesIO()
        values.categories = towns
        values.add_series("2024", people[0])
        values.add_series("2025", people[1])
        slide = deck.slides.add_slide(deck.slide_layouts[6])
        slide.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, 0, 0, 5_000_000, 3_000_000, values)
        deck.save(made)
        data, head = made.getvalue(), "Column chart"
    else:
        names = (2, lying(0, 1, count, 0))
        lines = [
            series(year, (1, lying(0, 1, count, c)), names, order=c, number=c, count=count)
            for c, year in ((1, "2024"), (2, "2025"))
        ]
        table = [["Town", "2024", "2025"], *map(list, zip(towns, *people, strict=True))]
        chart = drawn(*lines, title="People")
        data, head = (
            book(("Zahlen", 1, rows(table)), ("Bild", 0, chart), tail=places(0)),
            "Column chart: People",
        )
    parts = [
        chunk["text"] for chunk in ingest(tmp_path, data, f"long.{kind}").chunks if chunk["kind"] == "chart"
    ]
    assert len(parts) > 3
    for part in parts:
        assert head in part and f"| Category | 2024 | 2025 |\n{RULE}\n" in part, part[:300]
        assert part.count(RULE) == 1
    seen = [row for part in parts for row in part.split("\n") if row.startswith("| Town")]
    assert seen == [f"| {town} | {a} | {b} |" for town, a, b in zip(towns, *people, strict=True)]


def test_a_chart_without_room_is_left_out_with_a_warning():
    lines = [*rows(STOCK), *placed(prices(title="x" * 200)), *placed(prices(title="y" * 200), 20, 30)]
    doc = doctwill.load_bytes("lager.xls", book(("Lager", 0, lines), tail=places(0)), max_output_bytes=250)
    assert "| Nut | 0.5 | 30 |" in doc.content and "chart" not in doc.content and doc.metadata["incomplete"]
    assert doc.warnings == ["Left out 2 charts of sheet Lager: max_output_bytes (250) is reached."]


def test_the_points_of_all_charts_have_a_limit():
    """A few bytes name a column once more. A chart that is not whole would read as if it were."""
    count = 2000
    names = (2, lying(0, 0, count - 1, 0))
    chart = drawn(series("Price", (1, lying(0, 0, count - 1, 1)), names, count=count), title="Stock")
    table = rows([[f"Bolt {n}", n] for n in range(count)])
    lines = [*table, *[record for n in range(6) for record in placed(chart, 40 * n, 40 * n + 20)]]
    doc = doctwill.load_bytes("lager.xls", book(("Lager", 0, lines), tail=places(0)), max_cells=12_000)
    told = doc.content.count("## Column chart: Stock")
    assert 0 < told < 6 and doc.metadata["incomplete"]
    assert doc.warnings == [f"Left out {6 - told} charts of sheet Lager: max_cells (12000) is reached."]
    # Excel draws at most 256,000 points of a chart, 32,000 of each series.
    count = 32_000
    areas = [(1, lying(0, 0, count - 1, 1)), (2, lying(0, 0, count - 1, 0))]
    for many, told in ((8, True), (24, False)):
        chart = drawn(*[series(f"S{n}", *areas, order=n, number=n, count=count) for n in range(many)])
        lines = [*rows([[n, n * 1.5] for n in range(count)]), *placed(chart)]
        doc = doctwill.load_bytes("lager.xls", book(("Lager", 0, lines), tail=places(0)))
        assert ("## Column chart" in doc.content) is told and "| 31999 | 47998.5 |" in doc.content
        said = "Left out a chart of sheet Lager with more points than Excel draws."
        assert doc.warnings == ([] if told else [said])


def test_a_chart_of_excel_95():
    """Its texts have the letters of a code page, and its series name the sheets in another way."""

    def place(first, last, column):
        sheet = struct.pack("<h8xhh", -1, 0, 0)
        return b"\x3b" + sheet + struct.pack("<HHBB", first, last, column, column)

    def name(word):
        raw = word.encode("cp1252")
        return (0x100D, b"\0\0" + bytes([len(raw)]) + raw)

    line = series("", (1, place(1, 2, 1)), (2, place(1, 2, 0)))
    line = [name("Preis in €") if tag == 0x100D else (tag, body) for tag, body in line]
    chart = [
        name("Lager für Mai") if tag == 0x100D and body[2] == 1 else (tag, body)
        for tag, body in drawn(title="?")
    ]
    at = next(n for n, (tag, _) in enumerate(chart) if tag == 0x1044)
    chart = [(BOF, struct.pack("<HHHH", 0x0500, 0x0020, 0, 0)), *chart[1:at], *line, *chart[at:]]
    lines = [*rows(STOCK, page="cp1252"), stands(5), *chart]
    doc = doctwill.load_bytes("lager.xls", book(("Lager", 0, lines), early=True, page=1252))
    drawing = doc.content.split("## ")[1]
    assert drawing.startswith("Column chart: Lager für Mai\n\nChart, Lager!"), drawing
    assert drawing.endswith("| Category | Preis in € |\n| --- | --- |\n| Bolt | 2.5 |\n| Nut | 0.5 |")


def test_a_damaged_chart_ends_nothing_and_tells_nothing_hidden(tmp_path):
    table = [["Part", "Price", "Count"], ["Bolt", 2.5, 4], ["secret", 777123, 888456], ["Nut", 0.5, 30]]
    copies = [*kept(1, [2.5, 777123, 0.5], [4, 888456, 30]), *kept(2, *[["Bolt", "secret", "Nut"]] * 2)]
    chart = prices(last=3, title="Stock", kept=copies)
    # Without its first or its last record nothing tells the chart from its sheet.
    for at, (tag, body) in enumerate(chart[1:-1], 1):
        for less in ([], [(tag, body[: len(body) // 2])], [(tag, body)] * 3):
            damaged = [*chart[:at], *less, *chart[at + 1 :]]
            lines = [hidden_row(2), *rows(table), *placed(damaged)]
            doc = doctwill.load_bytes("lager.xls", book(("Lager", 0, lines), tail=places(0)))
            assert "| Nut | 0.5 | 30 |" in doc.content
            said = json.dumps(doc.to_dict())
            assert not any(word in said for word in ("secret", "777123", "888456")), (at, hex(tag), len(less))
