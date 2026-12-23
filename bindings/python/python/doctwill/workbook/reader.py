# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""``read_workbook()``: one scan of the file finds the tables; their rows are streamed from it on demand."""

from __future__ import annotations

import datetime
import io
import os
import re
import shutil
import tempfile
import zlib
from collections.abc import Callable, Iterator, Sequence
from contextlib import suppress
from dataclasses import replace
from pathlib import Path
from typing import IO, Union

from doctwill._columns import get_column_letter
from doctwill.core.base import ConversionError, UnsupportedFormatError
from doctwill.utils.number_format import format_cell_value
from doctwill.workbook import cells as k
from doctwill.workbook.cells import CellReader, Styles, text_kind
from doctwill.workbook.delimited import Delimited, caster
from doctwill.workbook.drawings import image_from_part, in_cell_pictures, read_drawing
from doctwill.workbook.layout import Grid, TablePlan, find_tables
from doctwill.workbook.model import (
    CellError,
    CellValue,
    InvalidWorkbookError,
    Row,
    Sheet,
    SheetImage,
    Table,
    TitleRow,
    UncachedFormula,
    Workbook,
    WorkbookError,
    WorkbookLimitError,
    WorkbookLimits,
)
from doctwill.workbook.package import (
    Clock,
    Package,
    Runs,
    SharedStrings,
    cell_position,
    range_position,
    typed_errors,
)
from doctwill.workbook.sheetxml import SheetXml

Source = Union[str, "os.PathLike[str]", IO[bytes], bytes]

_FORMATS = {".xlsx": "xlsx", ".xlsm": "xlsm", ".xls": "xls", ".csv": "csv", ".tsv": "tsv"}
# Templates and add-ins are workbooks with another ending.
_FORMATS |= {".xltx": "xlsx", ".xltm": "xlsm", ".xlam": "xlsm", ".xlt": "xls", ".xla": "xls"}
_ZIP, _OLE2 = b"PK\x03\x04", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"
# What else a file with the name of a workbook can be: text in fields, and markup with tables in it.
_FIELDS, _MARKUP = ("csv", "tsv", "txt", "md"), ("html", "eml", "xml")
_SHEETS_2003 = b"urn:schemas-microsoft-com:office:spreadsheet"
_HEAD = 64 << 10  # bytes that tell the format
# Files of other spreadsheet programs that look like text in fields. "ID;P" alone can begin a table of IDs and prices.
_SYLK = re.compile(rb"[\r\n](?:C;(?:[XY]\d{1,5};){1,2}K|B;[XY]\d{1,5};[XY]\d{1,5})")
_DIF = re.compile(rb'TABLE(?:\r\n?|\n)0,1(?:\r\n?|\n)"')
_ENCRYPTED = "EncryptedPackage".encode("utf-16-le")
_MAX_SAMPLES = 1_000  # formulas without a stored value listed per sheet
_MAX_FORMULA = 8_192  # characters, Excel's own limit
_MAX_LINK_CELLS = 10_000  # a hyperlink over a larger range is given to its first cell only


def read_workbook(
    source: Source,
    *,
    limits: WorkbookLimits | None = None,
    filename: str | None = None,
    include_formulas: bool = False,
    xls_engine: str = "auto",
) -> Workbook:
    """Read a spreadsheet as typed tables.

    Args:
        source: a path, a binary file object (seekable or not) or the file's bytes. Formats: ``.xlsx``,
            ``.xlsm``, ``.xls`` (Excel 2 to 2003), their templates and add-ins (``.xltx``, ``.xltm``,
            ``.xlam``, ``.xlt``, ``.xla``), ``.csv`` and ``.tsv``. The content decides, not the extension:
            a web page, a web archive, Excel 2003 XML or plain text named ``.xls`` is read as what it is,
            and :attr:`Workbook.format` tells it. Only text named ``.csv`` or ``.tsv`` is always read as such.
        limits: bounds on the work the file may cause (:class:`WorkbookLimits`; its defaults when None).
        include_formulas: expose worksheet formulas by cell address, including cached ones.
        filename: the file's name, when ``source`` is a stream or bytes.
        xls_engine: "auto" and "native" read ``.xls`` files in this process, with the values that they store.
            "libreoffice" converts them with LibreOffice first, which has to be installed.

    Returns:
        An open :class:`Workbook`; close it (or use ``with``) when done. The file is scanned once here; rows
        are read again from it by :meth:`Table.iter_rows`. Formulas are never computed.

    Raises:
        UnsupportedFormatError: the extension is not one of the above.
        WorkbookLimitError: the file exceeds a limit; ``.limit`` names which.
        InvalidWorkbookError: the file is damaged, uses unsupported encryption or is not a spreadsheet.
        ConversionError: LibreOffice was asked for and could not convert a ``.xls`` file.
    """
    if xls_engine not in ("auto", "native", "libreoffice"):
        raise ValueError("xls_engine must be auto, native or libreoffice")
    limits = WorkbookLimits() if limits is None else limits
    if not isinstance(limits, WorkbookLimits):
        raise TypeError("limits must be a WorkbookLimits")
    clock = Clock(limits)
    state = _State()
    closers: list[Callable[[], None]] = []
    try:
        stream, fmt, stem = _open(source, filename, limits, closers, xls_engine == "libreoffice")
        if fmt == "encrypted":
            from doctwill._native import DocumentError, LimitError, _excel_package

            limit = min(64 << 20, int(limits.max_total_bytes))
            if stream.seek(0, 2) > limit:
                raise WorkbookLimitError("max_total_bytes", limit)
            stream.seek(0)
            try:
                package = _excel_package(stream.read(limit + 1), int(limits.max_total_bytes))
            except LimitError as exc:
                raise WorkbookLimitError("max_total_bytes", limits.max_total_bytes, str(exc)) from exc
            except (DocumentError, UnsupportedFormatError):
                package = None
            if package is None:
                raise InvalidWorkbookError("the workbook is password-protected")
            fmt, raw = package
            stream = io.BytesIO(raw)
            limits = replace(limits, max_total_bytes=limits.max_total_bytes - len(raw))
            clock.check()
        unseen = dict
        notices = ()
        if fmt in _FIELDS:
            sheets = _DelimitedBook(stream, fmt, stem, limits, clock, state).read()
        else:
            sheets = damage = None
            if fmt == "xls" and xls_engine != "libreoffice":
                try:
                    sheets = _read_biff(stream, limits, clock, state, closers)
                except InvalidWorkbookError as exc:
                    damage = exc
            if sheets is not None:
                sheets, cells = sheets
                unseen = cells.copy
            else:
                if fmt == "xls" and xls_engine == "libreoffice":
                    stream = _from_xls(stream, clock, closers)
                elif fmt == "xls" or fmt in _MARKUP:
                    try:
                        stream, notices = _packaged(stream, fmt, stem, limits, clock, include_formulas)
                    except InvalidWorkbookError as exc:
                        raise damage or exc from None

                def scan(source):
                    book = _XlsxBook(source, limits, clock, state)
                    book.include_formulas = include_formulas
                    closers.append(book.close)
                    return book, book.read()

                try:
                    book, sheets = scan(stream)
                except InvalidWorkbookError:
                    from doctwill._native import DocumentError, LimitError, _recover_package

                    if fmt not in ("xlsx", "xlsm") or stream.seek(0, 2) > 64 << 20:
                        raise
                    clock.check()
                    stream.seek(0)
                    try:
                        result = _recover_package(
                            stream.read((64 << 20) + 1), "book." + fmt, limits.max_total_bytes
                        )
                    except LimitError as exc:
                        raise WorkbookLimitError("max_total_bytes", limits.max_total_bytes, str(exc)) from exc
                    except DocumentError as exc:
                        raise InvalidWorkbookError(str(exc)) from exc
                    if result is None:
                        raise
                    raw, warning = result
                    notices = (warning,)
                    clock.check()
                    state.notices.clear()
                    book, sheets = scan(io.BytesIO(raw))
                unseen = book.unseen
        closers.append(state.close)
        return Workbook(
            fmt,
            tuple(sheets),
            _on_close=closers,
            _unseen=unseen,
            warnings=(*notices, *state.notices),
            _salvaged=bool(notices),
        )
    except BaseException:
        for close in reversed(closers):
            with suppress(Exception):  # preserve the original read failure
                close()
        raise


