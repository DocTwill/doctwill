"""Interleave two local wheels with the same interpreter and warm file cache.

Install each with pip install --no-deps --target DIR path/to/wheel. Each worker
imports only its own package. The parent keeps only one timed read in flight.
"""

import argparse
import hashlib
import json
import os
import random
import subprocess
import sys
import time
from pathlib import Path
from statistics import median, quantiles

from run import ROOT, files


def worker(directory):
    sys.path.insert(0, str(directory))
    import doctwill

    if not Path(doctwill.__file__).resolve().is_relative_to(directory):
        raise RuntimeError("Unexpected loader import")
    loader = doctwill.UnifiedDocumentLoader(ocr_provider=None, judge="none")
    print(json.dumps(doctwill.__version__), flush=True)
    for line in sys.stdin:
        path = ROOT / "files" / line.strip()
        doc = None
        try:
            start = time.perf_counter_ns()
            doc = loader.load(path)
            text = doc.content
            elapsed = time.perf_counter_ns() - start
            result = {
                "ns": elapsed,
                "status": "ok" if text.strip() else "empty",
                "digest": hashlib.sha256(text.encode()).hexdigest(),
            }
            del text
        except doctwill.DocumentError as error:
            result = {"status": "error", "ns": time.perf_counter_ns() - start, "error": type(error).__name__}
        del doc
        print(json.dumps(result), flush=True)


def ask(process, name):
    process.stdin.write(name + "\n")
    process.stdin.flush()
    return json.loads(process.stdout.readline())


def summarize(rows):
    groups = {f: {} for f in ("all", *sorted({name.split(".")[-1] for name in rows}))}
    for ext, g in groups.items():
        paired = [
            [median(r["ns"] for r in sides[label]) / 1e6 for label in ("before", "after")]
            for name, sides in rows.items()
            if ext == "all" or name.endswith("." + ext)
        ]
        if not paired:
            continue
        g["files"] = len(paired)
        for label, times in zip(("before", "after"), zip(*paired)):
            g[label] = {
                "total_s": sum(times) / 1000,
                "median_ms": median(times),
                "p95_ms": quantiles(times, n=100, method="inclusive")[94] if len(times) > 1 else None,
            }
        g["speedup"] = g["before"]["total_s"] / g["after"]["total_s"]
        g["faster"] = sum(b < a for a, b in paired)
    return groups


def main():
    p = argparse.ArgumentParser()
    p.add_argument("before", type=Path)
    p.add_argument("after", type=Path)
    p.add_argument("report", type=Path)
    p.add_argument("--rounds", type=int, default=2)
    args = p.parse_args()
    if args.rounds < 2 or args.rounds % 2:
        p.error("Use an even number of rounds so each loader runs first equally often")
    items = files("all")
    for r in items:
        path = ROOT / "files" / r["file"]
        if (
            path.name != r["sha256"] + "." + r["ext"]
            or hashlib.sha256(path.read_bytes()).hexdigest() != r["sha256"]
        ):
            raise ValueError("Input differs from manifest")
    random.Random(42091).shuffle(items)
    rows = {r["file"]: {"before": [], "after": []} for r in items}
    processes = {}
    versions = {}
    try:
        for label, directory in (("before", args.before), ("after", args.after)):
            processes[label] = proc = subprocess.Popen(
                [
                    sys.executable,
                    "-I",
                    "-c",
                    "import sys;sys.path.insert(0,sys.argv[1]);from paired import worker; from pathlib import Path;worker(Path(sys.argv[2]))",
                    str(Path(__file__).resolve().parent),
                    str(directory.resolve()),
                ],
                text=True,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                env={
                    "CORPUS": str(ROOT.resolve()),
                    "PATH": os.environ["PATH"],
                    "OMP_NUM_THREADS": "1",
                    "RAYON_NUM_THREADS": "1",
                    "LANG": "en_US.UTF-8",
                },
            )
            versions[label] = json.loads(proc.stdout.readline())
            for ext in sorted({r["ext"] for r in items}):
                ask(proc, next(r["file"] for r in items if r["ext"] == ext))
        print(versions, flush=True)
        for round_no in range(args.rounds):
            for index, r in enumerate(items):
                k = r["file"]
                for label in ("before", "after") if (index + round_no) % 2 == 0 else ("after", "before"):
                    record = ask(processes[label], k)
                    previous = rows[k][label]
                    if previous and (record["status"], record.get("digest")) != (
                        previous[0]["status"],
                        previous[0].get("digest"),
                    ):
                        raise ValueError(f"Non-repeatable {label} output on {k}")
                    previous.append(record)
                if rows[k]["before"][0]["status"] == "ok" and rows[k]["after"][0]["status"] != "ok":
                    raise ValueError(f"Missing text on {k}")
            print("Round", round_no + 1, "complete", flush=True)
    finally:
        for proc in processes.values():
            proc.stdin.close()
            proc.wait()
    result = {"versions": versions, "rounds": args.rounds, "summary": summarize(rows), "records": rows}
    args.report.write_text(json.dumps(result))
    print(json.dumps(result["summary"]["all"]))


if __name__ == "__main__":
    main()
