"""Compare two damage runs on identical copies. Counts are per copy, across both APIs."""

import argparse
import csv
import json
from collections import Counter, defaultdict
from pathlib import Path

APIS = ("load", "ingest")
FLAGS = ("died", "slow", "growth", "memory", "exception", "panic", "new", "silent")
COLUMNS = ("cases", *FLAGS, "refused")


def growth(rows, api):
    """Flag sustained increases in CPU per input byte across successful prefixes.

    Refusing a truncated file early is not comparable to reading it in full.
    This signal warrants a paired scaling test. It cannot prove complexity.
    """
    costs = []
    for kind in ("cut-10", "cut-50", "cut-90", "good"):
        if kind not in rows:
            return False
        row = rows[kind]
        r = row[api]
        if not row["size"] or r["status"] not in ("ok", "partial") or not r.get("words"):
            return False
        costs.append(r["cpu"] / row["size"])
    return (
        rows["good"][api]["cpu"] >= 0.05
        and costs[3] > 2 * costs[0]
        and costs[3] > costs[2] > costs[1] > costs[0]
    )


def read(path):
    rows = {}
    by_file = defaultdict(dict)
    with path.open() as records:
        for line in records:
            row = json.loads(line)
            file, kind = row["file"], row["kind"]
            if kind == "generation-error":
                raise ValueError(f"{file} cannot be mutated: {row['error']}")
            if kind in by_file[file]:
                raise ValueError(f"repeated case {file} {kind}")
            by_file[file][kind] = row
            rows[file, kind] = row
    for cases in by_file.values():
        for api in APIS:
            if growth(cases, api):
                cases["cut-90"][api]["flags"].append("growth")
    return rows


def flags(row):
    issues = set().union(*(row[api]["flags"] for api in APIS))
    if row["load"]["status"] == "document-error" or row["ingest"]["status"] in (
        "failed",
        "unsupported",
        "limit",
    ):
        issues.add("refused")
    return issues


def pair(old, new):
    if old.keys() != new.keys():
        raise ValueError("different cases")
    for key, before in old.items():
        after = new[key]
        if before["sha256"] != after["sha256"]:
            raise ValueError(f"different bytes for {key}")
        yield before, after


def table(rows, fields):
    groups = defaultdict(lambda: (Counter(), Counter()))
    for before, after in rows:
        if before["kind"] == "good":
            continue
        group = tuple(before[f] for f in fields)
        for row, counts in zip((before, after), groups[group], strict=True):
            counts.update(flags(row) | {"cases"})
    for label, (left, right) in sorted(groups.items()):
        yield [*label, right["cases"], *(f"{left[k]}/{right[k]}" for k in COLUMNS[1:])]


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("baseline", type=Path)
    cli.add_argument("candidate", type=Path)
    cli.add_argument("--matrix", type=Path, help="write format × kind CSV")
    args = cli.parse_args()
    rows = list(pair(read(args.baseline), read(args.candidate)))
    if args.matrix:
        with args.matrix.open("w", newline="") as out:
            writer = csv.writer(out)
            writer.writerow(["format", "kind", *COLUMNS])
            writer.writerows(table(rows, ("format", "kind")))
    print("Counts per copy, before/after. A copy can have more than one flag.")
    for key in ("format", "kind"):
        print(key, *COLUMNS)
        for row in table(rows, (key,)):
            print(*row)
    print("total", *next(table(rows, ())))
    for label, ref in [("good", True), ("damaged", False)]:
        cases = [(flags(a), flags(b)) for a, b in rows if (a["kind"] == "good") == ref]
        print(label, len(cases), "removed / added")
        for flag in COLUMNS[1:]:
            print(flag, sum(flag in a - b for a, b in cases), sum(flag in b - a for a, b in cases))


if __name__ == "__main__":
    main()
