# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Streams the rows of a worksheet part, and what the part says about the sheet around them."""

from __future__ import annotations

from collections.abc import Iterator

from doctwill._native import DocumentError, LimitError, SheetReader
from doctwill.workbook.model import InvalidWorkbookError, WorkbookLimitError, WorkbookLimits
from doctwill.workbook.package import Clock, typed_errors

#: column, type, style, value text, formula text
RawCell = tuple[int, str | None, str | None, str | None, str | None]


def _relationship_id(attributes: dict) -> str | None:
    return next((value for name, value in attributes.items() if name.endswith(":id")), None)


class SheetXml:
    """One pass over a worksheet part.

    :meth:`rows` yields ``(row number, hidden, cells)`` for every row of the part. The other attributes are
    complete once it is exhausted: merged ranges and hyperlinks follow the rows in the part.
    """

    def __init__(self, stream, where: str, clock: Clock, limits: WorkbookLimits):
        self._stream, self._where, self._clock, self._limits = stream, where, clock, limits
        self.merges: list[str] = []
        self.links: list[tuple[str, str | None, str | None]] = []  # range, relationship id, location
        self.hidden_columns: list[tuple[int, int]] = []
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

        reader = SheetReader(read, self._limits.max_columns, self._limits.max_value_bytes)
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
            yield from rows

    def _around(self, tag: str, attributes: dict) -> None:
        """An element outside the rows."""
        if tag == "mergeCell":
            if len(self.merges) >= self._limits.max_merges:
                raise WorkbookLimitError("max_merges", self._limits.max_merges)
            self.merges.append(attributes.get("ref", ""))
        elif tag == "hyperlink":
            if len(self.links) >= self._limits.max_annotations:
                raise WorkbookLimitError("max_annotations", self._limits.max_annotations)
            self.links.append(
                (attributes.get("ref", ""), _relationship_id(attributes), attributes.get("location"))
            )
        elif tag == "col":
            if attributes.get("hidden") in ("1", "true"):
                first, last = attributes.get("min", ""), attributes.get("max", "")
                if first.isdecimal() and last.isdecimal() and len(self.hidden_columns) < 16_384:
                    self.hidden_columns.append((int(first), int(last)))
        elif tag == "drawing":
            self.drawing = self.drawing or _relationship_id(attributes)
