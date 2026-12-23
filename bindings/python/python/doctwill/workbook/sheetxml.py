# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Streams the rows of a worksheet part, and what the part says about the sheet around them."""

from __future__ import annotations

from collections.abc import Iterator

from doctwill._native import DocumentError, LimitError, SheetReader
from doctwill.workbook.model import InvalidWorkbookError, WorkbookLimitError, WorkbookLimits
from doctwill.workbook.package import Clock, flagged, typed_errors

#: column, type, style, value text, formula text
RawCell = tuple[int, str | None, str | None, str | None, str | None]


def _without_width(attributes: dict, key: str = "width") -> bool:
    """Whether a column has no width, which hides it as well."""
    try:
        return float(attributes[key]) == 0
    except (KeyError, ValueError):
        return False


def _columns(attributes: dict) -> tuple[int, int] | None:
    """The first and the last column that an entry is for, unless it does not say them."""
    ends = [attributes.get(key, "") for key in ("min", "max")]
    first, last = (int(end) if end.isdecimal() and len(end) < 6 else 0 for end in ends)
    return (first, last) if 1 <= first <= last <= 16_384 else None


class SheetXml:
    """One pass over a worksheet part.

    :meth:`rows` yields ``(row number, hidden, cells)`` for every row of the part. The other attributes are
    complete once it is exhausted: merged ranges and hyperlinks follow the rows in the part.

    ``centered`` are the styles whose text goes on over the blank cells after it.
    """

    def __init__(
        self, stream, where: str, clock: Clock, limits: WorkbookLimits, centered: frozenset[str] = frozenset()
    ):
        self._stream, self._where, self._clock, self._limits = stream, where, clock, limits
        self._centered = centered
        self.across: list[tuple[int, int, int]] = []  # such texts: row, first and last column
        self.again = 0  # cells that the part states again further on, where they count
        self.merges: list[str] = []
        self.links: list[tuple[str, str | None, str | None]] = []  # range, relationship id, location
        self.hidden_columns: list[tuple[int, int]] = []
        # Whether a column without an entry has no width, None where the part has not said so yet, and the
        # entries of columns that show as long as it can matter.
        self._bare: bool | None = None
        self._open: list[dict] = []
        self.drawing: str | None = None  # relationship id

    def rows(self) -> Iterator[tuple[int, bool, list[RawCell]]]:
        return self._batches(None)

    def scan(self, shared: bytes, temporal: set[str]) -> Iterator[tuple[int, bool, list[int], list[RawCell]]]:
        return self._batches((shared, temporal))

    def values(self, shared: bytes, temporal: set[str]):
        return self._batches((shared, temporal), True)

    def _batches(self, scan, decode=False):
        def read(n):
            self._clock.check()
            with typed_errors(self._where):
                return self._stream.read(n)

        limits = self._limits
        reader = SheetReader(
            read, limits.max_columns, limits.max_value_bytes, set(self._centered), limits.max_merges
        )
        done = False
        while not done:
            try:
                if scan is None:
                    rows, notes, done = reader.batch()
                elif decode:
                    rows, notes, done = reader.values(*scan)
                else:
                    rows, notes, done = reader.scan(*scan)
            except LimitError as exc:
                raise WorkbookLimitError(*exc.args) from exc
            except DocumentError as exc:
                from doctwill.workbook.model import WorkbookError

                if isinstance(exc, WorkbookError):
                    raise
                raise InvalidWorkbookError(f"{self._where}: {exc}") from exc
            for name, attrs in notes:
                self._around(name, attrs)
            self.across += reader.across()
            self.again = reader.again
            if done and self._bare:
                self.hidden_columns += self._others()
            yield from rows

    def _others(self) -> Iterator[tuple[int, int]]:
        """The columns that no entry shows."""
        after = 1
        for first, last in sorted(filter(None, map(_columns, self._open))):
            if after < first:
                yield after, first - 1
            after = max(after, last + 1)
        if after <= 16_384:
            yield after, 16_384

    def _around(self, tag: str, attributes: dict) -> None:
        """An element outside the rows."""
        if tag == "col":
            if flagged(attributes.get("hidden")) or _without_width(attributes):
                columns = _columns(attributes)
                # A caller would take the columns that the file means for ones that show.
                if columns is None or len(self.hidden_columns) >= 16_384:
                    raise InvalidWorkbookError(f"{self._where}: it does not say which columns it hides")
                self.hidden_columns.append(columns)
            elif self._bare is not False and len(self._open) < 16_384:
                self._open.append(attributes)
        elif tag == "mergeCell":
            if len(self.merges) >= self._limits.max_merges:
                raise WorkbookLimitError("max_merges", self._limits.max_merges)
            self.merges.append(attributes.get("ref", ""))
        elif tag == "hyperlink":
            if len(self.links) >= self._limits.max_annotations:
                raise WorkbookLimitError("max_annotations", self._limits.max_annotations)
            self.links.append((attributes.get("ref", ""), attributes.get("r:id"), attributes.get("location")))
        elif tag == "sheetFormatPr":
            self._bare = _without_width(attributes, "defaultColWidth")
        elif tag == "drawing":
            self.drawing = self.drawing or attributes.get("r:id")
