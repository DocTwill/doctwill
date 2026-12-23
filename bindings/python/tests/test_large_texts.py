"""A text beyond a limit is read up to it. Every word says in which line or record it stands."""

import json
import re
from functools import partial
from unittest import mock

import doctwill
import pytest
from doctwill import LimitError, ingestion


def lines_of(text):
    return [int(line) for line in re.findall(r"SEEN-(\d+)", text)]


def written(path, lines):
    path.write_text("\n".join(lines), encoding="utf-8")
    return path


def passages(path, **limits):
    with mock.patch.object(ingestion, "Loader", partial(doctwill.Loader, **limits)):
        (item,) = doctwill.ingest(path)
    return item


def test_a_log_ends_with_the_last_line_that_fits(tmp_path):
    path = written(tmp_path / "server.log", [f"SEEN-{i} started worker" for i in range(1, 11)])
    doc = doctwill.load(path, max_blocks=6)
    assert lines_of(doc.content) == [1, 2, 3, 4, 5, 6]
    assert doc.warnings == ["Left out the lines from line 7 on: max_blocks (6) is reached."]
    assert doc.metadata["incomplete"] is True
    assert (doc.metadata["line_count"], doc.metadata["word_count"]) == (6, 18)
    whole = doctwill.load(path)
    short = doctwill.load(path, max_output_bytes=len(whole.content) - 1)
    assert lines_of(short.content) == list(range(1, 10))
    assert "from line 10 on: max_output_bytes" in short.warnings[0]
    assert (
        doctwill.load(path, max_blocks=10, max_output_bytes=len(whole.content)).to_dict() == whole.to_dict()
    )
    item = passages(path, max_blocks=6)
    assert item.status == "partial"
    assert set(lines_of(str(item.chunks))) == {1, 2, 3, 4, 5, 6}


def test_a_text_without_room_for_one_line_is_refused(tmp_path):
    path = written(tmp_path / "long.txt", ["", "SEEN-2 " + "word " * 100])
    with pytest.raises(LimitError, match="max_output_bytes"):
        doctwill.load(path, max_output_bytes=100)


def test_a_table_keeps_the_rows_that_fit(tmp_path):
    rows = [f"| SEEN-{i} | b |" for i in range(6, 16)]
    head = ["# SEEN-1 plan", "", "See [this](a.md).", "", "| SEEN-5 | Name |", "| --- | --- |"]
    path = written(tmp_path / "plan.md", [*head, *rows, "", "[that](b.md)"])
    doc = doctwill.load(path, max_blocks=6, include_table_cells=True)
    (table,) = doc.tables
    assert table["rows"] == 4 and table["end_block"] == len(doc.blocks) == 6
    assert doc.content.endswith("| SEEN-8 | b |")
    assert {cell["row"] for cell in table["cells"]} == {1, 2, 3, 4}
    assert "from line 10 on" in doc.warnings[0]
    counts = [doc.metadata[f"{name}_count"] for name in ("line", "header", "link")]
    assert counts == [9, 1, 1]


def test_a_drawn_table_keeps_the_rows_that_fit(tmp_path):
    rule = "+---------+------+"
    rows = [f"| SEEN-{i:<2} | b    |" for i in range(6, 16)]
    path = written(tmp_path / "query.txt", ["Result", "", rule, "| No      | Name |", rule, *rows, rule])
    whole = doctwill.load(path)
    assert whole.tables[0]["rows"] == 11
    doc = doctwill.load(path, max_blocks=5, include_table_cells=True)
    (table,) = doc.tables
    assert table["rows"] == 4 and lines_of(doc.content) == [6, 7, 8]
    assert table["source"]["last"] == 8 and len(table["cells"]) == 8
    assert "from line 9 on" in doc.warnings[0]


def test_records_beyond_a_limit_are_named(tmp_path):
    lines = [json.dumps({"id": f"SEEN-{i}"}) for i in range(1, 9)]
    lines[2] = '{"id": "SEEN-3'
    path = written(tmp_path / "events.jsonl", lines)
    doc = doctwill.load(path, max_blocks=5)
    assert lines_of(doc.content) == [1, 2, 3, 4, 5]
    assert doc.metadata["record_count"] == 4
    assert [warning.split(":")[0] for warning in doc.warnings] == [
        "Invalid JSONL at line 3 column 14. Read damaged lines as text. Records may be incomplete.",
        "Left out the lines from line 6 on",
    ]
    # A damaged line that is not read is not told.
    assert len(doctwill.load(path, max_blocks=2).warnings) == 1


