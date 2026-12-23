"""Letters in number formats that are no codes are no text. `aaa` names the weekday in Chinese, Japanese and Korean sheets,
scripts write the year of a date as `AAAA` or `JJJJ`, and a unit without quotes makes a format that no sheet can show."""

import datetime
import html
import zipfile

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
    # An office hides small numbers. The section without a condition is for those below zero.
    (r"[>=5]##,###,##0;;\<\5", 1, "<5"),
    (r"[>=5]##,###,##0;;\<\5", 1234, "1,234"),
    # No condition holds for a negative number, and the section for all others writes no sign.
    ('[>=1000000]0.0,,"M";[>=1000]0.0,"K";0', 5000, "5.0K"),
    ('[>=1000000]0.0,,"M";[>=1000]0.0,"K";0', -5000, "-5000"),
    ('[>=1000]0.0,"K";[Red]0', -5000, "-5000"),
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
    text = html.unescape(doctwill.load(path).content).splitlines()
    [packets] = doctwill.ingest(path)
    passages = "\n".join(chunk["text"] for chunk in packets.chunks).splitlines()
    for row, (_, _, wanted) in enumerate(CELLS, 1):
        assert f"| visit {row} | {wanted} |" in text
        assert f"visit {row}: {wanted}" in passages


def test_a_sign_in_two_halves_makes_no_date_of_a_number(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    raw, path = tmp_path / "raw.xlsx", tmp_path / "prices.xlsx"
    with writer.Workbook(raw) as book:
        sheet = book.add_worksheet("Prices")
        sheet.write_row(0, 0, ["Item", "Price"])
        for row, price in enumerate([1651.5, 12, 7.25], 1):
            sheet.write(row, 0, f"item {row}")
            sheet.write_number(row, 1, price, book.add_format({"num_format": r"\LOCK#,##0"}))
    with zipfile.ZipFile(raw) as old, zipfile.ZipFile(path, "w") as new:
        for name in old.namelist():
            new.writestr(name, old.read(name).replace(rb"\LOCK", rb"\_xd83d_\_xdd12_"))
    assert "| item 1 | \U0001f5121,652 |" in doctwill.load(path).content
    passages = "\n".join(c["text"] for part in doctwill.ingest(path) for c in part.chunks)
    assert "\U0001f5121,652" in passages and "19" not in passages
    with doctwill.read_workbook(path) as book:
        rows = [row for table in book.sheets[0].tables for row in table.iter_rows()]
    assert [row["Price"] for row in rows if row["Item"] == "item 1"] == [1651.5]


@pytest.mark.parametrize(
    ("code", "value", "text"),
    [
        ("[>=100]0.00;0.000;0.0000", 100, "100.00"),
        ("[>=100]0.00;0.000;0.0000", 10, "10.0000"),
        ("[>=100]0.00;0.000;0.0000", -10, "-10.000"),
        ("[>=100]0.00;0.000", 10, "10.000"),
        ("[>=100]0.00;0.000;@", 10, "10.000"),
        ("[>=100]0.00;0.000;0.0000;@", 10, "10.0000"),
    ],
)
def test_a_section_beside_a_condition_keeps_its_numbers(code, value, text):
    assert doctwill.format_cell_value(value, code) == text
