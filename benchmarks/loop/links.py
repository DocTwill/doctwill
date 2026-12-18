"""Compare cross-page table links on labelled papers with the committed pairs, dev papers by default.

  python -I benchmarks/loop/links.py PAPERS OUT.csv [--split dev|held|all] [--jobs 8]

PAPERS is the papers folder made by: python benchmarks/local_data.py view field FOLDER
A false link joins two different tables, so it costs more than a missed one.
"""

import argparse
import csv
import json
import sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BASE / "complete"))
from pages import inspect
from pubtables import annotations

FIELDS = [
    "paper",
    "first",
    "second",
    "truth",
    "status",
    "both_text",
    "both_tables",
    "graph_link",
    "caption_candidate",
    "native_endpoints",
    "signal",
]


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("papers", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--split", choices=("dev", "held", "all"), default="dev")
    cli.add_argument("--jobs", type=int, default=8)
    a = cli.parse_args()
    gold = dict(annotations(a.papers, "cross-page-table-pairs"))
    papers = [json.loads(line) for line in (BASE / "complete/papers.jsonl").read_text().splitlines()]
    papers = [
        r
        for r in papers
        if r["status"] == "ready" and (a.split == "all" or (r["sha256"][0] in "0123") == (a.split == "dev"))
    ]
    with ProcessPoolExecutor(a.jobs) as pool:
        results = pool.map(inspect, [(a.papers, r, gold[r["id"]]) for r in papers])
        new = [dict(zip(FIELDS, map(str, row), strict=True)) for pairs, _ in results for row in pairs]
    with a.out.open("w", newline="") as f:
        writer = csv.DictWriter(f, FIELDS, lineterminator="\n")
        writer.writeheader()
        writer.writerows(new)
    with (BASE / "complete/results/pairs.csv").open(newline="") as f:
        recorded = {(r["paper"], r["first"], r["second"]): r for r in csv.DictReader(f)}
    old = [recorded[r["paper"], r["first"], r["second"]] for r in new]
    for name, pairs in (("baseline", old), ("candidate", new)):
        c = Counter((r["truth"], r["graph_link"]) for r in pairs)
        signals = Counter(r["signal"] or "-" for r in pairs if r["graph_link"] == "1")
        print(
            f"{name:9} {len(papers)} papers, true links {c['1', '1']} of {c['1', '1'] + c['1', '0']},"
            f" false links {c['0', '1']} of {c['0', '1'] + c['0', '0']}, {dict(signals)}"
        )
    for before, r in zip(old, new, strict=True):
        if before["graph_link"] != r["graph_link"]:
            kind = "gained" if r["truth"] == r["graph_link"] else "LOST"
            print(
                f"  {kind} {r['paper']} pages {r['first']}-{r['second']}, truth {r['truth']}, {r['signal']}"
            )


if __name__ == "__main__":
    main()