def test_a_list_of_objects_stays_json(tmp_path):
    path = tmp_path / "items.json"
    path.write_text(json.dumps([{"id": f"SEEN-{i}", "n": [i]} for i in range(1, 9)]))
    whole = doctwill.load(path)
    fenced = re.compile(r"```json\n(.*)\n```", re.DOTALL)
    for limits in ({"max_blocks": 3}, {"max_output_bytes": whole.blocks[3]["end"] + 5}):
        doc = doctwill.load(path, **limits)
        assert [item["id"] for item in json.loads(fenced.fullmatch(doc.content)[1])] == [
            "SEEN-1",
            "SEEN-2",
            "SEEN-3",
        ]
        assert doc.metadata["record_count"] == 3 and doc.metadata["item_count"] == 8
        assert "Left out the records from record 4 on" in doc.warnings[0]
    size = len(whole.content.encode())
    assert doctwill.load(path, max_output_bytes=size).to_dict() == whole.to_dict()


def test_json_that_is_too_long_over_many_lines_stays_as_it_is(tmp_path):
    path = tmp_path / "shape.json"
    text = json.dumps({"type": "Polygon", "coordinates": [[[i, i]] for i in range(200)]})
    path.write_text(text)
    whole = doctwill.load(path)
    assert len(whole.content) > 2 * len(text) and not whole.warnings
    doc = doctwill.load(path, max_output_bytes=len(text) + 20)
    assert doc.content == f"```json\n{text}\n```"
    assert "without reformatting" in doc.warnings[0] and "incomplete" not in doc.metadata
    doc = doctwill.load(path, max_output_bytes=len(text))
    left = json.loads(doc.content[len("```json\n") : -len("\n```")])
    assert left == {"type": "Polygon", "coordinates": [[[i, i]] for i in range(199)]}
    assert doc.warnings == [
        f"Left out the records from record 200 of coordinates on: max_output_bytes ({len(text)}) is reached."
    ]
    assert doc.metadata["incomplete"]


def test_records_inside_of_an_object_end_at_one_of_them(tmp_path):
    path = tmp_path / "orders.json"
    orders = [{"id": f"SEEN-{i}", "of": {"part": "a" * 20, "count": i}} for i in range(1, 100)]
    path.write_text(json.dumps({"about": "Orders", "result": {"orders": orders, "count": 99}, "next": None}))
    assert not doctwill.load(path).warnings
    for most in (6000, 3000, 1500):
        doc = doctwill.load(path, max_output_bytes=most)
        assert most - 100 < len(doc.content.encode()) <= most
        left = json.loads(doc.content[len("```json\n") : -len("\n```")])
        read = len(left["result"]["orders"])
        assert left == {"about": "Orders", "result": {"orders": orders[:read]}}
        assert doc.metadata["incomplete"] and doc.warnings == [
            f"Left out the records from record {read + 1} of result.orders on: max_output_bytes ({most}) is reached."
        ]
        (item,) = doctwill.ingest(path, limits={"max_output_bytes": most})
        text = "".join(passage["text"] for passage in item.chunks)
        assert item.status == "partial" and f"SEEN-{read}" in text and f"SEEN-{read + 1}" not in text
    with pytest.raises(LimitError):
        doctwill.load(path, max_output_bytes=25)


def test_deep_json_does_not_grow_beyond_the_limit(tmp_path):
    path = tmp_path / "deep.json"
    # Each number would take a line of its own with 240 spaces before it.
    path.write_text("[" * 120 + ",".join(["1"] * 700_000) + "]" * 120)
    doc = doctwill.load(path)
    assert len(doc.content) < 2_000_000 and "without reformatting" in doc.warnings[0]


def test_what_follows_an_open_quote_ends_at_a_line(tmp_path):
    lines = [f"SEEN-{i},b" for i in range(1, 5)] + ['SEEN-5,"open'] + [f"SEEN-{i},b" for i in range(6, 12)]
    path = written(tmp_path / "open.csv", lines)
    assert lines_of(doctwill.load(path).content) == list(range(1, 12))
    doc = doctwill.load(path, max_blocks=8)
    assert lines_of(doc.content) == list(range(1, 9))
    assert doc.warnings[-1] == "Left out the lines from line 9 on: max_blocks (8) is reached."
