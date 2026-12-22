# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Reading the parts of an .xlsx package without trusting it.

Nothing is extracted to disk and nothing outside the package is opened. XML is parsed as a stream by expat:
a part with a DTD (and so with entities) is refused, and no part is ever held in memory as a whole.
"""

from __future__ import annotations

import csv
import posixpath
import re
import struct
import tempfile
import threading
import time
import zipfile
import zlib
from array import array
from collections.abc import Callable
from contextlib import contextmanager
from typing import NamedTuple
from xml.parsers import expat

from doctwill._native import _plain_marks
from doctwill.workbook.model import InvalidWorkbookError, WorkbookError, WorkbookLimitError, WorkbookLimits

_RELATIONSHIPS = {
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
}
_CHUNK = 1 << 16  # bytes parsed between two looks at the clock
_MAX_TOKEN = 4 << 20  # one tag or comment; expat keeps it in memory until it ends
_MAX_DEPTH = 256  # nested elements
_MAX_DIRECTORY = 4 << 20  # the zip's list of parts, about 40,000 of them
_SPILL = 64 << 20  # shared strings kept in memory before they go to a temporary file
# What stands around the raised and lowered text of a string until all of it is read
_MARKS = {"superscript": ("\ufdd2", "\ufdd3"), "subscript": ("\ufdd4", "\ufdd5")}


@contextmanager
def typed_errors(what: str):
    """Turn whatever a damaged file makes the parsers raise into :class:`InvalidWorkbookError`."""
    try:
        yield
    except WorkbookError:
        raise
    except (
        zipfile.BadZipFile,
        zlib.error,
        expat.ExpatError,
        struct.error,
        EOFError,
        NotImplementedError,
        LookupError,
        ValueError,
        ArithmeticError,
        csv.Error,
    ) as exc:
        raise InvalidWorkbookError(f"{what}: {exc or type(exc).__name__}") from exc


class Clock:
    """The reading time left. ``pause()`` while the caller has the next row."""

    def __init__(self, limits: WorkbookLimits):
        self._allowed = limits.max_seconds
        self.restart()

    def restart(self) -> None:
        """Start counting again from zero: a new pass over a sheet."""
        self._used = 0.0
        self._since: float | None = time.monotonic()

    def pause(self) -> None:
        if self._since is not None:
            self._used += time.monotonic() - self._since
            self._since = None

    def resume(self) -> None:
        if self._since is None:
            self._since = time.monotonic()

    @property
    def left(self) -> float | None:
        if self._allowed is None:
            return None
        running = time.monotonic() - self._since if self._since is not None else 0.0
        return self._allowed - self._used - running

    def check(self) -> None:
        left = self.left
        if left is not None and left < 0:
            raise WorkbookLimitError("max_seconds", self._allowed)


# --------------------------------------------------------------------------- XML


class LocalNames(dict):
    """``{"x:row": "row"}``: element names without their prefix, worked out once per name."""

    def __missing__(self, name: str) -> str:
        local = self[name] = name.rpartition(":")[2]
        return local


class XmlStream:
    """Feeds a part to an expat parser, one chunk per :meth:`step`."""

    def __init__(self, stream, where: str, clock: Clock, namespaces: bool = False):
        self.parser = expat.ParserCreate(namespace_separator=" " if namespaces else None)
        self.parser.buffer_text = True
        self.parser.StartDoctypeDeclHandler = self._refuse_doctype
        self._stream, self._where, self._clock, self._fed = stream, where, clock, 0

    def _refuse_doctype(self, *_args):
        raise InvalidWorkbookError(f"{self._where}: a document type declaration is not allowed")

    def step(self) -> bool:
        """Parse the next chunk; False when that was the last one."""
        self._clock.check()
        with typed_errors(self._where):
            chunk = self._stream.read(_CHUNK)
            self.parser.Parse(chunk, not chunk)
        self._fed += len(chunk)
        if self._fed - self.parser.CurrentByteIndex > _MAX_TOKEN:
            raise InvalidWorkbookError(
                f"{self._where}: an XML tag or comment is longer than {_MAX_TOKEN:,} bytes"
            )
        return bool(chunk)


def walk_xml(
    stream,
    where: str,
    clock: Clock,
    start: Callable | None = None,
    end: Callable | None = None,
    max_text: int = 1 << 20,
) -> None:
    """Call ``start(name, attributes)`` and ``end(name, text)`` for the elements of a part, in order.

    Names come without their namespace, except that relationship attributes are ``r:id``, ``r:embed``, ...
    ``text`` is the text between the element's last child (or its start) and its end.
    """
    feed = XmlStream(stream, where, clock, namespaces=True)
    text, size, depth = [], 0, 0

    def local(name: str) -> str:
        space, _, tag = name.rpartition(" ")
        return "r:" + tag if space in _RELATIONSHIPS else tag

    def on_start(name, attributes):
        nonlocal size, depth
        depth += 1
        if depth > _MAX_DEPTH:
            raise InvalidWorkbookError(f"{where}: elements are nested too deeply")
        text.clear()
        size = 0
        if start is not None:
            start(name.rpartition(" ")[2], {local(key): value for key, value in attributes.items()})

    def on_text(data):
        nonlocal size
        size += len(data)
        if size > max_text:
            raise InvalidWorkbookError(f"{where}: a text is longer than {max_text:,} characters")
        text.append(data)

    def on_end(name):
        nonlocal size, depth
        depth -= 1
        if end is not None:
            end(name.rpartition(" ")[2], "".join(text))
        text.clear()
        size = 0

    feed.parser.StartElementHandler = on_start
    feed.parser.EndElementHandler = on_end
    feed.parser.CharacterDataHandler = on_text
    while feed.step():
        pass


# --------------------------------------------------------------------------- the zip


class Relationship(NamedTuple):
    kind: str  # the last segment of its type, e.g. "worksheet"
    target: str  # a part name, or an address when external
    external: bool


def _check_directory(stream) -> None:
    """Refuse a zip whose list of parts alone would fill the memory, before zipfile reads it."""
    size = stream.seek(0, 2)
    stream.seek(max(0, size - 65_557))
    tail = stream.read()
    at = tail.rfind(b"PK\x05\x06")
    if at < 0 or len(tail) - at < 22:
        raise InvalidWorkbookError("not an .xlsx package")
    directory, offset = struct.unpack_from("<II", tail, at + 12)
    start = size - len(tail) + at - directory - offset
    locator = tail.rfind(b"PK\x06\x07", 0, at)
    if locator >= 0 and len(tail) - locator >= 20:
        stream.seek(min(struct.unpack_from("<Q", tail, locator + 8)[0], size))
        record = stream.read(56)
        if len(record) == 56 and record[:4] == b"PK\x06\x06":
            start = struct.unpack_from("<Q", tail, locator + 8)[0] - sum(
                struct.unpack_from("<QQ", record, 40)
            )
            directory = max(
                directory if directory != 0xFFFFFFFF else 0, struct.unpack_from("<Q", record, 40)[0]
            )
    if directory > _MAX_DIRECTORY:
        raise InvalidWorkbookError("the package lists too many parts")
    if start > 0:
        # An embedded workbook has a directory of its own. Accept a
        # preceding ZIP only if it ends exactly at this one's beginning.
        stream.seek(0)
        if stream.read(4) == b"PK\x03\x04":
            stream.seek(max(0, start - 65_557))
            first = stream.read(min(start, 65_557))
            end = first.rfind(b"PK\x05\x06")
            if (
                end < 0
                or len(first) - end < 22
                or len(first) - end != 22 + struct.unpack_from("<H", first, end + 20)[0]
            ):
                raise InvalidWorkbookError("missing outer ZIP directory")
            if sum(struct.unpack_from("<II", first, end + 12)) != start - len(first) + end:
                raise InvalidWorkbookError("missing outer ZIP directory")


class Package:
    """The parts of an .xlsx file, read from the zip."""

    def __init__(self, stream, limits: WorkbookLimits, clock: Clock):
        self.limits, self.clock = limits, clock
        with typed_errors("not an .xlsx package"):
            _check_directory(stream)
            self._zip = zipfile.ZipFile(stream)
        infos = self._zip.infolist()
        total = sum(info.file_size for info in infos)
        if total > limits.max_total_bytes:
            raise WorkbookLimitError(
                "max_total_bytes", limits.max_total_bytes, f"{total:,} bytes uncompressed"
            )
        self._parts = {}
        for info in infos:  # part names are case-insensitive; some writers use backslashes
            self._parts.setdefault(info.filename.replace("\\", "/").lstrip("/").casefold(), info)

    def close(self) -> None:
        self._zip.close()

    def __contains__(self, part: str) -> bool:
        return part.casefold() in self._parts

    def find(self, suffix: str) -> str | None:
        """The first part (by name) whose name ends with ``suffix``, any case."""
        suffix = suffix.casefold()
        return next((name for name in sorted(self._parts) if name.endswith(suffix)), None)

    def size(self, part: str) -> int:
        return self._parts[part.casefold()].file_size

    def open(self, part: str):
        info = self._parts.get(part.casefold())
        if info is None:
            raise InvalidWorkbookError(f"the package has no part {part!r}")
        if info.flag_bits & 0x1:
            raise InvalidWorkbookError("the workbook is encrypted")
        if info.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
            raise InvalidWorkbookError(f"{part}: unsupported compression method")
        with typed_errors(part):
            return self._zip.open(info)

    def walk(self, part: str, start: Callable | None = None, end: Callable | None = None) -> None:
        with self.open(part) as stream:
            walk_xml(stream, part, self.clock, start, end)

    def relationships(self, part: str) -> dict[str, Relationship]:
        """The relationships of ``part`` (``""``: of the package), by id. Targets that point outside the
        package are left out; external ones are addresses and are never opened."""
        folder, _, name = part.rpartition("/")
        rels = f"{folder}/_rels/{name}.rels" if folder else f"_rels/{name}.rels"
        found: dict[str, Relationship] = {}
        if rels not in self:
            return found

        def start(tag, attributes):
            if tag != "Relationship":
                return
            if len(found) >= self.limits.max_annotations:
                raise WorkbookLimitError("max_annotations", self.limits.max_annotations, rels)
            target, external = attributes.get("Target", ""), attributes.get("TargetMode") == "External"
            if not external:
                target = resolve(part, target)
                if target is None:
                    return
            found[attributes.get("Id", "")] = Relationship(
                attributes.get("Type", "").rpartition("/")[2], target, external
            )

        self.walk(rels, start)
        return found


class Runs:
    """The text of the runs of a comment or a title, where some are raised or lowered."""

    def __init__(self) -> None:
        self.clear()

    def clear(self) -> None:
        self._parts: list[str] = []
        self._marks: tuple[str, str] | None = None
        self._marked = False

    def start(self, tag: str, attributes: dict[str, str]) -> None:
        """Takes in an element that begins a run or tells how its text looks."""
        if tag in ("r", "fld"):
            self._marks = None
        elif tag == "vertAlign":
            self._marks = _MARKS.get(attributes.get("val"))
        elif tag == "rPr":
            # Its height is a part of the size of the letters.
            height = _number(attributes.get("baseline", "").rstrip("%"))
            self._marks = _MARKS.get("superscript" if height > 0 else "subscript" if height < 0 else "")

    def add(self, text: str) -> None:
        if self._marks and text:
            text = f"{self._marks[0]}{text}{self._marks[1]}"
            self._marked = True
        self._parts.append(text)

    def text(self) -> str:
        """All of it, such as ``10³``."""
        text = "".join(self._parts)
        return _plain_marks(text) if self._marked else text


def _number(text: str) -> float:
    try:
        return float(text)
    except ValueError:
        return 0.0


def resolve(part: str, target: str) -> str | None:
    """The part a relationship of ``part`` points to, or None when it would leave the package."""
    target = target.split("#", 1)[0].replace("\\", "/")
    if not target:
        return None
    path = target if target.startswith("/") else posixpath.join(posixpath.dirname(part), target)
    path = posixpath.normpath(path).lstrip("/")
    return None if path == ".." or path.startswith("../") else path


# --------------------------------------------------------------------------- cell references

_REFERENCE = re.compile(r"\$?([A-Za-z]{1,3})\$?([0-9]{1,7})")
MAX_ROW, MAX_COLUMN = 1_048_576, 16_384


class ColumnNumbers(dict):
    """``{"A": 1, "AA": 27}``, worked out once per column; KeyError for what is not a column of a sheet."""

    def __missing__(self, letters: str) -> int:
        if not (0 < len(letters) <= 3 and letters.isascii() and letters.isalpha()):
            raise KeyError(letters)
        number = 0
        for letter in letters.upper():
            number = number * 26 + ord(letter) - 64
        if number > MAX_COLUMN:
            raise KeyError(letters)
        self[letters] = number
        return number


_COLUMNS = ColumnNumbers()


def cell_position(reference: str) -> tuple | None:
    """``"B3"`` as ``(3, 2)``, None when it is not a cell of a sheet."""
    match = _REFERENCE.fullmatch(reference)
    if match is None:
        return None
    row, column = int(match.group(2)), match.group(1)
    try:
        return (row, _COLUMNS[column]) if 0 < row <= MAX_ROW else None
    except KeyError:
        return None


def range_position(reference: str) -> tuple | None:
    """``"A1:C2"`` (or ``"A1"``) as ``(1, 1, 2, 3)``: first row, first column, last row, last column."""
    first, _, last = reference.partition(":")
    start, stop = cell_position(first), cell_position(last or first)
    if start is None or stop is None:
        return None
    return (min(start[0], stop[0]), min(start[1], stop[1]), max(start[0], stop[0]), max(start[1], stop[1]))


# --------------------------------------------------------------------------- shared strings

_ESCAPED = re.compile(r"_x([0-9A-Fa-f]{4})_")


def truth(value: str) -> bool | None:
    """What an attribute says, if it is a truth value as the file formats write them."""
    value = value.strip().lower()
    return None if value not in ("1", "true", "on", "0", "false", "off") else value in ("1", "true", "on")


def flagged(value: str | None) -> bool:
    """Whether an attribute ``hidden`` hides. One that is no truth value does: nothing says that the thing shows."""
    return value is not None and truth(value) is not False


def unescape(text: str) -> str:
    """The text of a stored string: ``_x000D_``-style escapes decoded, line breaks as ``\\n``."""
    if "_x" in text:
        text = _ESCAPED.sub(lambda match: chr(int(match.group(1), 16)), text)
        text = text.encode("utf-16", "surrogatepass").decode("utf-16", "replace")
    if "\r" in text:
        text = text.replace("\r\n", "\n").replace("\r", "\n")
    return text


class SharedStrings:
    """The workbook's string table, packed: a Python string per entry would cost five times the memory.

    ``kinds[i]`` is ``classify(text)`` of string ``i``, so that the first scan need not unpack the text.
    """

    def __init__(self, classify: Callable[[str], int], limits: WorkbookLimits):
        self.kinds = bytearray()
        self._classify, self._limits = classify, limits
        self._ends = array("Q")
        self._data = bytearray()
        self._file = None
        self._written = 0
        self._lock = threading.Lock()
        self._recent: dict[int, str] = {}
        self._recent_size = 0  # characters in _recent

    def __len__(self) -> int:
        return len(self.kinds)

    def add(self, text: str) -> None:
        text = unescape(text)
        packed = text.encode("utf-8", "replace")
        if len(packed) > self._limits.max_value_bytes:
            raise WorkbookLimitError("max_value_bytes", self._limits.max_value_bytes)
        if len(self.kinds) >= self._limits.max_cells:
            raise WorkbookLimitError("max_cells", self._limits.max_cells, "shared strings")
        self._data += packed
        self._ends.append(self._written + len(self._data))
        self.kinds.append(self._classify(text))
        if len(self._data) > _SPILL:
            self._spill()

    def _spill(self) -> None:
        if self._file is None:
            self._file = tempfile.TemporaryFile(prefix="doctwill-workbook-")  # noqa: SIM115 - owned by the workbook until close()
        self._file.write(self._data)
        self._written += len(self._data)
        self._data.clear()

    def __getitem__(self, index: int) -> str:
        text = self._recent.get(index)
        if text is None:
            if index < 0:
                raise IndexError("shared string index out of range")
            stop = self._ends[index]
            start = self._ends[index - 1] if index else 0
            if start >= self._written:
                packed = bytes(self._data[start - self._written : stop - self._written])
            else:
                with self._lock:
                    if self._file is None:
                        raise WorkbookError("the workbook is closed")
                    self._file.seek(start)
                    packed = self._file.read(stop - start)
            text = packed.decode("utf-8")
            if len(self._recent) >= 50_000 or self._recent_size > 16 << 20:
                self._recent.clear()
                self._recent_size = 0
            self._recent[index] = text
            self._recent_size += len(text)
        return text

    def close(self) -> None:
        if self._file is not None:
            self._file.close()
            self._file = None

    def load(self, stream, where: str, clock: Clock) -> None:
        feed = XmlStream(stream, where, clock)
        names = LocalNames()
        parts, reading, phonetic, depth = [], False, False, 0
        size, limit = 0, self._limits.max_value_bytes
        # The marks of a run with raised or lowered text, and whether a string has one.
        marks, marked = None, False

        def start(name, attributes):
            nonlocal reading, phonetic, depth, size, marks, marked
            depth += 1
            tag = names[name]
            if tag == "t":
                reading = not phonetic
                if marks and reading:
                    parts.append(marks[0])
                    marked = True
            elif tag == "r":
                marks = None
            elif tag == "vertAlign":
                marks = _MARKS.get(attributes.get("val"))
            elif tag == "si":
                parts.clear()
                size, marks, marked = 0, None, False
            elif tag == "rPh":
                phonetic = True

        def text(data):
            nonlocal size
            if reading:
                size += len(data)
                if size > limit:
                    raise WorkbookLimitError("max_value_bytes", limit)
                parts.append(data)

        def end(name):
            nonlocal reading, phonetic, depth
            depth -= 1
            tag = names[name]
            if tag == "t":
                if marks and reading:
                    parts.append(marks[1])
                reading = False
            elif tag == "si":
                text = parts[0] if len(parts) == 1 else "".join(parts)
                self.add(_plain_marks(text) if marked else text)
            elif tag == "rPh":
                phonetic = False

        feed.parser.StartElementHandler = start
        feed.parser.EndElementHandler = end
        feed.parser.CharacterDataHandler = text
        while feed.step():
            if depth > _MAX_DEPTH:
                raise InvalidWorkbookError(f"{where}: elements are nested too deeply")
        if self._file is not None:
            self._spill()
