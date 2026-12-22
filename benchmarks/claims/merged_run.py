"""The run of rule 15 of CONDITIONS-032.md, in parts that can go on where they stopped.

    python -I benchmarks/claims/merged_run.py pairs LIST OUT [--shard 0/8]
        LIST: `sha256 TAB format TAB path` a line; OUT gets one JSON row a file: its pairs, its false pairs, and what the
        four copies of its own tables make of them (merged_cells.py)

    python -I benchmarks/claims/merged_run.py score PAIRS OUT READER FORM LEDGER TEXTS [--shard 0/8]
        LEDGER: JSON rows with sha256, status and text_sha; TEXTS/XX/TEXT_SHA.gz the outputs; FORM: markdown, passages or
        structured. OUT gets one JSON row a file: which pairs are kept, which false pairs appear, strict and lenient

A row that is there already is not made again.
"""

from __future__ import annotations

import argparse
import gzip
import json
import sys
import time
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from merged_cells import COPIES, file_pairs, grids, markdown_grids, shares, ties  # noqa: E402
from merged_truth import Pair  # noqa: E402


def mine(name, shard):
    i, n = map(int, shard.split("/"))
    return int(name[:8], 16) % n == i


def done(path):
    out = set()
    if path.exists():
        with path.open(encoding="utf-8") as f:
            for line in f:
                if line.endswith("\n"):
                    out.add(json.loads(line)["sha256"])
    return out


def pairs_of(options):
    out = Path(f"{options.out}.{options.shard.replace('/', '-')}")
    known = done(out)
    with out.open("a", encoding="utf-8") as f:
        for line in Path(options.list).read_text(encoding="utf-8").splitlines():
            sha, fmt, path = line.split("\t")
            if sha in known or not mine(sha, options.shard):
                continue
            start, tally = time.time(), Counter()
            row = {"sha256": sha, "format": fmt}
            try:
                good, bad, found, texts = file_pairs(path, fmt, tally)
                row |= {"tables": len(found), "merges": sum(x.h * x.w > 1 for t in found for x in t.cells)}
                row |= {"pairs": [p.row() for p in good], "false": [p.row() for p in bad]}
                if good:
                    row["copies"] = {
                        n: shares(good, bad, *ties(markdown_grids(texts[n]), good, bad)) for n in COPIES
                    }
            except (MemoryError, RecursionError, Exception) as e:  # noqa: BLE001 - a broken file is a row of its own
                row["error"] = f"{type(e).__name__}: {e}"[:300]
            row |= {"tally": dict(tally), "seconds": round(time.time() - start, 3)}
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
            f.flush()


def score(options):
    ledger = {}
    with Path(options.ledger).open(encoding="utf-8") as f:
        for line in f:
            row = json.loads(line)
            ledger[row["sha256"]] = row["status"], row.get("text_sha")
    out = Path(f"{options.out}.{options.shard.replace('/', '-')}")
    known = done(out)
    with Path(options.pairs).open(encoding="utf-8") as f, out.open("a", encoding="utf-8") as to:
        for line in f:
            row = json.loads(line)
            sha = row["sha256"]
            if not row.get("pairs") or sha in known or not mine(sha, options.shard):
                continue
            start = time.time()
            good, bad = [Pair.of(p) for p in row["pairs"]], [Pair.of(p) for p in row["false"]]
            status, text = ledger.get(sha, ("missing", None))
            made = {"sha256": sha, "format": row["format"], "reader": options.reader, "status": status}
            groups = []
            if status == "ok" and text:
                body = gzip.decompress((Path(options.texts) / text[:2] / f"{text}.gz").read_bytes())
                groups = grids(body.decode("utf-8", "replace"), options.form)
            for name, lenient in (("", False), ("lenient ", True)):
                kept, false = ties(groups, good, bad, lenient=lenient)
                made[name + "kept"] = "".join("01"[x] for x in kept)
                made[name + "false"] = "".join("01"[x] for x in false)
            made["seconds"] = round(time.time() - start, 3)
            to.write(json.dumps(made) + "\n")
            to.flush()


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parts = parser.add_subparsers(required=True)
    p = parts.add_parser("pairs")
    p.add_argument("list")
    p.add_argument("out")
    p.set_defaults(run=pairs_of)
    s = parts.add_parser("score")
    for name in ("pairs", "out", "reader", "form", "ledger", "texts"):
        s.add_argument(name)
    s.set_defaults(run=score)
    for x in (p, s):
        x.add_argument("--shard", default="0/1")
    options = parser.parse_args()
    options.run(options)


if __name__ == "__main__":
    main()
