"""Reconcile every copied score without loading a model or any raw text."""

import csv
import importlib.util
import sys
from collections import Counter, defaultdict
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent


def module(name):
    spec = importlib.util.spec_from_file_location("rag_" + name, HERE / (name + ".py"))
    result = importlib.util.module_from_spec(spec)
    before = sys.path[:]
    try:
        spec.loader.exec_module(result)
    finally:
        sys.path[:] = before
    return result


def load(name):
    with (HERE / "results" / (name + ".csv")).open(newline="") as f:
        return list(csv.DictReader(f))


def test_matrix_coverage_and_format_attribution():
    formats = load("matrix")
    assert len(formats) == len({(r["format"], r["engine"]) for r in formats}) == 34 * 7
    grouped = defaultdict(Counter)
    for r in load("question-types"):
        for name in (
            "questions",
            "available",
            "format_hit1",
            "format_hit5",
            "oracle_hit5",
            "global_hit5",
            "grounded",
        ):
            grouped[r["format"], r["engine"]][name] += int(r[name])
    totals = Counter()
    for r in formats:
        name = r["engine"]
        if name == "pymupdf4llm" and r["format"] != "pdf":
            assert r["rag_status"] == "out_of_scope" and int(r["attempted"]) == 0
            continue
        assert int(r["attempted"]) == sum(int(r[k]) for k in ("nonempty", "empty", "failed", "timeouts"))
        if not r["qa"]:
            assert r["rag_status"] in ("ocr_control", "see_cad")
            continue
        totals[name] += int(r["qa"])
        assert int(r["vector_bytes"]) == int(r["chunks"]) * 256 * 4
        stats = grouped.pop((r["format"], name))
        for key, value in stats.items():
            assert value == int(r[{"questions": "qa", "grounded": "supported_em"}.get(key, key)])
        for scope in ("format", "oracle", "global"):
            ranks = [int(r[f"{scope}_hit{i}"]) for i in (1, 3, 5)]
            assert ranks == sorted(ranks)
            assert ranks[-1] <= min(int(r["available"]), int(r[scope + "_doc5"])) <= int(r["qa"])
    assert not grouped and len(totals) == 7
    assert totals.pop("pymupdf4llm") == 34192
    assert set(totals.values()) == {98705}


def test_source_and_timing_provenance():
    candidate = {r["file"]: r for r in load("candidate")}
    assert len(candidate) == 6605
    timing = load("timing-files")
    assert {r["file"] for r in timing} == candidate.keys()
    for r in load("papers"):
        if r["engine"] == "doctwill8":
            assert float(r["parse_ms"]) == float(candidate[r["file"]]["ms"])
    assert len(load("papers")) == 849 * 7
    for r in load("paired"):
        assert int(r["dev8_hits"]) - int(r["other_hits"]) == int(r["gained"]) - int(r["lost"])
        assert int(r["lost"]) == sum(int(r["lost_" + kind]) for kind in ("absent", "source", "passage"))
    assert len(load("native-files")) == 5184
    summary = load("native")[0]
    for key in ("questions", "available", "parents", "content_hit5", "detail_hit5", "all_hit5"):
        assert sum(int(r[key]) for r in load("native-files")) == int(summary[key])
    assert int(summary["questions"]) == 98705


def test_answer_provenance_and_strict_numeric_comparison():
    grade = module("grade")
    assert grade.decode("1.09%（片段 2）") == ("1.09%", 2)
    assert grade.decode("無法判定") == ("", 0)
    assert grade.decode("350") == ("350", 0)
    assert grade.clean_answer("−1,000.9%") == grade.clean_answer("-1000.9%")
    assert grade.clean_answer("−1,000.9%") != grade.clean_answer("1000.9")
    assert grade.token_f1("-12.8", "12.8") == 0
    data = load("inferences")
    assert len(data) == len({(r["panel"], r["engine"], r["question_id"]) for r in data}) == 950
    pairs = defaultdict(set)
    for r in data:
        pairs[r["panel"], r["engine"]].add(r["question_id"])
        assert int(r["grounded"]) == int(r["correct_citation"]) * int(r["em"])
        assert r["finish"] == "stop"
    assert pairs["known", "doctwill8"] == pairs["agent", "doctwill8"]
    for (panel, engine), ids in pairs.items():
        base = pairs[panel, "doctwill8"]
        assert ids <= base if engine == "pymupdf4llm" else ids == base
    for r in load("generation"):
        subset = [
            a
            for a in data
            if a["panel"] == r["panel"] and a["engine"] == r["engine"] and r["format"] in ("all", a["format"])
        ]
        assert len(subset) == int(r["n"])
        for key in ("grounded", "em", "refused", "evidence"):
            assert sum(int(a[key]) for a in subset) == int(r[key])


def test_boundaries_and_paired_failures():
    p = module("prepare")
    parts = list(p.chunks(" ".join(map(str, range(481))), False))
    assert [len(s.split()) for s in parts] == [256, 256, 33]
    assert parts[0].split()[-32:] == parts[1].split()[:32]
    assert not list(p.chunks("<tr><td></td></tr>", True))
    assert p.norm("１２,３４５") + " 元" == "12345 元"
    pair = module("paired_retrieval")
    assert pair.reason({"present": 0, "global": [1, 0]}, "global") == 1
    assert pair.reason({"present": 1, "global": [0, 0]}, "global") == 2
    assert pair.reason({"present": 1, "global": [1, 0]}, "global") == 3
    with pytest.raises(ValueError):
        pair.reason({"present": 0, "global": [1, 2]}, "global")
    with pytest.raises(ValueError):
        list(pair.compare({"a": ("1.pdf", (0, 0, 0))}, {}, "tika"))


def test_offline_report():
    assert module("report").build() == (HERE / "report.html").read_text()


def test_projection_is_paired_for_every_scope_and_engine():
    reference = {
        (r["engine"], r["scope"], r["name"]): r for r in load("retrieval") if r["dimension"] == "format"
    }
    for r in load("projection"):
        frozen = reference.pop((r["engine"], r["scope"], r["format"]))
        assert (r["questions"], r["available"], r["before"], r["before_doc5"]) == (
            frozen["questions"],
            frozen["available"],
            frozen["hit5"],
            frozen["doc5"],
        )
        assert int(r["after"]) <= min(int(r["available"]), int(r["after_doc5"]))
        assert 0 <= int(r["changed"]) <= int(r["chunks"])
    assert not reference