class _State:
    closed = False

    def __init__(self) -> None:
        self.notices: list[str] = []  # what a sheet states and nobody shows

    def close(self) -> None:
        self.closed = True

    def check(self) -> None:
        if self.closed:
            raise WorkbookError("the workbook is closed")


# --------------------------------------------------------------------------- opening the source


def _open(source: Source, filename: str | None, limits: WorkbookLimits, closers: list, converted: bool):
    """``(seekable binary stream, format, name without extension)``. ``converted``: LibreOffice gets what
    is named ``.xls``, whatever it holds."""
    if isinstance(source, (str, os.PathLike)):
        path = Path(source)
        name = Path(filename or path.name)
        fmt = _FORMATS.get(name.suffix.lower())
        if fmt is None:
            raise UnsupportedFormatError(
                f"read_workbook() reads .xlsx, .xlsm and .xls files, their templates and add-ins, .csv and .tsv files, "
                f"not {name.suffix or 'files without an extension'}"
            )
        stream = open(path, "rb")  # noqa: SIM115 - owned by the workbook until close()
        closers.append(stream.close)
        return stream, _checked(stream, fmt, name, converted), name.stem
    if isinstance(source, (bytes, bytearray, memoryview)):
        stream = io.BytesIO(bytes(source))
    elif isinstance(source, io.TextIOBase) or not hasattr(source, "read"):
        raise TypeError("read_workbook() takes a path, a file object opened in binary mode, or bytes")
    else:
        stream = source
        if not (getattr(stream, "seekable", None) and stream.seekable()):
            stream = _spooled(stream, limits)
            closers.append(stream.close)
    name = filename or getattr(source, "name", None)
    name = Path(name) if isinstance(name, str) else None
    fmt = _FORMATS.get(name.suffix.lower()) if name is not None else None
    fmt = _sniff(stream) if fmt is None else _checked(stream, fmt, name, converted)
    return stream, fmt, (name.stem if name is not None else "Sheet1")


def _spooled(stream, limits: WorkbookLimits):
    """A seekable copy of a stream that is not: in memory up to 8 MiB, else in a temporary file."""
    copy = io.BytesIO()
    size = 0
    while True:
        chunk = stream.read(1 << 20)
        if not chunk:
            break
        size += len(chunk)
        if size > limits.max_total_bytes:
            copy.close()
            raise WorkbookLimitError("max_total_bytes", limits.max_total_bytes)
        if isinstance(copy, io.BytesIO) and size > 8 << 20:
            spilled = tempfile.TemporaryFile(prefix="doctwill-workbook-")  # noqa: SIM115 - owned by the workbook until close()
            spilled.write(copy.getvalue())
            copy = spilled
        copy.write(chunk)
    copy.seek(0)
    return copy


def _head(stream) -> bytes:
    stream.seek(0)
    head = stream.read(_HEAD)
    stream.seek(0)
    return head


def _signed(stream, head: bytes, fmt: str | None) -> str | None:
    """The format of a workbook that its first bytes tell, else None: an .xls named .xlsx is read as .xls, an
    .xlsx named .xls as .xlsx. A password-protected one is ``encrypted``."""
    if head.startswith(_ZIP):
        return fmt if fmt in ("xlsx", "xlsm") else "xlsx"
    if not head.startswith(_OLE2):
        return None
    start = stream.read(1 << 20)
    stream.seek(max(0, stream.seek(0, 2) - (1 << 16)))
    encrypted = _ENCRYPTED in start or _ENCRYPTED in stream.read()
    stream.seek(0)
    return "encrypted" if encrypted else "xls"


