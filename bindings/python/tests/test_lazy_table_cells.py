"""Table geometry is enough while the packet's text carries all the values."""

from pathlib import Path

import doctwill
import pytest
from doctwill.agent import AgentDocument
from doctwill.layout import DocumentGraph, _native_graph


def _agent(name, body, include=True):
    doc = doctwill.load_bytes(name, body.encode(), include_table_cells=include)
    graph = DocumentGraph(name, doc.metadata["sha256"])
    _native_graph(graph, Path(name), None, doc)
    return doc, AgentDocument(doc, graph)


def test_many_plain_rows_need_no_python_copies_of_the_cells():
    body = "City,Quantity\n" + "".join(f"Åland {n},{n * 21}\n" for n in range(500))
    doc, source = _agent("regions.csv", body)
    assert "cells" not in source._tables[0]
    packets = list(source.chunks(max_size=2000))
    assert len(packets) > 2
    assert all("cells" not in packet["data"] for packet in packets)
    assert "cells" not in source._tables[0]
    assert len(doc.tables[0]["cells"]) == 1002


def test_merged_cells_and_complete_tables_keep_their_typed_citations():
    body = (
        "<table><tr><th>港</th><th>Month</th></tr>"
        "<tr><td rowspan='2'>大阪</td><td>May</td></tr><tr><td>June</td></tr></table>"
    )
    doc, source = _agent("schedule.html", body)
    table = doc.tables[0]
    assert table["merges"] and doc._table_layout()[0]["merges"]
    assert doc._table_cells(0) == table["cells"]
    (packet,) = source.chunks(max_size=16384)
    assert packet["data"]["cells"] == table["cells"]
    assert source._table_cells(0) is source._table_cells(0)


def test_missing_cells_and_invalid_table_numbers():
    doc, _ = _agent("data.csv", "X,Y\n1,2\n", False)
    assert doc._table_cells(0) is None
    with pytest.raises(IndexError):
        doc._table_cells(1)
    plain = doctwill.load_bytes("file.txt", b"Notes")
    assert plain._table_layout() == []
    with pytest.raises(IndexError):
        plain._table_cells(0)
