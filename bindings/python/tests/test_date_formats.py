"""Letters in number formats that are no codes are no text. `aaa` names the weekday in Chinese, Japanese and Korean sheets,
scripts write the year of a date as `AAAA` or `JJJJ`, and a unit without quotes makes a format that no sheet can show."""

import datetime

import doctwill
import pytest

MOMENT = datetime.datetime(2024, 1, 15, 14, 30)
CELLS = [
    ("yyyy/m/d(aaa)", MOMENT, "2024/1/15(Mon)"),
    ("[$-404]aaaa;@", MOMENT, "Monday"),
    ('[$-411]m"月"d"日"(aaa)', MOMENT, "1月15日(Mon)"),
    # The author meant the year. The sheet shows a weekday, which tells no date.
    ("DD/MM/AAAA", MOMENT, "2024-01-15 14:30:00"),
    ("aaaa-mm-dd", MOMENT, "2024-01-15 14:30:00"),
    ("TT.MM.JJJJ", MOMENT, "2024-01-15 14:30:00"),
    ("#,##0 USD", 1234.5, "1234.5"),
    ("0 Std", 5, "5"),
    ('0" h"', 5, "5 h"),
    # 59.7 seconds, and 59.996 seconds, which round to a full minute
    ("[mm]:ss.0", 8159.7 / 86400, "135:59.7"),
    ("mm:ss.0", 119.996 / 86400, "02:00.0"),
    ("[ss].00", 8.64 / 86400, "08.64"),
    # Text between the codes does not make a month of the minutes, and the month behind a time is one.
    ('m"m "ss"s"', 0.0056319775, "8m 07s"),
    (r"mm\.ss", MOMENT, "30.00"),
    (r"hh\.mm\.ss\ dd\.mm\.yyyy", MOMENT, "14.30.00 15.01.2024"),
    (r"hh:mm\ AM/PM\ yyyy/mm/dd", MOMENT, "02:30 PM 2024/01/15"),
    (r"hh:mm\ AM/PM\ mmm\-dd\-yyyy", MOMENT, "02:30 PM Jan-15-2024"),
]


def test_a_cell_shows_its_date_or_number_whatever_letters_its_format_has(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "visits.xlsx"
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet("Visits")
        sheet.write_row(0, 0, ["Visit", "Day"])
        for row, (mask, value, _) in enumerate(CELLS, 1):
            sheet.write(row, 0, f"visit {row}")
            shown = book.add_format({"num_format": mask})
            if isinstance(value, datetime.datetime):
                sheet.write_datetime(row, 1, value, shown)
            else:
                sheet.write_number(row, 1, value, shown)
    text = doctwill.load(path).content.splitlines()
    [packets] = doctwill.ingest(path)
    passages = "\n".join(chunk["text"] for chunk in packets.chunks).splitlines()
    for row, (_, _, wanted) in enumerate(CELLS, 1):
        assert f"| visit {row} | {wanted} |" in text
        assert f"visit {row}: {wanted}" in passages