def _markup(found: str, head: bytes) -> bool:
    """Whether this is markup that can hold tables. Of XML only the one of Excel 2003 does."""
    return found in _MARKUP and (found != "xml" or _SHEETS_2003 in head.replace(b"\0", b""))


def _refuse_codes(head: bytes, name: str) -> None:
    """Refuse the file of another spreadsheet program whose lines hold codes, before they pass for values."""
    kind = None
    if head.startswith(b"ID;P") and _SYLK.search(head):
        kind = "a SYLK file"
    elif _DIF.match(head):
        kind = "a DIF file"
    elif head.startswith(b"\x1f\x8b"):
        with suppress(zlib.error):
            if b"gnumeric.org/" in zlib.decompressobj(31).decompress(head, 1 << 10):
                kind = "a Gnumeric workbook"
    if kind:
        raise InvalidWorkbookError(
            f"{name} is {kind}, which DocTwill does not read. For a file named .xls, "
            'xls_engine="libreoffice" converts it'
        )


def _sniff(stream) -> str:
    """The format of a file without a name that tells one. What looks like nothing else is text in fields."""
    from doctwill._native import DocumentError, route

    head = _head(stream)
    if signed := _signed(stream, head, None):
        return signed
    _refuse_codes(head, "the file")
    with suppress(DocumentError, UnsupportedFormatError):
        found, _ = route("", head)
        if found == "xls" or _markup(found, head):
            return found
    line = head.split(b"\n", 1)[0]
    return "tsv" if line.count(b"\t") > max(line.count(b","), line.count(b";")) else "csv"


def _checked(stream, fmt: str, name: Path, converted: bool) -> str:
    """The format that the content has, by the rules of ``load()``. Programs on the web give the name ``.xls`` to
    whatever Excel opens."""
    from doctwill._native import DocumentError, route

    head = _head(stream)
    if signed := _signed(stream, head, fmt):
        return signed
    if fmt in ("csv", "tsv") or converted and fmt == "xls":
        return fmt
    _refuse_codes(head, name.name)
    try:
        found, notice = route(name.name, head)
    except (DocumentError, UnsupportedFormatError) as exc:
        raise InvalidWorkbookError(str(exc)) from exc
    if found in _FIELDS or found == "xls" or _markup(found, head):
        return found
    what = (notice or "").rpartition(": read as")[0]
    raise InvalidWorkbookError(what or f"not an .{fmt} file")


def _whole(stream, limits: WorkbookLimits, clock: Clock) -> bytes:
    """All bytes of a legacy workbook, up to the limit."""
    if stream.seek(0, 2) > limits.max_total_bytes:
        raise WorkbookLimitError("max_total_bytes", limits.max_total_bytes)
    stream.seek(0)
    data = io.BytesIO()
    while part := stream.read(1 << 20):
        clock.check()
        if data.tell() + len(part) > limits.max_total_bytes:
            raise WorkbookLimitError("max_total_bytes", limits.max_total_bytes)
        data.write(part)
    return data.getvalue()


def _packaged(stream, fmt: str, name: str, limits: WorkbookLimits, clock: Clock, include_formulas: bool):
    """``(package, centred cells of each sheet, warnings)``: a workbook of Excel 2 to 2003, or one that is markup,
    written as .xlsx in memory."""
    from doctwill._native import DocumentError, LimitError, text_package, xls_package

    caps = (
        limits.max_sheets,
        limits.max_cells,
        limits.max_merges,
        limits.max_annotations,
        limits.max_total_bytes,
    )
    caps = [min(int(cap), 1 << 62) for cap in caps]
    data = _whole(stream, limits, clock)
    try:
        if fmt == "xls":
            package, warnings = xls_package(data, caps, include_formulas)
        else:
            package, warnings = text_package(data, caps, include_formulas, fmt, name)
    except LimitError as exc:
        raise WorkbookLimitError(*exc.args) from exc
    except (DocumentError, OSError) as exc:  # what is read lies in memory, so an OSError is damage too
        raise InvalidWorkbookError(str(exc)) from exc
    clock.check()
    return io.BytesIO(package), tuple(warnings)


def _from_xls(stream, clock: Clock, closers: list):
    """A legacy workbook, converted to .xlsx by LibreOffice."""
    from doctwill.utils.libreoffice import convert_office_to

    work = tempfile.TemporaryDirectory(prefix="doctwill-workbook-")
    closers.append(work.cleanup)
    source = Path(work.name) / "workbook.xls"
    stream.seek(0)
    with open(source, "wb") as copy:
        shutil.copyfileobj(stream, copy, 1 << 20)
    left = clock.left
    clock.check()
    timeout = 60 if left is None else max(1, min(60, int(left)))
    try:
        converted = convert_office_to(source, "xlsx", work.name, timeout=timeout)
    except ConversionError:
        clock.check()
        raise
    opened = open(converted, "rb")  # noqa: SIM115 - owned by the workbook until close()
    closers.append(opened.close)
    return opened


# --------------------------------------------------------------------------- workbook-wide counts


class _Budget:
    """What the whole workbook has used of its limits so far."""

    def __init__(self, limits: WorkbookLimits):
        self.limits = limits
        self.cells = self.area = self.merges = self.annotations = self.media = 0

    def add(self, what: str, count: int, limit: str) -> None:
        total = getattr(self, what) + count
        setattr(self, what, total)
        allowed = getattr(self.limits, limit)
        if total > allowed:
            raise WorkbookLimitError(limit, allowed)


# --------------------------------------------------------------------------- reading rows


class _Cursor:
    """One pass over a sheet's rows, which a table below can take over from the table above it."""

    def __init__(self, source: _SheetSource):
        self.clock = Clock(source.limits)
        self._rows = source.stream(self.clock)
        self._held = None
        self.position = 0

    def between(self, first: int, last: int):
        while True:
            row, self._held = self._held, None
            if row is None:
                row = next(self._rows, None)
                if row is None:
                    return
            if row[0] > last:
                self._held = row
                return
            self.position = row[0]
            if row[0] >= first:
                yield row

    def close(self) -> None:
        self._rows.close()


