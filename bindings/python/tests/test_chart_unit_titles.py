"""A long series label can keep a chart's header out of a search unit. Keep its title."""

import doctwill
import pytest
import xlsxwriter
from doctwill._native import count_tokens

TITLE = "Walkers in winter"


def chart_book(path, columns, repeat, *, categories=False):
    with xlsxwriter.Workbook(path) as wb:
        sheet = wb.add_worksheet("Daily")
        chart = wb.add_chart({"type": "line"})
        sheet.write(0, 0, "Site")
        for row in range(1, 9):
            label = "Harbour " + ("district group " * repeat if categories else "")
            sheet.write(row, 0, label + f"Station{row}")
        for column in range(1, columns + 1):
            name = "Visits " + ("across the waterfront " * repeat if not categories else "")
            sheet.write(0, column, name + f"Series{column}")
            for row in range(1, 9):
                sheet.write(row, column, column * row)
            chart.add_series(
                {
                    "categories": ["Daily", 1, 0, 8, 0],
                    "values": ["Daily", 1, column, 8, column],
                    "name": ["Daily", 0, column],
                }
            )
        chart.set_title({"name": TITLE})
        sheet.insert_chart("A12", chart)
    return path


@pytest.mark.parametrize("columns,repeat", [(1, 86), (3, 28), (10, 8), (40, 2), (64, 1)])
def test_the_title_survives_a_long_list_of_series(tmp_path, columns, repeat):
    path = chart_book(tmp_path / "station.xlsx", columns, repeat)
    (item,) = doctwill.ingest(path)
    chart = next(c for c in item.chunks if c["kind"] == "chart")
    title = chart["text"].splitlines()[0]
    assert TITLE in title and len(chart.units) > 1
    assert chart.units[0]["text"].startswith(title + "\n")
    assert all(count_tokens(u["text"]) <= 384 for u in chart.units)
    words = "\n".join(u["text"] for u in chart.units)
    for label in ("Station1", "Station8", "Series1", f"Series{columns}"):
        assert label in words
    assert any(TITLE in unit for unit, packet in item.records() if packet["kind"] == "chart")
    converted = next(c for c in doctwill.convert(path, to="chunks") if c["packet"]["kind"] == "chart")
    assert converted["text"] == chart["text"]


@pytest.mark.parametrize("repeat", [1, 20, 120])
def test_long_categories_still_repeat_a_short_header(tmp_path, repeat):
    path = chart_book(tmp_path / "categories.xlsx", 2, repeat, categories=True)
    (item,) = doctwill.ingest(path)
    chart = next(c for c in item.chunks if c["kind"] == "chart")
    assert TITLE in chart.units[0]["text"]
    assert "Series1" in chart.units[0]["text"]
    assert all(count_tokens(u["text"]) <= 384 for u in chart.units)
