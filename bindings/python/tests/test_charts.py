"""Chart tables in files written by common Office libraries."""

import datetime
import io
import struct
import zipfile

import doctwill
import pytest

MAIN = "http://schemas.openxmlformats.org/drawingml/2006/main"
CHART = "http://schemas.openxmlformats.org/drawingml/2006/chart"


def test_workbook_charts_are_tables_with_their_place_and_source():
    xlsxwriter = pytest.importorskip("xlsxwriter")
    f = io.BytesIO()
    with xlsxwriter.Workbook(f) as wb:
        data = wb.add_worksheet("Plant output")
        day = wb.add_format({"num_format": "mmm yyyy"})
        data.write_row(0, 0, ["Month", "Tonnes", "Yield"])
        for row, (tonnes, share) in enumerate([(120, 0.914), (95, None), (143, 0.95)], 1):
            data.write_datetime(row, 0, datetime.datetime(2025, row, 1), day)
            data.write(row, 1, tonnes)
            data.write(row, 2, share)
        months = "='Plant output'!$A$2:$A$4"
        column = wb.add_chart({"type": "column"})
        column.add_series(
            {"name": "='Plant output'!$B$1", "categories": months, "values": "='Plant output'!$B$2:$B$4"}
        )
        line = wb.add_chart({"type": "line"})
        line.add_series(
            {
                "name": "='Plant output'!$C$1",
                "categories": months,
                "values": "='Plant output'!$C$2:$C$4",
                "y2_axis": True,
                "data_labels": {"value": True, "num_format": "0%"},
            }
        )
        column.combine(line)
        column.set_title({"name": "Output and yield"})
        column.set_x_axis({"date_axis": True, "num_format": "mmm yyyy"})
        column.set_y_axis({"name": "t/day"})
        data.insert_chart("E2", column, {"description": "Output fell in February"})

        secret = wb.add_worksheet("Secret")
        hidden = wb.add_chart({"type": "pie"})
        hidden.add_series({"name": "Concealed", "values": "='Plant output'!$B$2:$B$4"})
        secret.insert_chart("B2", hidden)
        secret.hide()

        sheet = wb.add_chartsheet("Overview")
        share = wb.add_chart({"type": "bar", "subtype": "stacked"})
        share.add_series(
            {
                "name": "Share",
                "categories": ["Plant output", 1, 0, 3, 0],
                "values": "='Plant output'!$C$2:$C$4",
            }
        )
        sheet.set_chart(share)
    doc = doctwill.load_bytes("plant.xlsx", f.getvalue(), include_table_cells=True)
    expected = """## Column and line chart: Output and yield

Chart 1, 'Plant output'!E2:L16. Alt text: Output fell in February. Value axis of Tonnes: t/day. \
Categories: 'Plant output'!$A$2:$A$4. Values: Tonnes 'Plant output'!$B$2:$B$4; Yield 'Plant output'!$C$2:$C$4.

| Category | Tonnes | Yield | Yield (label) |
| --- | --- | --- | --- |
| Jan 2025 | 120 | 0.914 | 91% |
| Feb 2025 | 95 |  |  |
| Mar 2025 | 143 | 0.95 | 95% |"""
    assert expected in doc.content, doc.content
    assert "Concealed" not in doc.content
    assert doc.metadata["sheet_names"] == ["Plant output", "Overview"]
    assert doc.content.index("# Plant output") < doc.content.index(expected)
    assert doc.content.index(expected) < doc.content.index("# Overview\n\n## Stacked bar chart: Share")
    chart = doc.metadata["charts"][0]
    assert chart["title"] == "Output and yield" and chart["source"]["sheet"] == "Plant output"
    table = doc.tables[chart["tables"][0]]
    assert table["headers"] == ["Category", "Tonnes", "Yield", "Yield (label)"]
    assert {(c["row"], c["column"]): c["text"] for c in table["cells"]}[2, 4] == "91%"