class _SheetSource:
    """Reads a sheet's rows: ``(number, hidden, columns, values, {column: formula} or None)``."""

    def __init__(self, limits: WorkbookLimits):
        self.limits = limits
        self._parked: _Cursor | None = None

    def stream(self, clock: Clock) -> Iterator[tuple]:
        raise NotImplementedError

    def fetch(self, wanted: set[int], clock: Clock) -> dict[tuple[int, int], tuple[CellValue, str | None]]:
        """``{(row, column): (value, number format)}`` of the cells of the rows ``wanted``."""
        raise NotImplementedError

    def take(self, first: int) -> _Cursor:
        cursor, self._parked = self._parked, None
        if cursor is not None:
            if cursor.position < first:
                cursor.clock.restart()
                return cursor
            cursor.close()
        return _Cursor(self)

    def release(self, cursor: _Cursor, finished: bool) -> None:
        cursor.clock.pause()
        if finished and self._parked is None:
            self._parked = cursor
        else:
            cursor.close()

    def close(self) -> None:
        if self._parked is not None:
            self._parked.close()
            self._parked = None


class _TableRows:
    """``Table.iter_rows()`` of one table."""

    def __init__(
        self,
        source: _SheetSource,
        plan: TablePlan,
        names: list[str],
        casts: list[tuple[int, Callable]],
        links: dict[int, dict[int, str]],
        comments: dict[int, dict[int, str]],
        state: _State,
    ):
        self.source, self.plan, self.names, self.casts = source, plan, names, casts
        self.links, self.comments, self.state = links, comments, state

    def __call__(self) -> Iterator[Row]:
        self.state.check()
        return self._rows()

    def _rows(self) -> Iterator[Row]:
        plan, names, casts, links, comments = self.plan, self.names, self.casts, self.links, self.comments
        if not plan.row_count:
            return
        low, high = plan.low, plan.high
        width = high - low + 1
        positions = {name: position for position, name in enumerate(names)}
        summary, fills, families = plan.summary_rows, plan.fills, plan.families
        pointer, active = 0, []
        cursor = self.source.take(plan.first_row)
        clock = cursor.clock
        finished = False
        try:
            for number, hidden, columns, values, uncached in cursor.between(plan.first_row, plan.last_row):
                if len(columns) == width and columns[0] == low and columns[-1] == high:
                    row = values
                else:
                    row = [None] * width
                    own = False
                    for column, value in zip(columns, values):
                        if low <= column <= high:
                            row[column - low] = value
                            own = True
                    if not own:
                        continue
                filled: dict[str, str] = {}
                if pointer < len(fills) or active:
                    while pointer < len(fills) and fills[pointer][0].first_row <= number:
                        merge, family = fills[pointer]
                        pointer += 1
                        value = row[merge.first_column - low] if merge.first_row == number else None
                        if value is not None:  # the columns it fills: those that hold its kind of value
                            reference = f"{get_column_letter(merge.first_column)}{merge.first_row}"
                            offsets = [
                                column - low
                                for column in range(merge.first_column, min(merge.last_column, high) + 1)
                                if not family or families.get(column, family) == family
                            ]
                            active.append((merge, value, reference, offsets))
                    if active and any(item[0].last_row < number for item in active):
                        active = [item for item in active if item[0].last_row >= number]
                    for merge, value, reference, offsets in active:
                        anchor = merge.first_column - low if merge.first_row == number else -1
                        for offset in offsets:
                            if offset != anchor:
                                row[offset] = value
                                filled[names[offset]] = reference
                for offset, cast in casts:
                    if row[offset] is not None:
                        row[offset] = cast(row[offset])
                row_links = _named(links.get(number), low, high, names) if links else {}
                row_comments = _named(comments.get(number), low, high, names) if comments else {}
                row_uncached = _named(uncached, low, high, names) if uncached else {}
                clock.pause()
                yield Row(
                    number,
                    tuple(row),
                    filled,
                    hidden,
                    number in summary,
                    row_links,
                    row_comments,
                    row_uncached,
                    positions,
                )
                clock.resume()
                self.state.check()
            finished = True
        finally:
            self.source.release(cursor, finished)


def _named(found: dict[int, object] | None, low: int, high: int, names: list[str]) -> dict:
    if not found:
        return {}
    return {names[column - low]: item for column, item in found.items() if low <= column <= high}


def _as_datetime(value):
    if type(value) is datetime.date:
        return datetime.datetime(value.year, value.month, value.day)
    return value


# --------------------------------------------------------------------------- tables from a scanned sheet


def _label(found: tuple[CellValue, str | None] | None) -> str:
    """A header or title cell as one line of text, as the sheet shows it."""
    if found is None or found[0] is None:
        return ""
    value, number_format = found
    if isinstance(value, CellError):
        text = value.code
    elif isinstance(value, str):
        text = value
    else:
        try:
            text = format_cell_value(value, number_format or "General")
        except (ValueError, ArithmeticError, TypeError):
            text = str(value)
    return " ".join(text.split())


