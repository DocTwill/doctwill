"""Recall, precision and F1 of the text on the results page, counted again from the rows in this folder.

  python -I benchmarks/words/recount.py [--check NUMBERS.json]

One row is one public file: how many words, groups of three words and numbers its pages show, and for each reader how
many words it wrote that count, how many of them the pages show, and how many of the words of the pages it has. The
rows name no file. What counts as a word of the page, and what counts neither way, is said in README.md.

Printed for every format: recall, precision and F1 (rule 27 of claims/CONDITIONS-040.md), as the mean over the files and
over all words together; then each call of DocTwill against each other reader, file by file, with the interval of 2,000
draws of the makers. With --check every value is compared with a file of published numbers ({"numbers": {name:
{"value": ...}}}).
"""

from __future__ import annotations

import argparse
import csv
import gzip
import json
import sys
from collections import defaultdict
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
FORMATS = ("pdf", "docx", "pptx", "xlsx", "xlsm")
OURS = ("doctwill", "doctwill-ingest")
NAMES = {
    "doctwill": "DocTwill load()",
    "doctwill-ingest": "DocTwill ingest()",
    "tika": "Tika, Markdown",
    "tika-text": "Tika, plain text",
    "xberg": "Xberg",
    "markitdown": "MarkItDown",
    "docling": "Docling",
    "pymupdf4llm": "PyMuPDF4LLM",
}
DRAWS, SEED = 2000, 20261218
MEASURES = ("recall", "precision", "f1")


def rows(fmt):
    """The rows of a format, every cell a number; None where the reader was not given the file."""
    with gzip.open(HERE / f"rows-{fmt}.csv.gz", "rt", encoding="utf-8", newline="") as f:
        return [{k: int(v) if v else None for k, v in r.items()} for r in csv.DictReader(f)]


def readers(found):
    return [k.removesuffix("_written") for k in found[0] if k.endswith("_written")]


def harmonic(precision, recall):
    return 2 * precision * recall / (precision + recall) if precision and recall else 0.0


def value(row, reader, measure):
    """One measure of a reader on one file. Recall: of the words of the pages, the share that the reader has. Precision: of
    the words that it wrote and that count, the share that the pages show; None where it wrote none. F1 is their harmonic
    mean, 0 where the reader has or wrote nothing."""
    written = row[f"{reader}_written"]
    if written is None:
        return None
    recall = row[f"{reader}_found"] / row["expected"]
    if measure == "recall":
        return recall
    precision = row[f"{reader}_there"] / written if written else None
    return precision if measure == "precision" else harmonic(precision, recall)


def shares(found, reader, measure):
    """(mean over the files, over all words together, files)."""
    got = [x for r in found if (x := value(r, reader, measure)) is not None]
    total = {k: sum(r[f"{reader}_{k}"] or 0 for r in found) for k in ("written", "there", "found")}
    recall, precision = total["found"] / sum(r["expected"] for r in found), total["there"] / total["written"]
    together = {"recall": recall, "precision": precision, "f1": harmonic(precision, recall)}[measure]
    return sum(got) / len(got), together, len(got)


def lead(found, ours, other, measure):
    """The mean difference over the files that both readers have, its interval, and what may be said of it."""
    groups = defaultdict(list)
    for r in found:
        a, b = value(r, ours, measure), value(r, other, measure)
        if a is not None and b is not None:
            groups[r["half"], r["maker"]].append(a - b)
    makers = np.array([(sum(x), len(x)) for x in groups.values()], dtype=float)
    mean = makers[:, 0].sum() / makers[:, 1].sum()
    drawn = np.random.default_rng(SEED).integers(0, len(makers), size=(DRAWS, len(makers)))
    sums = np.stack([np.bincount(i, minlength=len(makers)) @ makers for i in drawn])
    low, high = np.percentile(sums[:, 0] / sums[:, 1], (2.5, 97.5))
    near = low if mean > 0 else -high
    clear = near > 0 and near >= 0.05 * (high - low)  # the nearer end is a twentieth of the width from zero
    return mean, low, high, ("ahead" if mean > 0 else "behind") if clear else "open"


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--check", type=Path, help="a file of published numbers to compare with")
    a = p.parse_args(argv)
    made = {}
    for fmt in FORMATS:
        found = rows(fmt)
        print(f"\n{fmt.upper()}, {len(found):,} files: mean over the files (all words together)")
        for e in readers(found):
            told = []
            for measure in MEASURES:
                mean, together, _ = shares(found, e, measure)
                made[f"new/{measure}-per-file/{fmt}/{e}"], made[f"new/{measure}/{fmt}/{e}"] = mean, together
                told.append(f"{100 * mean:6.2f} ({100 * together:6.2f})")
            print(f"  {NAMES[e]:18} recall {told[0]}   precision {told[1]}   F1 {told[2]}")
        for ours in OURS:
            for other in (e for e in readers(found) if e not in OURS):
                told = []
                for measure in MEASURES:
                    mean, low, high, word = lead(found, ours, other, measure)
                    at = f"new/{measure}-per-file/{fmt}/{ours}/minus-{other}"
                    made |= {f"{at}/difference": mean, f"{at}/low": low, f"{at}/high": high}
                    made[f"claims/new/{measure}-per-file/{fmt}/{ours}/{other}"] = word
                    told.append(f"{100 * mean:+6.2f} ({100 * low:+.2f} to {100 * high:+.2f}) {word:6}")
                print(
                    f"  {NAMES[ours]:17} minus {NAMES[other]:16} recall {told[0]}  F1 {told[2]}  precision {told[1]}"
                )
    if not a.check:
        return 0
    published = json.loads(a.check.read_text(encoding="utf-8"))["numbers"]
    wrong = [
        f"{k}: {v} here, {published[k]['value'] if k in published else 'nothing'} there"
        for k, v in made.items()
        if k not in published
        or (v != published[k]["value"] if isinstance(v, str) else abs(v - published[k]["value"]) > 1e-9)
    ]
    print(f"\n{len(made)} values compared, {len(wrong)} different")
    for line in wrong[:20]:
        print(line)
    return bool(wrong)


if __name__ == "__main__":
    sys.exit(main())
