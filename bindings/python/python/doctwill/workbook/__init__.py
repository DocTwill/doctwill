# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Spreadsheets as typed tables: :func:`read_workbook` and :func:`render_for_model`.

One scan of the file finds every sheet's tables (title rows, header, typed columns, merged cells, summary
rows), pictures, charts, comments and links; rows are then streamed from the file by
:meth:`Table.iter_rows`, so a large sheet is never in memory as a whole. :func:`render_for_model` writes the
same tables as text for a language model.
"""

from doctwill.workbook.model import (
    WORKBOOK_SCHEMA_VERSION,
    CellError,
    CellValue,
    ChartSeries,
    Column,
    InvalidWorkbookError,
    Row,
    Sheet,
    SheetChart,
    SheetImage,
    Table,
    TitleRow,
    UncachedFormula,
    Workbook,
    WorkbookError,
    WorkbookLimitError,
    WorkbookLimits,
)
from doctwill.workbook.render import render_for_model

__all__ = [
    "WORKBOOK_SCHEMA_VERSION",
    "CellError",
    "CellValue",
    "ChartSeries",
    "Column",
    "InvalidWorkbookError",
    "Row",
    "Sheet",
    "SheetChart",
    "SheetImage",
    "Table",
    "TitleRow",
    "UncachedFormula",
    "Workbook",
    "WorkbookError",
    "WorkbookLimitError",
    "WorkbookLimits",
    "read_workbook",
    "render_for_model",
]


def read_workbook(source, *, limits=None, filename=None, include_formulas=False, xls_engine="auto"):
    """Read typed tables, formulas and artwork.

    The default reads tabular BIFF8 files natively. Pass xls_engine="native"
    to forbid external conversion, or "libreoffice" for the legacy conversion path.
    The utilities extra supplies the Python type helpers.
    """
    from .reader import read_workbook as read

    return read(
        source, limits=limits, filename=filename, include_formulas=include_formulas, xls_engine=xls_engine
    )
