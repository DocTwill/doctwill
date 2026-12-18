"""The title of a chart's axis of categories or x values heads their column. A chart without categories, or one
whose file stores no values, has no such column: the title is then told with the chart's other details."""

import io
import re
import zipfile

import doctwill
import xlsxwriter


def workbook(build, strip_values=False):
    f = io.BytesIO()
    with xlsxwriter.Workbook(f) as wb:
        sheet = wb.add_worksheet("Readings")
        sheet.write_row(0, 0, ["Quarter", "Visits", "MVAR", "MW"])
        for row, values in enumerate(
            [("Q1", 410, 0.1, 0.92), ("Q2", 388, 0.2, 0.95), ("Q3", 455, 0.3, 0.97)], 1
        ):
            sheet.write_row(row, 0, values)
        build(wb, sheet)
    data = f.getvalue()
    if not strip_values:
        return data
    # A chart written by a program that keeps only the references, as some generators do.
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as old, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as new:
        for item in old.infolist():
            part = old.read(item)
            if item.filename.startswith("xl/charts/chart"):
                part = re.sub(rb"<c:(numCache|strCache)>.*?</c:\1>", b"", part, flags=re.DOTALL)
            new.writestr(item, part)
    return out.getvalue()


def text(data):
    return doctwill.load_bytes("readings.xlsx", data).content


def test_the_axis_title_of_a_chart_without_categories_is_kept():
    def build(wb, sheet):
        chart = wb.add_chart({"type": "column"})
        chart.add_series({"name": "=Readings!$B$1", "values": "=Readings!$B$2:$B$4"})
        chart.set_x_axis({"name": "Quarters of the year"})
        chart.set_y_axis({"name": "Visits per day"})
        sheet.insert_chart("F2", chart)

    content = text(workbook(build))
    assert "Category axis: Quarters of the year." in content
    assert "Value axis: Visits per day." in content
    assert "| Point | Visits |" in content


def test_the_x_axis_title_of_a_chart_without_stored_values_is_kept():
    def build(wb, sheet):
        chart = wb.add_chart({"type": "scatter"})
        chart.add_series(
            {"name": "=Readings!$D$1", "categories": "=Readings!$C$2:$C$4", "values": "=Readings!$D$2:$D$4"}
        )
        chart.set_x_axis({"name": "MVAR (per unit)"})
        chart.set_y_axis({"name": "MW (per unit)"})
        sheet.insert_chart("F2", chart)

    content = text(workbook(build, strip_values=True))
    assert "The file stores no values for this chart." in content
    assert "X axis: MVAR (per unit)." in content
    assert "Value axis: MW (per unit)." in content


def test_an_axis_title_that_heads_the_column_of_categories_is_not_told_twice():
    def build(wb, sheet):
        chart = wb.add_chart({"type": "column"})
        chart.add_series(
            {"name": "=Readings!$B$1", "categories": "=Readings!$A$2:$A$4", "values": "=Readings!$B$2:$B$4"}
        )
        chart.set_x_axis({"name": "Quarters of the year"})
        sheet.insert_chart("F2", chart)

    content = text(workbook(build))
    assert "| Quarters of the year | Visits |" in content
    assert "Category axis" not in content