def test_workbook_charts_leave_out_points_of_hidden_rows_and_columns():
    xlsxwriter = pytest.importorskip("xlsxwriter")
    f = io.BytesIO()
    with xlsxwriter.Workbook(f) as wb:
        data = wb.add_worksheet("Data")
        data.write_row(0, 0, ["Region", "Sales", "Costs"])
        for row, values in enumerate(
            [("North", 10, 1), ("South", 20, 2), ("Secret", 30, 3), ("West", 40, 4)], 1
        ):
            data.write_row(row, 0, values)
        data.set_row(3, None, None, {"hidden": True})
        data.set_column("C:C", None, None, {"hidden": True})
        for place, title in (("E2", "Visible cells"), ("E20", "Hidden cells too")):
            chart = wb.add_chart({"type": "column"})
            for column in "BC":
                chart.add_series(
                    {
                        "name": f"=Data!${column}$1",
                        "categories": "=Data!$A$2:$A$5",
                        "values": f"=Data!${column}$2:${column}$5",
                    }
                )
            chart.set_title({"name": title})
            if title == "Hidden cells too":
                chart.show_hidden_data()
            data.insert_chart(place, chart)
    doc = doctwill.load_bytes("hidden.xlsx", f.getvalue())
    _, visible, drawn = doc.content.split("## Column chart: ")
    assert "| Category | Sales |\n| --- | --- |\n| North | 10 |\n| South | 20 |\n| West | 40 |" in visible
    assert "Secret" not in visible and "Costs" not in visible
    assert "| Secret | 30 | 3 |" in drawn
    assert [len(c["series"]) for c in doc.metadata["charts"]] == [1, 2]


def test_a_long_chart_keeps_its_first_and_last_points_with_their_numbers():
    """Two of its series share the names of their points, and the third one has others."""
    xlsxwriter = pytest.importorskip("xlsxwriter")
    count, f = 1_300, io.BytesIO()
    lines = [[f"Day {n}", n * 7919 % 1000 / 1000, 5 + n / 8, f"Week {n}", n / 1000] for n in range(count)]
    with xlsxwriter.Workbook(f) as wb:
        data = wb.add_worksheet("Data")
        data.write_row(0, 0, ["Day", "Share", "Load", "Week", "Part"])
        for row, line in enumerate(lines, 1):
            data.write_row(row, 0, line)
        chart = wb.add_chart({"type": "line"})
        for names, values in ("AB", "AC", "DE"):
            areas = [f"=Data!${column}$2:${column}${count + 1}" for column in (names, values)]
            chart.add_series({"name": f"=Data!${values}$1", "categories": areas[0], "values": areas[1]})
        data.insert_chart("G2", chart)
    copy = io.BytesIO()
    with zipfile.ZipFile(f) as source, zipfile.ZipFile(copy, "w", zipfile.ZIP_DEFLATED) as target:
        for item in source.infolist():
            part = source.read(item)
            if "/charts/chart" in item.filename:
                assert part.count(b">General<") >= 3
                part = part.replace(b">General<", b">0.0%<")
            target.writestr(item, part)
    doc = doctwill.load_bytes("long.xlsx", copy.getvalue(), include_table_cells=True)
    (chart,) = doc.metadata["charts"]
    first, second = (doc.tables[number] for number in chart["tables"])
    assert [first["headers"], second["headers"]] == [["Category", "Share", "Load"], ["Category", "Part"]]
    kept = [*range(500), *range(count - 500, count)]
    for table, columns in ((first, (0, 1, 2)), (second, (3, 4))):
        cells = {(c["row"], c["column"]): (c["text"], c.get("value")) for c in table["cells"] if c["row"] > 1}
        # A row of its own marks the gap between them.
        expected = {(502, column): ("…", None) for column in range(1, len(columns) + 1)}
        for at, n in enumerate(kept):
            row = 2 + at + (at >= 500)
            for column, place in enumerate(columns, 1):
                value = lines[n][place]
                shown = (value, None) if column == 1 else (f"{100 * value:.1f}%", f"{value:g}")
                expected[row, column] = shown
        assert cells == expected
    assert doc.content.count("The table lists 1000 of 1300 points.") == 2


