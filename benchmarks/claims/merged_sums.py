"""The numbers of rule 15 of CONDITIONS-032.md, from the rows of merged_run.py and merged_made.py.

    python -I benchmarks/claims/merged_sums.py RUN OUT.json

    RUN/pairs/FORMAT.*               rows of merged_run.py pairs (pdf: the tables of SciTSR)
    RUN/tables/FORMAT.*              rows of merged_run.py tables
    RUN/scores/FORMAT.READER.*       rows of merged_run.py score
    RUN/structured/FORMAT.READER.*   the same for the tables that a reader offers as data
    RUN/titles/FORMAT.READER.*       rows of merged_run.py score --titles, for the readers that were counted so
    RUN/made/READER.FORM.jsonl       rows of merged_made.py count
    RUN/makers.tsv                   sha256 TAB maker (pdf: the paper)
    RUN/opened.txt                   the files that count as open whatever their hash says (harvest/halves.py)

For each file the share of its pairs that a reader keeps, then the mean over the files of a format. The 95 % interval holds
the middle of 10,000 means, each over the makers drawn again with replacement; all readers of a format get the same draws, so
that the interval of a difference is one of paired files.
"""

from __future__ import annotations

import json
import sys
from collections import Counter
from pathlib import Path

import numpy as np

FORMATS = ("pdf", "docx", "pptx", "xlsx", "xlsm")
DOCTWILL = ("doctwill", "doctwill-ingest")
READERS = (*DOCTWILL, "tika", "xberg", "markitdown", "docling", "pymupdf4llm")
OFFERS_TABLES = ("doctwill", "docling", "xberg", "pymupdf4llm")  # the last as HTML, when it is asked for that
SHAPES = ("across", "down", "block")
MEASURES = ("both", *SHAPES, "false", "lenient", "lenient-false", "precision", "f1")
GAPS = (("both", "gap"), ("lenient", "lenient gap"), ("f1", "f1 gap"))  # before the best of the other readers
DRAWS, SEED = 10_000, 20261222


def readers(fmt, names=READERS):
    return [r for r in names if fmt == "pdf" or r != "pymupdf4llm"]


def rows(folder, stem):
    """sha256 -> row, from all the parts of one run."""
    out = {}
    for path in sorted(folder.glob(f"{stem}.*")):
        with path.open(encoding="utf-8") as f:
            for row in map(json.loads, f):
                out[row["sha256"]] = row
    return out


def half(sha, opened):
    return "open" if sha in opened or sha[-1] in "01234567" else "closed"


def share(marks, wanted):
    chosen = [mark == "1" for mark, want in zip(marks, wanted, strict=True) if want]
    return sum(chosen) / len(chosen) if chosen else np.nan


def balance(score):
    """(precision, F1) of one file (rule 27 of CONDITIONS-040.md). Precision: of the pairs that the output ties together, the right
    and the false ones, the share that is right; nan where it ties none. F1 of it and of the share of right pairs kept, which is the
    recall; 0 where no right pair is kept."""
    right, wrong = score["kept"].count("1"), score["false"].count("1")
    if not right:
        return 0.0 if wrong else np.nan, 0.0
    precision, recall = right / (right + wrong), right / len(score["kept"])
    return precision, 2 * precision * recall / (precision + recall)


def shares(pairs, score):
    """One file: the share for each of MEASURES; nan where the file has nothing of that kind."""
    shape = [p[1] for p in pairs["pairs"]]
    every, false = [True] * len(shape), [True] * len(pairs["false"])
    return [
        share(score["kept"], every),
        *(share(score["kept"], [x == s for x in shape]) for s in SHAPES),
        share(score["false"], false),
        share(score["lenient kept"], every),
        share(score["lenient false"], false),
        *balance(score),
    ]


def drawn(values, makers):
    """10,000 means of every column of `values` (files x columns), each over makers drawn again."""
    names = {m: i for i, m in enumerate(sorted(set(makers)))}
    of = np.array([names[m] for m in makers])
    there = ~np.isnan(values)
    top, bottom = np.zeros((2, len(names), values.shape[1]))
    np.add.at(top, of, np.where(there, values, 0.0))
    np.add.at(bottom, of, there.astype(float))
    rng, out = np.random.default_rng(SEED), []
    for _ in range(0, DRAWS, 500):
        times = rng.multinomial(len(names), np.full(len(names), 1 / len(names)), size=500).astype(float)
        with np.errstate(invalid="ignore"):
            out.append((times @ top) / (times @ bottom))
    return np.concatenate(out)


def interval(value, column):
    column = column[~np.isnan(column)]
    if np.isnan(value) or not len(column):
        return None
    low, high = np.percentile(column, (2.5, 97.5))
    return {"value": float(value), "low": float(low), "high": float(high)}


