"""Dates whose format names the weekday with the letters `aaa` or `aaaa`, as Chinese, Japanese and Korean sheets do, and
dates whose format has the letters of another language, such as `AAAA` for the year. These letters are no text."""

import datetime

import doctwill
import pytest

MOMENT = datetime.datetime(2024, 1, 15, 14, 30)
SHOWN = {
    "yyyy/m/d(aaa)": "2024/1/15(Mon)",
    "[$-404]aaaa;@": "Monday",
    '[$-411]m"月"d"日"(aaa)': "1月15日(Mon)",
    # The author meant the year. The sheet shows a weekday, which tells no date.
    "DD/MM/AAAA": "2024-01-15 14:30:00",
    "aaaa-mm-dd": "2024-01-15 14:30:00",
    "TT.MM.JJJJ": "2024-01-15 14:30:00",
}


def test_the_letters_of_a_weekday_or_a_year_are_no_text(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "visits.xlsx"
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet("Visits")
        sheet.write_row(0, 0, ["Visit", "Day"])
        for row, mask in enumerate(SHOWN, 1):
            sheet.write(row, 0, f"visit {row}")
            sheet.write_datetime(row, 1, MOMENT, book.add_format({"num_format": mask}))
    lines = [f"visit {row} | {text}" for row, text in enumerate(SHOWN.values(), 1)]
    text = doctwill.load(path).content
    [packets] = doctwill.ingest(path)
    passages = "\n".join(chunk["text"] for chunk in packets.chunks)
    for line in lines:
        assert line in text and line in passages
