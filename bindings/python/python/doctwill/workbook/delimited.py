# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""CSV and TSV files: the same tables as a worksheet, from text."""

from __future__ import annotations

import codecs
import csv
import datetime
import io
import re
import threading
from collections.abc import Callable, Iterator

from doctwill._native import DelimitedReader, DocumentError, LimitError
from doctwill.workbook.model import CellError, InvalidWorkbookError, WorkbookLimitError, WorkbookLimits
from doctwill.workbook.package import Clock

_SAMPLE = 64 << 10
_ERRORS = frozenset(
    ("#N/A", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#NULL!", "#SPILL!", "#CALC!", "#GETTING_DATA")
)
_INTEGER = re.compile(r"-?(?:0|[1-9][0-9]{0,17})", re.ASCII)
_DATE = re.compile(
    r"([0-9]{4})([-/])([0-9]{1,2})\2([0-9]{1,2})"
    r"(?:[ T]([0-9]{1,2}):([0-9]{2})(?::([0-9]{2})(?:\.([0-9]{1,6}))?)?)?",
    re.ASCII,
)
_ENCODINGS = {
    "big5": "cp950",
    "gb2312": "gb18030",
    "gbk": "gb18030",
    "shift_jis": "cp932",
    "euc-kr": "cp949",
    "iso-8859-1": "cp1252",
    "ascii": "utf-8",
    "windows-1252": "cp1252",
}


def _date(text: str):
    match = _DATE.fullmatch(text)
    year, _, month, day, hour, minute, second, fraction = match.groups()
    try:
        if hour is None:
            return datetime.date(int(year), int(month), int(day))
        return datetime.datetime(
            int(year),
            int(month),
            int(day),
            int(hour),
            int(minute),
            int(second or 0),
            int((fraction or "0").ljust(6, "0")),
        )
    except ValueError:
        return None


def caster(column_type: str) -> Callable[[str], object] | None:
    """How the text of a column of that type becomes a value; None for text."""

    def safe(convert):
        def cast(text):
            if text in _ERRORS:
                return CellError(text)
            try:
                return convert(text)
            except (ValueError, AttributeError):
                return text  # a summary row's label in a number column stays text

        return cast

    if column_type == "integer":
        return safe(int)
    if column_type == "float":
        return safe(lambda text: int(text) if _INTEGER.fullmatch(text) else float(text))
    if column_type in ("date", "datetime"):

        def as_date(text):
            value = _date(text)
            if value is None:
                raise ValueError(text)
            if column_type == "datetime" and not isinstance(value, datetime.datetime):
                return datetime.datetime(value.year, value.month, value.day)
            return value

        return safe(as_date)
    if column_type == "boolean":
        return safe(
            lambda text: (
                {"true": True, "false": False}[text.lower()] if text.lower() in ("true", "false") else text
            )
        )
    return None


class _View(io.RawIOBase):
    """A reading position of its own in a stream that other readers share."""

    def __init__(self, stream, lock: threading.Lock, start: int):
        super().__init__()
        self._stream, self._lock, self._at = stream, lock, start

    def readable(self) -> bool:
        return True

    def readinto(self, buffer) -> int:
        with self._lock:
            self._stream.seek(self._at)
            data = self._stream.read(len(buffer))
        buffer[: len(data)] = data
        self._at += len(data)
        return len(data)


class Delimited:
    """A CSV or TSV file. Its rows are read again for each pass, from the caller's stream or file."""

    def __init__(self, stream, tab: bool, limits: WorkbookLimits, clock: Clock):
        self._stream, self._limits, self._lock = stream, limits, threading.Lock()
        size = stream.seek(0, 2)
        if size > limits.max_total_bytes:
            raise WorkbookLimitError("max_total_bytes", limits.max_total_bytes, f"{size:,} bytes")
        self._start, self.encoding = self._find_encoding(clock)
        with self._text() as text:
            sample = text.read(_SAMPLE).replace("\0", "")
        self._skip = 0
        first = sample.split("\n", 1)[0].strip()
        if not tab and re.fullmatch(r"sep=.", first):  # a line Excel writes to name the delimiter
            self.delimiter, self._skip = first[4], 1
        else:
            self.delimiter = "\t" if tab else self._find_delimiter(sample)
        self._quoting = csv.QUOTE_NONE if tab else csv.QUOTE_MINIMAL

    def _find_encoding(self, clock: Clock) -> tuple[int, str]:
        """Where the text starts (after a byte order mark), and its encoding."""
        stream = self._stream
        with self._lock:
            stream.seek(0)
            head = stream.read(4)
        for mark, name in (
            (codecs.BOM_UTF8, "utf-8"),
            (codecs.BOM_UTF32_LE, "utf-32"),
            (codecs.BOM_UTF32_BE, "utf-32"),
            (codecs.BOM_UTF16_LE, "utf-16"),
            (codecs.BOM_UTF16_BE, "utf-16"),
        ):
            if head.startswith(mark):
                return (len(mark) if name == "utf-8" else 0), name
        with self._lock:
            stream.seek(0)
            start = stream.read(4096)
        if start.count(0) * 4 > len(start):  # UTF-16 without a byte order mark: every other byte is zero
            return 0, "utf-16-le" if start[1::2].count(0) > start[0::2].count(0) else "utf-16-be"
        decoder = codecs.getincrementaldecoder("utf-8")()
        view = _View(stream, self._lock, 0)
        sample = b""
        while True:
            clock.check()
            chunk = view.read(1 << 20)
            if not sample:
                sample = chunk[:_SAMPLE]
            try:
                decoder.decode(chunk, final=not chunk)
            except UnicodeDecodeError as error:
                window = chunk[max(0, error.start - _SAMPLE // 2) : error.start + _SAMPLE // 2]
                if error.start > _SAMPLE // 2 and b"\n" in window:  # start at a line, not inside a character
                    window = window[window.index(b"\n") + 1 :]
                return 0, self._guess(window or sample)
            if not chunk:
                return 0, "utf-8"

    @staticmethod
    def _guess(sample: bytes) -> str:
        import chardet

        found = (chardet.detect(sample).get("encoding") or "").lower()
        for name in (_ENCODINGS.get(found, found), "cp950", "gb18030", "cp932", "cp1252"):
            if not name:
                continue
            try:  # not final: the sample may end inside a character
                codecs.getincrementaldecoder(name)().decode(sample, final=False)
                return name
            except (UnicodeDecodeError, LookupError):
                continue
        return "cp1252"

    def _text(self) -> io.TextIOWrapper:
        raw = io.BufferedReader(_View(self._stream, self._lock, self._start), 1 << 16)
        return io.TextIOWrapper(raw, encoding=self.encoding, errors="replace", newline="")

    def _find_delimiter(self, sample: str) -> str:
        lines = [line for line in sample.splitlines()[:50] if line.strip()][:-1] or sample.splitlines()[:1]
        best, score = ",", (0, 0)
        for candidate in (",", ";", "\t", "|"):
            widths = [len(row) for row in csv.reader(lines, delimiter=candidate) if row]
            if not widths:
                continue
            common = max(set(widths), key=widths.count)
            found = (widths.count(common) if common > 1 else 0, common)
            if found > score:
                best, score = candidate, found
        return best

    def _read(self, clock: Clock, scan: bool):
        reader = DelimitedReader(
            self.delimiter,
            self._quoting != csv.QUOTE_NONE,
            self._skip,
            int(self._limits.max_columns),
            int(self._limits.max_value_bytes),
            csv.field_size_limit(),
        )
        with self._text() as text:
            while True:
                clock.check()
                chunk = text.read(65536)
                try:
                    rows = reader.feed(chunk, not chunk, scan)
                except LimitError as exc:
                    raise WorkbookLimitError(*exc.args) from exc
                except DocumentError as exc:
                    raise InvalidWorkbookError(str(exc)) from exc
                yield from rows
                if not chunk:
                    break

    def scan(self, clock: Clock):
        """Only the structural codes cross the language boundary on the first pass."""
        yield from self._read(clock, True)

    def rows(self, clock: Clock) -> Iterator[tuple[int, bool, list[int], list[str], None]]:
        yield from self._read(clock, False)
