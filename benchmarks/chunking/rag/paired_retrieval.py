"""Resample source files in pairs and keep all misses, including failed conversions."""

import argparse
import gzip
import json
import sys
from collections import defaultdict
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import READERS, save

SCOPES = ("global", "format", "oracle")


def reason(row, scope):
    source, answer = row[scope]
    if not 0 <= source <= 5 or not 0 <= answer <= 5:
        raise ValueError("Invalid rank")
    if answer:
        if not row["present"] or not source or source > answer:
            raise ValueError("Inconsistent evidence rank")
        return 0
    if not row["present"]:
        return 1
    return 2 if not source else 3


def hits(index, engine):
    observed = {}
    with gzip.open(index / engine / "per-query.jsonl.gz", "rt") as f:
        for r in map(json.loads, f):
            key = r["id"]
            if key in observed:
                raise ValueError("Duplicate question")
            observed[key] = (r["file"], tuple(reason(r, k) for k in SCOPES))
    return observed


def compare(candidate, baseline, engine):
    shared = {k for k, v in candidate.items() if engine != "pymupdf4llm" or v[0].endswith(".pdf")}
    if shared != baseline.keys():
        raise ValueError("Different question sets")
    files = defaultdict(lambda: np.zeros((3, 8), dtype=np.int32))
    for key in sorted(shared):
        name, first = candidate[key]
        other, second = baseline[key]
        if name != other:
            raise ValueError("Source changed")
        for j, (a, b) in enumerate(zip(first, second, strict=True)):
            files[name][j] += (
                1,
                a == 0,
                b == 0,
                a == 0 and b != 0,
                b == 0 and a != 0,
                a == 1 and b == 0,
                a == 2 and b == 0,
                a == 3 and b == 0,
            )
    groups = defaultdict(list)
    for name, stats in sorted(files.items()):
        groups["all"].append(stats)
        groups[name.split(".")[-1]].append(stats)
    rng = np.random.default_rng(48281)
    for fmt, values in sorted(groups.items()):
        data = np.array(values, dtype=np.int64)
        counts = data.sum(axis=0)
        delta = (data[:, :, 1] - data[:, :, 2]) / data[:, :, 0]
        samples = np.concatenate(
            [delta[rng.integers(len(data), size=(50, len(data)))].mean(axis=1) for _ in range(40)]
        )
        lo, hi = np.percentile(samples, (2.5, 97.5), axis=0)
        for j, scope in enumerate(SCOPES):
            n, a, b, wins, losses, absent, source, passage = counts[j]
            yield {
                "other": engine,
                "format": fmt,
                "scope": scope,
                "files": len(data),
                "questions": n,
                "dev8_hits": a,
                "other_hits": b,
                "gained": wins,
                "lost": losses,
                "lost_absent": absent,
                "lost_source": source,
                "lost_passage": passage,
                "micro_delta_pp": round(100 * (a - b) / n, 5),
                "mean_file_delta_pp": round(100 * delta[:, j].mean(), 5),
                "low95_pp": round(100 * lo[j], 5) if len(data) > 1 else "",
                "high95_pp": round(100 * hi[j], 5) if len(data) > 1 else "",
            }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("index", type=Path)
    cli.add_argument("dest", type=Path)
    args = cli.parse_args()
    new = hits(args.index, "doctwill8")
    save(args.dest / "paired.csv", [r for e in READERS for r in compare(new, hits(args.index, e), e)])
