"""Summarize paired retrieval changes without reading any source text or calling a service."""

import argparse
import csv
from collections import defaultdict
from pathlib import Path
from statistics import mean


def summarize(records):
    grouped = defaultdict(dict)
    for r in records:
        key = (r["split"], r["ranker"], r["mode"])
        identity = (r["doc"], r["qid"])
        if identity in grouped[key]:
            raise ValueError("Duplicate question")
        grouped[key][identity] = r
    for (split, ranker, mode), data in grouped.items():
        baseline = grouped[split, ranker, "baseline"]
        if data.keys() != baseline.keys() or any(v["gold"] != baseline[k]["gold"] for k, v in data.items()):
            raise ValueError("Not paired against baseline")
        row = {"split": split, "ranker": ranker, "mode": mode, "questions": len(data)}
        for name in ["any1", "any5", "all5", "scoped1", "scoped5"]:
            if split != "tw" and name.startswith("scoped"):
                continue
            deltas = [int(v[name]) - int(baseline[k][name]) for k, v in data.items()]
            row[name] = sum(int(r[name]) for r in data.values())
            row[name + "_won"] = deltas.count(1)
            row[name + "_lost"] = deltas.count(-1)
        row["multi"] = sum(int(r["multi"]) for r in data.values())
        row["multi_all5"] = sum(int(r["all5"]) for r in data.values() if int(r["multi"]))
        for key in ("rr", "recall5", "overlap5"):
            if key == "overlap5" and split == "tw":
                continue
            row["mean_" + key] = f"{mean(float(v[key]) for v in data.values()):.6f}"
        yield row


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("input", type=Path)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    with args.input.open() as f:
        rows = list(summarize(csv.DictReader(f)))
    with args.output.open("w") as f:
        writer = csv.DictWriter(f, fieldnames=dict.fromkeys(k for r in rows for k in r), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
