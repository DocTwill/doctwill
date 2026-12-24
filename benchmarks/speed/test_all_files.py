"""The run on all public files (README.md), without any reader: what is not given to a reader again, the longer warm-up,
the order of the readers from block to block, and evaluate.py on made-up results with known answers."""

import argparse
import collections
import csv
import gzip
import hashlib
import importlib.util
import json
import sys
import time
from pathlib import Path

import pytest


def load(name):
    """This folder's module by its path, under its own name (as in test_speed.py)"""
    key = f"speed_{name}"
    if key not in sys.modules:
        spec = importlib.util.spec_from_file_location(key, Path(__file__).resolve().parent / f"{name}.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules[key] = module
        spec.loader.exec_module(module)
    return sys.modules[key]


run, cut, evaluate = load("run"), load("cut"), load("evaluate")


def sha(name):
    return hashlib.sha256(name.encode()).hexdigest()


class Quiet:
    """A machine on which nothing else runs"""

    interval = 0.0

    def attach(self, pid, sink):
        pass

    def detach(self):
        pass

    def recent(self, seconds):
        return None

    def covering(self, t0, t1):
        return (0.0, 0.0)


@pytest.fixture
def timed(tmp_path, monkeypatch):
    """One pass of a made-up reader over a corpus and a warm-up folder; gives the summary, the files it was asked for,
    process by process, and the files of its journal"""

    def go(corpus, warm, stops_on=(), takes=0.0, warm_seconds=60.0):
        asked = []

        class Reader:
            def __init__(self, args, engine, log):
                self.started, self.ready = time.monotonic(), {"wall_ms": 1.0, "version": "1"}
                self.proc = argparse.Namespace(pid=1)
                asked.append([])

            def ask(self, path, seconds):
                asked[-1].append(path.name)
                if path.name in stops_on:
                    raise TimeoutError
                time.sleep(takes)
                return {"status": "ok", "ms": 2.0, "peak_mib": 1.0}

            def stop(self):
                pass

        for folder, rows in (("corpus", corpus), ("warm", warm)):
            (tmp_path / folder / "files").mkdir(parents=True)
            for r in rows:
                r.update(sha256=sha(r["file"]), bytes=1, format="pdf")
                (tmp_path / folder / "files" / r["file"]).write_bytes(b"x")
            text = "".join(json.dumps(r) + "\n" for r in rows)
            (tmp_path / folder / "sources.jsonl").write_text(text)
        monkeypatch.setattr(run, "Worker", Reader)
        monkeypatch.setattr(run, "check_start", lambda load, args, events: {})
        monkeypatch.setattr(run, "is_busy", lambda state, args: False)
        args = argparse.Namespace(
            out=tmp_path / "out",
            corpus=tmp_path / "corpus",
            warmup_corpus=tmp_path / "warm",
            warm_seconds=warm_seconds,
            timeout=300,
            retries=0,
            busy=1.0,
        )
        chosen = run.warmups(args, corpus)
        plan = {"warmup": [r["file"] for r in chosen], "warmup_corpus": str(tmp_path / "warm")}
        summary = run.run_pass(args, plan, "tika", 1, corpus, Quiet())
        read = [r["file"] for r in run.read_jsonl(tmp_path / "out/files/tika/pass1.jsonl")]
        return summary, asked, read

    return go


def test_a_reader_is_not_given_a_file_that_it_did_not_finish_before(timed):
    corpus = [{"file": "a.pdf", "skip": []}, {"file": "b.pdf", "skip": ["tika"]}, {"file": "c.pdf"}]
    summary, asked, read = timed(corpus, [{"file": "w.pdf"}])
    assert sorted(read) == ["a.pdf", "c.pdf"] and "b.pdf" not in asked[0]
    assert summary["complete"] is True and summary["files"] == 2


def test_a_process_warms_up_on_the_whole_list_in_its_order_but_not_on_a_file_of_the_corpus(timed):
    warm = [{"file": f"{i}.pdf"} for i in (3, 1, 2)]
    summary, asked, _ = timed([{"file": "1.pdf"}], warm)
    assert asked == [["3.pdf", "2.pdf", "1.pdf"]]  # two files of the list, then the file to time
    assert summary["starts"][0]["warmup"] == [2.0, 2.0] and summary["starts"][0]["warmup_not_ok"] == 0


def test_the_warm_up_ends_when_its_time_is_over(timed):
    warm = [{"file": f"w{i:03d}.pdf"} for i in range(200)]
    summary, asked, _ = timed([{"file": "a.pdf"}], warm, takes=0.02, warm_seconds=0.05)
    assert 1 <= len(summary["starts"][0]["warmup"]) <= 3 and asked[0][-1] == "a.pdf"


def test_a_warm_up_file_on_which_the_reader_stops_is_left_out_and_said(timed):
    warm = [{"file": f"w{i}.pdf"} for i in range(3)]
    summary, asked, read = timed([{"file": "a.pdf"}], warm, stops_on={"w1.pdf"})
    assert asked == [["w0.pdf", "w1.pdf"], ["w0.pdf", "w2.pdf", "a.pdf"]] and read == ["a.pdf"]
    assert summary["warm_dropped"] == [{"at": 1, "why": "TimeoutError"}] and len(summary["starts"]) == 1


def test_a_file_of_middling_size_stands_at_the_head_of_a_warm_up_list():
    size = {f"{i}.pdf": n for i, n in enumerate((9, 1, 5, 8, 4, 2, 7, 3, 6, 10))}
    names = list(size)  # the sizes 5 to 7 are middling, and 2.pdf is the first of them
    assert cut.middling_first(names, size) == ["2.pdf", "0.pdf", "1.pdf", *names[3:]]


def test_every_reader_comes_equally_often_at_every_place():
    assert cut.NOT == evaluate.NOT and cut.READERS == evaluate.READERS and cut.BEFORE == evaluate.BEFORE
    for fmt, ways in evaluate.WAYS.items():
        n = len(ways)
        # without the release before: the order of 22 December 2026
        orders = [[w for w in cut.order(fmt, i) if w in ways] for i in range(2 * n)]
        assert orders[0] == list(ways) and orders[1] == [*ways[1:], ways[0]] and orders[n] == orders[0][::-1]
        for place in range(n):
            assert set(collections.Counter(o[place] for o in orders).values()) == {2}


def test_the_release_before_stands_beside_the_new_one_and_goes_first_in_every_second_block():
    for fmt, ways in evaluate.WAYS.items():
        n = len(ways)
        orders = [cut.order(fmt, i) for i in range(2 * n)]
        assert all(sorted(o) == sorted(evaluate.TIMED[fmt]) for o in orders)
        for new, old in cut.BEFORE.items():
            after = [o.index(old) - o.index(new) for o in orders]
            assert after[:n:2] == [1] * len(after[:n:2]) and after[1:n:2] == [-1] * len(after[1:n:2])
            assert sum(after) == 0  # in the next full turn it is the other way round


def test_the_second_run_keeps_the_order_and_turns_the_two_outputs_of_tika():
    three = ("doctwill", "doctwill-ingest", "tika")
    for fmt, ways in evaluate.WAYS.items():
        orders = [cut.second_order(fmt, i) for i in range(2 * len(ways))]
        for i, o in enumerate(orders):
            assert sorted(o) == ["doctwill", "doctwill-ingest", "tika", "tika-text"]
            assert [w for w in o if w in three] == [w for w in cut.order(fmt, i) if w in three]
        after = [o.index("tika-text") - o.index("tika") for o in orders]
        assert set(after) == {1, -1} and sum(after) == 0


def test_the_longest_blocks_of_the_run_before_go_out_first(tmp_path):
    lines = ["block,began,ended", "b-pdf-001,2026-12-22T23:59:00Z,2026-12-23T01:00:30Z"]
    (tmp_path / "blocks.csv").write_text(
        "\n".join([*lines, "b-dxf-002,2026-12-22T14:36:07Z,2026-12-22T14:36:09Z\n"])
    )
    assert cut.took(tmp_path / "blocks.csv") == {"b-pdf-001": 3690, "b-dxf-002": 2}


TIMES = {"doctwill": 1, "doctwill-ingest": 2, "tika": 3, "xberg": 0.5, "markitdown": 40, "docling": 100}
OLD = {"doctwill-before": 1.5, "doctwill-ingest-before": 5}  # the release before


@pytest.fixture
def results(tmp_path):
    """Three blocks of Word files. One was read twice, the later try with absurd times; one file was left out of the set,
    one ran out of Docling's time, one is not given to Xberg, one is given to nobody, one was timed again, and one the
    release before had not finished."""
    plan, facts = {}, []
    for b in ("s-docx-000", "b-docx-001", "b-docx-002"):
        names = [f"{sha(f'{b}{i}')}.docx" for i in range(9 if b == "b-docx-002" else 8)]
        plan[b] = {"format": "docx", "sample": b[0] == "s", "order": cut.order("docx", 0), "files": names}
        facts += [{"sha256": n[:64], "format": "docx", "skip": []} for n in names]
    gone, late = plan["b-docx-001"]["files"][:2]
    skipped, again = plan["b-docx-002"]["files"][0], plan["s-docx-000"]["files"][0]
    better = plan["s-docx-000"]["files"][1]
    nobody = plan["b-docx-002"]["files"][-1]
    next(f for f in facts if f["sha256"] == skipped[:64])["skip"] = ["xberg"]
    next(f for f in facts if f["sha256"] == nobody[:64])["skip"] = list(evaluate.TIMED["docx"])
    next(f for f in facts if f["sha256"] == better[:64])["skip"] = list(OLD)
    (tmp_path / "results").mkdir()
    for b, v in plan.items():
        for later in (0, 1) if b == "b-docx-002" else (0,):
            head = {"kind": "block", "block": b, "began": 100 + later, "ended": 200, "order": v["order"]}
            rows = [head]
            for e in v["order"]:
                start = {"version": "1", "ready_wall_ms": 5.0, "first_doc_wall_ms": 9.0, "warm_wall_ms": 50.0}
                start |= {"warmup": [1.0, 1.0], "warmup_not_ok": 0}
                rows.append({"kind": "reader", "engine": e, "block": b, "starts": [start]})
                for i, n in enumerate(v["files"], 1):
                    if n == nobody or e == "xberg" and n == skipped or e in OLD and n == better:
                        continue
                    times = {**TIMES, **OLD}[e]
                    ms = 10.0 * i * times * (1000 if later else 1)
                    r = {"kind": "row", "file": n, "format": "docx", "bytes": 1, "attempt": 1, "engine": e}
                    r |= {
                        "ms": ms,
                        "cpu_ms": ms,
                        "peak_mib": 100.0 * times + i,
                        "chars": 7,
                        "status": "ok",
                    }
                    if e == "docling" and n == late:
                        r |= {"ms": 300_000.0, "status": "timeout", "peak_mib": None, "chars": None}
                    if e == "tika" and n == late:
                        r["peak_mib"] = 5000.0
                    if e == "tika" and n == again:
                        rows.append({**r, "ms": 9e9, "disturbed": True})
                        r["attempt"] = 2
                    rows.append(r)
            path = tmp_path / f"results/{b}@machine-{b}-{later}.jsonl.gz"
            path.write_bytes(gzip.compress("".join(json.dumps(r) + "\n" for r in rows).encode()))
    (tmp_path / "blocks-plan.json").write_text(json.dumps(plan))
    (tmp_path / "facts.jsonl").write_text("".join(json.dumps(f) + "\n" for f in facts))
    (tmp_path / "withdrawn.txt").write_text(gone[:64] + "\n")
    (tmp_path / "opened.txt").write_text(f"# read before the halves were fixed\n{late[:64]}\n")
    evaluate.merge(tmp_path, tmp_path / "rows-out")
    return argparse.Namespace(folder=tmp_path / "rows-out", plan=plan, gone=gone, late=late)


def test_the_numbers_are_the_ones_that_were_put_in(results):
    got = evaluate.numbers(results.folder, False)
    assert got["given"]["docx"] == 23 and got["files_in_blocks"]["docx"] == 24
    assert sum(got["given_halves"]["docx"].values()) == 23
    assert got["blocks"] == got["blocks_planned"] == 3 and got["machines"] == 3
    for other, times in TIMES.items():
        if other != "doctwill":
            p = got["pairs"][f"doctwill|{other}|docx"]
            assert [p["ratio"], p["low"], p["high"]] == pytest.approx([times] * 3)
    assert got["pairs"]["doctwill|tika|docx"]["files"] == 23
    assert (
        got["pairs"]["doctwill|docling|docx"]["files"] == 22 == got["pairs"]["doctwill|xberg|docx"]["files"]
    )
    assert got["timeouts"]["docx"] == {e: int(e == "docling") for e in TIMES}
    assert got["tried"]["docx"]["xberg"] == 22 and got["same_files"]["docx"]["files"] == 21
    assert got["memory"]["docx"]["tika"]["max_mib"] == 308.0
    # the file that Docling did not finish is not in the table, but Tika read it and needed the most memory for it
    tika = got["memory"]["docx"]["tika"]
    assert (tika["own_max_mib"], tika["own_files"]) == (5000.0, 23)
    assert evaluate.numbers(results.folder, True)["pairs"]["doctwill|tika|docx"]["files"] == 8


def test_the_release_before_stands_only_beside_the_new_one_and_has_its_own_numbers(results):
    got = evaluate.numbers(results.folder, False)
    p, q = (
        got["pairs"]["doctwill|doctwill-before|docx"],
        got["pairs"]["doctwill-ingest|doctwill-ingest-before|five"],
    )
    assert [p["ratio"], p["low"], p["high"], q["ratio"]] == pytest.approx([1.5, 1.5, 1.5, 2.5])
    assert p["files"] == 22 == q["files"] and p["other_max_mib"] == 158.0
    assert sum("before" in k for k in got["pairs"]) == 2 * 4  # both ways; docx, five, office, all
    assert not any(
        "before" in e
        for k in ("read", "tried", "same_files", "memory", "first")
        for e in str(got[k]).split("'")
    )
    old = evaluate.numbers(results.folder, False, before=True)
    # the file that it had not finished was given to the others all the same
    assert (
        old["given"]["docx"] == 23 == old["tried"]["docx"]["tika"] and old["tried"]["docx"]["doctwill"] == 22
    )
    assert old["pairs"]["doctwill|tika|docx"]["ratio"] == pytest.approx(3 / 1.5)
    assert old["pairs"]["doctwill|doctwill-ingest|docx"]["ratio"] == pytest.approx(5 / 1.5)
    assert old["same_files"]["docx"]["files"] == 20 and not any("before" in k for k in old["pairs"])


def test_the_published_rows_hold_no_name_and_the_same_run_gives_the_same_bytes(results, tmp_path):
    before = {p.name: p.read_bytes() for p in results.folder.iterdir()}
    names = [n[:64] for v in results.plan.values() for n in v["files"]]
    for name, data in before.items():
        text = (gzip.decompress(data) if name.endswith(".gz") else data).decode()
        assert not any(n[:12] in text for n in names) and "machine-" not in text, name
    with gzip.open(results.folder / "rows-docx.csv.gz", "rt") as f:
        rows = list(csv.DictReader(f))
    by_time = collections.defaultdict(list)
    for r in rows:
        if r["reader"] == "doctwill":
            by_time[r["block"]].append(float(r["ms"]))
    assert all(v == sorted(v) for v in by_time.values()) and {r["half"] for r in rows} == {"open", "closed"}
    evaluate.merge(tmp_path, results.folder)
    assert before == {p.name: p.read_bytes() for p in results.folder.iterdir()}


def test_a_row_that_should_be_there_and_is_not_stops_the_evaluation(results, tmp_path):
    path = next((tmp_path / "results").glob("s-docx-000@*"))
    lines = gzip.decompress(path.read_bytes()).decode().splitlines(True)
    path.write_bytes(gzip.compress("".join(lines[:-1]).encode()))
    with pytest.raises(SystemExit, match="rows are missing"):
        evaluate.merge(tmp_path, results.folder)


# The second run of rule 24: Tika 4.3.0 beside load() and ingest() on machines of other speed, which differ from block to block
SLOWER = {"s-docx-000": 1.0, "b-docx-001": 2.0, "b-docx-002": 0.5}
AGAIN = {"doctwill": 1, "doctwill-ingest": 2, "tika": 4, "tika-text": 3.5}


@pytest.fixture
def second(results, tmp_path):
    """The same blocks without one file, in which Tika's Markdown runs out of time on another one"""
    run = tmp_path / "second"
    (run / "results").mkdir(parents=True)
    left, late = results.plan["b-docx-002"]["files"][3], results.plan["b-docx-001"]["files"][4]
    plan = {}
    for b, v in results.plan.items():
        files = [n for n in v["files"] if n != left and not (b == "b-docx-002" and n == v["files"][-1])]
        plan[b] = {**v, "order": list(AGAIN), "files": files}
        rows = [{"kind": "block", "block": b, "began": 1, "ended": 2, "order": list(AGAIN)}]
        for e, times in AGAIN.items():
            start = {
                "version": "4.3.0",
                "ready_wall_ms": 5.0,
                "first_doc_wall_ms": 30.0,
                "warm_wall_ms": 50.0,
            }
            start |= {"warmup": [1.0], "warmup_not_ok": 0}
            rows.append({"kind": "reader", "engine": e, "block": b, "starts": [start]})
            for n in files:
                # the time that the first run took for this file with load(), on this block's machine
                ms = 10.0 * (v["files"].index(n) + 1) * times * SLOWER[b]
                stopped = e == "tika" and n == late
                r = {"kind": "row", "file": n, "format": "docx", "bytes": 1, "attempt": 1, "engine": e}
                r |= {"ms": 300_000.0 if stopped else ms, "cpu_ms": ms, "peak_mib": 50.0 * times, "chars": 9}
                rows.append(r | {"status": "timeout" if stopped else "ok"})
        path = run / f"results/{b}@other-{b}.jsonl.gz"
        path.write_bytes(gzip.compress("".join(json.dumps(r) + "\n" for r in rows).encode()))
    facts = [{"sha256": n[:64], "format": "docx", "skip": []} for v in plan.values() for n in v["files"]]
    (run / "facts.jsonl").write_text("".join(json.dumps(f) + "\n" for f in facts))
    (run / "blocks-plan.json").write_text(json.dumps(plan))
    for name in ("withdrawn.txt", "opened.txt"):
        (run / name).write_text((tmp_path / name).read_text())
    evaluate.merge(run, run / "rows-out", tmp_path)
    return argparse.Namespace(folder=run / "rows-out", run=run, left=left, late=late)


def rows_of(folder, fmt="docx"):
    with gzip.open(folder / f"rows-{fmt}.csv.gz", "rt") as f:
        return list(csv.DictReader(f))


def test_the_files_of_the_second_run_have_the_numbers_of_the_first(results, second):
    first = {(r["block"], r["number"]): r for r in rows_of(results.folder) if r["reader"] == "doctwill"}
    again = {(r["block"], r["number"]): r for r in rows_of(second.folder) if r["reader"] == "doctwill"}
    assert len(first) == 23 and len(again) == 22 and again.keys() < first.keys()
    for k, r in again.items():
        assert float(r["ms"]) == pytest.approx(float(first[k]["ms"]) * SLOWER[k[0]])
        assert r["half"] == first[k]["half"]
    assert {r["reader"] for r in rows_of(second.folder)} == set(AGAIN)


def test_tika_of_the_second_run_is_compared_within_it_and_stands_on_the_scale_of_the_first(results, second):
    got = evaluate.numbers(results.folder, False, second=second.folder)
    for name, times in (("tika", 4), ("tika-text", 3.5)):
        p, q = got["pairs"][f"doctwill|{name}|docx"], got["pairs"][f"doctwill-ingest|{name}|five"]
        assert [p["ratio"], p["low"], p["high"], q["ratio"]] == pytest.approx(
            [times, times, times, times / 2]
        )
        assert p["files"] == (21 if name == "tika" else 22)  # without the file that Tika did not finish
        # Xberg read these files in the first run only, in half of load()'s time
        assert got["pairs"][f"{name}|xberg|docx"]["ratio"] == pytest.approx(0.5 / times)
    assert got["pairs"]["tika|tika-text|docx"]["ratio"] == pytest.approx(3.5 / 4)
    table = got["same_files"]["docx"]
    # without the file that Docling did not finish, the one that Xberg was not given, and the two of the second run
    plain = evaluate.numbers(results.folder, False)
    assert table["files"] == 19 == plain["same_files"]["docx"]["files"] - 2
    assert list(table["seconds"])[:4] == ["doctwill", "doctwill-ingest", "tika", "tika-text"]
    assert table["seconds"]["tika"] == pytest.approx(4 * table["seconds"]["doctwill"])
    assert table["seconds"]["tika-text"] == pytest.approx(3.5 * table["seconds"]["doctwill"])
    assert table["times_load_interval"]["tika"] == pytest.approx([4, 4])
    raw = table["seconds_measured"]
    assert raw["tika"] == pytest.approx(4 * raw["doctwill"])
    assert raw["doctwill"] != pytest.approx(table["seconds"]["doctwill"])
    assert got["timeouts"]["docx"]["tika"] == 1 and got["timeouts"]["docx"]["tika-text"] == 0
    # the file that is not in the second run counts for no reader
    assert got["tried"]["docx"]["tika"] == 22 == got["given"]["docx"] == got["files_in_blocks"]["docx"]
    assert got["tried"]["docx"]["doctwill"] == 22 == plain["tried"]["docx"]["doctwill"] - 1
    assert got["memory"]["docx"]["tika"]["median_mib"] == 200.0
    # DocTwill and the other readers keep the times of the first run
    ours, before = got["pairs"]["doctwill|xberg|docx"], plain["pairs"]["doctwill|xberg|docx"]
    assert ours["ratio"] == pytest.approx(before["ratio"]) and ours["files"] == 21 == before["files"] - 1
    assert ours["ours_s"] < before["ours_s"]


def test_the_second_run_says_how_far_it_repeats_the_first(results, second):
    got = evaluate.numbers(results.folder, False, second=second.folder)
    seen = got["second_run"]
    assert seen["scale"] == pytest.approx({b: 1 / x for b, x in SLOWER.items()}) and seen["blocks"] == 3
    first = {
        (r["block"], r["number"]): float(r["ms"])
        for r in rows_of(results.folder)
        if r["reader"] == "doctwill"
    }
    again = {
        (r["block"], r["number"]): float(r["ms"]) for r in rows_of(second.folder) if r["reader"] == "doctwill"
    }
    one = seen["again"]["docx"]["doctwill"]
    assert one["ratio"] == pytest.approx(sum(again.values()) / sum(first[k] for k in again))
    assert one["low"] >= 0.5 and one["high"] <= 2 and one["files"] == 22 and one["blocks"] == 3
    # the plain rows of the first run know nothing of it
    plain = evaluate.numbers(results.folder, False)
    assert "second_run" not in plain and "tika-text" not in json.dumps(plain)
    assert plain["pairs"]["doctwill|tika|docx"]["ratio"] == pytest.approx(3)


def test_the_first_document_of_tika_stands_on_the_scale_of_the_block(results, second):
    got = evaluate.numbers(results.folder, False, second=second.folder)
    # 30 ms in each block, on machines that needed 1, 2 and 0.5 times as long as those of the first run
    assert got["first_by_format"]["tika|docx"] == 30.0 and "first_measured" in got
    assert got["first_by_format"]["xberg|docx"] == 9.0 and got["warmup_files"]["tika-text|docx"] == 1