def table(values, makers, names):
    """measure -> reader -> value and interval, and "gap ...": the reader minus the best of the other readers. For a row of
    DocTwill the other row of DocTwill is no other reader."""
    out = {m: {} for m in MEASURES} | {gap: {} for _, gap in GAPS}
    if not len(values):
        return out
    flat = values.reshape(len(values), -1)
    with np.errstate(invalid="ignore"):
        point = np.nansum(flat, axis=0) / (~np.isnan(flat)).sum(axis=0)
    means, k = drawn(flat, makers), len(MEASURES)
    for i, reader in enumerate(names):
        for j, measure in enumerate(MEASURES):
            if (made := interval(point[i * k + j], means[:, i * k + j])) is not None:
                out[measure][reader] = made
        for measure, gap in GAPS:
            j = MEASURES.index(measure)
            mine = DOCTWILL if reader in DOCTWILL else (reader,)
            other = max(
                (n for n in range(len(names)) if names[n] not in mine), key=lambda n: point[n * k + j]
            )
            made = interval(
                point[i * k + j] - point[other * k + j], means[:, i * k + j] - means[:, other * k + j]
            )
            out[gap][reader] = made | {"other": names[other]}
    return out


def format_sums(run, fmt, folders, maker, opened):
    """The numbers of one format, from the folder of rows of each reader; None without rows."""
    names = list(folders)
    found = rows(run / "pairs", fmt) if names else None
    if not found:
        return None
    scores = {reader: rows(run / folder, f"{fmt}.{reader}") for reader, folder in folders.items()}
    if not all(scores.values()):
        return None
    counted = {sha: row for sha, row in found.items() if row.get("pairs")}
    failed = {reader: {sha for sha, row in scores[reader].items() if "error" in row} for reader in names}
    out = set().union(*failed.values())
    keep = sorted(sha for sha in counted if sha not in out)
    # "missing" is a file that was never given to the reader: no zero, but a hole in the run.
    missing = {
        r: [sha for sha in keep if scores[r].get(sha, {}).get("status", "missing") == "missing"]
        for r in names
    }
    if any(missing.values()):
        raise ValueError(f"{fmt}: no score for { ({r: len(x) for r, x in missing.items() if x}) }")
    held = rows(run / "tables", fmt)
    values = np.array([[shares(counted[sha], scores[r][sha]) for r in names] for sha in keep]).reshape(
        len(keep), len(names), len(MEASURES)
    )
    makers = [maker[sha] for sha in keep]
    result = {
        "all": table(values, makers, names),
        "files": len(keep),
        "tables": sum(held[sha]["tables"] for sha in keep) if held else None,
        "makers": len(set(makers)),
        "pairs": sum(len(counted[sha]["pairs"]) for sha in keep),
        "false pairs": sum(len(counted[sha]["false"]) for sha in keep),
        "cells": sum(len({p[5] for p in counted[sha]["pairs"]}) for sha in keep),
        "copied": sum(any(p[6] for p in counted[sha]["pairs"]) for sha in keep),
        "looked at": len(found),
        "left out in all": len(out) + sum("error" in r for r in found.values()),
        "not readable": Counter(r["error"].split(":")[0] for r in found.values() if "error" in r),
        "left out": {
            r: Counter(scores[r][s]["error"].split(":")[0] for s in x) for r, x in failed.items() if x
        },
        "status": {r: Counter(scores[r][sha]["status"] for sha in keep) for r in names},
    }
    if fmt != "pdf":
        halves = np.array([half(sha, opened) for sha in keep])
        for name in ("open", "closed"):
            chosen = np.flatnonzero(halves == name)
            result[name] = table(values[chosen], [makers[i] for i in chosen], names)
            result[f"files {name}"] = len(chosen)
    return result


def made_sums(run):
    """format -> reader (form) -> right merged cells, all of them, right tables, all of them."""
    out = {}
    for path in sorted((run / "made").glob("*.jsonl")):
        reader, form = path.name.removesuffix(".jsonl").rsplit(".", 1)
        name = reader if form != "structured" else f"{reader} structured"
        for row in map(json.loads, path.read_text(encoding="utf-8").splitlines()):
            for fmt in (row["format"], f"{row['format']} {row['kind']}"):
                mine = out.setdefault(fmt, {}).setdefault(name, Counter())
                mine.update({"right": row["right"], "cells": row["cells"], "files": 1})
                if "table" in row:
                    mine.update({"tables": 1, "right tables": int(row["table"])})
    return out


def sums(run):
    maker = dict(line.split("\t") for line in (run / "makers.tsv").read_text(encoding="utf-8").splitlines())
    opened = set((run / "opened.txt").read_text(encoding="utf-8").split())
    out = {"draws": DRAWS, "seed": SEED, "main": {}, "structured": {}, "against data": {}, "titles": {}}
    for fmt in FORMATS:
        data = dict.fromkeys(readers(fmt, OFFERS_TABLES), "structured")
        titles = [r for r in readers(fmt) if any((run / "titles").glob(f"{fmt}.{r}.*"))]
        for part, folders in (
            ("main", dict.fromkeys(readers(fmt), "scores")),
            ("structured", data),
            # The two calls of DocTwill as they stand in the column, beside the tables that others offer as data.
            ("against data", data | dict.fromkeys(DOCTWILL, "scores")),
            ("titles", dict.fromkeys(titles, "titles")),
        ):
            if (made := format_sums(run, fmt, folders, maker, opened)) is not None:
                out[part][fmt] = made
    out["made"] = made_sums(run)
    return out


def main():
    run, out = map(Path, sys.argv[1:])
    out.write_text(json.dumps(sums(run), indent=1) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