def _make_tables(
    sheet: str,
    grid: Grid,
    source: _SheetSource,
    clock: Clock,
    budget: _Budget,
    state: _State,
    samples: list[tuple[int, int, str | None]],
    links: dict[int, dict[int, str]],
    comments: dict[int, dict[int, str]],
    cast_for: Callable[[str], Callable | None],
) -> tuple[tuple[Table, ...], dict[tuple[int, int], str]]:
    """The tables of a scanned sheet, and the texts of the header cells (for chart series names)."""
    plans = find_tables(grid, clock.check)
    budget.add(
        "area",
        sum((plan.high - plan.low + 1) * (plan.row_count + len(plan.header_rows)) for plan in plans),
        "max_cells",
    )
    wanted: set[int] = set()
    for plan in plans:
        wanted.update(row for row, _ in plan.title_rows)
        wanted.update(plan.header_rows)
        wanted.update(plan.sample_rows)
    found = source.fetch(wanted, clock)
    labels: dict[tuple[int, int], str] = {}
    tables = []
    for plan in plans:
        names = _names(plan, found)
        for row in plan.header_rows:
            for column in range(plan.low, plan.high + 1):
                if (row, column) in found:
                    labels[(row, column)] = _label(found[(row, column)])
        columns = []
        casts = []
        for offset, column in enumerate(range(plan.low, plan.high + 1)):
            kind = plan.types[offset]
            hint = next(
                (
                    found[(row, column)][1]
                    for row in plan.sample_rows
                    if (row, column) in found and found[(row, column)][1] not in (None, "General", "@")
                ),
                None,
            )
            columns.append(_column(names[offset], column, kind, hint))
            cast = cast_for(kind)
            if cast is not None:
                casts.append((offset, cast))
        titles = tuple(
            TitleRow(
                row, " ".join(text for text in (_label(found.get((row, column))) for column in where) if text)
            )
            for row, where in plan.title_rows
        )
        uncached = tuple(
            UncachedFormula(f"{get_column_letter(column)}{row}", formula)
            for row, column, formula in samples
            if plan.top <= row <= plan.bottom and plan.low <= column <= plan.high
        )
        reference = f"{get_column_letter(plan.low)}{plan.top}:{get_column_letter(plan.high)}{plan.bottom}"
        reader = _TableRows(source, plan, names, casts, links, comments, state)
        tables.append(
            Table(
                sheet,
                reference,
                titles,
                tuple(plan.header_rows),
                tuple(columns),
                plan.row_count,
                tuple(sorted(plan.summary_rows)),
                uncached,
                plan.uncached,
                reader,
            )
        )
    return tuple(tables), labels


def _column(name: str, column: int, kind: str, hint: str | None):
    from doctwill.workbook.model import Column

    return Column(name, get_column_letter(column), column, kind, hint)


def _names(plan: TablePlan, found) -> list[str]:
    """Column names: the header rows' texts, top-down, joined with ``/``; unique."""
    covering: dict[tuple[int, int], tuple[int, int]] = {}
    for merge in plan.header_merges:
        for row in plan.header_rows:
            if merge.first_row <= row <= merge.last_row:
                for column in range(max(plan.low, merge.first_column), min(plan.high, merge.last_column) + 1):
                    covering[(row, column)] = (merge.first_row, merge.first_column)
    names: list[str] = []
    used: set[str] = set()
    following: dict[str, int] = {}  # the next suffix to try for a repeated name
    for column in range(plan.low, plan.high + 1):
        parts: list[str] = []
        previous = None
        for row in plan.header_rows:
            anchor = covering.get((row, column), (row, column))
            if anchor == previous:
                continue
            previous = anchor
            text = _label(found.get(anchor))
            if text and (not parts or parts[-1] != text):
                parts.append(text)
        base = "/".join(parts) or f"column_{get_column_letter(column)}"
        name, suffix = base, following.get(base.casefold(), 2)
        while name.casefold() in used:
            name, suffix = f"{base}_{suffix}", suffix + 1
        following[base.casefold()] = suffix
        used.add(name.casefold())
        names.append(name)
    return names


def _column_letters(ranges, last_column):
    """The letters of the columns in these ranges, up to the last one with content."""
    columns, done = [], 0
    for first, last in sorted(ranges):
        columns += range(max(first, done + 1), min(last, last_column) + 1)
        done = max(done, last)
    return tuple(get_column_letter(column) for column in columns)


# --------------------------------------------------------------------------- .xlsx


class _BiffSheet(_SheetSource):
    """Replay a bounded BIFF8 cell store. The Rust reader owns the decoded data."""

    def __init__(self, sheet, formats, date1904, limits):
        super().__init__(limits)
        self.sheet = sheet
        self.hidden = set(sheet.hidden_rows)
        self.formats = formats
        self.cells = CellReader(None, formats, date1904)

    def _records(self, clock):
        start = 0
        while True:
            clock.check()
            batch = self.sheet.batch(start)
            if not batch:
                break
            start += len(batch)
            yield from batch

    def stream(self, clock):
        value = self.cells.value
        for number, fields in self._records(clock):
            columns, values = [], []
            for column, ty, fmt, raw in fields:
                found = value(ty, fmt, raw)
                if found is not None:
                    columns.append(column)
                    values.append(found)
            if columns:
                yield number, number in self.hidden, columns, values, None

    def fetch(self, wanted, clock):
        found = {}
        last = max(wanted, default=0)
        for number, fields in self._records(clock):
            if number > last:
                break
            if number in wanted:
                for column, ty, fmt, raw in fields:
                    value = self.cells.value(ty, fmt, raw)
                    if value is not None:
                        found[number, column] = (value, self.formats.formats.get(fmt, "General"))
        return found

    def close(self):
        super().close()
        self.sheet = None

    def describe(self, index, budget, state, clock):
        grid = Grid()
        kind = self.cells.kind
        for number, fields in self._records(clock):
            codes = [col << 4 | typ for col, ty, fmt, raw in fields if (typ := kind(ty, fmt, raw, None))]
            if codes:
                grid.add(number, codes)
                budget.add("cells", len(codes), "max_cells")
                if len(grid) > self.limits.max_rows:
                    raise WorkbookLimitError("max_rows", self.limits.max_rows)
        used = grid.columns()
        if len(used) > self.limits.max_columns:
            raise WorkbookLimitError("max_columns", self.limits.max_columns)
        merges = self.sheet.merges
        budget.add("merges", len(merges), "max_merges")
        grid.set_merges(filter(None, map(range_position, merges)), clock.check, self.sheet.across)
        tables, _ = _make_tables(
            self.sheet.name,
            grid,
            self,
            clock,
            budget,
            state,
            [],
            {},
            {},
            lambda kind_name: _as_datetime if kind_name == "datetime" else None,
        )
        last_row = grid.rows[-1] if used else 0
        last_column = max(used, default=0)
        return Sheet(
            self.sheet.name,
            index,
            "worksheet",
            self.sheet.state,
            hidden_rows=tuple(sorted(n for n in self.hidden if n <= last_row)),
            hidden_columns=_column_letters(self.sheet.hidden_columns, last_column),
            merges=tuple(merges),
            tables=tables,
        )


