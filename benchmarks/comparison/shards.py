"""Partition unmeasured inputs by size, without selecting on a score. Preserve all completed attempts."""

import argparse
import json
from pathlib import Path

SHARDED = ("docling", "markitdown", "pymupdf4llm")


def split(files, measurements, dest, count):
    rows = list(map(json.loads, (files / "manifest.jsonl").read_text().splitlines()))
    for name in SHARDED:
        done = [
            r["file"]
            for p in (measurements / name).glob("worker-*.jsonl")
            for r in map(json.loads, p.read_text().splitlines())
        ]
        if len(set(done)) != len(done):
            raise ValueError(name)
        skip = set(done)
        cases = [r for r in rows if (name != "pymupdf4llm" or r["format"] == "pdf") and r["file"] not in skip]
        cases.sort(key=lambda r: (r["format"], -r["bytes"], r["file"]))
        print(name, len(rows), len(skip), len(cases))
        for i in range(count):
            path = dest / str(i) / name
            path.mkdir(exist_ok=True, parents=True)
            with (path / "manifest.jsonl").open("x") as f:
                for row in cases[i::count]:
                    print(json.dumps(row, sort_keys=True), file=f)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("data", type=Path)
    cli.add_argument("receipts", type=Path)
    cli.add_argument("dest", type=Path)
    cli.add_argument("--count", type=int, default=3)
    a = cli.parse_args()
    split(a.data, a.receipts, a.dest, a.count)
