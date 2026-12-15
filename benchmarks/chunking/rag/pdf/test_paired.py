"""Ledger checks that run without any native build or downloaded corpus."""

import csv
import shutil
from pathlib import Path

import pytest

from benchmarks.chunking.rag.pdf import paired


def test_visibility_only_removes_table_markup():
    assert paired.visible("<table><tr><td>A</td><td>B &amp; C</td></tr></table>").split() == [
        "A",
        "B",
        "&",
        "C",
    ]
    assert paired.visible("x < 4 &gt; 1 <title>Caption</title>") == "x < 4 > 1 <title>Caption</title>"


def test_locked_split():
    for c in "0123":
        assert paired.split(c + "a" * 63) == "development"
    for c in "456789abcdef":
        assert paired.split(c + "1" * 63) == "held_out"
    with pytest.raises(ValueError):
        paired.split("paper.pdf")


def test_bad_identity_and_unpaired_denominator_are_rejected():
    first = {"id": "example", "sha256": "1" * 64, "row_expected": 3, "row_matched": 1}
    with pytest.raises(ValueError, match="identities"):
        paired.pair(0, first, dict(first, id="unrelated"))
    with pytest.raises(ValueError, match="denominator"):
        paired.pair(0, first, dict(first, row_expected=2))


def test_ledger_is_complete_and_regenerates_both_summaries(tmp_path: Path):
    src = paired.HERE
    with (src / "per-paper.csv").open() as ledger, (paired.SCIENTIFIC / "results.csv").open() as original:
        rows = list(csv.DictReader(ledger))
        baseline = list(csv.DictReader(original))
    assert len(rows) == len(baseline)
    for i, (r, b) in enumerate(zip(rows, baseline, strict=True)):
        assert r["sha256"] == b["sha256"] and r["id"] == b["id"]
        assert r["first"] == ("candidate" if i % 2 else "baseline")
        for m in paired.METRICS:
            if m != "visible_row":
                assert r[m + "_baseline"] == b[m + "_matched"]
                assert r[m + "_expected"] == b[m + "_expected"]
    shutil.copyfile(src / "per-paper.csv", tmp_path / "per-paper.csv")
    paired.summarize(tmp_path)
    for filename in ("summary.csv", "timing.csv"):
        assert (tmp_path / filename).read_bytes() == (src / filename).read_bytes()
