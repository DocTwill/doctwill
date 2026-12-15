"""Check packet scope on independently located schema pages and count multi-window inputs."""

import argparse
import csv
import json
import re
import zlib
from pathlib import Path

import numpy as np
from corpus import ROOT, rows


def audit(root, budget):
    labels = rows(ROOT / "taiwan.jsonl")
    oracle = {}
    for q in labels:
        if oracle.setdefault(q["page"], q["code"]) != q["code"]:
            raise ValueError("Ambiguous reference page")
    codes = set(oracle.values())
    windowed = count = 0
    for item in rows(ROOT / "manifest.jsonl"):
        if item["split"] == "qa":
            continue
        name = Path(item["file"]).stem
        with np.load(root / "vectors" / "context" / (name + ".npz")) as data:
            assert not int(data["truncated"])
            assert not int(data.get("windowed", 0)) or int(data["pool_version"]) == 1
            matrix = data["embeddings"]
            assert np.allclose(np.linalg.norm(matrix, axis=1), 1.0, atol=1e-5)
            count += len(matrix)
            windowed += int(data.get("windowed", 0))
    for mode in ("context", "reviewed_context"):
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
        yield (budget, mode, count, windowed, len(covered), matching, missing, conflict)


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
                "multi_window",
                "schema_pages",
                "matching_code",
                "no_code",
                "conflicting_code",
            ]
        )
        writer.writerows(data)