def _read_biff(stream, limits, clock, state, closers):
    from doctwill._native import DocumentError, LimitError, read_biff

    stream.seek(0)
    if stream.read(8) != _OLE2:
        return None
    data = _whole(stream, limits, clock)
    try:
        result = read_biff(
            data,
            int(limits.max_sheets),
            int(limits.max_cells),
            int(limits.max_value_bytes),
            int(limits.max_merges),
        )
    except LimitError as exc:
        raise WorkbookLimitError(*exc.args) from exc
    except (DocumentError, OSError) as exc:
        raise InvalidWorkbookError(str(exc)) from exc
    clock.check()
    if result is None:
        return None
    date1904, declared, parts = result
    styles = Styles()
    styles.formats = {**k.BUILTIN_FORMATS, **k._EAST_ASIAN_FORMATS, **declared}
    styles.temporal = {fmt: kind for fmt, code in styles.formats.items() if (kind := k.temporal_kind(code))}
    budget = _Budget(limits)
    sheets = []
    for i, part in enumerate(parts):
        source = _BiffSheet(part, styles, date1904, limits)
        closers.append(source.close)
        sheets.append(source.describe(i, budget, state, clock))
    return sheets, {part.name: (part.unseen, ()) for part in parts if part.unseen}


class _XlsxSheet(_SheetSource):
    def __init__(self, book: _XlsxBook, part: str):
        super().__init__(book.limits)
        self.book, self.part = book, part

    def stream(self, clock: Clock) -> Iterator[tuple]:
        value = self.book.cells.value
        with self.book.package.open(self.part) as stream:
            xml = SheetXml(stream, self.part, clock, self.limits)
            strings = self.book.strings
            for number, hidden, columns, values, refs, special in xml.values(
                self.book._shared_kinds, self.book._temporal
            ):
                uncached = None
                for offset, index in refs:
                    values[offset] = strings[index]
                if special:
                    with typed_errors(self.part):
                        for offset, (column, ctype, style, text, formula) in reversed(special):
                            found = value(ctype, style, text)
                            if found is None:
                                if formula is None or (ctype == "str" and text is not None):
                                    del columns[offset], values[offset]
                                    continue
                                if uncached is None:
                                    uncached = {}
                                uncached[column] = _formula(formula)
                            values[offset] = found
                    if uncached:
                        uncached = dict(reversed(uncached.items()))
                if columns:
                    yield number, hidden, columns, values, uncached

    def physical_rows(self):
        """Replay stored coordinates through the bounded native XML reader."""
        self.book.state.check()
        clock = Clock(self.limits)
        clock.restart()
        for record in self.stream(clock):
            clock.pause()
            yield record
            clock.restart()

    def fetch(self, wanted, clock):
        found = {}
        if not wanted:
            return found
        last, value, formats = max(wanted), self.book.cells.value, self.book.styles.formats
        with self.book.package.open(self.part) as stream:
            for number, _hidden, cells in SheetXml(stream, self.part, clock, self.limits).rows():
                if number > last:
                    break
                if number in wanted:
                    with typed_errors(self.part):
                        for column, ctype, style, text, _formula_text in cells:
                            item = value(ctype, style, text)
                            if item is not None:
                                found[(number, column)] = (item, formats.get(style, "General"))
        return found


def _formula(text: str | None) -> str | None:
    if not text:
        return None
    return "=" + (text if len(text) <= _MAX_FORMULA else text[:_MAX_FORMULA] + "…")