def test_a_chart_tells_its_trend_lines_below_the_table():
    """With the name that somebody gave to one, its kind, and the text beside it if the file holds one."""
    xlsxwriter = pytest.importorskip("xlsxwriter")
    lines = [
        {"type": "linear", "display_equation": True},
        {"type": "moving_average", "period": 2, "name": "Two months"},
        {"type": "polynomial", "order": 3},
        {"type": "log", "name": "secret line"},
    ]
    f = io.BytesIO()
    with xlsxwriter.Workbook(f) as wb:
        data = wb.add_worksheet("Data")
        data.write_row(0, 0, ["Month", "Bolts", "Nuts", "Screws", "Tacks"])
        for row in range(1, 4):
            data.write_row(row, 0, [f"M{row}", row, 5 - row, row * row, 7])
        data.set_column("E:E", None, None, {"hidden": True})
        chart = wb.add_chart({"type": "line"})
        for column, line in zip("BCDE", lines, strict=True):
            values = {"categories": "=Data!$A$2:$A$4", "values": f"=Data!${column}$2:${column}$4"}
            chart.add_series({"name": f"=Data!${column}$1", **values, "trendline": line})
        chart.set_x_axis({"name": "m", "name_font": {"name": "Symbol"}})
        data.insert_chart("G2", chart)
    told = "| M3 | 3 | 2 | 9 |\n\nTrend line of Bolts: linear{}\n\n"
    told += "Trend line of Nuts: Two months, moving average of 2 points\n\n"
    told += "Trend line of Screws: polynomial of order 3"
    plain = doctwill.load_bytes("data.xlsx", f.getvalue()).content
    assert plain.endswith(told.format("")) and "secret" not in plain and "| μ | Bolts | Nuts |" in plain
    # Somebody typed a text in the place of the equation.
    part = "xl/charts/chart1.xml"
    xml = zipfile.ZipFile(f).read(part).decode()
    typed = '<a:p><a:r><a:t>y = 2x</a:t></a:r><a:r><a:rPr baseline="30000"/><a:t>2</a:t></a:r></a:p>'
    label = f'<c:trendlineLbl><c:tx><c:rich><a:bodyPr xmlns:a="{MAIN}"/>{typed}</c:rich></c:tx>'
    assert xml.count("<c:trendlineLbl>") == 1
    package = changed(f.getvalue(), part, xml.replace("<c:trendlineLbl>", label))
    content = doctwill.load_bytes("data.xlsx", package).content
    assert content.endswith(told.format(", y = 2x<sup>2</sup>")), content


def embedded_rows_hidden(package, rows, *, plot_hidden=False, padding=0):
    """Hide rows of the workbooks embedded in a package, and let its charts draw hidden cells.
    `padding` spaces go into each sheet of those workbooks."""

    def edit(name, data):
        if name.endswith(".xlsx"):
            return embedded_rows_hidden(data, rows, padding=padding)
        if name.startswith("xl/worksheets/sheet"):
            for row in rows:
                data = data.replace(f'<row r="{row}"'.encode(), f'<row r="{row}" hidden="1"'.encode())
            data = data.replace(b"<sheetData>", b"<sheetData>" + b" " * padding)
        if plot_hidden and "/charts/chart" in name:
            data = data.replace(b"</c:chart>", b'<c:plotVisOnly val="0"/></c:chart>')
        return data

    source, copy = zipfile.ZipFile(io.BytesIO(package)), io.BytesIO()
    with zipfile.ZipFile(copy, "w", zipfile.ZIP_DEFLATED) as target:
        for item in source.infolist():
            target.writestr(item, edit(item.filename, source.read(item.filename)))
    return copy.getvalue()


def test_a_line_break_in_the_title_of_a_workbook_chart_parts_two_words(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    f = io.BytesIO()
    with xlsxwriter.Workbook(f) as wb:
        sheet = wb.add_worksheet("Wells")
        sheet.write_column(0, 0, ["Yield", 7, 8])
        chart = wb.add_chart({"type": "line"})
        chart.add_series({"name": "=Wells!$A$1", "values": "=Wells!$A$2:$A$3"})
        chart.set_title({"name": "Flow of the wells"})
        sheet.insert_chart("C2", chart)
    part = "xl/charts/chart1.xml"
    with zipfile.ZipFile(f) as package:
        chart = package.read(part)
    lines = b"</a:t></a:r><a:br><a:rPr/></a:br><a:r><a:t>of the"
    assert b"Flow of the wells" in chart
    path = tmp_path / "wells.xlsx"
    path.write_bytes(changed(f.getvalue(), part, chart.replace(b" of the", lines)))
    title = "Flow of the wells"
    assert f": {title}\n" in doctwill.load(path).content
    with doctwill.read_workbook(path) as book:
        assert [chart.title for chart in book.sheets[0].charts] == [title]
    texts = [chunk["text"] for chunk in doctwill.read_agent(path).chunks()]
    assert any(title in text for text in texts) and not any("Flowof" in text for text in texts)


def test_slide_charts_leave_out_points_hidden_in_their_workbook():
    pptx = pytest.importorskip("pptx")
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE

    deck = pptx.Presentation()
    data = CategoryChartData()
    data.categories = ["North", "Secret", "South"]
    data.add_series("Sales", (10, 30, 20))
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    slide.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, 0, 0, 5_000_000, 3_000_000, data)
    f = io.BytesIO()
    deck.save(f)
    shown = doctwill.load_bytes("deck.pptx", embedded_rows_hidden(f.getvalue(), [3])).content
    assert shown.endswith("| Category | Sales |\n| --- | --- |\n| North | 10 |\n| South | 20 |"), shown
    drawn = doctwill.load_bytes("deck.pptx", embedded_rows_hidden(f.getvalue(), [3], plot_hidden=True))
    assert "| Secret | 30 |" in drawn.content


