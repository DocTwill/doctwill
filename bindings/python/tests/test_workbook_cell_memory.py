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


def test_plain_and_formatted_cells_are_independent_ordered_dicts(tmp_path):
    import json
    import pickle

    path = tmp_path / "orders.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Sales")
        sheet.write_row(0, 0, ["Location", "Quantity", "Total"])
        price = book.add_format({"num_format": "0.00"})
        for row in range(1, 501):
            sheet.write_row(row, 0, [f"Yard {row}", row])
            sheet.write_formula(row, 2, f"=B{row + 1}*2", price, row * 2)
    (doc,) = doctwill.ingest(path, chunk_size=256)
    (other,) = doctwill.ingest(path, chunk_size=256)

    def cells(item):
        return {
            cell["cell"]: cell
            for packet in item.chunks
            if packet["kind"] == "row"
            for cell in packet["data"]["cells"]
        }

    first, second = cells(doc), cells(other)
    assert first == second == json.loads(json.dumps(first)) == pickle.loads(pickle.dumps(first))
    assert all(type(d) is dict for d in first.values())
    assert list(first["A2"]) == ["cell", "value", "field"]
    assert list(first["C2"]) == ["cell", "value", "shown", "field", "value_source"]
    assert first["C2"]["value_source"] == "cached" and first["C2"]["shown"] == "2.00"
    for key in ("A2", "C2"):
        first[key]["annotation"] = "Checked"
        first[key].pop("value")
        assert "annotation" not in second[key] and "value" in second[key]
    assert "annotation" not in first["C3"] and first["C3"]["value"] == "4"


def test_large_workbook_uses_compact_dicts_when_the_runtime_supports_them(tmp_path):
    import sys

    from doctwill._cell_records import templates

    if templates() is None:
        return
    path = tmp_path / "measure.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet()
        sheet.write_row(0, 0, ["Station", "Weather", "Label"])
        for row in range(1, 501):
            sheet.write_row(row, 0, [f"Site {row}", "Wind", "Day"])
    (result,) = doctwill.ingest(path, chunk_size=64)
    cells = [cell for p in result.chunks if p["kind"] == "row" for cell in p["data"]["cells"]]
    assert len(cells) > 1024
    assert sum(map(sys.getsizeof, cells)) < sum(sys.getsizeof(dict(c.items())) for c in cells)
