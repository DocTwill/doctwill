"""Matched-file estimates over the public cohort. No model calls."""

import argparse
import csv
import gzip
import hashlib
import statistics
from collections import defaultdict
from pathlib import Path

import numpy as np


def compare(by_engine, primary, stratum):
    first = by_engine[primary]
    for name, cases in sorted(by_engine.items()):
        if name == primary:
            continue
        if set(cases) != set(first):
            raise ValueError("Unpaired inventory")
        diffs = []
        ratios = []
        readable = 0
        for f in sorted(first):
            a, b = first[f], cases[f]
            if a["facts"] != b["facts"]:
                raise ValueError("Unequal source probes")
            if "not_applicable" in {a["state"], b["state"]}:
                continue
            diffs.append((int(a["matched"] or 0) - int(b["matched"] or 0)) / int(a["facts"]) * 100)
            readable += int(a["state"] == b["state"] == "observable")
            if (
                primary == "doctwill"
                and a["state"] in {"observable", "unobservable"}
                and b["state"] in {"observable", "unobservable"}
                and float(a["ms"] or 0) > 0
                and float(b["ms"] or 0) > 0
            ):
                ratios.append(float(b["ms"]) / float(a["ms"]))
        if not diffs:
            continue
        low = high = ""
        if len(diffs) >= 10:
            seed = int(hashlib.sha256(repr(stratum).encode()).hexdigest()[:16], 16)
            rng = np.random.default_rng(seed)
            samples = rng.choice(np.asarray(diffs), size=(2000, len(diffs)), replace=True).mean(axis=1)
            low, high = map(float, np.quantile(samples, [0.025, 0.975]).round(4))
        yield {
            "format": stratum[0],
            "facet": stratum[1],
            "primary": primary,
            "other": name,
            "files": len(diffs),
            "both_observable": readable,
            "wins": sum(d > 0 for d in diffs),
            "ties": diffs.count(0),
            "losses": sum(d < 0 for d in diffs),
            "mean_delta_pp": round(statistics.mean(diffs), 4),
            "lower_95_pp": low,
            "upper_95_pp": high,
            "speed_pairs": len(ratios),
            "median_other_over_primary_ms": round(statistics.median(ratios), 4) if ratios else "",
        }


def build(folder, primary):
    groups = defaultdict(lambda: defaultdict(dict))
    with gzip.open(folder / "files.csv.gz", "rt") as handle:
        for r in csv.DictReader(handle):
            if r["cohort"] == "public":
                groups[r["format"], r["facet"]][r["engine"]][r["file"]] = r
    rows = [item for k, v in sorted(groups.items()) for item in compare(v, primary, k)]
    if not rows:
        raise ValueError("No applicable public pairs")
    with (folder / "paired-public.csv").open("w", newline="") as handle:
        writer = csv.DictWriter(handle, list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    print(len(rows), "public paired estimates")
    if primary != "doctwill":
        separate = []
        for key, v in sorted(groups.items()):
            for split, prefix in (("development", "0123"), ("remaining", "456789abcdef")):
                pair = {
                    engine: {name: r for name, r in v[engine].items() if name[0] in prefix}
                    for engine in (primary, "doctwill")
                }
                if not pair[primary]:
                    continue
                for row in compare(pair, primary, (*key, split)):
                    aggregate = {
                        f"{engine}_matched": sum(int(r["matched"] or 0) for r in cases.values())
                        for engine, cases in pair.items()
                    }
                    facts = sum(int(r["facts"]) for r in pair[primary].values())
                    separate.append({"split": split, **row, "facts": facts, **aggregate})
        if separate:
            with (folder / "paired-prefix.csv").open("w", newline="") as f:
                writer = csv.DictWriter(f, list(separate[0]), lineterminator="\n")
                writer.writeheader()
                writer.writerows(separate)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("folder", type=Path, nargs="?", default=Path(__file__).parent / "results")
    p.add_argument("--primary", default="doctwill")
    a = p.parse_args()
    build(a.folder, a.primary)
