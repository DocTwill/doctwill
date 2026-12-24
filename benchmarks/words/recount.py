"""The shares of words on the results page, counted again from the rows in this folder.

  python -I benchmarks/words/recount.py [--check NUMBERS.json]

One row is one public file: how many words, groups of three words and numbers its pages show, and for each reader how
many words it wrote that count, how many of them the pages show, and how many of the words of the pages it has. The
rows name no file. What counts as a word of the page, and what counts neither way, is said in README.md.

Printed for every format: words found and words really there, as the mean over the files and over all words together;
then each call of DocTwill against each other reader, file by file, with the interval of 2,000 draws of the makers.
With --check every value is compared with a file of published numbers ({"numbers": {name: {"value": ...}}}).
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
# a measure -> (the words that count for it, out of): found, of the words of the page; there, of the words written
MEASURES = {"recall": ("found", "expected"), "precision": ("there", "written")}


def rows(fmt):
    """The rows of a format, every cell a number; None where the reader was not given the file."""
    with gzip.open(HERE / f"rows-{fmt}.csv.gz", "rt", encoding="utf-8", newline="") as f:
        return [{k: int(v) if v else None for k, v in r.items()} for r in csv.DictReader(f)]


def readers(found):
    return [k.removesuffix("_written") for k in found[0] if k.endswith("_written")]


def pair(row, reader, measure):
    """(part, whole) of one measure of a reader on a file; None where there is nothing to divide by."""
    part, whole = MEASURES[measure]
    n = row[f"{reader}_{part}"]
    of = row["expected"] if whole == "expected" else row[f"{reader}_{whole}"]
    return None if n is None or not of else (n, of)


def shares(found, reader, measure):
    """(mean over the files, over all words together, files)."""
    got = [x for r in found if (x := pair(r, reader, measure))]
    return (
        sum(n / of for n, of in got) / len(got),
        sum(n for n, _ in got) / sum(of for _, of in got),
        len(got),
    )


def lead(found, ours, other, measure):
    """The mean difference over the files that both readers have, its interval, and what may be said of it."""
    groups = defaultdict(list)
    for r in found:
        a, b = pair(r, ours, measure), pair(r, other, measure)
        if a and b:
            groups[r["half"], r["maker"]].append(a[0] / a[1] - b[0] / b[1])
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
            print(f"  {NAMES[e]:18} found {told[0]}   really there {told[1]}")
        for ours in OURS:
            for other in (e for e in readers(found) if e not in OURS):
                told = []
                for measure in MEASURES:
                    mean, low, high, word = lead(found, ours, other, measure)
                    at = f"new/{measure}-per-file/{fmt}/{ours}/minus-{other}"
                    made |= {f"{at}/difference": mean, f"{at}/low": low, f"{at}/high": high}
                    made[f"claims/new/{measure}-per-file/{fmt}/{ours}/{other}"] = word
                    told.append(f"{100 * mean:+6.2f} ({100 * low:+.2f} to {100 * high:+.2f}) {word:6}")
                print(f"  {NAMES[ours]:18}minus {NAMES[other]:17} found {told[0]}  really there {told[1]}")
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
