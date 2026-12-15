"""Negative controls for the independent source oracles and report counts."""

import csv
import json
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest
from lxml.etree import fromstring

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from office import compare_tables, powerpoint_cells, reconcile, word_cells
from pages import continuation
from probes import Ledger
from report import physical


def test_move_a_correct_value_out_of_its_column():
    table = fromstring(b'<tbl><tr><tc><tcPr><gridSpan val="2"/></tcPr><p><t>Total</t></p></tc></tr></tbl>')
    truth = {(0, 1): word_cells(table)}
    record = {"row": 1, "column": 2, "rowspan": 1, "colspan": 2, "text": "Total"}
    out = {}
    compare_tables(truth, SimpleNamespace(tables=[{"source": {}, "cells": [record]}]), out)
    assert out["values_matched"] == 1 and out["position_matched"] == 0
    assert out["tables_exact"] == out["spans_matched"] == 0


def test_nested_and_continuation_cells_are_not_counted_twice():
    w = fromstring(
        b'<tbl><tr><tc><tcPr><vMerge val="restart"/></tcPr><p><t>A</t></p><tbl><tr><tc><p><t>B</t></p></tc></tr></tbl></tc></tr><tr><tc><tcPr><vMerge/></tcPr></tc></tr></tbl>'
    )
    assert word_cells(w) == [[1, 1, 2, 1, "A"]]
    p = fromstring(b'<tbl><tr><tc gridSpan="2"><t>A</t></tc><tc hMerge="1"/></tr></tbl>')
    assert powerpoint_cells(p) == [[1, 1, 1, 2, "A"]]


def test_reused_picture_requires_both_anchors_and_the_sheet():
    ref = ("Site", "A1", "D4", "abc")
    got = [("Site", "A1", "D5", "abc"), ("Other", "A1", "D4", "abc"), ref]
    result = {}
    reconcile(result, "picture", [ref, ref], got)
    assert result == {"picture_expected": 2, "picture_reported": 3, "picture_matched": 1}


def test_numbered_table_candidate_is_conservative():
    assert continuation("Table 12. Finance", "Table 12 (continued)")
    assert not continuation("Table 12. Finance", "Table 13 (continued)")
    assert not continuation("Table 12. Finance", "Table 12. New balance")
    assert not continuation("See Table 12", "Table 12 (continued)")


def test_duplicate_metric_cannot_erase_a_failure():
    ledger = Ledger()
    ledger.test("format", "load", "a", 1, False)
    with pytest.raises(ValueError):
        ledger.test("format", "load", "a", 1, True)


def test_report_does_not_count_a_reencoding_or_a_reference_as_an_extra_input():
    observed = set()
    for tag in ("rich", "government", "civil"):
        rows = (HERE / "manifests" / (tag + ".jsonl")).read_text().splitlines()
        for line in rows:
            row = json.loads(line)
            assert row["file"] == row["sha256"] + "." + row["ext"]
            assert row["sha256"] not in observed
            observed.add(row["sha256"])
    ids = set()
    for line in (HERE / "papers.jsonl").read_text().splitlines():
        r = json.loads(line)
        if r["status"] == "ready":
            assert r["sha256"] not in observed
            observed.add(r["sha256"])
            ids.add(r["id"])
    assert len(observed) == 2736
    with (HERE / "results/papers.csv").open() as f:
        counts = {r["paper"]: int(r["pairs"]) for r in csv.DictReader(f)}
    assert ids == counts.keys() and sum(counts.values()) == 1818
    assert sum(v > 0 for v in counts.values()) == 811
    with (HERE / "summary.csv").open() as f:
        actual = list(csv.reader(f))[1:]
    assert actual == [list(map(str, row)) for row in physical(HERE / "results")]
