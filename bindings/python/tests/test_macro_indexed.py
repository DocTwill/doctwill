"""A module can assign indexed values declared elsewhere in the VBA project."""

import json

import doctwill
import pytest
from test_macro_passages import macro_book, project


def procedure(lines, declarations="", tail=""):
    code = "\r\n".join([declarations, "Sub Collect()", *lines, "End Sub", tail])
    data = macro_book(project(code))
    doc = doctwill.load_bytes("items.xlsm", data, include_workflows=True)
    return doc.metadata["workflows"]["procedures"][0]


@pytest.mark.parametrize("declared", [False, True])
@pytest.mark.parametrize("indices", [("1", "2"), ("2, 1", "2, 2"), ("n", "n + 1")])
def test_indexed_assignment_in_a_different_module(declared, indices):
    lines = [
        'first = Worksheets("Warehouse").Range("D7").Value',
        f'coeff({indices[0]}) = Worksheets("Warehouse").Range("G6").Value',
        f'coeff({indices[1]}) = Worksheets("Warehouse").Range("J6").Value',
    ]
    proc = procedure(lines, declarations="Public coeff(3, 3)" if declared else "")
    assignments = [s for s in proc["steps"] if s["action"] == "set" and "coeff" in s["text"]]
    assert [s["line"] for s in assignments] == [4, 5]
    for step, cell in zip(assignments, ("G6", "J6")):
        assert f"Warehouse!{cell}" in step["text"]
        assert step["text"] in proc["description"]
    assert "2 more steps" in proc["summary"]
    assert not proc["calls"]


@pytest.mark.parametrize(
    "lhs",
    ["lineItems()", "result(, 2)", "result(1,)", "result(2,,3)", "result(n:=2)", "Len(j)", "result (1)"],
)
def test_a_possible_call_or_invalid_index_is_counted(lhs):
    proc = procedure([f'{lhs} = Range("C8").Value'])
    assert 3 in proc["dynamic_lines"]
    assert "Line 3 has unresolved" in proc["description"]
    assert not any(step["action"] == "set" for step in proc["steps"])


def test_a_real_call_and_a_cell_assignment_keep_their_kind():
    proc = procedure(
        ["Total (j) = 8", "Cells(1, 2) = 3", 'Range("B4") = 4'],
        tail="Private Sub Total(flag As Boolean)\r\nEnd Sub",
    )
    assert proc["calls"] == ["Total"]
    assert sum(s["action"] == "write" for s in proc["steps"]) == 2
    assert not any(step["action"] == "set" for step in proc["steps"])


def test_hidden_values_do_not_come_back_through_an_index():
    proc = procedure(['passwords(2) = "secret-example-543210"'])
    assert "secret-example" not in json.dumps(proc)
    assert proc["dynamic_lines"] or "not shown" in proc["description"]


def test_unused_local_assignment_is_still_local():
    proc = procedure(["Dim localItems(8)", "localItems(3) = 47", 'Range("C8").Value = 2'])
    assert "localItems" not in proc["description"]