def test_a_chart_without_values_gives_the_names_that_it_shows(tmp_path):
    pptx = pytest.importorskip("pptx")
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE

    def deck(values):
        deck, data = pptx.Presentation(), CategoryChartData()
        data.categories = ["North", "Secret", "South"]
        data.add_series("Boats", values)
        data.add_series("Ferries", (None, None, None))
        slide = deck.slides.add_slide(deck.slide_layouts[6])
        slide.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, 0, 0, 5_000_000, 3_000_000, data)
        f = io.BytesIO()
        deck.save(f)
        return f.getvalue()

    def read(package):
        return doctwill.load_bytes("deck.pptx", package).content

    empty = deck((None, None, None))
    names = "| Category | Boats | Ferries |\n| --- | --- | --- |\n| North |  |  |\n| Secret |  |  |\n| South |  |  |"
    assert read(empty).endswith(f"The file stores no values for this chart.\n\n{names}")
    path = tmp_path / "deck.pptx"
    path.write_bytes(empty)
    (item,) = doctwill.ingest(path)
    assert item.status == "ok" and "South" in item.chunks[0]["text"]
    # The name of a hidden row stays out, with a value beside it or without one.
    for values in ((None, None, None), (10, None, 20)):
        shown = read(embedded_rows_hidden(deck(values), [3]))
        assert "South" in shown and "Secret" not in shown, shown
        assert "Secret" in read(embedded_rows_hidden(deck(values), [3], plot_hidden=True))
    # Of a chart whose rows are all hidden nothing shows.
    assert "North" not in read(embedded_rows_hidden(empty, [2, 3, 4]))


def test_the_name_of_a_hidden_column_without_values_stays_out():
    xlsxwriter = pytest.importorskip("xlsxwriter")
    f = io.BytesIO()
    with xlsxwriter.Workbook(f) as wb:
        data = wb.add_worksheet("Data")
        data.write_row(0, 0, ["Region", "Sales", "Secret"])
        data.write_column(1, 0, ["North", "South"])
        data.set_column("C:C", None, None, {"hidden": True})
        chart = wb.add_chart({"type": "column"})
        for column in "BC":
            names = {"name": f"=Data!${column}$1", "categories": "=Data!$A$2:$A$3"}
            chart.add_series({**names, "values": f"=Data!${column}$2:${column}$3"})
        data.insert_chart("E2", chart)
    drawn = doctwill.load_bytes("a.xlsx", f.getvalue()).content.split("chart", 1)[1]
    assert "| Category | Sales |\n| --- | --- |\n| North |  |\n| South |  |" in drawn
    assert "Secret" not in drawn


def word_charts(count, padding=0):
    """A Word document with `count` column charts of North, Secret and South that share one
    embedded workbook, which holds `padding` more bytes, and the size of that workbook."""
    docx = pytest.importorskip("docx")
    pytest.importorskip("pptx")
    from docx.opc.constants import RELATIONSHIP_TYPE
    from docx.opc.packuri import PackURI
    from docx.opc.part import Part
    from docx.oxml import parse_xml
    from docx.oxml.ns import nsdecls
    from pptx.chart.data import CategoryChartData
    from pptx.chart.xmlwriter import ChartXmlWriter
    from pptx.enum.chart import XL_CHART_TYPE

    doc = docx.Document()
    data = CategoryChartData()
    data.categories = ["North", "Secret", "South"]
    data.add_series("Sales", (10, 30, 20))
    kind = "application/vnd.openxmlformats-officedocument."
    xml = ChartXmlWriter(XL_CHART_TYPE.COLUMN_CLUSTERED, data).xml.encode()
    blob = data.xlsx_blob
    if padding:
        source, padded = zipfile.ZipFile(io.BytesIO(blob)), io.BytesIO()
        with zipfile.ZipFile(padded, "w", zipfile.ZIP_DEFLATED) as target:
            for item in source.infolist():
                target.writestr(item, source.read(item.filename))
            target.writestr("docProps/padding.bin", b"\0" * padding, zipfile.ZIP_STORED)
        blob = padded.getvalue()
    book = Part(PackURI("/word/embeddings/Book1.xlsx"), kind + "spreadsheetml.sheet", blob, doc.part.package)
    for number in range(1, count + 1):
        part = PackURI(f"/word/charts/chart{number}.xml")
        chart = Part(part, kind + "drawingml.chart+xml", xml, doc.part.package)
        chart.relate_to(book, RELATIONSHIP_TYPE.PACKAGE)
        link = doc.part.relate_to(chart, RELATIONSHIP_TYPE.CHART)
        run = f"""<w:r><w:drawing><wp:inline {nsdecls("wp")}><wp:extent cx="9" cy="9"/>
            <wp:docPr id="{number}" name="Chart {number}"/><a:graphic xmlns:a="{MAIN}"><a:graphicData uri="{CHART}">
            <c:chart xmlns:c="{CHART}" {nsdecls("r")} r:id="{link}"/></a:graphicData></a:graphic></wp:inline>
            </w:drawing></w:r>"""
        doc.add_paragraph()._p.append(parse_xml(f"<w:p {nsdecls('w')}>{run}</w:p>")[0])
    f = io.BytesIO()
    doc.save(f)
    return f.getvalue(), len(blob)


