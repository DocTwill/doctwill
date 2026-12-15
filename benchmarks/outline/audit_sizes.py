"""Check packet scope on independently located schema pages."""

import argparse
import csv
import json
import re
import zlib
from pathlib import Path

from corpus import ROOT, rows


def audit(root, budget):
    labels = rows(ROOT / "taiwan.jsonl")
    oracle = {}
    for q in labels:
        if oracle.setdefault(q["page"], q["code"]) != q["code"]:
            raise ValueError("Ambiguous reference page")
    codes = set(oracle.values())
    count = sum(
        len(json.loads(zlib.decompress(f.read_bytes()))["chunks"]) for f in (root / "context").glob("*.z")
    )
    for mode in ("context",):
        chunks = json.loads(zlib.decompress((root / mode / "twmig.z").read_bytes()))["chunks"]
        matching = missing = conflict = 0
        covered = set()
        for c in chunks:
            (page,) = c["pages"]
            if page not in oracle:
                continue
            covered.add(page)
            hints = set(re.findall(r"(?<![A-Z0-9])[A-Z]\d{4}(?![A-Z0-9])", " ".join(c["inherited"]))) & codes
            if not hints:
                missing += 1
            elif hints == {oracle[page]}:
                matching += 1
            else:
                conflict += 1
        yield (budget, mode, count, len(covered), matching, missing, conflict)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("dest", type=Path)
    p.add_argument("budgets", type=int, nargs="+")
    args = p.parse_args()
    data = [r for b in sorted(set(args.budgets)) for r in audit(args.root / f"size{b}", b)]
    with args.dest.open("w") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(
            [
                "budget",
                "mode",
                "chunks",
                "schema_pages",
                "matching_code",
                "no_code",
                "conflicting_code",
            ]
        )
        writer.writerows(data)
