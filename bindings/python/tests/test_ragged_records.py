"""Delimited records count explicit fields, even when one row is very wide."""

import json
import xml.etree.ElementTree as ET

import doctwill
import pytest


@pytest.mark.parametrize(("suffix", "sep"), [("csv", ","), ("tsv", "\t")])
@pytest.mark.parametrize("first", [True, False])
def test_one_wide_record_never_expands_the_following_rows(tmp_path, suffix, sep, first):
    n = 3700
    wide = sep.join(["id", *(f"欄{i}" for i in range(n - 2)), "最後"]) + "\n"
    short = "été\n" * (n - 1) + "cierre\n"
    path = tmp_path / ("list." + suffix)
    path.write_text(wide + short if first else short + wide, encoding="utf-8")
    doc = doctwill.load(path, include_table_cells=True, max_cells=2 * n)
    assert doc.metadata["column_count"] == n
    assert doc.metadata["row_count"] == n + 1
    assert len(doc.content.encode()) < path.stat().st_size * 6
    (table,) = doc.tables
    assert table["rows"] == n + 1 and table["columns"] == n
    assert len(table["cells"]) == 2 * n
    lines = doc.content.splitlines()
    assert lines[0].count("|") == lines[1].count("|") == n + 1
    assert lines.count("| été |") == n - 1 - int(not first)
    short = doctwill.load(path, max_cells=2 * n - 1)
    assert short.metadata["row_count"] == n and doc.content.startswith(short.content if first else "")
    assert short.warnings == [f"Left out the rows from row {n + 1} on: max_cells ({2 * n - 1}) is reached."]
    xml = ET.fromstring(doctwill.convert(path, to="xml"))
    assert len(xml.findall(".//cell")) == 2 * n
    assert json.loads(doctwill.convert(path, to="json"))["content"] == doc.content
    assert "最後" in doctwill.convert(path, to="text")
    assert "cierre" in doctwill.convert(path, to="html")
    (item,) = doctwill.ingest(path, chunk_size=512)
    assert item.status == "ok", item.warnings
    joined = "\n".join(c["text"] for c in item.chunks)
    assert "最後" in joined and "cierre" in joined
    assert joined.count("été") == n - 1
    assert len(joined) < 3 * len(doc.content)
    assert all("rows" in c["data"] for c in item.chunks)


def test_a_written_empty_field_is_counted_and_quoted_commas_belong_to_their_cell():
    raw = b'id,note,\n001,"a,b"\n,tail,\n'
    doc = doctwill.load_bytes("sample.csv", raw, max_cells=8)
    assert doc.content.splitlines() == [
        "| id | note |  |",
        "| --- | --- | --- |",
        "| 001 | a,b |",
        "|  | tail |  |",
    ]
    assert doctwill.load_bytes("sample.csv", raw, max_cells=7).metadata["row_count"] == 2
    doc = doctwill.load_bytes("sample.csv", b"item,count\na,3\nb,4\n")
    assert "ragged_rows" not in doc.metadata
    assert doc.content == "| item | count |\n| --- | --- |\n| a | 3 |\n| b | 4 |"