def test_word_charts_leave_out_points_hidden_in_their_workbook():
    package, _ = word_charts(1)
    shown = doctwill.load_bytes("chart.docx", embedded_rows_hidden(package, [3])).content
    assert shown.endswith("| Category | Sales |\n| --- | --- |\n| North | 10 |\n| South | 20 |"), shown
    drawn = doctwill.load_bytes("chart.docx", embedded_rows_hidden(package, [3], plot_hidden=True))
    assert "| Secret | 30 |" in drawn.content


def test_charts_that_share_a_workbook_read_it_once():
    charts = 20
    package, book = word_charts(charts, padding=64 << 10)
    package = embedded_rows_hidden(package, [3])
    stored = sum(item.file_size for item in zipfile.ZipFile(io.BytesIO(package)).infolist())
    # Room for the file and a few readings of its workbook, not for one reading per chart.
    shown = doctwill.load_bytes("charts.docx", package, max_archive_bytes=stored + 4 * book).content
    assert shown.count("| North | 10 |\n| South | 20 |") == charts, shown
    assert "Secret" not in shown


EMBEDDED = "Embedded files were not read separately (1 xlsx)."


def test_the_workbook_of_a_chart_that_is_read_needs_no_warning():
    package, _ = word_charts(2)
    doc = doctwill.load_bytes("charts.docx", package)
    assert doc.content.count("| North | 10 |") == 2 and not doc.warnings
    # It is an embedded file all the same.
    assert doc.metadata["embedded_package_types"] == {"xlsx": 1}
    assert "embedded_workbooks_of_charts" not in doc.metadata
    # Another one beside it is not read, and neither is that of a chart without values.
    both = io.BytesIO(package)
    with zipfile.ZipFile(both, "a") as target:
        target.writestr("word/embeddings/Other.xlsx", b"another workbook")
    other = doctwill.load_bytes("charts.docx", both.getvalue())
    assert other.warnings == [EMBEDDED] and other.metadata["embedded_package_count"] == 2
    empty = f'<c:chartSpace xmlns:c="{CHART}"><c:chart><c:plotArea/></c:chart></c:chartSpace>'.encode()
    bare = doctwill.load_bytes("charts.docx", changed(package, "word/charts/chart2.xml", empty))
    assert bare.content.count("| North | 10 |") == 1 and bare.warnings == [EMBEDDED]


def test_a_workbook_beyond_the_budget_is_named_in_a_warning():
    package, _ = word_charts(1)
    # The sheet of the workbook holds 4 MiB that deflate to a few kilobytes.
    package = embedded_rows_hidden(package, [3], padding=4 << 20)
    stored = sum(item.file_size for item in zipfile.ZipFile(io.BytesIO(package)).infolist())
    loaded = doctwill.load_bytes("charts.docx", package, max_archive_bytes=stored + (64 << 10))
    expected = "Left out the points of charts on xl/worksheets/sheet1.xml of word/embeddings/Book1.xlsx,"
    assert any(w.startswith(expected) and "max_archive_bytes" in w for w in loaded.warnings), loaded.warnings
    # Nothing tells the hidden point from the others.
    assert "Secret" not in loaded.content and "North" not in loaded.content
    # With room for the sheet, the same file reads without the warning and without the hidden point.
    roomy = doctwill.load_bytes("charts.docx", package, max_archive_bytes=stored + (8 << 20))
    assert not roomy.warnings, roomy.warnings
    assert "Secret" not in roomy.content and "| North | 10 |\n| South | 20 |" in roomy.content


