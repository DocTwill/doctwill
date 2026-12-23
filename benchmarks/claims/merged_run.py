"""The run of rule 15 of CONDITIONS-032.md, in parts that can go on where they stopped.

    python -I benchmarks/claims/merged_run.py pairs LIST OUT [--shard 0/8]
        LIST: `sha256 TAB format TAB path` a line; OUT gets one JSON row a file: its pairs, its false pairs, and what the
        four copies of its own tables make of them (merged_cells.py)

    python -I benchmarks/claims/merged_run.py tables LIST OUT PAIRS... [--shard 0/8]
        how many tables of each file hold at least one of its pairs

    python -I benchmarks/claims/merged_run.py scitsr FOLDER OUT
        the lists of SciTSR's test part (FOLDER/pdf, FOLDER/structure): OUT/labels.tsv for `pairs`, OUT/pdf.tsv for
        merged_read.py, OUT/papers.tsv with sha256 TAB paper; each file under the hash of its PDF

    python -I benchmarks/claims/merged_run.py score PAIRS OUT READER FORM LEDGER TEXTS [--shard 0/8] [--titles]
            [--without-arrows]
        LEDGER: JSON rows with sha256, status and text_sha; TEXTS/XX/TEXT_SHA.gz the outputs; FORM: markdown, passages or
        structured. OUT gets one JSON row a file: which pairs are kept, which false pairs appear, strict and lenient.
        --titles: in the generous reading of titles (merged_titles.py)
        --without-arrows: an arrow is a sign like any other, as in the rule of 0.3.2 (see CONDITIONS-040.md)

A row that is there already is not made again. A file on which the program itself fails, or needs longer than --seconds,
gets a row with "error": it is no zero for a reader.
"""

from __future__ import annotations

import argparse
import ctypes
import fcntl
import gc
import gzip
import hashlib
import json
import re
import signal
import sys
import time
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from merged_cells import file_pairs, grids, places, ties, without_arrows
from merged_titles import generous
from merged_truth import Pair, holding, tables

READ = ("ok", "partial")  # states of a reading that gave a text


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


def whole(path):
    """Cut off a last line that a stopped run did not finish."""
    with path.open("r+b") as f:
        raw = f.read()
        if raw and not raw.endswith(b"\n"):
            f.truncate(raw.rfind(b"\n") + 1)


def late(*_):
    raise TimeoutError("over the time limit")


def trim():
    """Give the memory of a large file back, so that many shards fit beside each other."""
    gc.collect()
    if hasattr(libc := ctypes.CDLL(None), "malloc_trim"):
        libc.malloc_trim(0)


def rows_of(options, jobs):
    """Write one row for each (sha256, format, function that fills it) that has none yet."""
    out = Path(f"{options.out}.{options.shard.replace('/', '-')}")
    signal.signal(signal.SIGALRM, late)
    with out.open("a", encoding="utf-8") as f:
        try:
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            sys.exit(f"{out}: another run writes these rows")
        whole(out)
        known = done(out)
        for sha, fmt, fill in jobs:
            if sha in known or not mine(sha, options.shard):
                continue
            start, row = time.time(), {"sha256": sha, "format": fmt}
            signal.alarm(options.seconds)
            try:
                fill(row)
            except Exception as e:  # noqa: BLE001 - a file on which the program fails is a row of its own
                row = {"sha256": sha, "format": fmt, "error": f"{type(e).__name__}: {e}"[:300]}
            signal.alarm(0)
            row["seconds"] = round(time.time() - start, 3)
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
            f.flush()
            if row["seconds"] > 2:
                trim()


def pairs_of(options):
    def job(path, fmt):
        def fill(row):
            tally = Counter()
            good, bad, found, seen = file_pairs(path, fmt, tally)
            row |= {"tables": len(found), "merges": sum(x.h * x.w > 1 for t in found for x in t.cells)}
            row |= {"pairs": [p.row() for p in good], "false": [p.row() for p in bad], "tally": dict(tally)}
            if good:
                row["copies"] = seen

        return fill

    lines = (line.split("\t") for line in Path(options.list).read_text(encoding="utf-8").splitlines())
    rows_of(options, ((sha, fmt, job(path, fmt)) for sha, fmt, path in lines))


