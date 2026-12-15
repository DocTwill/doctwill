"""Cross-suite invariants. No external readers, downloads or GPU required."""

import csv
import importlib.util
import json
import subprocess
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent


def load(name):
    with (HERE / name).open(newline="") as f:
        return list(csv.DictReader(f))


def test_ledger_roundtrip(tmp_path):
    target = tmp_path / "observed.csv"
    subprocess.run([sys.executable, "-I", str(HERE / "suite.py"), "--out", str(target)], check=True)
    assert target.read_bytes() == (HERE / "scores.csv").read_bytes()
    cases = {r["case"] for r in load("scores.csv")}
    assert len(cases) == 27 and len({s.split("/")[0] for s in cases}) == 8
    for key in cases:
        assert (HERE / key / "README.md").is_file()
    spec = importlib.util.spec_from_file_location("dashboard", HERE / "report.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    assert module.render() == (HERE / "report.html").read_text()


def test_every_engine_and_hash_accounted_for():
    cases = [json.loads(v) for v in (HERE / "comparison/results/manifest.jsonl").read_text().splitlines()]
    ids = {r["file"] for r in cases}
    assert len(ids) == len(cases) == 6605
    assert len({r["sha256"] for r in cases}) == 6599
    assert len(load("comparison/results/provenance.csv")) == 6779
    assert {r["file"] for r in load("comparison/results/references.csv")} == ids
    results = load("comparison/results/full-files.csv")
    engines = {"doctwill", "markitdown", "pymupdf4llm", "tika", "docling", "xberg"}
    assert {r["engine"] for r in results} == engines
    assert len(results) == len({(r["engine"], r["file"]) for r in results}) == len(ids) * len(engines)
    assert sum(r["status"] != "not_applicable" for r in results) == 35041
    for row in results:
        assert row["file"] in ids
        assert (row["status"] == "not_applicable") == (
            row["engine"] == "pymupdf4llm" and row["format"] != "pdf"
        )
        if row["reference"] != "ok" or row["status"] == "not_applicable":
            assert row["f1"] == ""
        elif row["status"] != "ok":
            assert float(row["f1"]) == 0
    assert {r["file"] for r in load("comparison/results/opendocument-rerun.csv")} == {
        v["file"] for v in cases if v["format"] in ("ods", "odt", "odp")
    }


def test_question_coverage_keeps_negatives_and_underfilled_documents():
    files = load("qa/results/coverage.csv")
    overall = load("qa/results/formats.csv")[0]
    assert len(files) == len({r["file"] for r in files}) == int(overall["files"])
    for key in (
        "questions",
        "agent",
        "rule",
        "negative",
        "only_negative",
        "masked",
        "at_least_30",
        "deficit",
    ):
        assert int(overall[key]) == sum(int(f[key]) for f in files)
    assert int(overall["partial"]) > 0 and int(overall["only_negative"]) > 0
    for r in files:
        n = int(r["questions"])
        assert n == int(r["agent"]) + int(r["rule"]) <= 50
        assert int(r["deficit"]) == max(0, 30 - n)


def test_layer_ablation_uses_identical_documents_questions_and_reachable_evidence():
    queries = load("chunking/multivector/results/queries.csv")
    key = lambda r: (r["group"], r["case"], r["qid"])
    base = {key(r): r for r in queries if r["mode"] == "content"}
    for r in queries:
        original = base[key(r)]
        assert (r["chunks"], r["reachable"]) == (original["chunks"], original["reachable"])
        hits = r["top_indices"].split()
        assert len(hits) == len(set(hits)) <= 5
        assert int(r["top1"]) <= int(r["top5"]) <= int(r["reachable"])
    assert Counter(r["group"] for r in base.values())["science"] == 360
    assert Counter(r["group"] for r in base.values())["tw"] == 291


def test_all_journal_inputs_measured_directly():
    readings = load("comparison/results/full-papers.csv")
    ids = {r["id"] for r in load("domains/scientific/results.csv")}
    assert len(ids) == 849
    assert len(readings) == len({(r["id"], r["engine"]) for r in readings}) == 849 * 6
    assert {r["id"] for r in readings} == ids
    assert len({r["id"] for r in readings if r["scie"] == "1"}) == 83
    for row in readings:
        for k in ("word", "numeric", "title", "section", "table", "figure", "row", "mention"):
            assert 0 <= int(row[k + "_matched"]) <= int(row[k + "_expected"])
