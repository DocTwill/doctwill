"""Source-weighted comparisons and paired uncertainty from the frozen per-input results."""

import argparse
import csv
from collections import defaultdict
from pathlib import Path

import numpy as np

BASE = Path(__file__).resolve().parents[1]
DESIGNED = {
    "matched",
    "offline",
    "field-controls",
    "scans",
    "earlier-grids",
    "merged",
    "aligned",
    "assembly",
    "converted",
}


def csvrows(p):
    with p.open() as f:
        return list(csv.DictReader(f))


def save(path, rows):
    with path.open("w") as f:
        w = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(rows)


def bootstrap(diff, weights=None):
    if len(diff) < 2:
        return "", ""
    rng = np.random.default_rng(92973)
    vals = np.asarray(diff)
    w = np.ones(len(vals)) if weights is None else np.array(weights)
    means = []
    for _ in range(100):
        idx = rng.integers(0, len(vals), size=(100, len(vals)))
        means.extend(vals[idx].sum(axis=1) / w[idx].sum(axis=1))
    return list(np.round(np.quantile(means, [0.025, 0.975]), 6))


def compare(folder):
    rows = csvrows(folder / "full-files.csv")
    engines = sorted({r["engine"] for r in rows})
    for name, keep in [
        ("all", lambda r: True),
        ("public", lambda r: r["group"] not in DESIGNED),
        ("pdf", lambda r: r["format"] == "pdf"),
        ("office", lambda r: r["format"] in ("docx", "xlsx", "xlsm", "pptx")),
    ]:
        by_engine = defaultdict(dict)
        for r in rows:
            if r["f1"] != "" and keep(r):
                by_engine[r["engine"]][r["file"]] = r
        for engine in engines:
            if engine != "pymupdf4llm" or name == "pdf":
                baseline = by_engine["doctwill"]
                tested = by_engine[engine]
                if baseline.keys() != tested.keys():
                    raise ValueError("Misaligned engine cohorts")
                files = sorted(tested)
                for key in ("recall", "f1", "order_recall"):
                    keys = [f for f in files if baseline[f][key] != "" and tested[f][key] != ""]
                    values = np.array([float(tested[f][key]) for f in keys])
                    first = np.array([float(baseline[f][key]) for f in keys])
                    diff = first - values
                    lo, hi = (0, 0) if engine == "doctwill" else bootstrap(diff)
                    yield {
                        "cohort": name,
                        "engine": engine,
                        "metric": key,
                        "files": len(keys),
                        "macro": round(float(values.mean()), 7),
                        "doctwill_minus_reader": round(float(diff.mean()), 7),
                        "lo95": lo,
                        "hi95": hi,
                        "wins": int((diff > 0).sum()),
                        "losses": int((diff < 0).sum()),
                        "ties": int((diff == 0).sum()),
                    }


def science(folder):
    rows = csvrows(folder / "full-papers.csv")
    for cohort in ("all", "scie"):
        for engine in sorted({r["engine"] for r in rows}):
            files = [r for r in rows if r["engine"] == engine and (cohort == "all" or r["scie"] == "1")]
            if len(files) != (849 if cohort == "all" else 83):
                raise ValueError(cohort)
            for key in ("title", "section", "word", "numeric", "table", "figure", "row", "mention"):
                matched = sum(int(r[key + "_matched"]) for r in files)
                expected = sum(int(r[key + "_expected"]) for r in files)
                yield {
                    "engine": engine,
                    "cohort": cohort,
                    "metric": key,
                    "files": len(files),
                    "nonempty": sum(r["status"] == "ok" for r in files),
                    "eligible": sum(int(r[key + "_expected"]) > 0 for r in files),
                    "matched": matched,
                    "expected": expected,
                    "recall": round(matched / expected, 7),
                }


def dense(folder):
    rows = csvrows(folder / "queries.csv")
    baseline = {(r["group"], r["case"], r["qid"]): r for r in rows if r["mode"] == "content"}
    for cohort in ("tw", "workbooks", "finance", "science"):
        for mode in ("scope", "detail", "relation", "all"):
            group = [r for r in rows if r["group"] == cohort and r["mode"] == mode]
            changes = defaultdict(list)
            for r in group:
                b = baseline[cohort, r["case"], r["qid"]]
                if b["chunks"] != r["chunks"] or b["reachable"] != r["reachable"]:
                    raise ValueError("Gold changed")
                changes[r["cluster"]].append(int(r["top5"]) - int(b["top5"]))
            low, high = bootstrap([sum(v) for v in changes.values()], [len(v) for v in changes.values()])
            yield {
                "group": cohort,
                "mode": mode,
                "questions": len(group),
                "documents": len(changes),
                "delta": round(sum(sum(v) for v in changes.values()) / len(group), 6),
                "lo95": low,
                "hi95": high,
            }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--results", type=Path, default=BASE / "comparison/results")
    parser.add_argument("--dense", type=Path, default=BASE / "chunking/multivector/results")
    cli = parser.parse_args()
    save(cli.results / "source-paired.csv", list(compare(cli.results)))
    save(cli.results / "papers-summary.csv", list(science(cli.results)))
    save(cli.dense / "intervals.csv", list(dense(cli.dense)))