def tables_of(options):
    held = {}
    for path in options.pairs:
        with Path(path).open(encoding="utf-8") as f:
            held |= {
                row["sha256"]: {p[5] for p in row["pairs"]} for row in map(json.loads, f) if row.get("pairs")
            }

    def job(sha, path, fmt):
        def fill(row):
            row["tables"] = holding(tables(path, fmt), held[sha])

        return fill

    lines = (line.split("\t") for line in Path(options.list).read_text(encoding="utf-8").splitlines())
    rows_of(options, ((sha, fmt, job(sha, path, fmt)) for sha, fmt, path in lines if sha in held))


def scitsr(options):
    folder, lists = Path(options.folder), {"labels": [], "pdf": [], "papers": []}
    for path in sorted((folder / "pdf").glob("*.pdf")):
        sha = hashlib.sha256(path.read_bytes()).hexdigest()
        lists["labels"].append((sha, "scitsr", (folder / "structure" / f"{path.stem}.json").resolve()))
        lists["pdf"].append((sha, "pdf", path.resolve()))
        lists["papers"].append((sha, re.sub(r"v\d+\.\d+$", "", path.stem)))
    Path(options.out).mkdir(parents=True, exist_ok=True)
    for name, rows in lists.items():
        text = "".join("\t".join(map(str, row)) + "\n" for row in rows)
        (Path(options.out) / f"{name}.tsv").write_text(text, encoding="utf-8")


def score(options):
    ledger = {}
    with Path(options.ledger).open(encoding="utf-8") as f:
        for line in f:
            row = json.loads(line)
            ledger[row["sha256"]] = row["status"], row.get("text_sha")

    def job(known):
        def fill(row):
            good, bad = [Pair.of(p) for p in known["pairs"]], [Pair.of(p) for p in known["false"]]
            status, text = ledger.get(known["sha256"], ("missing", None))
            row |= {"reader": options.reader, "status": status}
            hits = []
            if status in READ and text:
                body = gzip.decompress((Path(options.texts) / text[:2] / f"{text}.gz").read_bytes())
                body = body.decode("utf-8", "replace")
                if options.titles:
                    body = generous(body, options.form)
                if options.without_arrows:
                    body = without_arrows(body, options.form)
                hits = places(grids(body, options.form), good, bad)
            for name, lenient in (("", False), ("lenient ", True)):
                kept, false = ties(hits, good, bad, lenient=lenient)
                row[name + "kept"] = "".join("01"[x] for x in kept)
                row[name + "false"] = "".join("01"[x] for x in false)

        return fill

    with Path(options.pairs).open(encoding="utf-8") as f:
        found = (json.loads(line) for line in f)
        rows_of(options, ((x["sha256"], x["format"], job(x)) for x in found if x.get("pairs")))


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parts = parser.add_subparsers(required=True)
    p = parts.add_parser("pairs")
    p.add_argument("list")
    p.add_argument("out")
    p.set_defaults(run=pairs_of)
    n = parts.add_parser("tables")
    n.add_argument("list")
    n.add_argument("out")
    n.add_argument("pairs", nargs="+")
    n.set_defaults(run=tables_of)
    t = parts.add_parser("scitsr")
    t.add_argument("folder")
    t.add_argument("out")
    t.set_defaults(run=scitsr)
    s = parts.add_parser("score")
    for name in ("pairs", "out", "reader", "form", "ledger", "texts"):
        s.add_argument(name)
    s.add_argument("--titles", action="store_true")
    s.add_argument("--without-arrows", action="store_true")
    s.set_defaults(run=score)
    for x in (p, n, s):
        x.add_argument("--shard", default="0/1")
        x.add_argument("--seconds", type=int, default=600)
    options = parser.parse_args()
    options.run(options)


if __name__ == "__main__":
    main()
