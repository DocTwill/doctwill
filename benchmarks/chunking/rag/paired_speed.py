"""Interleave the installed candidate and a distinct baseline extension on the same input bytes."""

import argparse
import csv
import hashlib
import importlib.util
import json
import statistics
import time
from collections import defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path


def setup(baseline):
    global engines
    import doctwill

    spec = importlib.util.spec_from_file_location("previous._native", baseline)
    old = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(old)
    assert old.Loader is not doctwill.Loader
    engines = [old, doctwill._native]


def run(job):
    root, row, i = job
    raw = (root / row["file"]).read_bytes()
    if hashlib.sha256(raw).hexdigest() != row["sha256"]:
        raise ValueError(row["file"])
    rec = {"file": row["file"], "format": row["format"], "first": "dev8" if i % 2 else "dev7"}
    for j in [i % 2, 1 - i % 2]:
        reader = engines[j]
        key = "dev" + str(j + 7)
        before = time.perf_counter_ns()
        try:
            doc = reader.Loader().load_bytes(row["file"], raw)
            ms = (time.perf_counter_ns() - before) / 1e6
            text = doc.content
            status = "ok" if text.strip() else "empty"
            del doc
        except (ValueError, RuntimeError, OSError) as exc:
            ms = (time.perf_counter_ns() - before) / 1e6
            text = ""
            status = type(exc).__name__
        rec[key + "_ms"] = round(ms, 6)
        rec[key + "_status"] = status
        rec[key + "_digest"] = hashlib.sha256(text.encode()).hexdigest()
    return rec


def save(dest, rows):
    with dest.open("w") as f:
        w = csv.DictWriter(f, fieldnames=sorted(rows[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(rows)


def summary(rows):
    groups = defaultdict(list)
    for r in rows:
        groups[r["format"]].append(r)
        groups["all"].append(r)
    for fmt, g in sorted(groups.items()):
        shared = [r for r in g if r["dev7_status"] == r["dev8_status"] == "ok"]
        result = {
            "format": fmt,
            "attempts": len(g),
            "common_nonempty": len(shared),
            "changed": sum(r["dev7_digest"] != r["dev8_digest"] for r in g),
            "status_changes": sum(r["dev7_status"] != r["dev8_status"] for r in g),
        }
        for engine in ("dev7", "dev8"):
            values = [float(r[engine + "_ms"]) for r in shared]
            result[engine + "_median_ms"] = round(statistics.median(values), 6) if values else ""
            result[engine + "_sum_ms"] = round(sum(values), 5)
        yield result


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for k in ("corpus", "baseline", "dest"):
        cli.add_argument(k, type=Path)
    cli.add_argument("--jobs", type=int, default=6)
    args = cli.parse_args()
    cases = list(map(json.loads, (args.corpus / "manifest.jsonl").open()))
    if len(cases) != 6605:
        raise ValueError("Cohort changed")
    args.dest.mkdir(exist_ok=True, parents=True)
    with ProcessPoolExecutor(args.jobs, initializer=setup, initargs=(args.baseline,)) as pool:
        out = []
        for i, item in enumerate(
            pool.map(run, [(args.corpus / "files", r, i) for i, r in enumerate(cases)]), 1
        ):
            out.append(item)
            if i % 500 == 0:
                print(i, flush=True)
    save(args.dest / "timing-files.csv", out)
    save(args.dest / "timing.csv", list(summary(out)))
