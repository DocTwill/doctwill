"""The made-up tables of rule 15 of CONDITIONS-032.md: 100 layouts, each as XLSX, DOCX, PPTX and ruled PDF.

    python -I benchmarks/claims/merged_made.py make FOLDER
        writes FOLDER/00.xlsx to 99.pdf, with the seeds of the rule, and 00.json, the table in the form of SciTSR

    python -I benchmarks/claims/merged_made.py list FOLDER
        prints `sha256 TAB format TAB path` for merged_read.py

    python -I benchmarks/claims/merged_made.py count FOLDER READER FORM LEDGER TEXTS OUT [--without-arrows]
        OUT gets one JSON row a file: how many of its merged cells are right, and whether the whole table is
        --without-arrows: an arrow is a sign like any other, as in the rule of 0.3.2 (see CONDITIONS-040.md)

A merged cell is right when the output keeps all its pairs and shows none of its false ones; a table is right when all its
merged cells are, and every text stands in its row and column. LEDGER and TEXTS are those of merged_read.py.
"""

from __future__ import annotations

import gzip
import hashlib
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from merged_cells import empty, file_pairs, grids, judged, without_arrows
from merged_truth import key, tables

HERE = Path(__file__).resolve().parent
COMMIT = "c593becd417061138c0c5f03b3b7baa8748b5b78"  # the one that put rule 15 on main
LAYOUTS = range(100)
FORMATS = ("xlsx", "docx", "pptx", "pdf")


def layout(n):
    """(rows, columns, cells), seed of layout n: the first 50 dense, the others financial tables."""
    for folder in (HERE.parent, HERE.parent / "engines"):
        sys.path.insert(0, str(folder))
    from merged_inputs import dense, ledger

    seed = int(hashlib.sha256(f"{COMMIT}|{n}".encode()).hexdigest(), 16)
    return (dense if n < 50 else ledger)(seed), seed


def label(data):
    """The table as a label file of SciTSR: first and last row and column of every cell."""
    names = ("start_row", "end_row", "start_col", "end_col")
    return {
        "cells": [
            {"id": i, "tex": text, "content": text.split()}
            | dict(zip(names, (r, r + h - 1, c, c + w - 1), strict=True))
            for i, (r, c, h, w, text) in enumerate(data[2])
        ]
    }


def make(folder):
    from merged_inputs import render, validate

    folder.mkdir(parents=True)
    for n in LAYOUTS:
        data, seed = layout(n)
        validate(data)
        (folder / f"{n:02d}.json").write_text(json.dumps(label(data)), encoding="utf-8")
        for fmt in FORMATS:
            render(folder / f"{n:02d}.{fmt}", data, seed)


def truth(folder, n, fmt):
    """(pairs, false pairs, the table): from the file's own XML, for a PDF from the label; both must be the same table."""
    named = folder / f"{n:02d}.json"
    path, kind = (named, "scitsr") if fmt == "pdf" else (folder / f"{n:02d}.{fmt}", fmt)
    good, bad, found, _ = file_pairs(path, kind)
    (table,), (told,) = found, tables(named, "scitsr")
    if {(x.r, x.c, x.h, x.w, x.shown) for x in table.cells} != {
        (x.r, x.c, x.h, x.w, x.shown) for x in told.cells
    }:
        raise ValueError(f"{path} does not hold the table of its label")
    return good, bad, told


def in_place(groups, table):
    """Whether one table of the output has every text in its row and column and no other text. The covered cells may hold
    the text again; empty rows above and empty columns before the table do not count."""
    want = {}
    for x in table.cells:
        for r in range(x.r, x.r + x.h):
            for c in range(x.c, x.c + x.w):
                want[r, c] = key(x.text), (r, c) == (x.r, x.c)
    for grid in (g for group in groups for g in group):
        have = {}
        for r0, c0, r1, c1, text, *_ in grid.cells:
            if not empty(text):
                have |= {(r, c): key(text) for r in range(r0, r1 + 1) for c in range(c0, c1 + 1)}
        if not have:
            continue
        top, left = min(r for r, _ in have), min(c for _, c in have)
        have = {(r - top, c - left): text for (r, c), text in have.items()}
        if all(have.get(at) == text for at, (text, first) in want.items() if first) and all(
            at in want and want[at][0] == text for at, text in have.items()
        ):
            return True
    return False


def right(good, bad, kept, false):
    """merged cell -> whether all its pairs are kept and none of its false ones shown."""
    out = {}
    for rows, marks, wanted in ((good, kept, True), (bad, false, False)):
        for p, mark in zip(rows, marks, strict=True):
            if wanted or p.merge in out:
                out[p.merge] = out.get(p.merge, True) and mark == wanted
    return out


def count(folder, reader, form, ledger, texts, out, *, arrows=True):
    rows = {r["sha256"]: r for r in map(json.loads, ledger.read_text(encoding="utf-8").splitlines())}
    with out.open("w", encoding="utf-8") as f:
        for fmt in FORMATS:
            names = [hashlib.sha256((folder / f"{n:02d}.{fmt}").read_bytes()).hexdigest() for n in LAYOUTS]
            given = sum(sha in rows for sha in names)
            if not given:
                continue  # a format that this reader does not read
            if given < len(names):
                raise ValueError(f"{reader} {form}: {given} of {len(names)} files in {fmt} were read")
            for n, sha in zip(LAYOUTS, names, strict=True):
                good, bad, table = truth(folder, n, fmt)
                row, groups = rows[sha], []
                if row["status"] in ("ok", "partial"):
                    name = row["text_sha"]
                    body = gzip.decompress((texts / name[:2] / f"{name}.gz").read_bytes()).decode("utf-8")
                    body = body if arrows else without_arrows(body, form)
                    groups = grids(body, form)
                    marks = right(good, bad, *judged(body, good, bad, form))
                else:
                    marks = right(good, bad, [False] * len(good), [False] * len(bad))
                cells = {"right": sum(marks.values()), "cells": len(marks)}
                whole = (
                    {} if form == "passages" else {"table": all(marks.values()) and in_place(groups, table)}
                )
                kind = "dense" if n < 50 else "ledger"
                known = {"layout": n, "kind": kind, "format": fmt, "reader": reader, "status": row["status"]}
                f.write(json.dumps(known | cells | whole) + "\n")


def main():
    option = "--without-arrows"
    what, folder, *rest = (x for x in sys.argv[1:] if x != option)
    folder = Path(folder)
    if what == "make":
        layout(0)
        make(folder)
    elif what == "list":
        for fmt in FORMATS:
            for n in LAYOUTS:
                path = (folder / f"{n:02d}.{fmt}").resolve()
                print(hashlib.sha256(path.read_bytes()).hexdigest(), fmt, path, sep="\t")
    else:
        reader, form, ledger, texts, out = rest
        paths = map(Path, (ledger, texts, out))
        count(folder, reader, form, *paths, arrows=option not in sys.argv)


if __name__ == "__main__":
    main()
