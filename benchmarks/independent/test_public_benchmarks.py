"""The hand-over to the public benchmarks, on made-up answers: python -m pytest benchmarks/independent/test_public_benchmarks.py"""

import importlib.util
import json
import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))


def module(name):
    spec = importlib.util.spec_from_file_location(name, HERE / f"{name}.py")
    found = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(found)
    return found


bench = module("parsebench2")
worker = module("public_worker")


@pytest.mark.parametrize(
    ("rotation", "expected"),
    [
        (0, (0.1, 0.1, 0.2, 0.05)),
        (90, (0.85, 0.1, 0.05, 0.2)),
        (180, (0.7, 0.85, 0.2, 0.05)),
        (270, (0.1, 0.7, 0.05, 0.2)),
    ],
)
def test_a_box_turns_with_its_page(rotation, expected):
    assert bench.turned([10, 20, 30, 30], 100, 200, rotation) == pytest.approx(expected)


def test_rows_of_one_table_are_one_piece_and_two_tables_stay_apart():
    first, second = "| a | ü |\n| --- | --- |\n| 1 | 2 |", "| b |\n| --- |\n| 3 |"
    content = f"# Übersicht\n\n{first}\n\n{second}"
    raw = content.encode()
    blocks, at = [{"kind": "heading", "start": 0, "end": len("# Übersicht".encode())}], 0
    for table in (first, second):
        at = raw.index(table.encode())
        head = at + table.encode().index(b"\n| ", table.encode().index(b"---"))
        blocks.append({"kind": "table_header", "start": at, "end": head})
        blocks.append({"kind": "table_row", "start": head + 1, "end": at + len(table.encode())})
    found = worker.doctwill_blocks(content, blocks, {"0": [1, 2, 3, 4], "1": [5, 5, 9, 9], "2": [5, 5, 9, 9]})
    assert [f["kind"] for f in found] == ["heading", "table", "table"]
    assert [f["text"] for f in found] == ["# Übersicht", first, second]
    assert [f["box"] for f in found] == [[1, 2, 3, 4], [5, 5, 9, 9], None]


def test_pieces_of_both_readers_land_on_the_same_place():
    frame = [(30, 40, 230, 440, 90)]  # a page of 200 by 400, cropped out of a larger one and turned
    ours = {
        "blocks": [
            {"kind": "text", "text": "- a", "box": [10, 20, 60, 40]},
            {"kind": "text", "text": "b", "box": None},
        ]
    }
    theirs = {"elements": [{"kind": "list_item", "text": "a", "page": 1, "box": [40, 400, 90, 420]}]}
    (a,), (b,) = bench.pieces("doctwill", ours, frame), bench.pieces("xberg", theirs, frame)
    assert a[:3] == (1, "List-item", "- a") and b[:3] == (1, "List-item", "a")
    assert a[3] == pytest.approx(b[3])
    assert a[3] == pytest.approx((360 / 400, 10 / 200, 20 / 400, 50 / 200))


def test_the_four_means_are_read_wherever_they_stand(tmp_path):
    found = module("opendataloader_bench")
    path = tmp_path / "evaluation.json"
    path.write_text(json.dumps({"metrics": {"score": dict.fromkeys(found.MEANS, 0.5)}, "documents": []}))
    assert found.means(path) == dict.fromkeys(found.MEANS, 0.5)