class _XlsxBook:
    def __init__(self, stream, limits: WorkbookLimits, clock: Clock, state: _State):
        self.limits, self.clock, self.state = limits, clock, state
        self.stream = stream
        self.package = Package(stream, limits, clock)
        self.budget = _Budget(limits)
        self.strings = SharedStrings(text_kind, limits)
        self.styles = Styles()
        self.cells: CellReader | None = None
        self._sources: list[_SheetSource] = []
        self.include_formulas = False

    def close(self) -> None:
        for source in self._sources:
            source.close()
        self.strings.close()
        self.package.close()

    def unseen(self) -> dict[str, list[list[str]]]:
        from doctwill import _native

        self.state.check()
        self.stream.seek(0)
        return _native.unseen(self.stream.read())

    def read(self) -> list[Sheet]:
        package, limits = self.package, self.limits
        main = next(
            (
                rel.target
                for rel in package.relationships("").values()
                if rel.kind == "officeDocument" and not rel.external
            ),
            "xl/workbook.xml",
        )
        if main not in package:
            raise InvalidWorkbookError("the package holds no workbook")
        entries: list[tuple[str, str, str | None]] = []
        date1904 = []
        undrawn = []

        def start(tag, attributes):
            if tag == "sheet":
                if len(entries) >= limits.max_sheets:
                    raise WorkbookLimitError("max_sheets", limits.max_sheets)
                entries.append(
                    (attributes.get("name", ""), attributes.get("state", "visible"), attributes.get("r:id"))
                )
            elif tag == "workbookPr":
                if attributes.get("date1904") in ("1", "true"):
                    date1904.append(True)
                # `none` shows no object, `placeholders` a gray box for each picture and chart.
                if attributes.get("showObjects", "all") != "all":
                    undrawn.append(True)

        package.walk(main, start)
        self._undrawn = bool(undrawn)
        rels = package.relationships(main)
        for rel in rels.values():
            if rel.kind == "sharedStrings" and rel.target in package and not len(self.strings):
                with package.open(rel.target) as stream:
                    self.strings.load(stream, rel.target, self.clock)
            elif rel.kind == "styles" and rel.target in package and not self.styles.formats:
                self.styles.load(package, rel.target)
        self.cells = CellReader(self.strings, self.styles, bool(date1904), in_cell_pictures(package))
        self._shared_kinds = bytes(self.strings.kinds)
        self._temporal = set(self.styles.temporal)
        sheets: list[Sheet] = []
        headers: dict[str, dict[tuple[int, int], str]] = {}
        for index, (name, state, rid) in enumerate(entries):
            rel = rels.get(rid or "")
            if state not in ("visible", "hidden", "veryHidden"):
                # Some programs write `show`. Any other word does not say that the sheet shows.
                state = "visible" if state == "show" else "hidden"
            if rel is None and state != "visible":
                # Preserve the original sheet index for scoped names, without inventing a part.
                sheets.append(Sheet(name, index, "other", state))
                continue
            if rel is None or rel.external or rel.target not in package:
                raise InvalidWorkbookError(f"sheet {name!r}: its part is missing")
            if rel.kind == "worksheet":
                sheet, headers[name] = self._worksheet(index, name, state, rel.target)
            elif rel.kind == "chartsheet":
                sheet = self._chartsheet(index, name, state, rel.target)
            else:
                sheet = Sheet(name, index, "other", state)
            sheets.append(sheet)
        _name_series(sheets, headers)
        return sheets

    # ----------------------------------------------------------------------- sheets

    def _worksheet(self, index: int, name: str, state: str, part: str):
        limits, clock, budget = self.limits, self.clock, self.budget
        grid, hidden_rows, samples, placed = Grid(), [], [], []
        formulas = {}
        kind, pictures = self.cells.kind, self.cells.pictures
        with self.package.open(part) as stream:
            xml = SheetXml(stream, part, clock, limits, self.styles.centered)
            for number, hidden, codes, cells in xml.scan(self._shared_kinds, self._temporal):
                if hidden:
                    hidden_rows.append(number)
                if cells:
                    with typed_errors(part):
                        for column, ctype, style, text, formula in cells:
                            if self.include_formulas and formula is not None:
                                budget.add("annotations", 1, "max_annotations")
                                formulas[f"{get_column_letter(column)}{number}"] = _formula(formula)
                            found = kind(ctype, style, text, formula)
                            if found:
                                codes.append(column << 4 | found)
                                if found == k.UNCACHED and len(samples) < _MAX_SAMPLES:
                                    samples.append((number, column, _formula(formula)))
                            elif pictures and ctype and ctype[2:] in pictures and ctype.startswith("vm"):
                                budget.add("annotations", 1, "max_annotations")
                                placed.append((number, column, pictures[ctype[2:]]))
                    codes.sort()
                if codes:
                    grid.add(number, codes)
                    budget.add("cells", len(codes), "max_cells")
                    if len(grid) > limits.max_rows:
                        raise WorkbookLimitError("max_rows", limits.max_rows, f"sheet {name!r}")
        # The name of a hidden sheet is hidden too.
        if xml.again and state == "visible":
            what = "a cell" if xml.again == 1 else f"{xml.again} cells"
            self.state.notices.append(
                f"Ignored {what} of sheet {name} that the file states again further on."
            )
        used = grid.columns() if len(grid) else set()
        if len(used) > limits.max_columns:
            raise WorkbookLimitError("max_columns", limits.max_columns, f"sheet {name!r}")
        budget.add("merges", len(xml.merges), "max_merges")
        grid.set_merges(filter(None, map(range_position, xml.merges)), clock.check, xml.across)
        rels = self.package.relationships(part)
        links, sheet_links = self._links(xml.links, rels)
        comments, sheet_comments = self._comments(rels)
        images, charts = self._drawing(rels, xml.drawing, name, part)
        if self._undrawn:
            images = [replace(image, hidden=True) for image in images]
            charts = [replace(chart, hidden=True) for chart in charts]
        looked: dict[str, SheetImage] = {}
        for row, column, picture in placed:  # pictures placed in a cell: anchored to it
            clock.check()
            reference = f"{get_column_letter(column)}{row}"
            if picture not in looked:
                looked[picture] = image_from_part(
                    self.package, picture, name, None, None, None, self._read_media
                )
            images.append(replace(looked[picture], from_cell=reference, to_cell=reference))
        source = _XlsxSheet(self, part)
        self._sources.append(source)
        tables, headers = _make_tables(
            name,
            grid,
            source,
            clock,
            budget,
            self.state,
            samples,
            links,
            comments,
            lambda kind_name: _as_datetime if kind_name == "datetime" else None,
        )
        last_row, last_column = (grid.rows[-1], max(used)) if used else (0, 0)
        from .._associations import table_definitions

        sheet = Sheet(
            name,
            index,
            "worksheet",
            state,
            _table_definitions=table_definitions(self.package, rels) if self.include_formulas else (),
            hidden_rows=tuple(row for row in hidden_rows if row <= last_row),
            hidden_columns=_column_letters(xml.hidden_columns, last_column),
            merges=tuple(xml.merges),
            images=tuple(images),
            charts=tuple(charts),
            tables=tables,
            links=sheet_links,
            comments=sheet_comments,
            formulas=formulas,
            _physical=source.physical_rows,
        )
        return sheet, headers

    def _chartsheet(self, index: int, name: str, state: str, part: str) -> Sheet:
        rels = self.package.relationships(part)
        drawing: list[str] = []
        self.package.walk(
            part,
            lambda tag, attributes: drawing.append(attributes.get("r:id", "")) if tag == "drawing" else None,
        )
        images, charts = self._drawing(rels, drawing[0] if drawing else None, name, part)
        return Sheet(name, index, "chartsheet", state, images=tuple(images), charts=tuple(charts))

    def _drawing(self, rels, rid: str | None, sheet: str, part: str):
        rel = rels.get(rid or "")
        if rel is None or rel.external or rel.target not in self.package:
            return [], []
        return read_drawing(self.package, rel.target, sheet, self._read_media)

    def _read_media(self, part: str) -> bytes:
        self.state.check()
        self.budget.add("media", self.package.size(part), "max_media_bytes")
        with self.package.open(part) as stream, typed_errors(part):
            return stream.read()

    def _links(self, found, rels):
        """Hyperlinks, ``{row: {column: target}}`` and ``{reference: target}``."""
        by_row: dict[int, dict[int, str]] = {}
        listed: dict[str, str] = {}
        self.budget.add("annotations", len(found), "max_annotations")
        expanded = 0
        for reference, rid, location in found:
            rel = rels.get(rid or "")
            target = rel.target if rel is not None else None
            if location:
                target = f"{target}#{location}" if target else f"#{location}"
            position = range_position(reference)
            if not target or position is None:
                continue
            listed[reference] = target
            first_row, first_column, last_row, last_column = position
            area = (last_row - first_row + 1) * (last_column - first_column + 1)
            if area > _MAX_LINK_CELLS or expanded + area > self.limits.max_annotations:
                last_row, last_column, area = first_row, first_column, 1
            expanded += area
            for row in range(first_row, last_row + 1):
                for column in range(first_column, last_column + 1):
                    by_row.setdefault(row, {})[column] = target
        return by_row, listed

    def _comments(self, rels):
        """Comments and notes, ``{row: {column: text}}`` and ``{cell: text}``."""
        notes: dict[str, str] = {}
        threads: dict[str, list[str]] = {}
        limit = self.limits.max_value_bytes
        for rel in rels.values():
            if rel.external or rel.target not in self.package:
                continue
            if rel.kind == "comments":
                self._comment_part(rel.target, notes, limit)
            elif rel.kind.lower() in ("threadedcomment", "threadedcomments"):
                self._threaded_part(rel.target, threads, limit)
        for reference, texts in threads.items():  # the conversation, not the placeholder note Excel writes
            self._note(notes, reference, "\n".join(texts), limit)
        by_row: dict[int, dict[int, str]] = {}
        for reference, text in notes.items():
            position = cell_position(reference)
            if position is not None:
                by_row.setdefault(position[0], {})[position[1]] = text
        return by_row, notes

    def _comment_part(self, part, notes, limit):
        path: list[str] = []
        runs = Runs()
        current = ["", 0]  # the comment's cell, and the characters of its text so far

        def start(tag, attributes):
            path.append(tag)
            runs.start(tag, attributes)
            if tag == "comment":
                current[:] = [attributes.get("ref", ""), 0]
                runs.clear()

        def end(tag, text):
            path.pop()
            if tag == "t" and "rPh" not in path:
                current[1] += len(text)
                if current[1] > limit:
                    raise WorkbookLimitError("max_value_bytes", limit, f"comment on {current[0]}")
                runs.add(text)
            elif tag == "comment":
                self._note(notes, current[0], runs.text(), limit)

        self.package.walk(part, start, end)

    def _threaded_part(self, part, threads, limit):
        where = [""]
        sizes: dict[str, int] = {}

        def start_thread(tag, attributes):
            if tag == "threadedComment":
                where[0] = attributes.get("ref", "")
                if where[0] not in threads:
                    self.budget.add("annotations", 1, "max_annotations")

        def end_thread(tag, text):
            if tag == "text" and where[0]:
                sizes[where[0]] = sizes.get(where[0], 0) + len(text)
                if sizes[where[0]] > limit:
                    raise WorkbookLimitError("max_value_bytes", limit, f"comment on {where[0]}")
                threads.setdefault(where[0], []).append(text)

        self.package.walk(part, start_thread, end_thread)

    def _note(self, notes: dict[str, str], reference: str, text: str, limit: int) -> None:
        if reference not in notes:
            self.budget.add("annotations", 1, "max_annotations")
        self.clock.check()
        if len(text.encode("utf-8", "replace")) > limit:
            raise WorkbookLimitError("max_value_bytes", limit, f"comment on {reference}")
        notes[reference] = text.replace("\r\n", "\n").replace("\r", "\n")


