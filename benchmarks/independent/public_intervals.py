"""95% intervals for the scores of opendataloader-bench and ParseBench 2, and for the lead of one reader over another.

  python benchmarks/independent/public_intervals.py opendataloader OUT                  OUT of opendataloader_bench.py
  python benchmarks/independent/public_intervals.py parsebench OUT/parsebench-2         OUT of parsebench2.py

The files are drawn again 10,000 times with replacement, the same draw for every reader, and each draw is scored with
the benchmark's own formula. What is drawn is a document: where the names of ParseBench's files show that several pages
come from one document, these pages stay together, because pages of one report look alike. Each subset is drawn on its
own. The first number is the benchmark's own score, and the script stops if its own sum differs from it.

A difference whose interval holds 0 may be chance. The intervals say how much the choice of the files matters. They say
nothing about other kinds of files.
"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

import numpy as np

SEED, DRAWS = 20261222, 10_000
MEANS = {"overall": "overall_mean", "nid": "nid_mean", "teds": "teds_mean", "mhs": "mhs_mean"}


def document(name):
    """The name of the document that a page of ParseBench 2 comes from, as far as the file's name says it."""
    name = re.sub(r"--p\d+__\w+$", "", re.sub(r"_page1$", "", name))
    return re.sub(r"[_ -]*(?:page|p)[_ -]?\d+$", "", name) or name


def drawn(groups, lot):
    """For each draw, how often each case is in it: whole groups are drawn, as many as there are."""
    names = sorted(set(groups))
    at = np.array([names.index(g) for g in groups])
    times = lot.multinomial(len(names), [1 / len(names)] * len(names), size=DRAWS)
    return times[:, at].astype(np.float32)


def means(values, times=None):
    """The mean over the cases that have a value (NaN: the benchmark does not count this case), for each draw."""
    has = ~np.isnan(values)
    filled = np.where(has, values, 0).astype(np.float32)
    if times is None:
        return filled.sum() / has.sum()
    return times @ filled / np.maximum(times @ has.astype(np.float32), 1)


def ends(values):
    return np.quantile(values, [0.025, 0.975])


def table(title, full, draws, first, scale):
    """The scores of one column with their intervals, and the lead of `first` over each other reader."""
    print(f"\n{title}\n\n| reader | score | 95% interval | {first} minus this reader | 95% interval |")
    print("|---|---:|---:|---:|---:|")
    digits = 1 if scale == 100 else 3
    found = {}
    for reader in sorted(full, key=lambda r: -full[r]):
        low, high = scale * ends(draws[reader])
        gap = scale * (full[first] - full[reader])
        a, b = scale * ends(draws[first] - draws[reader])
        found[reader] = {
            "score": scale * full[reader],
            "interval": [low, high],
            "lead": gap,
            "lead_interval": [a, b],
        }
        lead = (
            "| |"
            if reader == first
            else f"{gap:+.{digits}f} | {a:+.{digits}f} to {b:+.{digits}f} |"
            + (" may be chance" if a <= 0 <= b else "")
        )
        print(
            f"| {reader} | {scale * full[reader]:.{digits}f} | {low:.{digits}f} to {high:.{digits}f} | {lead}"
        )
    return found


def opendataloader(out):
    scores = json.loads((out / "scores.json").read_text())
    lot = np.random.default_rng(SEED)
    cases = {
        r: {
            d["document_id"]: d["scores"]
            for d in json.loads((out / r / "evaluation.json").read_text())["documents"]
        }
        for r in scores
    }
    names = sorted(cases["doctwill"])
    times = drawn(names, lot)
    found = {}
    for key, mean in MEANS.items():
        values = {
            r: np.array([np.nan if (v := cases[r][n][key]) is None else v for n in names], dtype=np.float64)
            for r in scores
        }
        for r in scores:
            if abs(means(values[r]) - scores[r][mean]) > 1e-6:
                raise SystemExit(f"{r} {key}: {means(values[r])} here, {scores[r][mean]} in the scores")
        full = {r: scores[r][mean] for r in scores}
        found[key] = table(key, full, {r: means(values[r], times) for r in scores}, "doctwill", 1)
    return found


def parsebench(out):
    scores = {
        p.parent.name: json.loads(p.read_text())
        for p in sorted((out / "_score").glob("*/_next_score.json"))
        if (out / "text" / p.parent.name).is_dir()
    }
    lot, times, names = np.random.default_rng(SEED), {}, {}
    full, draws = {}, {}
    slots = {
        (s["subset"], s["metric"])
        for score in scores.values()
        for d in score["dimensions"].values()
        for s in d["slots"]
    }
    value = {}
    for subset, metric in sorted(slots):
        for r in scores:
            path = out / subset / r / "_evaluation_report.json"
            cases = {
                c["test_id"]: next(
                    (float(m["value"]) for m in c["metrics"] if m["metric_name"] == metric), np.nan
                )
                for c in json.loads(path.read_text())["per_example_results"]
            }
            names.setdefault(subset, sorted(cases))
            if sorted(cases) != names[subset]:
                raise SystemExit(f"{r} {subset}: {len(cases)} cases, {len(names[subset])} expected")
            value[r, subset, metric] = np.array([cases[n] for n in names[subset]])
    for subset in sorted(names):
        groups = [document(n.rsplit("/", 1)[-1]) for n in names[subset]]
        times[subset] = drawn(groups, lot)
        print(f"{subset}: {len(groups)} cases from {len(set(groups))} documents")
    for r, score in scores.items():
        parts = {}
        for name, d in score["dimensions"].items():
            total, spread = 0, np.zeros(DRAWS)
            for s in d["slots"]:
                own = means(value[r, s["subset"], s["metric"]])
                if abs(own - s["score"]) > 1e-6:
                    raise SystemExit(
                        f"{r} {s['subset']} {s['metric']}: {own} here, {s['score']} in the score"
                    )
                total += s["weight"] * own
                spread += s["weight"] * means(value[r, s["subset"], s["metric"]], times[s["subset"]])
            parts[name] = (total, spread)
        parts["overall"] = tuple(sum(p[i] for p in parts.values()) / len(parts) for i in (0, 1))
        if abs(parts["overall"][0] - score["next_score"]) > 1e-6:
            raise SystemExit(f"{r}: {parts['overall'][0]} here, {score['next_score']} in the score")
        for name, (total, spread) in parts.items():
            full.setdefault(name, {})[r], draws.setdefault(name, {})[r] = total, spread
    first = next(r for r in scores if r.startswith("doctwill"))
    order = ["overall", *(n for n in full if n != "overall")]
    return {name: table(name, full[name], draws[name], first, 100) for name in order}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("benchmark", choices=("opendataloader", "parsebench"))
    p.add_argument("out", type=Path)
    a = p.parse_args()
    found = {"opendataloader": opendataloader, "parsebench": parsebench}[a.benchmark](a.out)
    (a.out / "intervals.json").write_text(json.dumps(found, indent=1) + "\n")


if __name__ == "__main__":
    main()