def changed(package, part, data):
    """The package with another part in the place of this one, or without it."""
    source, copy = zipfile.ZipFile(io.BytesIO(package)), io.BytesIO()
    with zipfile.ZipFile(copy, "w", zipfile.ZIP_DEFLATED) as target:
        for item in source.infolist():
            if item.filename != part:
                target.writestr(item, source.read(item.filename))
            elif data is not None:
                target.writestr(item, data)
    return copy.getvalue()


def test_points_stay_only_where_no_workbook_could_hide_them(tmp_path):
    docx = pytest.importorskip("docx")
    book = "word/embeddings/Book1.xlsx"
    doc, f = docx.Document(io.BytesIO(word_charts(1)[0])), io.BytesIO()
    doc.add_paragraph("Sales of the year")
    doc.save(f)
    package = embedded_rows_hidden(f.getvalue(), [3])
    points = ["| North | 10 |", "| Secret | 30 |", "| South | 20 |"]
    # The workbook is not there: the chart is all that knows its numbers.
    gone = doctwill.load_bytes("chart.docx", changed(package, book, None))
    assert all(point in gone.content for point in points) and not gone.warnings
    # It is there and cannot be read.
    broken = tmp_path / "chart.docx"
    broken.write_bytes(changed(package, book, b"no workbook"))
    told = doctwill.load(broken)
    assert not any(point in told.content for point in points)
    assert book in told.warnings[0] and told.warnings[1:] == [EMBEDDED]
    (read,) = doctwill.ingest(broken)
    text = repr([dict(chunk) for chunk in read.chunks])
    assert read.status == "partial" and "Sales of the year" in text and "Secret" not in text


def test_charts_leave_out_what_an_old_workbook_hides():
    xlwt = pytest.importorskip("xlwt")
    book = xlwt.Workbook()
    sheet = book.add_sheet("Sheet1")
    for r, row in enumerate([(None, "Sales"), ("North", 10), ("Secret", 30), ("South", 20)]):
        for c, value in enumerate(row):
            sheet.write(r, c, value)
    sheet.row(2).hidden = True
    f = io.BytesIO()
    book.save(f)
    package, _ = word_charts(1)
    doc = doctwill.load_bytes("chart.docx", changed(package, "word/embeddings/Book1.xlsx", f.getvalue()))
    assert "| North | 10 |\n| South | 20 |" in doc.content and "Secret" not in doc.content
    assert not doc.warnings


def binary_workbook(rows, row_flags=(), columns=()):
    """A workbook in the binary format (`.xlsb`), record by record as [MS-XLSB] lays it out. `row_flags` has the
    height and the flags of a row by its index, and `columns` the first one, the last one, their width and flags."""

    def record(kind, data=b""):
        head = bytes([kind]) if kind < 128 else bytes([kind & 127 | 128, kind >> 7])
        size = len(data)
        while size > 127:
            head += bytes([size & 127 | 128])
            size >>= 7
        return head + bytes([size]) + data

    def text(value):
        return struct.pack("<I", len(value)) + value.encode("utf-16-le")

    def cell(column, value):
        if isinstance(value, str):
            return record(6, struct.pack("<II", column, 0) + text(value))
        return record(5, struct.pack("<IId", column, 0, value))

    book = record(131) + record(143)
    book += record(156, struct.pack("<II", 0, 1) + text("rId1") + text("Sheet1")) + record(144) + record(132)
    sheet = record(129) + record(390)
    for first, last, width, flags in columns:
        sheet += record(60, struct.pack("<IIIIBB", first, last, width, 0, flags, 0))
    sheet += record(391) + record(145)
    for n, row in enumerate(rows):
        height, flags = dict(row_flags).get(n, (300, 0))
        sheet += record(0, struct.pack("<IIHBBBI", n, 0, height, 0, flags, 0, 0))
        sheet += b"".join(cell(c, value) for c, value in enumerate(row) if value is not None)
    sheet += record(146) + record(130)
    types, links = (
        "application/vnd.ms-excel",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    )
    package = "http://schemas.openxmlformats.org/package/2006"
    parts = {
        "[Content_Types].xml": f'<Types xmlns="{package}/content-types"><Default Extension="rels" '
        'ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override '
        f'PartName="/xl/workbook.bin" ContentType="{types}.sheet.binary.macroEnabled.main"/><Override '
        f'PartName="/xl/worksheets/sheet1.bin" ContentType="{types}.worksheet"/></Types>',
        "_rels/.rels": f'<Relationships xmlns="{package}/relationships"><Relationship Id="rId1" '
        f'Type="{links}/officeDocument" Target="xl/workbook.bin"/></Relationships>',
        "xl/_rels/workbook.bin.rels": f'<Relationships xmlns="{package}/relationships"><Relationship Id="rId1" '
        f'Type="{links}/worksheet" Target="worksheets/sheet1.bin"/></Relationships>',
        "xl/workbook.bin": book,
        "xl/worksheets/sheet1.bin": sheet,
    }
    f = io.BytesIO()
    with zipfile.ZipFile(f, "w", zipfile.ZIP_DEFLATED) as target:
        for name, data in parts.items():
            target.writestr(name, data)
    return f.getvalue()


