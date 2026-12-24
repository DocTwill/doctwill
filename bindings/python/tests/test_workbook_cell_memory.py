"""The caller owns each cell record. Repeated names and values need just one string per workbook."""

from __future__ import annotations

import doctwill
import xlsxwriter


def test_repeated_fields_and_values_are_shared_but_their_cell_records_are_not(tmp_path):
    path = tmp_path / "zones.xlsx"
    region = "Harbour district 西"
    field = "Delivery region"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Deliveries")
        sheet.write_row(0, 0, ["Package", field, "Weight"])
        for row in range(1, 501):
            sheet.write_row(row, 0, [f"Order {row}", region, row])
    (doc,) = doctwill.ingest(path, chunk_size=256)
    matches = [
        [cell for cell in packet["data"]["cells"] if cell["value"] == region]
        for packet in doc.chunks
        if packet["kind"] == "row"
    ]
    matches = [part for part in matches if part]
    assert len(matches) > 1
    cells = [cell for part in matches for cell in part]
    assert len(cells) == 500
    assert all(cell["field"] == field for cell in cells)
    assert len({id(cell["field"]) for cell in cells}) == 1
    assert len({id(cell["value"]) for cell in cells}) == 1
    cells[0]["value"] = "Reassigned"
    cells[0].pop("field")
    assert all(cell["value"] == region and cell["field"] == field for cell in cells[1:])


def test_many_different_values_and_long_text_stay_exact(tmp_path):
    path = tmp_path / "identifiers.xlsx"
    labels = [f"Package {i}" for i in range(5_000)]
    labels.extend(["North " * 100 + "depot", "North " * 100 + "branch", labels[0]])
    with xlsxwriter.Workbook(path, {"constant_memory": True}) as book:
        sheet = book.add_worksheet("Catalog")
        sheet.write_row(0, 0, ["Item identifier", "Length"])
        for row, label in enumerate(labels, 1):
            sheet.write_row(row, 0, [label, row])
    (doc,) = doctwill.ingest(path)
    got = {
        cell["cell"]: cell["value"]
        for packet in doc.chunks
        if packet["kind"] == "row"
        for cell in packet["data"]["cells"]
    }
    assert [got[f"A{n}"] for n in range(2, len(labels) + 2)] == labels
