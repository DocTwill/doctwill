"""Separate missing tokens in exported text, missing joined evidence and ranking misses."""

import argparse
import csv
from collections import Counter, defaultdict
from pathlib import Path

from capture import BUDGETS
from evaluate import hit, normalized, save
from texts import dataset


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("results", type=Path)
    a = parser.parse_args()
    with (a.results / "scores.csv").open() as f:
        ranks = {
            (r["group"], r["sha"], r["format"], int(r["budget"]), int(r["qid"])): int(r["top5"])
            for r in csv.DictReader(f)
            if r["mode"] == "graph"
        }
    tally = defaultdict(Counter)
    for d in dataset(a.root):
        group = d["group"]
        for budget in BUDGETS:
            rows = [(d["sha"], *c) for c in d["chunks"].get(str(budget), ())]
            counts = tally[group, d["format"], budget]
            words = Counter(normalized(" ".join(c[1] for c in rows)).split())
            counts["files"] += 1
            if not rows:
                counts["empty"] += 1
            for i, q in enumerate(d["queries"]):
                counts["n"] += 1
                matched = any(hit(d, q, c, True) for c in rows)
                found = ranks[group, d["sha"], d["format"], budget, i]
                if found and not matched:
                    raise ValueError("Inconsistent rank")
                if found:
                    counts["top5"] += 1
                elif matched:
                    counts["rank"] += 1
                elif group in ("public", "fixture", "protocol", "converted"):
                    wanted = Counter((q["q"] + " " + " ".join(q["answer"])).split())
                    counts["not_joined" if wanted <= words else "missing"] += 1
                else:
                    counts["no_match"] += 1
    keys = ["files", "empty", "n", "top5", "rank", "not_joined", "missing", "no_match"]
    save(
        a.results / "diagnostics.csv",
        "group format budget files empty probes top5 below5 terms_not_joined missing_terms other_no_match",
        [(*k, *(v[name] for name in keys)) for k, v in sorted(tally.items())],
    )
    for group in sorted({k[0] for k in tally}):
        print(group, dict(sum((v for k, v in tally.items() if k[0] == group and k[2] == 384), Counter())))


if __name__ == "__main__":
    main()