def test_charts_leave_out_what_a_binary_workbook_hides():
    package, _ = word_charts(1)
    rows = [(None, "Sales"), ("North", 10), ("Secret", 30), ("South", 20)]
    points = ["| North | 10 |", "| Secret | 30 |", "| South | 20 |"]

    def read(book):
        doc = doctwill.load_bytes("chart.docx", changed(package, "word/embeddings/Book1.xlsx", book))
        return [point in doc.content for point in points], doc

    # Excel and add-ins of PowerPoint embed this format in ordinary files. Without hidden cells all points stand.
    shown, doc = read(binary_workbook(rows))
    assert all(shown) and not doc.warnings
    for hides in [{2: (300, 0x10)}, {2: (0, 0x20)}]:
        shown, doc = read(binary_workbook(rows, hides))
        assert shown == [True, False, True] and "Secret" not in doc.content and not doc.warnings
    for column in [(1, 1, 2304, 1), (1, 1, 0, 2)]:
        shown, doc = read(binary_workbook(rows, columns=[column]))
        assert not any(shown) and not any("cannot be read" in warning for warning in doc.warnings)
    # A sheet that is cut off says nothing about the rest of its rows.
    whole = binary_workbook(rows, {2: (300, 0x10)})
    sheet = zipfile.ZipFile(io.BytesIO(whole)).read("xl/worksheets/sheet1.bin")
    shown, doc = read(changed(whole, "xl/worksheets/sheet1.bin", sheet[: len(sheet) // 2]))
    assert not any(shown) and "Secret" not in doc.content
    assert "xl/worksheets/sheet1.bin of word/embeddings/Book1.xlsx, which cannot be read" in doc.warnings[0]


def test_slide_charts_keep_gaps_levels_and_points():
    pptx = pytest.importorskip("pptx")
    from pptx.chart.data import BubbleChartData, CategoryChartData, XyChartData
    from pptx.enum.chart import XL_CHART_TYPE

    deck = pptx.Presentation()
    box = (0, 0, 5_000_000, 3_000_000)
    charts = deck.slides.add_slide(deck.slide_layouts[6]).shapes
    data = CategoryChartData()
    for region, places in (("North", ("Oslo", "Turku")), ("South", ("Rome",))):
        level = data.add_category(region)
        for place in places:
            level.add_sub_category(place)
    data.add_series("2024", (1.5, None, 3))
    data.add_series("2025", (None, 2.25, 4))
    charts.add_chart(XL_CHART_TYPE.BAR_STACKED_100, *box, data)
    points = XyChartData()
    for name, values in (("Wells", ((1, 2.5), (3, 4))), ("Springs", ((7, 8),))):
        series = points.add_series(name)
        for x, y in values:
            series.add_data_point(x, y)
    charts.add_group_shape().shapes.add_chart(XL_CHART_TYPE.XY_SCATTER, *box, points)
    sizes = BubbleChartData()
    sizes.add_series("Cities").add_data_point(10, 20, 30)
    charts.add_chart(XL_CHART_TYPE.BUBBLE, *box, sizes)

    hidden = deck.slides.add_slide(deck.slide_layouts[6])
    data = CategoryChartData()
    data.categories = ["a"]
    data.add_series("Concealed", (1,))
    hidden.shapes.add_chart(XL_CHART_TYPE.PIE, *box, data)
    hidden._element.set("show", "0")
    f = io.BytesIO()
    deck.save(f)
    doc = doctwill.load_bytes("deck.pptx", f.getvalue())
    assert (
        doc.content
        == """100% stacked bar chart

| Category 1 | Category 2 | 2024 | 2025 |
| --- | --- | --- | --- |
| North | Oslo | 1.5 |  |
| North | Turku |  | 2.25 |
| South | Rome | 3 | 4 |

Scatter chart

| Series | X | Y |
| --- | --- | --- |
| Wells | 1 | 2.5 |
| Wells | 3 | 4 |
| Springs | 7 | 8 |

Bubble chart: Cities

| Series | X | Y | Size |
| --- | --- | --- | --- |
| Cities | 10 | 20 | 30 |"""
    )
    assert [t["source"]["slide"] for t in doc.tables] == [1, 1, 1]
    assert [c["kind"] for c in doc.metadata["charts"]] == ["100% stacked bar", "scatter", "bubble"]


def test_word_charts_leave_no_trace_in_the_text_around_them():
    docx = pytest.importorskip("docx")
    pytest.importorskip("pptx")
    from docx.enum.style import WD_STYLE_TYPE
    from docx.opc.constants import RELATIONSHIP_TYPE
    from docx.opc.packuri import PackURI
    from docx.opc.part import Part
    from docx.oxml import parse_xml
    from docx.oxml.ns import nsdecls
    from pptx.chart.data import CategoryChartData
    from pptx.chart.xmlwriter import ChartXmlWriter
    from pptx.enum.chart import XL_CHART_TYPE

    doc = docx.Document()
    loud = doc.styles.add_style("Loud", WD_STYLE_TYPE.PARAGRAPH)
    loud.font.bold = loud.font.italic = True
    names = []

    def draw(paragraph, name, around="{}", properties=""):
        names.append(name)
        data = CategoryChartData()
        data.categories = ["North", "South"]
        data.add_series(name, (1.5, None))
        part = Part(
            PackURI(f"/word/charts/chart{len(names)}.xml"),
            "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
            ChartXmlWriter(XL_CHART_TYPE.COLUMN_CLUSTERED, data).xml.encode(),
            doc.part.package,
        )
        link = doc.part.relate_to(part, RELATIONSHIP_TYPE.CHART)
        run = f"""<w:r>{properties}<w:drawing><wp:inline {nsdecls("wp")}><wp:extent cx="9" cy="9"/>
            <wp:docPr id="{len(names)}" name="Chart"/><a:graphic xmlns:a="{MAIN}"><a:graphicData uri="{CHART}">
            <c:chart xmlns:c="{CHART}" {nsdecls("r")} r:id="{link}"/></a:graphicData></a:graphic></wp:inline>
            </w:drawing></w:r>"""
        holder = parse_xml(f"<w:p {nsdecls('w')}>{around.format(run)}</w:p>")
        paragraph._p.append(holder[0])

    draw(doc.add_paragraph(style="Heading 1"), "alone in a heading")
    draw(doc.add_paragraph("Results", style="Heading 2"), "beside a heading")
    draw(doc.add_paragraph(style="Loud"), "alone in bold")
    draw(doc.add_paragraph("Loud words", style="Loud"), "beside bold")
    doc.add_paragraph("first", style="List Bullet")
    draw(doc.add_paragraph("second", style="List Bullet"), "in a list")
    doc.add_paragraph("third", style="List Bullet")
    deleted = '<w:del w:id="1" w:author="a">{}</w:del>'
    draw(doc.add_paragraph("before a deletion"), "deleted chart", deleted)
    vanished = "<w:rPr><w:vanish/></w:rPr>"
    draw(doc.add_paragraph("before hidden text"), "hidden chart", properties=vanished)
    inserted = '<w:ins w:id="2" w:author="a">{}</w:ins>'
    draw(doc.add_paragraph("before an insertion"), "inserted chart", inserted)
    linked = '<w:hyperlink w:anchor="top">{}</w:hyperlink>'
    draw(doc.add_paragraph("before a link"), "linked chart", linked)
    between = doc.add_paragraph()
    between.add_run("left").bold = True
    draw(between, "between bold words", properties="<w:rPr><w:b/></w:rPr>")
    between.add_run("right").bold = True
    f = io.BytesIO()
    doc.save(f)
    result = doctwill.load_bytes("places.docx", f.getvalue())

    def chart(name):
        return f"Column chart: {name}\n\n| Category | {name} |\n| --- | --- |\n| North | 1.5 |\n| South |  |"

    expected = [
        chart("alone in a heading"),
        "## Results",
        chart("beside a heading"),
        chart("alone in bold"),
        "***Loud words***",
        chart("beside bold"),
        "- first\n- second\n- third",
        chart("in a list"),
        "before a deletion",
        "before hidden text",
        "before an insertion",
        chart("inserted chart"),
        "before a link",
        chart("linked chart"),
        "**left right**",
        chart("between bold words"),
    ]
    assert result.content == "\n\n".join(expected)
    assert len(result.metadata["charts"]) == 8 and not result.warnings
