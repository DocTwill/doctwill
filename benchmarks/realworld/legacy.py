"""Check automatic XLS routing, row fidelity and exact differences with the conversion path.

The compatibility hash uses the original workbook verifier. Independent
xlrd checks read the stored BIFF cells for workbooks routed to Rust.
"""

import argparse
import hashlib
import json
import math
from collections import Counter
from datetime import datetime

import doctwill
import xlrd
from openpyxl.utils.cell import coordinate_to_tuple, get_column_letter
from run import ROOT, files


def raw_value(sheet, row, col, epoch):
    if row >= sheet.nrows or col >= sheet.row_len(row):
        return None
    cell = sheet.cell(row, col)
    if cell.ctype in (xlrd.XL_CELL_EMPTY, xlrd.XL_CELL_BLANK):
        return None
    if cell.ctype == xlrd.XL_CELL_DATE:
        return xlrd.xldate_as_datetime(cell.value, epoch)
    if cell.ctype == xlrd.XL_CELL_ERROR:
        return xlrd.error_text_from_code[cell.value]
    if cell.ctype == xlrd.XL_CELL_BOOLEAN:
        return bool(cell.value)
    if isinstance(cell.value, str) and not cell.value.strip():
        return None
    return cell.value


def compare(path, converted=False):
    stats = Counter()
    try:
        data = doctwill.read_workbook(path, include_formulas=True, xls_engine="native")
    except doctwill.UnsupportedFormatError:
        return {"file": path.name, "engine": "conversion"}
    with data:
        oracle = xlrd.open_workbook(path, formatting_info=True, ragged_rows=True)
        try:
            if [s.name for s in data.sheets] != oracle.sheet_names():
                raise ValueError("Sheet identity mismatch")
            for sheet in data.sheets:
                origin = oracle.sheet_by_index(sheet.index)
                merges = {
                    f"{get_column_letter(left + 1)}{top + 1}:{get_column_letter(right)}{bottom}"
                    for top, bottom, left, right in origin.merged_cells
                }
                if set(sheet.merges) != merges:
                    raise ValueError(f"{path.name}: merged ranges differ from source")
                stats["merges"] += len(merges)
                for table in sheet.tables:
                    for row in table.iter_rows():
                        stats["rows"] += 1
                        for column, value in zip(table.columns, row.values, strict=True):
                            number, index = row.number, column.index
                            if column.name in row.filled_from:
                                number, index = coordinate_to_tuple(row.filled_from[column.name])
                            raw = raw_value(origin, number - 1, index - 1, oracle.datemode)
                            if isinstance(raw, datetime) and not isinstance(value, datetime):
                                raw = raw.date()
                            if isinstance(value, doctwill.workbook.CellError):
                                value = str(value)
                            if value != raw:
                                raise ValueError(
                                    f"Source mismatch {path.name} sheet {sheet.index}, row {number}, column {index}: {value!r} vs {raw!r}"
                                )
                            stats["positions"] += 1
                            if value is not None:
                                stats["nonempty"] += 1
        finally:
            oracle.release_resources()
        if converted:
            with doctwill.read_workbook(path, include_formulas=True, xls_engine="libreoffice") as old:
                for new_sheet, old_sheet in zip(data.sheets, old.sheets, strict=True):
                    if (new_sheet.name, new_sheet.state, new_sheet.hidden_rows, new_sheet.hidden_columns) != (
                        old_sheet.name,
                        old_sheet.state,
                        old_sheet.hidden_rows,
                        old_sheet.hidden_columns,
                    ):
                        raise ValueError(f"{path.name}: sheet visibility changed")
                    stats["converted_merge_changes"] += len(set(old_sheet.merges) ^ set(new_sheet.merges))
                    for new, prev in zip(new_sheet.tables, old_sheet.tables, strict=True):
                        if (new.range, new.header_rows, new.summary_rows, new.title_rows) != (
                            prev.range,
                            prev.header_rows,
                            prev.summary_rows,
                            prev.title_rows,
                        ):
                            raise ValueError(f"{path.name}: table metadata changed")
                        for c, b in zip(new.columns, prev.columns, strict=True):
                            if (c.index, c.name, c.type) != (b.index, b.name, b.type):
                                raise ValueError(f"{path.name}: column identity or type changed")
                            if c.number_format != b.number_format:
                                stats["format_changes"] += 1
                        for row, r in zip(new.iter_rows(), prev.iter_rows(), strict=True):
                            if (row.number, row.hidden, row.filled_from, row.summary) != (
                                r.number,
                                r.hidden,
                                r.filled_from,
                                r.summary,
                            ):
                                raise ValueError(f"{path.name}: row metadata changed")
                            for v, w in zip(row.values, r.values, strict=True):
                                if v != w or type(v) is not type(w):
                                    if not (
                                        isinstance(v, float)
                                        and isinstance(w, float)
                                        and math.isclose(v, w, rel_tol=1e-14)
                                    ):
                                        raise ValueError(
                                            f"{path.name}: unexpected converted value difference at row {row.number}"
                                        )
                                    stats["rounded_in_conversion"] += 1
    return dict(file=path.name, engine="native", **stats)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--compare-conversion",
        action="store_true",
        help="Also inspect each native workbook through LibreOffice",
    )
    args = parser.parse_args()
    results = []
    for entry in files("all"):
        if entry["ext"] != "xls":
            continue
        path = ROOT / "files" / entry["file"]
        if hashlib.sha256(path.read_bytes()).hexdigest() != entry["sha256"]:
            raise ValueError(path.name)
        results.append(compare(path, args.compare_conversion))
    print(Counter(r["engine"] for r in results))
    for k in [
        "rows",
        "positions",
        "nonempty",
        "merges",
        "converted_merge_changes",
        "format_changes",
        "rounded_in_conversion",
    ]:
        print(k, sum(r.get(k, 0) for r in results))
    (ROOT / f"legacy-{doctwill.__version__}.json").write_text(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
