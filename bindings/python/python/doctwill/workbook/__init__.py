# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Import typed spreadsheet rows with read_workbook and render_for_model.

Keep the workbook open while iterating. The native BIFF8 reader holds decoded
cells in memory. CSV, TSV and worksheet XML are scanned and read again for rows.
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
    """Return a replayable Workbook. Close it when done or use a with statement.

    Pass a path, bytes or a binary stream for XLSX, XLSM, XLS, CSV or TSV.
    Use filename to supply a format hint. Pass a WorkbookLimits instance
    as limits. Request include_formulas for stored worksheet expressions.
    The typed view can contain hidden values. Check sheet, row and column flags.

    The reader can open supported XLS files and Standard AES-128 XLSX or XLSM
    files that use Excel's built-in default password.

    XLS files of Excel 2 to 2003 are read in this process. So are web pages,
    web archives, Excel 2003 XML and plain text with the name of a workbook.
    Only xls_engine="libreoffice" converts them with LibreOffice first.
    """
    from .reader import read_workbook as read

    return read(
        source, limits=limits, filename=filename, include_formulas=include_formulas, xls_engine=xls_engine
    )
