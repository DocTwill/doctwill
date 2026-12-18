"""The split follows each page file's hash, and the scorer's own summary is read back exactly."""

import hashlib
import importlib.util
import json
import sys
from argparse import Namespace
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("olmocr_bench", HERE / "olmocr_bench.py")
bench = importlib.util.module_from_spec(spec)
sys.modules["olmocr_bench"] = bench
spec.loader.exec_module(bench)

# The lines below follow the print statements of olmocr/bench/benchmark.py at the pinned commit.
SUMMARY = """Evaluating candidate: doctwill
Candidate: doctwill
  [FAIL] Test t1 on arxiv_math/a page 1 average pass ratio: 0.000 (0/1 repeats passed). Ex: none
Candidate: broken
  [ERROR] Error running test t2 on broken/arxiv_math/a_pg1_repeat1.md: 'utf-8' codec can't encode character
  [ERROR] Error running test t3 on broken/arxiv_math/a_pg1_repeat1.md: 'utf-8' codec can't encode character

============================================================
Final Summary with 95% Confidence Intervals:
doctwill             : Average Score: 52.3% ± 1.4% (average of per-JSONL scores)
    baseline: 92.0% average pass rate over 330 tests
    math    : 10.5% average pass rate over 680 tests

    Results by JSONL file:
        arxiv_math.jsonl              : 10.5% (71/680 tests)
        baseline                      : 92.0% (303/330 tests)

broken               : Average Score: FAILED (errors)  (average of per-JSONL scores)
    baseline: 0.0% average pass rate over 330 tests

    Results by JSONL file:
        arxiv_math.jsonl              : 0.0% (0/680 tests)

"""


def test_the_summary_is_read_per_reader_file_and_type():
    found = bench.parse("noise before\n" + SUMMARY)
    assert found["doctwill"]["overall"] == 52.3 and found["doctwill"]["half_width"] == 1.4
    assert found["doctwill"]["files"]["arxiv_math.jsonl"] == {"score": 10.5, "passed": 71, "tests": 680}
    assert found["doctwill"]["files"]["baseline"]["passed"] == 303
    assert found["doctwill"]["types"]["math"] == {"score": 10.5, "tests": 680}


def test_a_failed_reader_keeps_its_own_lines_and_no_score():
    found = bench.parse(SUMMARY)
    assert found["broken"]["overall"] is None
    assert found["broken"]["files"]["arxiv_math.jsonl"]["passed"] == 0
    assert found["doctwill"]["files"]["arxiv_math.jsonl"]["passed"] == 71


def test_the_tests_that_raised_an_error_are_counted_per_reader():
    found = bench.parse(SUMMARY)
    assert found["broken"]["errors"] == 2 and found["doctwill"]["errors"] == 0


def test_a_failed_reader_is_not_measured_never_0_in_the_table(tmp_path, monkeypatch):
    import csv
    import subprocess

    (tmp_path / "pdfs" / "arxiv_math").mkdir(parents=True)
    (tmp_path / "pdfs" / "arxiv_math" / "a.pdf").write_bytes(b"%PDF")
    (tmp_path / "split.json").write_text(json.dumps({"split": "dev", "pages": 1, "pages_all": 1}))
    given = {}

    def scorer(*a, **k):
        given.update(k)
        return subprocess.CompletedProcess(a, 0, stdout=SUMMARY, stderr="")

    monkeypatch.setattr(bench.subprocess, "run", scorer)
    bench.score(Namespace(out=tmp_path, scorer=Path(sys.executable)))
    # KaTeX's message about an equation that it cannot parse may hold half of a letter: the scorer prints it escaped
    assert given["env"]["PYTHONIOENCODING"] == "utf-8:backslashreplace"
    table = {r["reader"]: r for r in csv.DictReader((tmp_path / "scores.csv").open())}
    assert table["doctwill"]["ArXiv"] == "10.5" and table["doctwill"]["status"] == "measured"
    assert (
        table["broken"]["overall"] == "" and table["broken"]["ArXiv"] == "" and table["broken"]["Base"] == ""
    )
    assert table["broken"]["status"].startswith(
        "not measured: the pinned scorer raised an error on 2 of its tests"
    )
    md = (tmp_path / "scores.md").read_text()
    assert (
        "| broken |" in md and "not measured" in md and "0.0" not in md.split("| broken |")[1].split("\n")[0]
    )


def test_the_split_follows_the_hash_of_each_page(tmp_path):
    data = tmp_path / "data"
    (data / "pdfs" / "cat").mkdir(parents=True)
    names = []
    for i in range(40):
        body = f"%PDF-1.4 page {i}".encode()
        (data / "pdfs" / "cat" / f"p{i}.pdf").write_bytes(body)
        names.append((f"cat/p{i}.pdf", hashlib.sha256(body).hexdigest()))
    tests = [json.dumps({"pdf": n, "id": f"t{i}", "type": "present"}) for i, (n, _) in enumerate(names)]
    (data / "cat.jsonl").write_text("\n".join(tests) + "\n")
    out = tmp_path / "out"
    bench.prepare(Namespace(data=data, out=out, split="dev"))
    dev = {n for n, digest in names if digest[0] in "0123"}
    linked = {p.relative_to(out / "pdfs").as_posix() for p in (out / "pdfs").rglob("*.pdf")}
    assert linked == dev
    kept = [json.loads(s)["pdf"] for s in (out / "cat.jsonl").read_text().split("\n") if s.strip()]
    assert set(kept) == dev
    about = json.loads((out / "split.json").read_text())
    assert about["pages"] == len(dev) and about["pages_all"] == 40


def test_the_scores_carry_the_record_of_the_pages_the_split_and_doctwill_s_build(tmp_path, monkeypatch):
    import subprocess

    for page in ("arxiv_math/a.pdf", "baseline/b.pdf"):
        (tmp_path / "pdfs" / page).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / "pdfs" / page).write_bytes(b"%PDF")
    (tmp_path / "split.json").write_text(json.dumps({"split": "dev", "pages": 2, "pages_all": 4}))
    bench.log_folder(tmp_path).mkdir(parents=True, exist_ok=True)
    (bench.log_folder(tmp_path) / "builds.json").write_text(
        json.dumps({"doctwill": {"commit": "c", "modified": False}})
    )
    monkeypatch.setattr(
        bench.subprocess, "run", lambda *a, **k: subprocess.CompletedProcess(a, 0, stdout=SUMMARY, stderr="")
    )
    bench.score(Namespace(out=tmp_path, scorer=Path(sys.executable)))
    record = json.loads((tmp_path / "identity.json").read_text())
    assert (record["scorer"], record["split"], record["rows"]) == ("olmocr_bench.py", "dev", "scores.csv")
    assert record["files"]["count"] == 2
    assert record["doctwill"] == {"commit": "c", "native": "", "modified": False}
    assert record["corpus"] == f"olmOCR-bench {bench.DATA_REVISION}"
