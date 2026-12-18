"""Number formats and the date and time values stored in SpreadsheetML cells."""

import re
from datetime import date, datetime, time, timedelta

# ECMA-376, 18.8.30. Column.number_format exposes the spelling of the code, including
# the spacing and escapes. Keep the historical unseparated spelling of 44 for that API.
BUILTIN_FORMATS = {
    0: "General",
    1: "0",
    2: "0.00",
    3: "#,##0",
    4: "#,##0.00",
    5: '"$"#,##0_);("$"#,##0)',
    6: '"$"#,##0_);[Red]("$"#,##0)',
    7: '"$"#,##0.00_);("$"#,##0.00)',
    8: '"$"#,##0.00_);[Red]("$"#,##0.00)',
    9: "0%",
    10: "0.00%",
    11: "0.00E+00",
    12: "# ?/?",
    13: "# ??/??",
    14: "mm-dd-yy",
    15: "d-mmm-yy",
    16: "d-mmm",
    17: "mmm-yy",
    18: "h:mm AM/PM",
    19: "h:mm:ss AM/PM",
    20: "h:mm",
    21: "h:mm:ss",
    22: "m/d/yy h:mm",
    37: "#,##0_);(#,##0)",
    38: "#,##0_);[Red](#,##0)",
    39: "#,##0.00_);(#,##0.00)",
    40: "#,##0.00_);[Red](#,##0.00)",
    41: r'_(* #,##0_);_(* \(#,##0\);_(* "-"_);_(@_)',
    42: r'_("$"* #,##0_);_("$"* \(#,##0\);_("$"* "-"_);_(@_)',
    43: r'_(* #,##0.00_);_(* \(#,##0.00\);_(* "-"??_);_(@_)',
    44: r'_("$"* #,##0.00_)_("$"* \(#,##0.00\)_("$"* "-"??_)_(@_)',
    45: "mm:ss",
    46: "[h]:mm:ss",
    47: "mmss.0",
    48: "##0.0E+0",
    49: "@",
}


def elapsed(days: float) -> timedelta:
    """Elapsed time has no epoch. Keep the reader's rounding from microseconds to milliseconds."""
    value = timedelta(days=days)
    micros = value.microseconds
    if micros % 1000:
        value += timedelta(microseconds=round(micros / 1000) * 1000 - micros)
    return value


def from_serial(number: float, date1904: bool) -> datetime | time:
    """Serial days and fractions of a day (ECMA-376, 18.17.4)."""
    days, fraction = divmod(number, 1)
    # Round via seconds even at half a millisecond. Midnight can carry into the next day.
    clock = timedelta(milliseconds=round(fraction * 86400 * 1000))
    if 0 <= number < 1 and not clock.days:
        return (datetime.min + clock).time()
    if date1904:
        epoch = datetime(1904, 1, 1)
    else:
        # Excel reserves day 60 for a fictitious leap day. Both 59 and 60 read as February 28.
        epoch = datetime(1899, 12, 30)
        if 0 < number < 60:
            days += 1
    return epoch + timedelta(days=days) + clock


# Excel's ISO 8601 cells have millisecond precision and no time zone. As in earlier
# releases, read the recoverable prefix (including a date alone) and ignore any suffix.
_DATE = re.compile(r"(\d{4})-(\d\d)-(\d\d)")
_CLOCK = re.compile(r"T?(\d\d):(\d\d)(?::(\d\d)(?:\.(\d{1,3}))?)?")
_DURATION = re.compile(r"PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+(?:\.\d{1,3})?)S)?")


def from_iso(text: str) -> date | time | timedelta:
    """Read t="d" cells, including the PT... durations some writers put in them."""
    if text.startswith("PT"):
        duration = _DURATION.match(text)
        if duration and duration.end() > 2:
            hours, minutes, seconds = duration.groups("0")
            return timedelta(hours=int(hours), minutes=int(minutes), seconds=float(seconds))
    calendar = _DATE.match(text)
    day = date(*map(int, calendar.groups())) if calendar else None
    clock = _CLOCK.match(text, calendar.end() if calendar else 0)
    if clock:
        h, m, s, fraction = clock.groups("0")
        value = time(int(h), int(m), int(s), int(fraction.ljust(6, "0")))
        return datetime.combine(day, value) if day else value
    if day:
        return day
    raise ValueError("Invalid spreadsheet date or time")
