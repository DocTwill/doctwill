"""Two readers on the same generated pages: the units that each keeps and the other breaks, by paint order.

  python -I benchmarks/order/compare.py OLD.jsonl NEW.jsonl [--examples N]

A unit that the new reader breaks and the old one keeps is a break; the other way round it is a mend.
Every unit is counted under the paint orders of its page; a page with none of them is plain. The goals:
in each paint order the new reader breaks no more units than it mends, and none where it mends none;
on plain pages it breaks none; over all pages it breaks at most one unit in a thousand.
"""

import argparse
import collections
import importlib.util
import json
import sys
from pathlib import Path


def _generator():
    # Other benchmarks have a module named pages too, so this one is loaded by its path.
    path = Path(__file__).resolve().with_name("pages.py")
    spec = importlib.util.spec_from_file_location("order_pages", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ORDERS = _generator().ORDERS


def load(path):
    out = {}
    with open(path) as f:
        for line in f:
            record = json.loads(line)
            out[record["case"]] = record
    return out


def kinds(record):
    """The paint orders of a page, its writer, or plain."""
    features = set(record["features"])
    orders = [f for f in ORDERS if f in features]
    if record.get("writer") == "office":
        return ["office"]
    return orders or ["plain"]


def compare(old, new):
    rows = collections.defaultdict(lambda: collections.Counter())
    examples = collections.defaultdict(list)
    for case in sorted(set(old) & set(new)):
        o, n = old[case], new[case]
        if o.get("error") or n.get("error"):
            for k in kinds(n):
                rows[k]["errors"] += 1
            continue
        broken_new = {b["i"]: b for b in n["breaks"]}
        broken_old = {b["i"]: b for b in o["breaks"]}
        breaks = [i for i in broken_new if i not in broken_old]
        mends = [i for i in broken_old if i not in broken_new]
        groups = kinds(n) + ["all"]
        groups += [f for f in n["features"] if f.startswith(("font:", "size:", "script:", "cols"))]
        for k in groups:
            row = rows[k]
            row["pages"] += 1
            row["units"] += n["units"]
            row["breaks"] += len(breaks)
            row["mends"] += len(mends)
            row["both"] += len(set(broken_new) & set(broken_old))
            row["pages with breaks"] += bool(breaks)
        for i in breaks:
            b = broken_new[i]
            key = (b["kind"], b["why"])
            if len(examples[key]) < 50:
                examples[key].append(case)
    return rows, examples


def goals(rows):
    out = []
    for k, row in sorted(rows.items()):
        if k in ("all", "plain") or ":" in k or k.startswith("cols"):
            continue
        ok = row["breaks"] <= row["mends"] and (row["mends"] > 0 or row["breaks"] == 0)
        out.append((f"{k}: breaks {row['breaks']} <= mends {row['mends']}", ok))
    plain = rows.get("plain", collections.Counter())
    out.append((f"plain pages: breaks {plain['breaks']} == 0", plain["breaks"] == 0))
    total = rows["all"]
    out.append(
        (
            f"all: breaks {total['breaks']} <= units {total['units']} / 1000",
            total["breaks"] * 1000 <= total["units"],
        )
    )
    return out


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("old")
    cli.add_argument("new")
    cli.add_argument("--examples", type=int, default=0, help="cases of each kind of break to print")
    a = cli.parse_args()
    rows, examples = compare(load(a.old), load(a.new))
    head = ("pages", "units", "breaks", "mends", "both", "pages with breaks", "errors")
    print(f"{'kind':<24}" + "".join(f"{h.split()[0]:>12}" for h in head))
    order = ["all", "plain", *ORDERS, "office"]
    for k in order + sorted(k for k in rows if k not in order):
        if k in rows:
            print(f"{k:<24}" + "".join(f"{rows[k][h]:>12d}" for h in head))
    print()
    failed = 0
    for text, ok in goals(rows):
        print(("met   " if ok else "MISSED") + "  " + text)
        failed += not ok
    if a.examples:
        print()
        for (kind, why), cases in sorted(examples.items(), key=lambda kv: -len(kv[1])):
            print(f"{kind:8} {why:12} {len(cases):4}+ cases, e.g. {cases[: a.examples]}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
