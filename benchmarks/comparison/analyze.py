"""Combine engine measurements without mixing unsupported output types or dropping failures."""

import argparse
import csv
import os
import sys
from collections import Counter
from pathlib import Path
from statistics import median

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "engines")]
os.environ.setdefault("CORPUS", str(HERE))
from evaluate import parse_records, read_body, save
from merged_eval import NATIVE, checked_inputs
from merged_score import score
from shared import READERS


def merged(source, run):
    cases, truth = checked_inputs(source)
    for mode, engines in (("md", READERS), ("native", NATIVE)):
        for engine in engines:
            folder = run / mode / engine
            inputs = [r for r in cases if engine != "pymupdf4llm" or r["ext"] == "pdf"]
            rows = parse_records(folder)
            if Counter(r["file"] for r in rows) != Counter(r["file"] for r in inputs):
                raise ValueError("Missing controls")
            files = {r["file"]: r for r in rows}
            for item in inputs:
                name = item["file"]
                r = files[name]
                if r["engine"] != engine:
                    raise ValueError("Incorrect engine")
                metrics = score(truth[item["case"]], read_body(folder, r), mode)
                yield {
                    "engine": engine,
                    "mode": "plain" if engine == "tika" else mode,
                    "format": item["ext"],
                    "case": item["case"],
                    "sha256": item["sha256"],
                    "status": r["status"],
                    "ms": r["ms"],
                    **metrics,
                }


def summarize(rows):
    for engine, mode in sorted({(r["engine"], r["mode"]) for r in rows}):
        subset = [r for r in rows if r["engine"] == engine and r["mode"] == mode]
        for fmt in ("merged", "plain", *sorted({r["format"] for r in subset})):
            part = [
                r
                for r in subset
                if (r["expected"] == 0) == (fmt == "plain") and fmt in ("plain", "merged", r["format"])
            ]
            if not part:
                continue
            values = {
                k: sum(r[k] for r in part)
                for k in (
                    "labels",
                    "found",
                    "positioned",
                    "matched",
                    "predicted",
                    "expected",
                    "exact",
                    "horizontal_matched",
                    "horizontal_expected",
                    "vertical_matched",
                    "vertical_expected",
                    "both_matched",
                    "both_expected",
                )
            }
            if mode == "plain":
                for k in values.keys() - {"labels", "found", "expected"}:
                    values[k] = ""
            yield {
                "engine": engine,
                "mode": mode,
                "format": fmt,
                "files": len(part),
                "nonempty": sum(r["status"] == "ok" for r in part),
                "ms": round(sum(r["ms"] for r in part), 4),
                "p50_ms": round(median(r["ms"] for r in part), 5),
                **values,
            }


def load(folder, name):
    with (folder / (name + ".csv")).open() as f:
        return list(csv.DictReader(f))


def paired(folder):
    quality = load(folder, "quality")
    for engine in READERS[1:]:
        for fmt in ("all", "pdf", "docx", "pptx", "xlsx"):
            ref = {v["file"]: v for v in quality if v["engine"] == "doctwill" and fmt in ("all", v["ext"])}
            cur = {v["file"]: v for v in quality if v["engine"] == engine and fmt in ("all", v["ext"])}
            if engine == "pymupdf4llm" and fmt != "pdf":
                continue
            if cur.keys() != ref.keys():
                raise ValueError(engine)
            names = sorted(ref)
            rng = np.random.default_rng(993267)
            draws = rng.integers(len(names), size=(10000, len(names)))
            for key in ("recall", "triples", "token_f1", "median_ms"):
                v = np.array([float(ref[f][key]) - float(cur[f][key]) for f in names])
                low, high = np.quantile(v[draws].mean(1), [0.025, 0.975])
                yield {
                    "reference": "doctwill",
                    "other": engine,
                    "format": fmt,
                    "metric": key,
                    "files": len(names),
                    "mean_diff": round(v.mean(), 8),
                    "low95": round(low, 8),
                    "high95": round(high, 8),
                    "higher": int((v > 0).sum()),
                    "lower": int((v < 0).sum()),
                    "ties": int((v == 0).sum()),
                }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("source", type=Path)
    cli.add_argument("runs", type=Path)
    cli.add_argument("results", type=Path)
    a = cli.parse_args()
    raw = list(merged(a.source, a.runs))
    save(a.results / "grids.csv", raw)
    save(a.results / "structure.csv", list(summarize(raw)))
    save(a.results / "paired.csv", list(paired(a.results)))
