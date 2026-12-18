"""Compare typed workbook values with the previous reader's public conversion functions."""

import datetime as dt
import random

import pytest
from doctwill.workbook import cells
from doctwill.workbook._formats import BUILTIN_FORMATS, elapsed, from_iso, from_serial
from openpyxl.styles import numbers
from openpyxl.utils.datetime import CALENDAR_MAC_1904, CALENDAR_WINDOWS_1900, from_excel, from_ISO8601


def test_builtin_formats_and_elapsed_units():
    assert BUILTIN_FORMATS == numbers.BUILTIN_FORMATS
    for code in [*BUILTIN_FORMATS.values(), *cells._EAST_ASIAN_FORMATS.values()]:
        assert (cells.temporal_kind(code) == cells.DURATION) == numbers.is_timedelta_format(code)
    for unit in ("h", "HH", "m", "mM", "s", "SS", "d", "mmm", "hhh", "sss", "ms"):
        code = f"[{unit}]:mm:ss.000"
        expected = numbers.is_timedelta_format(code)
        assert (cells.temporal_kind("[Red]" + code) == cells.DURATION) == expected
        assert cells.temporal_kind(f'0 "{code}"') == cells.BLANK
        assert cells.temporal_kind(f"0;{code}") == cells.BLANK


@pytest.mark.parametrize("epoch", [CALENDAR_WINDOWS_1900, CALENDAR_MAC_1904])
def test_serial_dates_times_and_elapsed_days(epoch):
    rng = random.Random(421)
    values = [-1, -0.5, 0, 0.5, 1, 59, 59.5, 60, 60.5, 61, 1462, 2957000]
    # The last half millisecond of the day can round to midnight, even on days 0 and 59.
    for day in (0, 1, 59, 60, 61):
        values.extend(day - n / 86_400_000 for n in (0.49, 0.5, 0.51))
    values.extend((n + 0.5) / 86_400_000 for n in range(1000))
    values.extend(rng.uniform(-50000, 100000) for _ in range(2000))
    values.extend(rng.random() for _ in range(1000))
    for value in values:
        assert from_serial(value, epoch == CALENDAR_MAC_1904) == from_excel(value, epoch), value
        assert elapsed(value) == from_excel(value, epoch, timedelta=True), value


def test_cell_dates_keep_numbers_outside_the_calendar():
    styles = cells.Styles()
    styles.temporal = {"d": cells.DATE, "t": cells.TIME, "dt": cells.DATETIME, "e": cells.DURATION}
    reader = cells.CellReader(None, styles, False)
    assert reader.value("n", "d", "60") == dt.date(1900, 2, 28)
    assert reader.value("n", "dt", "61") == dt.datetime(1900, 3, 1)
    assert reader.value("n", "d", "0.5") == 0.5
    assert reader.value("n", "t", "0.5") == dt.time(12)
    assert reader.value("n", "t", "-0.5") == -0.5
    assert reader.value("n", "e", "-0.5") == dt.timedelta(hours=-12)
    for style in styles.temporal:
        assert reader.value("n", style, "1e99") == 1e99


def test_iso_cells_read_dates_times_and_durations():
    dates = ("", "0001-01-01", "1900-02-28", "2024-02-29", "9999-12-31")
    times = ("", "00:00", "07:30:59", "18:00:00.1", "10:30:20.05Z", "23:59:59.999999", "13:57:00+08:00")
    for day in dates:
        for clock in times:
            for between in ("", "T"):
                if clock or day:
                    text = day + between + clock
                    assert from_iso(text) == from_ISO8601(text)
    for text in ("PT0S", "PT120H", "PT3M", "PT72H2M1.05S", "PT0.001S", "PT5400.5S", "2021-05-03 14:15"):
        assert from_iso(text) == from_ISO8601(text)
    reader = cells.CellReader(None, cells.Styles(), True)
    for text in ("1900-02-29", "20220212", "24:00", "03:30:60", "PT", "P1D", "PT4.1234S", "x"):
        with pytest.raises(ValueError):
            from_ISO8601(text)
        assert reader.value("d", None, text) == text
