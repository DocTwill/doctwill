"""Validate the paired cohort by digest and count packet limitations separately from retrieval accuracy."""

import argparse
import csv
from collections import Counter
from pathlib import Path


def read(path):
    with path.open(newline="", encoding="utf8") as f:
        return list(csv.DictReader(f))


def identity(r):
    return (r["group"], r["format"], r["sha256"])


def summarize(rows, witness):
    seen = Counter(identity(r) for r in witness)
    if not seen:
        raise ValueError("Empty cohort")
    outputs = []
    for budget in (2048, 4096):
        group = [r for r in rows if int(r["budget"]) == budget]
        if Counter(identity(r) for r in group) != seen:
            raise ValueError(f"Source or multiplicity changed at {budget}")
        for fmt in ["all", *sorted({r["format"] for r in group})]:
            selected = [r for r in group if fmt == "all" or r["format"] == fmt]
            statuses = Counter(r["status"] for r in selected)
            result = {"budget": budget, "format": fmt, "files": len(selected)}
            for key in ("ok", "partial", "needs_ocr", "empty", "failed", "limit", "unsupported", "exception"):
                result["status_" + key] = statuses[key]
            result["with_chunks"] = sum(int(r["chunks"]) > 0 for r in selected)
            result["max_tokens"] = max(int(r["peak"]) for r in selected)
            for key in (
                "chunks",
                "empty",
                "uncited",
                "over",
                "distinct",
                "split",
                "omitted_packets",
                "omitted_nodes",
                "missing_context",
                "clipped",
                "fragments",
                "incomplete",
            ):
                result[key] = sum(int(r[key]) for r in selected)
            result["affected_files"] = sum(
                any(int(r[k]) for k in ("omitted_packets", "missing_context", "clipped", "fragments"))
                for r in selected
            )
            outputs.append(result)
    if len(rows) != 2 * len(witness):
        raise ValueError("Unexpected budget")
    return outputs


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("paired", type=Path)
    cli.add_argument("files", type=Path)
    cli.add_argument("out", type=Path)
    args = cli.parse_args()
    rows = summarize(read(args.paired), read(args.files))
    with args.out.open("w") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    for row in rows:
        if row["format"] == "all":
            print(row)