def _name_series(sheets: Sequence[Sheet], headers: dict[str, dict[tuple[int, int], str]]) -> None:
    """A series whose name is only a reference to a header cell gets that cell's text."""
    for sheet in sheets:
        charts = []
        for chart in sheet.charts:
            series = []
            for item in chart.series:
                if item.name is None and item.name_range:
                    where, _, cell = item.name_range.rpartition("!")
                    position = cell_position(cell.replace("$", ""))
                    text = headers.get(where.strip("'").replace("''", "'") or sheet.name, {}).get(
                        position or (0, 0)
                    )
                    if text:
                        item = replace(item, name=text)
                series.append(item)
            charts.append(replace(chart, series=tuple(series)))
        sheet.charts = tuple(charts)


# --------------------------------------------------------------------------- .csv and .tsv


class _DelimitedSheet(_SheetSource):
    def __init__(self, reader: Delimited, limits: WorkbookLimits):
        super().__init__(limits)
        self.reader = reader

    def stream(self, clock: Clock) -> Iterator[tuple]:
        return self.reader.rows(clock)

    def fetch(self, wanted, clock):
        found = {}
        if wanted:
            last = max(wanted)
            rows = self.reader.rows(clock)
            for number, _hidden, columns, values, _ in rows:
                if number > last:
                    break
                if number in wanted:
                    for column, value in zip(columns, values):
                        found[(number, column)] = (value, None)
            rows.close()
        return found


class _DelimitedBook:
    def __init__(self, stream, fmt: str, name: str, limits: WorkbookLimits, clock: Clock, state: _State):
        self.stream, self.fmt, self.name, self.limits, self.clock, self.state = (
            stream,
            fmt,
            name,
            limits,
            clock,
            state,
        )

    def read(self) -> list[Sheet]:
        limits, clock = self.limits, self.clock
        with typed_errors(self.name):
            reader = Delimited(self.stream, self.fmt == "tsv", limits, clock)
        grid, budget = Grid(), _Budget(limits)
        for number, codes in reader.scan(clock):
            grid.add(number, codes)
            budget.add("cells", len(codes), "max_cells")
            if len(grid) > limits.max_rows:
                raise WorkbookLimitError("max_rows", limits.max_rows)
        source = _DelimitedSheet(reader, limits)
        tables, _ = _make_tables(self.name, grid, source, clock, budget, self.state, [], {}, {}, caster)
        return [Sheet(self.name, 0, "worksheet", "visible", tables=tables)]
