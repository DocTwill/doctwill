"""The key of a row can be a number while its name follows a repeated group."""

import re
from collections import Counter

import doctwill
import pytest
from doctwill._native import count_tokens
from test_table_passages import save, sheet


def measurements(path, labels):
    rows = [["No.", "Area", "Asset", *[f"Reading {n}" for n in range(1, 61)]]]
    for n, label in enumerate(labels, 1):
        rows.append([n, f"Zone {n // 5}", label, *[n * 1000 + c for c in range(1, 61)]])
    if path.suffix == ".ods":
        return save(path, sheet([[str(v) for v in row] for row in rows]))
    wb = pytest.importorskip("xlwt").Workbook()
    tab = wb.add_sheet("Survey")
    for r, row in enumerate(rows):
        for c, value in enumerate(row):
            tab.write(r, c, value)
    wb.save(str(path))
    return path


@pytest.mark.parametrize("ext", ["xls", "ods"])
@pytest.mark.parametrize(("size", "name"), [(192, "Pump"), (512, "Pump"), (4096, "Pump"), (512, "水泵")])
def test_a_distinct_number_does_not_replace_the_name_of_a_row(tmp_path, ext, size, name):
    labels = [f"{name} {i:02}" for i in range(1, 31)]
    path = measurements(tmp_path / f"readings.{ext}", labels)
    (doc,) = doctwill.ingest(path, chunk_size=size)
    assert doc.status == "ok"
    amounts = []
    for packet in doc.chunks:
        assert count_tokens(packet["text"]) <= size
        for line in packet["text"].splitlines():
            for m in re.finditer(r"\b(\d{1,2})0(\d\d)\b", line):
                n = int(m[1])
                amounts.append(int(m[0]))
                assert f"Zone {n // 5}" in line and labels[n - 1] in line
    # Each reading is still a value and occurs exactly once.
    assert sorted(amounts) == [n * 1000 + c for n in range(1, 31) for c in range(1, 61)]
    chunks = doctwill.convert(path, to="chunks", size=size)
    assert [c["text"] for c in chunks] == [p["text"] for p in doc.chunks]
    assert any(
        labels[23] in u["text"] and "24031" in c["text"][slice(*u["span"])]
        for c in chunks
        for u in c["embed"]
    )


@pytest.mark.parametrize("ext", ["xls", "ods"])
def test_a_repeated_group_or_an_amount_is_not_another_name(tmp_path, ext):
    for labels in [[f"Harbour {n // 5}" for n in range(1, 31)], [700 + n for n in range(1, 31)]]:
        path = measurements(tmp_path / f"readings.{ext}", labels)
        (doc,) = doctwill.ingest(path, chunk_size=512)
        found = [
            cell.strip() for p in doc.chunks for line in p["text"].splitlines() for cell in line.split("|")
        ]
        values = Counter(map(str, labels))
        assert Counter(v for v in found if v in values) == values
