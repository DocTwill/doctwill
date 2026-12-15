"""Interleave two local wheels with the same interpreter and warm file cache.

Install each with pip install --no-deps --target DIR path/to/wheel. Each worker
imports only its own package. The parent keeps only one timed read in flight.
"""

import argparse
import contextlib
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


def worker(directory, typed=False, reference=False):
    sys.path.insert(0, str(directory))
    if reference:
        import doc2mark as doctwill
    else:
        import doctwill

    if not Path(doctwill.__file__).resolve().is_relative_to(directory):
        raise RuntimeError("Unexpected loader import")
    with contextlib.redirect_stdout(sys.stderr):
        loader = doctwill.UnifiedDocumentLoader(ocr_provider=None, judge="none") if not typed else None
    print(json.dumps(doctwill.__version__), flush=True)
    for line in sys.stdin:
        path = ROOT / "files" / line.strip()
        doc = None
        if typed:
            with contextlib.redirect_stdout(sys.stderr):
                start = time.perf_counter_ns()
                with doctwill.read_workbook(path) as book:
                    opened = time.perf_counter_ns()
                    n = cells = 0
                    for sheet in book.sheets:
                        for table in sheet.tables:
                            for row in table.iter_rows():
                                n += 1
                                cells += len(row.values)
                stop = time.perf_counter_ns()
            result = {
                "ns": stop - start,
                "open_ns": opened - start,
                "rows": n,
                "cells": cells,
                "status": "ok",
            }
            print(json.dumps(result), flush=True)
            continue
        try:
            start = time.perf_counter_ns()
            with contextlib.redirect_stdout(sys.stderr):
                doc = loader.load(path)
            text = doc.content
            elapsed = time.perf_counter_ns() - start
            result = {
                "ns": elapsed,
                "status": "ok" if text.strip() else "empty",
                "digest": hashlib.sha256(text.encode()).hexdigest(),
            }
            del text
        except Exception as error:
            if reference or not isinstance(error, doctwill.DocumentError):
                raise
            result = {"status": "error", "ns": time.perf_counter_ns() - start, "error": type(error).__name__}
        del doc
        print(json.dumps(result), flush=True)


def ask(process, name):
    process.stdin.write(name + "\n")
    process.stdin.flush()
    return json.loads(process.stdout.readline())


def summarize(rows, labels=("before", "after"), metric="ns"):
    groups = {f: {} for f in ("all", *sorted({name.split(".")[-1] for name in rows}))}
    for ext, g in groups.items():
        paired = [
            [median(r[metric] for r in sides[label]) / 1e6 for label in labels]
            for name, sides in rows.items()
            if ext == "all" or name.endswith("." + ext)
        ]
        if not paired:
            continue
        g["files"] = len(paired)
        for label, times in zip(labels, zip(*paired)):
            g[label] = {
                "total_s": sum(times) / 1000,
                "median_ms": median(times),
                "p95_ms": quantiles(times, n=100, method="inclusive")[94] if len(times) > 1 else None,
            }
        g["speedup"] = g["before"]["total_s"] / g["after"]["total_s"]
        g["faster"] = sum(row[1] < row[0] for row in paired)
    return groups


def main():
    p = argparse.ArgumentParser()
    p.add_argument("before", type=Path)
    p.add_argument("after", type=Path)
    p.add_argument("report", type=Path)
    p.add_argument("--rounds", type=int, default=2)
    p.add_argument("--typed", action="store_true", help="Time opening and iterating all workbook rows")
    p.add_argument("--reference", type=Path, help="Also compare a checked out doc2mark tree")
    p.add_argument("--sample", type=int, help="Files per extension from the shared-success set")
    args = p.parse_args()
    if args.rounds < 2 or args.rounds % 2:
        p.error("Use an even number of rounds so each loader runs first equally often")
    items = files("all")
    if args.typed:
        items = [r for r in items if r["ext"] in ("csv", "xls", "xlsx")]
    if args.sample:
        from score import lookup

        ref = lookup("reference010")
        cohort = [r for r in items if ref[r["file"]]["status"] == "ok"]
        items = [
            r
            for ext in sorted({r["ext"] for r in cohort})
            for r in sorted((r for r in cohort if r["ext"] == ext), key=lambda r: r["sha256"])[: args.sample]
        ]
    for r in items:
        path = ROOT / "files" / r["file"]
        if (
            path.name != r["sha256"] + "." + r["ext"]
            or hashlib.sha256(path.read_bytes()).hexdigest() != r["sha256"]
        ):
            raise ValueError("Input differs from manifest")
    random.Random(42091).shuffle(items)
    directories = {"before": args.before, "after": args.after}
    if args.reference:
        directories["reference"] = args.reference
    rows = {r["file"]: {label: [] for label in directories} for r in items}
    processes = {}
    versions = {}
    try:
        for label, directory in directories.items():
            processes[label] = proc = subprocess.Popen(
                [
                    sys.executable,
                    "-I",
                    "-c",
                    "import sys;sys.path.insert(0,sys.argv[1]);from paired import worker; from pathlib import Path;worker(Path(sys.argv[2]),sys.argv[3]=='1',sys.argv[4]=='1')",
                    str(Path(__file__).resolve().parent),
                    str(directory.resolve()),
                    str(int(args.typed)),
                    str(int(label == "reference")),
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
                labels = list(directories)
                shift = index % len(labels)
                order = labels[shift:] + labels[:shift]
                for label in reversed(order) if round_no % 2 else order:
                    record = ask(processes[label], k)
                    previous = rows[k][label]
                    if previous and (record["status"], record.get("digest")) != (
                        previous[0]["status"],
                        previous[0].get("digest"),
                    ):
                        raise ValueError(f"Non-repeatable {label} output on {k}")
                    if (
                        args.typed
                        and previous
                        and any(previous[0][key] != record[key] for key in ("rows", "cells"))
                    ):
                        raise ValueError(f"Non-repeatable {label} workbook on {k}")
                    previous.append(record)
                if args.typed and len({(r[0]["rows"], r[0]["cells"]) for r in rows[k].values()}) != 1:
                    raise ValueError(f"Workbook shape changed on {k}")
                if rows[k]["before"][0]["status"] == "ok" and rows[k]["after"][0]["status"] != "ok":
                    raise ValueError(f"Missing text on {k}")
            print("Round", round_no + 1, "complete", flush=True)
    finally:
        for proc in processes.values():
            proc.stdin.close()
            proc.wait()
    result = {
        "versions": versions,
        "rounds": args.rounds,
        "summary": summarize(rows, directories),
        "typed": args.typed,
        "records": rows,
    }
    if args.typed:
        result["open"] = summarize(rows, directories, "open_ns")
    args.report.write_text(json.dumps(result))
    print(json.dumps(result["summary"]["all"]))


if __name__ == "__main__":
    main()
