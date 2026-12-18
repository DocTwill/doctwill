"""A made-up unseen set from development copies, to try the scoring of another set of files before the unseen set is
read (decided on 17 December 2026): its numbers must equal those of the frozen corpus for the same files.

  python -I trial.py set OUT [--per-format 40] [--seed 20261217]   OUT/files and OUT/sources.jsonl, as dist/unseen
  python -I trial.py same OURS THEIRS [--column ...]               the rows of OURS equal those of THEIRS, file by file

set draws, with a fixed seed, development files of the unseen set's five formats from the frozen corpus and links
them under their own names, with the corpus's group of each. same compares two CSV files of one scorer by file (and
reader, where the CSV has one): every row of OURS must have its twin in THEIRS with the same values in every column
but the named ones, which hold paths or times. It prints counts by format only, no value of a file.
"""

from __future__ import annotations

import argparse
import collections
import csv
import json
import random
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEV = frozenset("0123")
FORMATS = ("pdf", "docx", "pptx", "xlsx", "xlsm")  # the formats of the unseen set
SEED = 20261217


def make_set(out, frozen, per_format, seed):
    """OUT/files: links to `per_format` drawn development files of each format; OUT/sources.jsonl: their rows."""
    rows = [json.loads(s) for s in (frozen / "manifest.jsonl").read_text().split("\n") if s.strip()]
    chosen = []
    for fmt in FORMATS:
        pool = sorted(
            (r for r in rows if r["format"] == fmt and r["sha256"][0] in DEV), key=lambda r: r["file"]
        )
        chosen += random.Random(f"{seed}:{fmt}").sample(pool, min(per_format, len(pool)))
    (out / "files").mkdir(parents=True, exist_ok=False)
    for r in chosen:
        (out / "files" / r["file"]).symlink_to((frozen / "files" / r["file"]).resolve())
    keep = ("file", "sha256", "format", "bytes", "group")
    (out / "sources.jsonl").write_text(
        "".join(json.dumps({k: r[k] for k in keep}) + "\n" for r in sorted(chosen, key=lambda r: r["file"]))
    )
    return dict(collections.Counter(r["format"] for r in chosen))


def same(ours, theirs, ignore=()):
    """{format: {"same": n, "other": n, "missing": n}} of the rows of `ours` against their twins in `theirs`."""

    def keyed(path):
        with Path(path).open(newline="", encoding="utf-8") as f:
            found = list(csv.DictReader(f))
        reader = next((c for c in ("engine", "reader") if found and c in found[0]), None)
        return {(r["file"], r.get(reader, "")): r for r in found}

    mine, other = keyed(ours), keyed(theirs)
    counts = collections.defaultdict(collections.Counter)
    for key, row in mine.items():
        fmt = key[0].rsplit(".", 1)[-1]
        twin = other.get(key)
        if twin is None:
            counts[fmt]["missing"] += 1
            continue
        columns = (set(row) | set(twin)) - set(ignore)
        counts[fmt]["same" if all(row.get(c) == twin.get(c) for c in columns) else "other"] += 1
    return {f: {k: c[k] for k in ("same", "other", "missing")} for f, c in sorted(counts.items())}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    s = sub.add_parser("set")
    s.add_argument("out", type=Path)
    s.add_argument("--per-format", type=int, default=40)
    s.add_argument("--seed", type=int, default=SEED)
    s.add_argument("--frozen", type=Path, help="the frozen corpus folder (default: the data's)")
    c = sub.add_parser("same")
    c.add_argument("ours", type=Path)
    c.add_argument("theirs", type=Path)
    c.add_argument("--ignore", nargs="*", default=[], help="columns that hold paths or times")
    a = p.parse_args()
    if a.command == "set":
        sys.path[:0] = [str(HERE.parent)]
        from local_data import root

        print(
            json.dumps(
                make_set(a.out, a.frozen or root() / "benchmark-0.2.0.dev7/corpus", a.per_format, a.seed)
            )
        )
    else:
        found = same(a.ours, a.theirs, a.ignore)
        print(json.dumps(found))
        if any(c["other"] or c["missing"] for c in found.values()) or not found:
            sys.exit(1)


if __name__ == "__main__":
    main()
