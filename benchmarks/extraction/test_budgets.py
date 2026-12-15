"""A hidden file failure or a dropped negative label must break report verification."""

import importlib.util
from collections import Counter
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("packet_budgets", HERE / "budgets.py")
budgets = importlib.util.module_from_spec(spec)
spec.loader.exec_module(budgets)


def test_removed_source_rejected():
    ref = [{"group": "f", "format": "pdf", "sha256": "a"}]
    with pytest.raises(ValueError, match="multiplicity"):
        budgets.summarize([], ref)


def test_all_formats_use_identical_witnesses():
    prior = budgets.read(HERE / "baseline/files.csv")
    after = budgets.read(HERE / "results/files.csv")
    keys = ("group", "sha256", "format", "unit", "reference", "expected", "triples")
    assert len(after) == len(prior) == 3005
    assert Counter(tuple(row[k] for k in keys) for row in prior) == Counter(
        tuple(row[k] for k in keys) for row in after
    )
    assert len({row["format"] for row in after}) == 32
    assert sum(bool(row["expected"]) for row in after) == 2664
    for row in after:
        if row["expected"]:
            assert 0 <= int(row["matched"]) <= int(row["expected"])


def test_packet_accounting_and_budget():
    rows = budgets.read(HERE / "results/paired.csv")
    ref = budgets.read(HERE / "results/files.csv")
    summary = budgets.summarize(rows, ref)
    assert [{k: str(v) for k, v in r.items()} for r in summary] == budgets.read(HERE / "results/budgets.csv")
    for row in summary:
        assert row["files"] == sum(v for k, v in row.items() if k.startswith("status_"))
        assert row["max_tokens"] <= row["budget"]
        assert not any(row[k] for k in ("empty", "uncited", "over", "status_exception"))
        assert row["with_chunks"] == row["status_ok"] + row["status_partial"]


def test_pair_labels_did_not_change_and_fragments_are_distinguishable():
    after = budgets.read(HERE.parent / "complete/results/pairs.csv")
    before = budgets.read(HERE / "baseline/pairs.csv")
    # Table detection and caption recognition are measured reader outputs.
    keys = ("paper", "first", "second", "truth", "status", "both_text")
    assert sum(int(r["graph_link"]) for r in before) == 0
    assert Counter((r["truth"], r["graph_link"]) for r in after) == {
        ("1", "1"): 776,
        ("1", "0"): 300,
        ("0", "1"): 3,
        ("0", "0"): 739,
    }
    positives = [r for r in after if r["truth"] == "1"]
    assert sum(int(r["both_tables"]) for r in positives) == 542
    assert sum(int(r["caption_candidate"]) for r in positives) == 366
    assert len(after) == 1818
    for a, b in zip(before, after, strict=True):
        assert all(a[k] == b[k] for k in keys)
        if b["graph_link"] == "1":
            assert b["native_endpoints"] in ("0", "1", "2")
            assert b["signal"]


def test_controlled_labels_and_long_records_are_separate():
    cases = budgets.read(HERE / "results/controlled.csv")
    assert len(cases) == 450
    assert all(r["matched"] == r["expected"] == "15" and not int(r["extra"]) for r in cases)
    long = budgets.read(HERE / "results/long-records.csv")
    assert len(long) == 144
    assert all(int(r["complete"]) <= int(r["both_ends"]) <= int(r["across_packets"]) == 1 for r in long)
