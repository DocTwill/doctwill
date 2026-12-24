"""Logic of the timing run that needs no engine: which attempt counts, pairs, the quiet gate and the plan."""

import argparse
import collections
import hashlib
import importlib.util
import json
import os
import sys
from pathlib import Path

import pytest


def load(name):
    """This folder's module by its path, under its own name: other folders of benchmarks/ have a report.py and a run.py,
    and one pytest process imports them all."""
    key = f"speed_{name}"
    if key not in sys.modules:
        spec = importlib.util.spec_from_file_location(key, Path(__file__).resolve().parent / f"{name}.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules[key] = module
        spec.loader.exec_module(module)
    return sys.modules[key]


report = load("report")
run = load("run")


def rec(file, attempt, ms, disturbed=False, status="ok", fmt="pdf", sha="a"):
    return {
        "file": file,
        "attempt": attempt,
        "ms": ms,
        "disturbed": disturbed,
        "status": status,
        "format": fmt,
        "bytes": 1,
        "sha": sha,
        "peak_mib": 10.0,
    }


def test_a_quiet_retry_replaces_a_disturbed_attempt():
    records = [rec("a", 1, 50, disturbed=True), rec("a", 2, 10), rec("b", 1, 5)]
    assert run.latest(records)["a"]["ms"] == 10
    assert report.counted(records)["a"]["ms"] == 10


def test_a_disturbed_retry_never_replaces_a_quiet_attempt():
    records = [rec("a", 1, 10), rec("a", 2, 90, disturbed=True)]
    assert run.latest(records)["a"]["ms"] == 10


def test_the_last_attempt_counts_when_every_attempt_was_disturbed():
    records = [rec("a", 1, 50, disturbed=True), rec("a", 2, 40, disturbed=True)]
    assert run.latest(records)["a"]["ms"] == 40


def test_disturbed_files_are_retried_a_bounded_number_of_times():
    args = argparse.Namespace(retries=2)
    assert run.disturbed([rec("a", 1, 50, disturbed=True)], args) == [("a", 1)]
    records = [rec("a", i, 50, disturbed=True) for i in (1, 2, 3)]
    assert run.disturbed(records, args) == []


def test_engine_order_changes_between_passes():
    engines = ["a", "b", "c", "d"]
    orders = [run.pass_order(engines, k) for k in (1, 2, 3)]
    assert orders[0] == engines and orders[1] == ["d", "c", "b", "a"] and orders[2] == ["c", "d", "a", "b"]
    assert len({tuple(o) for o in orders}) == 3


def test_file_order_is_seeded_and_differs_between_passes():
    rows = [{"file": str(i)} for i in range(50)]
    assert run.file_order(rows, 1) == run.file_order(rows, 1)
    assert run.file_order(rows, 1) != run.file_order(rows, 2)


def engines_for_pairs():
    def f(s, status="ok", fmt="pdf"):
        return {
            "format": fmt,
            "s": s,
            "cpu_s": s,
            "instructions": s * 1e9,
            "status": status,
            "peak_mib": 1,
            "passes": 1,
        }

    return {
        "doctwill": {"x": f(1.0), "y": f(2.0), "z": f(0.5, fmt="docx"), "w": f(1.0, "error")},
        "tika": {"x": f(2.0), "y": f(1.0), "z": f(0.1, fmt="docx"), "w": f(300.0, "timeout")},
    }


def test_pairs_use_only_files_both_read_and_report_all_files_beside_them():
    rows = {(r["other"], r["format"]): r for r in report.pair_rows(engines_for_pairs(), "doctwill")}
    pdf = rows["tika", "pdf"]
    assert pdf["both_read"] == 2  # w failed for both, so it is not compared
    assert pdf["engine_total_s"] == 3.0 and pdf["other_total_s"] == 3.0
    assert pdf["engine_instructions_e9"] == 3.0
    assert pdf["engine_quicker_share"] == 0.5 and pdf["other_quicker_share"] == 0.5
    assert pdf["other_files_given"] == 3 and pdf["other_total_s_all_given"] == 303.0
    every = rows["tika", "all"]
    assert every["both_read"] == 3 and every["other_total_s_all_given"] == 303.1


def test_a_timeout_counts_as_the_deadline():
    assert report.seconds({"status": "timeout", "ms": 301234}, 300) == 300
    assert report.seconds({"status": "error", "ms": 1500}, 300) == 1.5


class FakeLoad:
    def __init__(self, states):
        self.states = list(states)

    def recent(self, seconds):
        return self.states.pop(0) if len(self.states) > 1 else self.states[0]


def test_the_gate_refuses_a_busy_machine(tmp_path, monkeypatch):
    monkeypatch.setattr(run.time, "sleep", lambda s: None)
    monkeypatch.setattr(run, "top_processes", lambda: [{"cpu_percent": 800.0, "pid": 1, "name": "rustc"}])
    args = argparse.Namespace(busy=1.0, min_free_gib=8, probe=1, settle=0, wait_quiet=False)
    busy = {"foreign": 6.0, "available_gib": 30, "load1": 9, "seconds": 1}
    with pytest.raises(SystemExit) as stop:
        run.check_start(FakeLoad([busy]), args, tmp_path / "events.jsonl")
    assert stop.value.code == 3
    events = [json.loads(s) for s in (tmp_path / "events.jsonl").read_text().splitlines()]
    assert [e["event"] for e in events] == ["probe", "refused"] and events[1]["top"][0]["name"] == "rustc"


def test_the_gate_waits_for_quiet_when_asked(tmp_path, monkeypatch):
    clock = iter(range(0, 10_000, 5))
    monkeypatch.setattr(run.time, "sleep", lambda s: None)
    monkeypatch.setattr(run.time, "monotonic", lambda: next(clock))
    monkeypatch.setattr(run, "top_processes", list)
    args = argparse.Namespace(busy=1.0, min_free_gib=8, probe=1, settle=10, wait_quiet=True)
    busy = {"foreign": 3.0, "available_gib": 30, "load1": 9, "seconds": 1}
    low_memory = {"foreign": 0.1, "available_gib": 2, "load1": 1, "seconds": 1}
    quiet = {"foreign": 0.2, "available_gib": 30, "load1": 1, "seconds": 1}
    run.check_start(
        FakeLoad([busy, busy, low_memory, quiet, quiet, quiet, quiet]), args, tmp_path / "e.jsonl"
    )
    events = [json.loads(s)["event"] for s in (tmp_path / "e.jsonl").read_text().splitlines()]
    assert events == ["probe", "pause", "resume"]


def test_a_sample_takes_the_same_files_of_every_format(tmp_path):
    rows = [
        {"file": f"{c}{i:03d}.{fmt}", "sha256": f"{c}{i:03d}", "format": fmt, "bytes": 10}
        for fmt in ("pdf", "docx")
        for c in "0a"
        for i in range(10)
    ]
    (tmp_path / "manifest.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    args = argparse.Namespace(corpus=tmp_path, split="dev", formats=[], sample=3)
    first = run.corpus_rows(args)
    assert first == run.corpus_rows(args)
    assert len(first) == 6 and {r["format"] for r in first} == {"pdf", "docx"}
    assert all(r["sha256"][0] in run.DEV for r in first)


def test_a_share_takes_the_first_files_of_every_format_in_the_sample_s_order_and_the_folder_call_copies_them(
    tmp_path,
):
    """Docling's folder call over a tenth of each format's files (final run, part 2): at least one file of a format,
    the same ones on every run and in the order of --sample, copied to a folder of their own, and named in the
    timing report."""
    corpus = tmp_path / "corpus"
    (corpus / "files").mkdir(parents=True)
    rows = [
        {"file": f"{i:03d}.{fmt}", "sha256": f"{fmt}{i:03d}", "format": fmt, "bytes": 1}
        for fmt, n in (("pdf", 25), ("docx", 4))
        for i in range(n)
    ]
    for r in rows:
        (corpus / "files" / r["file"]).write_bytes(b"x")
    (corpus / "manifest.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    share = argparse.Namespace(
        corpus=corpus, split="all", formats=[], sample=0, share=0.1, out=tmp_path / "run"
    )
    chosen = run.corpus_rows(share)
    assert collections.Counter(r["format"] for r in chosen) == {"pdf": 3, "docx": 1}
    assert chosen == run.corpus_rows(share)
    first = run.corpus_rows(argparse.Namespace(**{**vars(share), "share": 0, "sample": 3}))
    assert [r for r in first if r["format"] == "pdf"] == [r for r in chosen if r["format"] == "pdf"]
    folder = run.folder_input(share, chosen)
    assert folder.parent == tmp_path / "run" and folder.name.startswith("folder-input-")
    assert sorted(p.name for p in folder.iterdir()) == sorted(r["file"] for r in chosen)
    more = run.folder_input(argparse.Namespace(**{**vars(share), "share": 0, "sample": 4}), rows)
    assert more != folder and sorted(p.name for p in more.iterdir()) == sorted(r["file"] for r in rows)
    assert sorted(p.name for p in run.folder_input(share, chosen).iterdir()) == sorted(
        r["file"] for r in chosen
    )
    whole = argparse.Namespace(**{**vars(share), "share": 0})
    assert run.folder_input(whole, run.corpus_rows(whole)) == corpus / "files"
    out = tmp_path / "speed"
    (out / "folder").mkdir(parents=True)
    (out / "folder" / "docling.json").write_text(
        json.dumps(
            {
                "engine": "docling",
                "files": 4,
                "share": 0.1,
                "files_by_format": {"docx": 1, "pdf": 3},
                "wall_s": 9.0,
                "statuses": {"ok": 4},
                "exit_code": 0,
                "settings": "s",
            }
        )
    )
    (out / "folder" / "tika.json").write_text(
        json.dumps({"engine": "tika", "files": 29, "wall_s": 3.0, "statuses": {"ok": 29}, "exit_code": 0})
    )
    md = report.folder_lines(out)
    assert any("docling's folder call reads a share of 10% of each format's files" in line for line in md)
    assert any("(4 files: DOCX 1, PDF 3)" in line for line in md)
    assert not any("tika's folder call" in line for line in md)


def test_a_process_that_ends_takes_no_time_away_from_the_others():
    before = {(10, 1.0): 5.0, (11, 2.0): 40.0}  # the worker has used 40 s when it ends
    after = {(10, 1.0): 5.5, (12, 3.0): 0.25}  # the next worker has just started
    assert run.cpu_used(before, after) == pytest.approx(0.75)
    assert run.cpu_used(after, after) == 0.0
    assert run.cpu_used({}, after) == pytest.approx(5.75)


def test_the_worker_cannot_reach_a_network():
    import shutil
    import subprocess

    probe = [
        sys.executable,
        "-I",
        "-c",
        "import socket\ntry:\n socket.create_connection(('192.0.2.1', 80), timeout=3)\nexcept OSError as e:\n print('blocked', e.errno)",
    ]
    if sys.platform != "darwin" and not (
        shutil.which("bwrap") or Path.home().joinpath(".local/bin/bwrap").exists()
    ):
        with pytest.raises(SystemExit):
            run.no_network(probe)
        return
    done = subprocess.run(run.no_network(probe), capture_output=True, text=True, timeout=60, check=False)
    assert done.stdout.startswith("blocked"), done.stdout + done.stderr


def test_a_second_source_folder_is_read_from_its_sources_list(tmp_path):
    (tmp_path / "files").mkdir()
    (tmp_path / "files" / "a.dxf").write_bytes(b"0\nSECTION\n")
    (tmp_path / "files" / "b.xlsm").write_bytes(b"PK")
    (tmp_path / "sources.jsonl").write_text(
        '{"file": "a.dxf", "maker": "Somebody", "licence": "CC-BY-4.0"}\n'
        '{"file": "b.xlsm", "format": "xlsm", "sha256": "0abc", "bytes": 2}\n'
    )
    rows = {r["file"]: r for r in run.source_rows(tmp_path)}
    assert rows["a.dxf"]["format"] == "dxf" and rows["a.dxf"]["bytes"] == 10
    assert rows["a.dxf"]["sha256"] == __import__("hashlib").sha256(b"0\nSECTION\n").hexdigest()
    assert rows["a.dxf"]["maker"] == "Somebody"
    assert rows["b.xlsm"]["sha256"] == "0abc"
    (tmp_path / "manifest.jsonl").write_text(
        '{"file": "b.xlsm", "format": "xlsm", "sha256": "0abc", "bytes": 2}\n'
    )
    assert [r["file"] for r in run.source_rows(tmp_path)] == ["b.xlsm"]


def test_every_worker_finds_the_programs_that_its_formats_need(tmp_path, monkeypatch):
    office = tmp_path / "office" / "program" / "soffice"
    office.parent.mkdir(parents=True)
    office.write_text("#!/bin/sh\n")
    exiftool = tmp_path / "envs" / "markitdown" / "exiftool" / "exiftool"
    exiftool.parent.mkdir(parents=True)
    exiftool.write_text("#!/bin/sh\n")
    monkeypatch.setattr(run.shutil, "which", lambda name: str(office) if name == "soffice" else None)
    args = argparse.Namespace(envs=tmp_path / "envs", home=tmp_path / "home")
    for engine in ("tika", "xberg", "docling", "markitdown", "pymupdf4llm"):
        env = run.worker_env(args, engine)
        assert str(office.parent) in env["PATH"].split(":"), engine
        assert env["HOME"] == str((tmp_path / "home").resolve())
    assert run.worker_env(args, "markitdown")["EXIFTOOL_PATH"] == str(exiftool.absolute())
    assert "EXIFTOOL_PATH" not in run.worker_env(args, "docling")


def test_a_text_run_goes_on_only_with_the_same_files_settings_and_environments(tmp_path, monkeypatch):
    rows = [{"file": "a.pdf", "format": "pdf"}, {"file": "b.docx", "format": "docx"}]
    args = argparse.Namespace(
        out=tmp_path, corpus=tmp_path, split="all", envs=tmp_path, timeout=300, docling_device="cuda"
    )
    versions = {"tika": ["jpype1==1.8.1"], "docling": ["docling==2.159.0", "odfdo==3.28.0"]}
    monkeypatch.setattr(run, "freeze", lambda env: versions[env.name])
    args.engines = ["tika"]
    run.text_plan(args, rows)
    args.engines = ["tika", "docling"]
    plan = run.text_plan(args, rows)
    assert plan["engines"] == ["tika", "docling"] and plan["docling_device"] == "cuda"
    versions["docling"] = ["docling==2.159.0"]
    with pytest.raises(SystemExit, match="docling"):
        run.text_plan(args, rows)
    versions["docling"] = ["docling==2.159.0", "odfdo==3.28.0"]
    args.timeout = 600
    with pytest.raises(SystemExit, match="timeout_s"):
        run.text_plan(args, rows)


def test_a_text_run_keeps_every_text_that_a_reader_returned_and_counts_the_rest(tmp_path, monkeypatch):
    (tmp_path / "files").mkdir()
    rows = [
        {"file": f"{c}.{fmt}", "format": fmt, "sha256": c * 64, "bytes": 1}
        for c, fmt in (("0", "pdf"), ("1", "png"), ("2", "docx"))
    ]
    (tmp_path / "manifest.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    replies = {"0.pdf": ("text", "ok"), "1.png": ("<!-- image -->", "empty"), "2.docx": (None, "error")}
    warm = tmp_path / "warm"
    (warm / "files").mkdir(parents=True)
    (warm / "files/w.pdf").write_bytes(b"%PDF")
    (warm / "sources.jsonl").write_text(
        json.dumps({"file": "w.pdf", "format": "pdf", "sha256": "f" * 64}) + "\n"
    )
    asked = []

    class Reader:
        def __init__(self, args, engine, log):
            pass

        def ask(self, path, seconds):  # a warm-up file: read, and its answer not kept
            asked.append(Path(path).name)
            return {"status": "ok"}

        def ask_saving(self, path, seconds, save):
            asked.append(Path(path).name)
            text, status = replies[Path(path).name]
            if text is not None:
                save.parent.mkdir(parents=True, exist_ok=True)
                save.write_text(text)
            return {"status": status, "ms": 1.0, "chars": len(text or ""), "sha": "x"}

        def stop(self):
            pass

    monkeypatch.setattr(run, "Worker", Reader)
    monkeypatch.setattr(run, "freeze", lambda env: [])
    args = argparse.Namespace(
        out=tmp_path / "out",
        corpus=tmp_path,
        split="all",
        formats=[],
        sample=0,
        envs=tmp_path,
        timeout=300,
        startup_timeout=600,
        docling_device="cuda",
        engines=["tika"],
        warmup_corpus=warm,
        warm_seconds=0,
    )
    run.cmd_text(args, None)
    assert asked[0] == "w.pdf" and sorted(asked[1:]) == ["0.pdf", "1.png", "2.docx"]  # warmed before any file
    texts = tmp_path / "out" / "text" / "tika"
    assert sorted(p.name for p in texts.iterdir()) == ["0.pdf.txt", "1.png.txt"]
    with (tmp_path / "out" / "text" / "tika.csv").open() as fp:
        assert [r["status"] for r in __import__("csv").DictReader(fp)] == ["ok", "empty", "error"]
    # what a page takes: one row per reader and file, and the record of what the run was given
    record = json.loads((tmp_path / "out" / "text" / "identity.json").read_text())
    assert (record["scorer"], record["split"], record["rows"]) == ("speed/run.py text", "all", "files.csv")
    assert record["files"]["count"] == 3 and record["corpus"]
    with (tmp_path / "out" / "text" / "files.csv").open() as fp:
        assert [(r["engine"], r["status"]) for r in __import__("csv").DictReader(fp)] == [
            ("tika", "ok"),
            ("tika", "empty"),
            ("tika", "error"),
        ]


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("[Image 640 × 480]", False),  # DocTwill's picture
        ("<!-- image -->\n\n<!-- image -->", False),  # Docling's
        ("![](figure-1.png)", False),  # an image link
        ("ImageSize: 1100x600\n", False),  # MarkItDown's, from exiftool
        ("ImageSize: 1100x600\nCreateDate: 2019:01:01 10:00:00\n", False),  # a picture's metadata alone
        (
            "<!-- Start of picture text -->\nTotal 42<br><!-- End of picture text -->",
            True,
        ),  # text in a picture
        ("Title: Annual report\nRevenue grew by 4%.", True),
        ("[Image 640 × 480]\n\nFigure 1. The plant.", True),
        ("", False),
    ],
)
def test_one_rule_for_text_removes_every_readers_placeholder_for_a_picture(text, expected):
    assert load("worker").has_text(text) is expected


def test_a_crash_counts_as_the_deadline_and_a_killed_call_has_no_peak(tmp_path):
    assert report.seconds({"status": "crash", "ms": 12.0}, 300) == 300
    (tmp_path / "files" / "tika").mkdir(parents=True)
    (tmp_path / "files" / "tika" / "pass1.jsonl").write_text(
        json.dumps(
            {"file": "a.pdf", "format": "pdf", "bytes": 1, "status": "crash", "ms": 12.0, "attempt": 1}
        )
        + "\n"
        + json.dumps(
            {"file": "b.pdf", "format": "pdf", "bytes": 1, "status": "ok", "ms": 9.0, "attempt": 1}
            | {"peak_mib": 120.0, "before_mib": 100.0}
        )
        + "\n"
    )
    files = report.load_run(tmp_path, 300)[0]["tika"]
    assert files["a.pdf"]["peak_mib"] is None and files["a.pdf"]["s"] == 300
    assert files["b.pdf"]["rise_mib"] == 20.0


def test_a_run_records_each_build_and_goes_on_only_with_the_same_one(tmp_path, monkeypatch):
    import hashlib

    wheel = tmp_path / "wheels" / "doctwill-0.2.0-cp312-abi3-linux_aarch64.whl"
    wheel.parent.mkdir()
    wheel.write_bytes(b"one")
    (tmp_path / "wheels" / "doctwill.json").write_text(json.dumps({"commit": "abc", "modified": False}))
    monkeypatch.setattr(run, "freeze", lambda env: [f"doctwill @ file://{wheel}"])
    args = argparse.Namespace(
        out=tmp_path / "out",
        corpus=tmp_path,
        split="all",
        envs=tmp_path / "envs",
        timeout=300,
        docling_device="cuda",
        engines=["doctwill"],
    )
    rows = [{"file": "a.pdf", "format": "pdf"}]
    plan = run.text_plan(args, rows)
    assert plan["builds"]["doctwill"] == {
        "wheels": {wheel.name: hashlib.sha256(b"one").hexdigest()},
        "commit": "abc",
        "modified": False,
    }
    wheel.write_bytes(b"two")  # built again under the same name
    with pytest.raises(SystemExit, match="build"):
        run.text_plan(args, rows)


def test_a_pass_that_was_stopped_and_continued_keeps_its_time_for_the_number_of_passes():
    # 20 files of 250 s: stopped at file 19 and continued, the pass counted only the last 500 s of wall time
    assert run.takes_an_hour({"wall_s": 500.0, "pauses_s": 0.0, "sum_ms": 5_000_000.0})
    assert not run.takes_an_hour({"wall_s": 500.0, "pauses_s": 0.0, "sum_ms": 400_000.0})
    assert run.takes_an_hour({})  # nothing known: one pass, as before


@pytest.mark.skipif(not sys.platform.startswith("linux"), reason="the process tree is read from /proc")
def test_the_processes_that_a_call_starts_are_measured_from_outside_the_worker_and_nothing_samples_inside_it(
    tmp_path,
):
    import subprocess

    worker = load("worker")
    assert not hasattr(worker, "Children")  # no sampler thread in the timed process
    meter = worker.Footprint()
    cpu0 = meter.counters()[0]
    child = "x = b'a' * (300 * 2**20)\nimport time\nt = time.process_time()\nwhile time.process_time() - t < 0.3: pass\n"
    subprocess.run([sys.executable, "-c", child + "time.sleep(0.3)"], check=True)
    assert meter.counters()[0] - cpu0 >= 0.25  # the processor time of a child that ended is counted
    fake = (
        "import json, subprocess, sys\n"
        "for line in sys.stdin:\n"
        f"    subprocess.run([sys.executable, '-c', {child + 'time.sleep(0.3)'!r}], check=True)\n"
        "    print(json.dumps({'ms': 1.0, 'status': 'ok', 'own_peak_mib': 10.0}), flush=True)\n"
    )
    w = object.__new__(run.Worker)
    w.proc = subprocess.Popen(
        [sys.executable, "-c", fake], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
    )
    w.memory_mib = 1e9
    try:
        answer = w.ask(tmp_path / "a.pdf", 30)
    finally:
        w.proc.stdin.close()
        w.proc.wait()
    assert answer["children_peak_mib"] >= 250, answer
    assert answer["peak_mib"] == round(10.0 + answer["children_peak_mib"], 1) and "own_peak_mib" not in answer


@pytest.mark.skipif(not sys.platform.startswith("linux"), reason="bubblewrap cuts the network on Linux")
@pytest.mark.parametrize("parent", ["bubblewrap", "shell"])
def test_with_the_network_cut_the_worker_is_none_of_the_processes_that_its_call_starts(tmp_path, parent):
    import subprocess

    # As in a real run: the network cut by bubblewrap, which stays above the worker as its parent. A shell above the
    # worker makes the same two processes; it stands in for bubblewrap where that is missing (a rented machine
    # without it), so the case runs on every machine.
    def above(command):
        if parent == "bubblewrap":
            try:
                return run.no_network(command)
            except SystemExit:
                pass
        return ["/bin/sh", "-c", '"$@"; exit $?', "sh", *command]

    child = "y = b'b' * (250 * 2**20)\nimport time\ntime.sleep(0.6)\n"

    def worker(starts):
        fake = (
            "import json, os, subprocess, sys, time\n"
            "x = b'a' * (200 * 2**20)\n"  # the worker holds 200 MiB itself
            "print(json.dumps({'event': 'ready', 'pid': os.getpid()}), flush=True)\n"
            "for line in sys.stdin:\n"
            + (
                f"    subprocess.run([sys.executable, '-c', {child!r}], check=True)\n"
                if starts
                else "    time.sleep(0.6)\n"
            )
            + "    print(json.dumps({'ms': 1.0, 'status': 'ok', 'own_peak_mib': 210.0}), flush=True)\n"
        )
        w = object.__new__(run.Worker)
        w.proc = subprocess.Popen(
            above([sys.executable, "-c", fake]),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            start_new_session=True,
        )
        w.memory_mib = 1e9
        w.ready = w.receive(30)
        w.keep_pids()
        return w

    for starts, low, high in ((False, 0.0, 0.0), (True, 250.0, 300.0)):
        w = worker(starts)
        try:
            # bubblewrap (or the shell in its place), then the worker
            assert w.ready["started_pid"] == w.proc.pid != w.ready["worker_pid"]
            assert "pid" not in w.ready
            answer = w.ask(tmp_path / "a.pdf", 30)
        finally:
            w.proc.stdin.close()
            w.proc.wait()
        # a worker that starts nothing has started nothing; one that starts 250 MiB has those and no more
        assert low <= answer["children_peak_mib"] <= high, answer
        assert answer["peak_mib"] == round(210.0 + answer["children_peak_mib"], 1)


def test_a_linux_run_without_the_rule_of_its_memory_has_no_peak_and_says_why(tmp_path):
    spec = importlib.util.spec_from_file_location("speed_report", Path(run.__file__).with_name("report.py"))
    report = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(report)
    record = {
        "file": "a.pdf",
        "format": "pdf",
        "bytes": 1,
        "status": "ok",
        "ms": 5.0,
        "peak_mib": 420.5,
        "before_mib": 400.0,
    }
    for name, plan, void in (
        ("linux", {"machine": {"os": "Linux-6.17.0"}}, True),
        ("counted once", {"machine": {"os": "Linux-6.17.0"}, "memory": "the first repair"}, True),
        (
            "vfork counted",
            {"machine": {"os": "Linux-6.17.0"}, "memory": "the second repair", "memory_version": 2},
            True,
        ),
        (
            "repaired",
            {
                "machine": {"os": "Linux-6.17.0"},
                "memory": run.MEMORY_RULE,
                "memory_version": run.MEMORY_VERSION,
            },
            False,
        ),
        ("mac", {"machine": {"os": "macOS-26.5-arm64"}}, False),
    ):
        out = tmp_path / name
        (out / "files/doctwill").mkdir(parents=True)
        (out / "plan.json").write_text(json.dumps({"timeout_s": 300, **plan}))
        (out / "files/doctwill/pass1.jsonl").write_text(json.dumps(record) + "\n")
        got = report.load_run(out, 300)[0]["doctwill"]["a.pdf"]
        assert (got["peak_mib"], got["rise_mib"]) == ((None, None) if void else (420.5, 20.5)), name
        assert got["s"] == 0.005
        assert bool(report.memory_void(plan)) is void


def test_the_warm_up_files_come_from_outside_the_timed_corpus(tmp_path):
    import zipfile

    corpus = tmp_path / "corpus"
    (corpus / "files").mkdir(parents=True)
    rows = [
        {"file": f"0{i}.{fmt}", "sha256": f"0{i}", "format": fmt, "bytes": 50_000}
        for i, fmt in enumerate(("pdf", "docx", "xlsx", "pptx"))
    ]
    (corpus / "manifest.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    args = argparse.Namespace(
        corpus=corpus, warmup_corpus=corpus, warm_seconds=0, split="all", formats=[], sample=0
    )
    with pytest.raises(SystemExit, match="outside"):
        run.warmups(args, run.corpus_rows(args))
    warm = tmp_path / "warm"
    run.make_warmups(warm)
    args.warmup_corpus = warm
    chosen = run.warmups(args, run.corpus_rows(args))
    assert [r["format"] for r in chosen] == list(run.WARMUP_FORMATS)
    for r in chosen:
        path = warm / "files" / r["file"]
        if r["format"] == "pdf":
            assert path.read_bytes().startswith(b"%PDF-") and b"%%EOF" in path.read_bytes()
        else:
            with zipfile.ZipFile(path) as z:
                assert z.testzip() is None and "[Content_Types].xml" in z.namelist()


def test_every_reader_names_its_threads_and_doctwills_follow_its_source():
    import re

    worker = load("worker")
    assert all("threads" in s for s in worker.SETTINGS.values()), [
        e for e, s in worker.SETTINGS.items() if "threads" not in s
    ]
    source = (Path(__file__).resolve().parents[2] / "crates/parsers/src/pdf_ahead.rs").read_text()
    threads = int(re.search(r"const THREADS: usize = (\d+);", source)[1])
    pages = int(re.search(r"const MIN_PAGES: usize = (\d+);", source)[1])
    for engine in ("doctwill", "doctwill-ingest"):
        said = worker.SETTINGS[engine]["threads"]
        assert f"{pages} or more pages" in said and f"up to {threads} threads" in said, said


def test_a_text_run_reads_the_formats_given_first_and_a_shard_takes_every_nth_file():
    formats = ["pdf", "xlsx", "png", "docx", "xlsx", "pdf", "ods"]
    rows = [{"file": f"{i:02d}.{fmt}", "format": fmt} for i, fmt in enumerate(formats)]
    args = argparse.Namespace(
        first=["xlsx", "docx", "ods", "pdf"], shard=None, again=None, engines=["docling"]
    )
    ordered = ["01.xlsx", "04.xlsx", "03.docx", "06.ods", "00.pdf", "05.pdf", "02.png"]
    assert [r["file"] for r in run.text_rows(args, rows)] == ordered
    args.shard = run.shard("2/3")
    assert [r["file"] for r in run.text_rows(args, rows)] == ["04.xlsx", "00.pdf"]
    with pytest.raises(argparse.ArgumentTypeError):
        run.shard("4/3")


def test_a_text_run_again_reads_the_files_that_ended_in_a_time_out_or_a_lack_of_memory(tmp_path):
    shared = tmp_path / "shared"
    (shared / "text").mkdir(parents=True)
    statuses = [
        ("a.pdf", "ok", ""),
        ("b.pdf", "timeout", ""),
        ("c.pdf", "memory", ""),
        ("d.pdf", "crash", ""),
        ("e.pdf", "error", "OutOfMemoryError: CUDA out of memory. Tried to allocate 2.00 GiB"),
        ("f.dwg", "error", "ValueError: Docling status ConversionStatus.SKIPPED"),
    ]
    (shared / "text" / "docling.csv").write_text(
        "file,format,status,ms,chars,sha256,error\n"
        + "".join(f"{f},pdf,{s},1,0,,{e}\n" for f, s, e in statuses)
    )
    rows = [{"file": f, "format": f.rsplit(".", 1)[1]} for f, _, _ in statuses]
    args = argparse.Namespace(first=None, shard=None, again=[shared], engines=["docling"])
    assert [r["file"] for r in run.text_rows(args, rows)] == ["b.pdf", "c.pdf", "d.pdf", "e.pdf"]


def test_docling_s_lost_pages_are_recorded_and_such_a_file_is_read_again_alone(tmp_path):
    from types import SimpleNamespace as NS

    worker = load("worker")
    whole = NS(status=NS(name="SUCCESS"), errors=[])
    part = NS(
        status=NS(name="PARTIAL_SUCCESS"),
        errors=[NS(page_no=3), NS(page_no=3), NS(page_no=None), NS(page_no=7)],
    )
    assert worker.docling_lost(whole) == {}
    assert worker.docling_lost(part) == {"engine_status": "partial_success", "lost_pages": 2}
    shared = tmp_path / "shared"
    (shared / "text").mkdir(parents=True)
    (shared / "text" / "docling.csv").write_text(
        ",".join(run.TEXT_FIELDS)
        + "\n"
        + "a.pdf,pdf,ok,1,9,x,,,\n"
        + "b.pdf,pdf,ok,1,9,y,,partial_success,2\n"
    )
    rows = [{"file": f, "format": "pdf"} for f in ("a.pdf", "b.pdf")]
    args = argparse.Namespace(first=None, shard=None, again=[shared], engines=["docling"])
    assert [r["file"] for r in run.text_rows(args, rows)] == ["b.pdf"]


def test_a_short_call_is_judged_by_the_sample_that_covers_its_end(tmp_path):
    import collections
    import threading

    meter = run.Load.__new__(run.Load)  # its samples only, without the sampling thread
    meter.interval, meter.lock = 1.0, threading.Lock()
    meter.samples = collections.deque([{"t": 10.0, "foreign": 0.1}])
    journal = tmp_path / "pass1.jsonl"
    judged = run.Judged(meter, journal, busy=1.0)
    judged.add({"file": "a.pdf"}, 10.2, 10.25)  # a call of 50 ms; the sample that covers it ends at 11.0
    assert not journal.exists()
    meter.samples.append({"t": 11.0, "foreign": 6.0})  # another process was busy during that second
    judged.add({"file": "b.pdf"}, 11.1, 11.12)
    written = [json.loads(s) for s in journal.read_text().splitlines()]
    assert [(r["file"], r["foreign_mean"], r["disturbed"]) for r in written] == [("a.pdf", 6.0, True)]
    judged.write(wait=0.01)  # no later sample comes: the last call is written without a judgement
    written = [json.loads(s) for s in journal.read_text().splitlines()]
    assert [(r["file"], r["foreign_mean"], r["disturbed"]) for r in written][1] == ("b.pdf", None, False)
    # a longer call takes every sample from its start to the first that ends after it, and no later one
    meter.samples.extend(
        {"t": t, "foreign": f} for t, f in [(12.0, 2.0), (13.0, 0.0), (14.0, 1.0), (15.0, 9.0)]
    )
    assert meter.covering(11.5, 13.2) == (1.0, 2.0)


def test_the_report_gives_the_spread_between_passes_counts_every_file_and_refuses_an_incomplete_pass(
    tmp_path,
):
    folder = tmp_path / "files" / "tika"
    folder.mkdir(parents=True)
    for k, (a_ms, b_status) in enumerate([(1000, "ok"), (3000, "timeout")], 1):
        (folder / f"pass{k}.jsonl").write_text(
            json.dumps(rec("a.pdf", 1, a_ms))
            + "\n"
            + json.dumps(rec("b.pdf", 1, 500, status=b_status))
            + "\n"
        )
        (folder / f"pass{k}.json").write_text(
            json.dumps({"complete": True, "wall_s": 10.0, "sum_ms": 4000.0})
        )
    engines, summaries = report.load_run(tmp_path, 300)
    row = report.engine_rows(engines, summaries, {})[0]
    assert row["unstable"] == 1 and row["read"] == 1
    assert sum(row[c] for c in ("read", "empty", "error", "timeout", "crash", "unstable")) == row["files"]
    assert row["pass_totals_s"] == "1.0 / 3.0" and row["pass_spread_pct"] == 100.0  # over a.pdf, read in each
    assert report.incomplete(tmp_path, {"engines": ["tika"], "passes": 2}) == []
    # a reader of the plan that has no pass at all, and a pass that the plan names but that was never run
    plan = {"engines": ["tika", "xberg"], "passes": 3}
    assert report.incomplete(tmp_path, plan) == [
        "tika: 2 of 3 passes complete",
        "xberg: 0 of 3 passes complete",
    ]
    with pytest.raises(SystemExit, match="give --passes"):
        report.incomplete(tmp_path, {"engines": ["tika"]})
    assert report.incomplete(tmp_path, {"engines": ["tika"]}, passes=2) == []
    (folder / "pass2.json").write_text(json.dumps({"complete": False, "wall_s": 10.0}))
    engines, summaries = report.load_run(tmp_path, 300)
    row = report.engine_rows(engines, summaries, {})[0]
    assert row["passes_complete"] == 1
    assert report.incomplete(tmp_path, {"engines": ["tika"], "passes": 2}) == ["tika: 1 of 2 passes complete"]
    # the record and the rows per file, from which the page makes its own rows over its split
    (tmp_path / "corpus").mkdir()
    (tmp_path / "corpus/manifest.jsonl").write_text("{}\n")
    plan = {"split": "dev", "corpus": str(tmp_path / "corpus"), "builds": {"doctwill": {"commit": "c"}}}
    (tmp_path / "report").mkdir()
    made = report.record(tmp_path, plan, engines, [{"engine": "tika", "version": "3.3.1"}])
    assert made["files"]["count"] == 2 and made["split"] == "dev" and made["versions"] == {"tika": "3.3.1"}
    assert made["doctwill"] == {"commit": "c", "native": "", "modified": None}  # not stated: the page refuses
    assert [(r["engine"], r["file"], r["status"]) for r in report.file_rows(engines)] == [
        ("tika", "a.pdf", "ok"),
        ("tika", "b.pdf", "unstable"),
    ]


def test_a_pass_stopped_after_its_last_file_is_complete_when_it_goes_on(tmp_path):
    rows = [{"file": f, "format": "pdf"} for f in ("a.pdf", "b.pdf")]
    folder = tmp_path / "files" / "tika"
    folder.mkdir(parents=True)
    (folder / "pass1.jsonl").write_text("".join(json.dumps(rec(r["file"], 1, 100)) + "\n" for r in rows))
    (folder / "pass1.json").write_text(
        json.dumps({"engine": "tika", "pass": 1, "files": 2})
    )  # no end written
    args = argparse.Namespace(out=tmp_path, retries=2, busy=1.0)
    summary = run.run_pass(args, {}, "tika", 1, rows, None)
    assert summary["complete"] is True and summary["sum_ms"] == 200.0
    assert json.loads((folder / "pass1.json").read_text())["complete"] is True


def test_a_timing_plan_goes_on_only_on_its_machine_and_names_doctwills_native_module(tmp_path, monkeypatch):
    import types

    native = tmp_path / "envs/doctwill/lib/python3.12/site-packages/doctwill/_native.abi3.so"
    native.parent.mkdir(parents=True)
    native.write_bytes(b"build one")
    machine = {"model": "m1", "cpu": "c1", "cores": 8, "logical_cores": 16, "memory_gib": 64, "os": "Linux 6"}
    monkeypatch.setattr(run, "warmups", lambda args, rows: [])
    monkeypatch.setattr(run, "freeze", lambda path: [])
    monkeypatch.setattr(run, "machine", lambda: dict(machine))
    args = types.SimpleNamespace(
        warmup_corpus=tmp_path / "w",
        out=tmp_path / "run",
        corpus=tmp_path,
        split="dev",
        formats=None,
        sample=None,
        passes=1,
        timeout=300,
        busy=0,
        envs=tmp_path / "envs",
    )
    args.out.mkdir()
    rows = [{"file": "0a.pdf"}]
    plan = run.make_plan(args, rows, ["doctwill"])
    assert plan["builds"]["doctwill"]["native_sha256"] == hashlib.sha256(b"build one").hexdigest()
    machine["power"] = ["on battery"]  # what one machine may change between two calls
    run.make_plan(args, rows, ["doctwill"])
    for key, value in (("cpu", "c2"), ("memory_gib", 32)):
        machine[key] = value
        with pytest.raises(SystemExit, match=f"begun on another machine \\({key}\\)"):
            run.make_plan(args, rows, ["doctwill"])
        machine.update(cpu="c1", memory_gib=64)
    native.write_bytes(b"build two")
    with pytest.raises(SystemExit, match="The build of doctwill changed"):
        run.make_plan(args, rows, ["doctwill"])
    built = {"commit": "c1", "native_sha256": "n1", "modified": False}
    record = report.record(
        tmp_path, {"corpus": str(tmp_path), "split": "dev", "builds": {"doctwill": built}}, {}, []
    )
    assert record["doctwill"] == {"commit": "c1", "native": "n1", "modified": False}


def test_a_child_counts_its_private_pages_and_not_those_that_it_shares_with_the_worker_that_started_it(
    tmp_path,
):
    """Between fork and exec a new child shares every page of the worker: by resident size it would count the worker
    again. Here a worker of 200 MiB starts a child that never runs a program of its own."""
    import signal
    import subprocess

    script = tmp_path / "worker.py"
    script.write_text(
        "import os, time\n"
        "block = bytearray(200 * 2**20)\n"
        "for i in range(0, len(block), 4096):\n"
        "    block[i] = 1\n"
        "child = os.fork()\n"
        "if child == 0:\n"
        "    time.sleep(60)\n"
        "    os._exit(0)\n"
        "print(child, flush=True)\n"
        "time.sleep(60)\n"
    )
    proc = subprocess.Popen([sys.executable, "-I", str(script)], stdout=subprocess.PIPE, text=True)
    child = int(proc.stdout.readline())
    try:
        worker = run.Worker.__new__(run.Worker)
        worker.proc, worker.worker_pid = proc, proc.pid
        assert worker.tree_mib(root=False) > 150  # resident: the worker's pages again
        assert worker.children_mib() < 20
        assert worker.rss_mib() > 350  # the limit still counts every resident page of the tree
    finally:
        os.kill(child, signal.SIGKILL)
        proc.kill()
        proc.wait()


def _proc(root, pid, statm, exe, rss_mib, private_mib, kids=()):
    """A process of a made-up /proc: its statm, program, resident size, private pages and children."""
    folder = root / str(pid)
    (folder / "task" / str(pid)).mkdir(parents=True)
    (folder / "statm").write_text(statm)
    (folder / "exe").symlink_to(exe)
    (folder / "status").write_text(f"Name:\tx\nVmRSS:\t{rss_mib * 1024} kB\n")
    (folder / "smaps_rollup").write_text(
        f"Rss: {rss_mib * 1024} kB\nPrivate_Clean: 0 kB\nPrivate_Dirty: {private_mib * 1024} kB\n"
    )
    (folder / "task" / str(pid) / "children").write_text(" ".join(map(str, kids)))


def test_a_child_that_shares_the_map_of_the_process_that_started_it_counts_nothing(tmp_path, monkeypatch):
    """Decided on 17 December 2026: a child started by vfork shares the worker's map until it runs its own program,
    so its smaps_rollup is the worker's; where its statm equals the starter's it counts nothing, in the peak and in
    the limit. Here a worker of 400 MiB has a child in that window (100 -> 200), and a program of its own (300) whose
    own vfork child (400) shares its map."""
    from types import SimpleNamespace

    monkeypatch.setattr(run, "PROC", tmp_path)
    python, true = "/usr/bin/python3", "/usr/bin/true"
    _proc(tmp_path, 100, "120000 102400 1000 1 0 101000 0\n", python, 400, 400, kids=(200, 300))
    _proc(tmp_path, 200, "120000 102400 1000 1 0 101000 0\n", python, 400, 400)
    _proc(tmp_path, 300, "600 512 400 1 0 100 0\n", true, 2, 1, kids=(400,))
    _proc(tmp_path, 400, "600 512 400 1 0 100 0\n", true, 2, 1)
    worker = run.Worker.__new__(run.Worker)
    worker.proc, worker.worker_pid = SimpleNamespace(pid=100), 100
    assert worker.children_mib() == 2  # the program of its own; neither child that shares a map
    assert worker.tree_mib() == 402  # the limit: the worker, and the program of its own
    (tmp_path / "200" / "statm").write_text("121000 102500 1000 1 0 101100 0\n")  # its map grew apart: a fork
    assert worker.children_mib() == 402  # its private pages count, as before
    assert worker.tree_mib() == 802


def test_two_thousand_calls_of_a_worker_that_starts_a_program_by_vfork_count_no_page_of_the_worker_twice(
    tmp_path,
):
    """The reviewer's bar (17 December 2026): a worker of 400 MiB starts /bin/true by subprocess.run (vfork on Linux)
    over 15 ms of each call, so the sampler finds a child in each call and sometimes one that has not yet run its own
    program; in 2,000 calls no peak of the processes that a call starts reaches half the worker."""
    import subprocess

    script = tmp_path / "worker.py"
    script.write_text(
        "import json, os, subprocess, sys, time\n"
        "block = bytearray(400 * 2**20)\n"
        "for i in range(0, len(block), 4096):\n"
        "    block[i] = 1\n"
        "print(json.dumps({'event': 'ready', 'pid': os.getpid()}), flush=True)\n"
        "for line in sys.stdin:\n"
        "    end = time.monotonic() + 0.015\n"
        "    while time.monotonic() < end:\n"
        "        subprocess.run(['/bin/true'], check=True)\n"
        "    print(json.dumps({'ms': 15.0, 'status': 'ok', 'own_peak_mib': 410.0}), flush=True)\n"
    )
    worker = run.Worker.__new__(run.Worker)
    worker.proc = subprocess.Popen(
        [sys.executable, "-I", str(script)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
        start_new_session=True,
    )
    try:
        worker.memory_mib = 10**9
        worker.ready = worker.receive(60)
        worker.keep_pids()
        peaks = [worker.ask("/x", 30)["children_peak_mib"] for _ in range(2000)]
    finally:
        worker.proc.stdin.close()
        worker.proc.wait(timeout=60)
    assert (
        len(peaks) == 2000 and sum(peak > 0 for peak in peaks) > 200
    )  # the sampler found children (716 on an NVIDIA DGX Spark)
    assert [peak for peak in peaks if peak >= 200] == []


def test_a_text_run_of_docTwill_names_the_sha256_of_its_native_module(tmp_path, monkeypatch):
    """A page takes a scorer's folder only with the native module of DocTwill's build (identity.py): the development
    trial of the final scripts found run.py text recording it empty, so the page refused the fresh files' texts."""
    (tmp_path / "corpus").mkdir()
    (tmp_path / "corpus/manifest.jsonl").write_text('{"file": "a.pdf", "format": "pdf"}\n')
    (tmp_path / "out/text").mkdir(parents=True)
    (tmp_path / "out/text/doctwill.csv").write_text("file,status\na.pdf,ok\n")
    built = {"doctwill": {"commit": "c1", "native_sha256": "n1", "modified": False}}
    monkeypatch.setattr(run, "builds", lambda args, engines: built)
    args = argparse.Namespace(
        out=tmp_path / "out", corpus=tmp_path / "corpus", split="all", engines=["doctwill"]
    )
    run.text_record(args, [{"file": "a.pdf", "format": "pdf"}])
    made = json.loads((tmp_path / "out/text/identity.json").read_text())
    assert made["doctwill"] == {"commit": "c1", "native": "n1", "modified": False}


def _folder_args(tmp_path, engines):
    corpus = tmp_path / "corpus"
    (corpus / "files").mkdir(parents=True, exist_ok=True)
    rows = [{"file": f"{i}.pdf", "sha256": f"{i}", "format": "pdf", "bytes": 1} for i in range(3)]
    for r in rows:
        (corpus / "files" / r["file"]).write_bytes(b"x")
    (corpus / "manifest.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    out = tmp_path / "speed"
    out.mkdir(exist_ok=True)
    return argparse.Namespace(
        corpus=corpus,
        split="all",
        formats=[],
        sample=0,
        share=0,
        out=out,
        engines=engines,
        docling_device="cpu",
        envs=tmp_path / "envs",
        home=tmp_path / "home",
        workers=4,
        offline=False,
    ), rows


class _Load:
    def attach(self, pid, path):
        pass

    def detach(self):
        pass


def _fake_folder_worker(monkeypatch, rows, code):
    """A reader's folder call that answers for every file and ends with `code`."""

    class Proc:
        pid = 1

        def __init__(self, *a, **k):
            lines = (
                [{"event": "ready"}]
                + [{"file": r["file"], "status": "ok"} for r in rows]
                + [{"event": "done"}]
            )
            self.stdout = [json.dumps(x) + "\n" for x in (lines if code == 0 else lines[:1])]

        def wait(self):
            return code

    monkeypatch.setattr(run.subprocess, "Popen", Proc)
    monkeypatch.setattr(run, "check_start", lambda load, args, events: {})
    monkeypatch.setattr(run, "prewarm_cache", lambda paths: (0, 0))
    monkeypatch.setattr(run, "worker_env", lambda args, engine: {})


def test_a_folder_call_that_fails_fails_the_command_and_is_run_again_by_the_next_one(tmp_path, monkeypatch):
    """timing1 was marked ok although DocTwill's folder call ended with exit code 1 (final run, 18 December 2026): a
    step with a failed reader must fail, and its failed result must not stand as a time."""
    args, rows = _folder_args(tmp_path, ["doctwill"])
    _fake_folder_worker(monkeypatch, rows, 1)
    with pytest.raises(SystemExit) as stop:
        run.cmd_folder(args, _Load())
    assert stop.value.code == 4
    failed = json.loads((args.out / "folder/doctwill.json").read_text())
    assert failed["exit_code"] == 1 and run.folder_failure(failed) == "exit code 1"
    _fake_folder_worker(monkeypatch, rows, 0)
    run.cmd_folder(args, _Load())  # run again, and this time it ends well: no exit
    again = json.loads((args.out / "folder/doctwill.json").read_text())
    assert again["exit_code"] == 0 and again["statuses"] == {"ok": 3}
    assert json.loads((args.out / "folder/doctwill.json.failed-1").read_text())["exit_code"] == 1
    assert [
        r["engine"] for r in map(json.loads, map(Path.read_text, (args.out / "folder").glob("*.json")))
    ] == ["doctwill"]  # report.py reads *.json: only the call made again
    assert run.folder_failure({"exit_code": 0, "statuses": {}}) == "no answer for any file"


def _timed(folder, engine, passes=1, complete=True):
    (folder / "files" / engine).mkdir(parents=True)
    for k in range(1, passes + 1):
        (folder / "files" / engine / f"pass{k}.jsonl").write_text(json.dumps(rec("0.pdf", 1, 5.0)) + "\n")
        (folder / "files" / engine / f"pass{k}.json").write_text(
            json.dumps({"engine": engine, "pass": k, "complete": complete, "wall_s": 10, "sum_ms": 5})
        )


def test_adopt_takes_the_other_readers_times_of_an_older_run_on_the_same_machine_files_and_builds(
    tmp_path, monkeypatch
):
    """The final run of a new version times DocTwill again and keeps the other readers' times of the run before, with
    the same machine, files, seed, deadline and warm-up files; each adopted reader's environment and build unchanged."""
    machine = {"model": "m1", "cpu": "c1", "cores": 8, "logical_cores": 16, "memory_gib": 64, "os": "Linux 6"}
    envs = {"tika": ["tika-app 3.3.1"], "xberg": ["xberg==1.5.5"], "doctwill": ["doctwill @ file:///w1.whl"]}
    monkeypatch.setattr(run, "machine", lambda: dict(machine))
    monkeypatch.setattr(run, "freeze", lambda env: list(envs[env.name]))
    monkeypatch.setattr(run, "builds", lambda args, engines: {})
    old = tmp_path / "old"
    (old / "warmup" / "files").mkdir(parents=True)
    (old / "warmup" / "files" / "warmup.pdf").write_bytes(b"warm")
    (old / "warmup" / "sources.jsonl").write_text("{}\n")
    plan = {
        "created": "2026-12-18T07:58:56+0800",
        "files_sha256": "f",
        "seed": run.SEED,
        "timeout_s": 300,
        "warmup_sha256": {"warmup.pdf": "w"},
        "warmup_corpus": str(old / "warmup"),
        "passes": 3,
        "engines": ["doctwill", "tika", "xberg"],
        "machine": dict(machine),
        "environments": dict(envs),
        "builds": {"doctwill": {"commit": "eb55c9d0"}},
    }
    (old / "plan.json").write_text(json.dumps(plan))
    for e in ("doctwill", "tika", "xberg"):
        _timed(old, e, passes=3)
    (old / "folder").mkdir()
    (old / "folder" / "tika.json").write_text(
        json.dumps({"engine": "tika", "exit_code": 0, "statuses": {"ok": 1}})
    )
    (old / "folder" / "doctwill.json").write_text(
        json.dumps({"engine": "doctwill", "exit_code": 1, "statuses": {}})
    )
    (old / "events.jsonl").write_text("{}\n")
    args = argparse.Namespace(
        source=old, out=tmp_path / "new", engines=["xberg", "tika"], envs=tmp_path / "envs"
    )
    run.cmd_adopt(args)
    new = json.loads((tmp_path / "new/plan.json").read_text())
    assert new["engines"] == ["tika", "xberg"] and set(new["environments"]) == {"tika", "xberg"}
    assert (
        new["builds"] == {}
        and new["files_sha256"] == "f"
        and new["warmup_corpus"] == str(tmp_path / "new/warmup")
    )
    assert new["adopted"]["from"] == str(old) and new["adopted"]["engines"] == ["tika", "xberg"]
    assert new["adopted"]["folder_calls"] == ["tika"]
    assert (tmp_path / "new/warmup/files/warmup.pdf").read_bytes() == b"warm"
    assert sorted(p.name for p in (tmp_path / "new/files").iterdir()) == ["tika", "xberg"]
    assert sorted(p.name for p in (tmp_path / "new/folder").iterdir()) == ["tika.json"]
    assert json.loads((tmp_path / "new/adopted/plan.json").read_text()) == plan
    assert report.adopted_lines(new)[1].startswith("The times of tika, xberg come from")
    with pytest.raises(SystemExit, match="holds a timing run already"):
        run.cmd_adopt(args)
    envs["tika"] = ["tika-app 3.4.0"]
    with pytest.raises(SystemExit, match="The environment of tika is not the one"):
        run.cmd_adopt(argparse.Namespace(**{**vars(args), "out": tmp_path / "other"}))
    envs["tika"] = ["tika-app 3.3.1"]
    machine["cpu"] = "c2"
    with pytest.raises(SystemExit, match="begun on another machine"):
        run.cmd_adopt(argparse.Namespace(**{**vars(args), "out": tmp_path / "third"}))
    machine["cpu"] = "c1"
    _timed(tmp_path / "half", "tika", passes=1, complete=False)
    (tmp_path / "half/plan.json").write_text(json.dumps(plan))
    with pytest.raises(SystemExit, match="passes of tika .* are not complete"):
        run.cmd_adopt(
            argparse.Namespace(
                **{**vars(args), "source": tmp_path / "half", "engines": ["tika"], "out": tmp_path / "fourth"}
            )
        )


def test_the_outputs_of_tika_share_one_environment_and_one_reader():
    """Rule 24 of claims/CONDITIONS-040.md: the default Markdown stands under `tika`, the plain text beside it."""
    worker = run.local("worker")
    ways = ("tika", "tika-text", "tika-macros", "tika-text-macros")
    assert {run.ENV_OF.get(e, e) for e in ways} == {"tika"}
    assert ["Markdown" in worker.SETTINGS[e]["call"] for e in ways] == [True, False, True, False]
    assert ["macros" in worker.SETTINGS[e] for e in ways] == [False, False, True, True]
    assert {worker.version(e) for e in ways} == {"4.3.0"}
    assert set(worker.SETTINGS) == set(run.ENGINES + run.EXTRA)
