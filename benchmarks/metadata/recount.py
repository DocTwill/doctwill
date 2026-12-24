"""Metadata and markup on the results page, counted again from the rows in this folder.

  python -I benchmarks/metadata/recount.py [--check NUMBERS.json] [--write OUT.json]

A row of rows-FORMAT.csv.gz is one public file: how many items of each kind stand in it beside its pages, and how many of
them stand in the text of each reader. A row of form-FORMAT.csv.gz is one public file of another lot: how long the text of
each reader is, with and without its form (README.md). The rows name no file. Printed: for
each kind and format the share of the items that a reader's text gives, as the mean over the files that have any; the same
for all kinds together; the share of a reader's text that is form, in characters and in tokens; and what DocTwill's calls
have more or less than each other reader, file by file, with the interval of 2,000 draws of the makers. With --check
every value is compared with a file of published numbers ({"numbers": {name: {"value": ...}}}).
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
KINDS = ("addresses", "file-names", "sheet-names", "bookmarks", "form-fields", "pinned-notes")
READERS = {
    "doctwill": "load()",
    "doctwill-ingest": "ingest()",
    "tika": "Tika",
    "tika-text": "Tika text",
    "xberg": "Xberg",
    "markitdown": "MarkItDown",
    "docling": "Docling",
    "pymupdf4llm": "PyMuPDF4LLM",
}
OURS = ("doctwill", "doctwill-ingest")
DRAWS, SEED, FEWEST = 2000, 27, 20  # a kind that fewer files have gets no value


def rows(fmt, of="rows"):
    """The rows of a format, every cell a number; None where the file or the reader has nothing to count."""
    with gzip.open(HERE / f"{of}-{fmt}.csv.gz", "rt", encoding="utf-8", newline="") as f:
        return [{k: int(v) if v else None for k, v in r.items()} for r in csv.DictReader(f)]


def given(row, reader, kind=None):
    """The share of the items of a kind, or of all kinds, that the reader's text gives; None where the file has none."""
    kinds = [k for k in ([kind] if kind else KINDS) if row.get(f"items_{k}")]
    if not kinds or row.get(f"{reader}_{kinds[0]}") is None:
        return None
    return sum(row[f"{reader}_{k}"] for k in kinds) / sum(row[f"items_{k}"] for k in kinds)


def form(row, reader, unit):
    """The share of the reader's text that is form, in characters ("") or in tokens ("_tokens")."""
    whole = row.get(f"{reader}_text{unit}")
    return 1 - row[f"{reader}_bare{unit}"] / whole if whole else None


def interval(values, makers):
    """(mean, low, high): the files of a maker are drawn together, 2,000 times."""
    groups = defaultdict(list)
    for v, m in zip(values, makers, strict=True):
        groups[m].append(v)
    x = np.array([(sum(v), len(v)) for v in groups.values()], dtype=float)
    drawn = np.random.default_rng(SEED).multinomial(len(x), np.full(len(x), 1 / len(x)), size=DRAWS) @ x
    low, high = np.percentile(drawn[:, 0] / drawn[:, 1], (2.5, 97.5))
    return float(x[:, 0].sum() / x[:, 1].sum()), float(low), float(high)


def count():
    made = {"new/metadata/files/five": 0, "new/markup/files/five": 0}
    for fmt in FORMATS:
        found, texts = rows(fmt), rows(fmt, "form")
        made["new/metadata/files/five"] += len(found)
        made["new/markup/files/five"] += len(texts)
        readers = [e for e in READERS if f"{e}_text" in texts[0]]
        for kind in (None, *KINDS):
            at = f"new/metadata/{kind}/{fmt}" if kind else f"new/metadata/{fmt}"
            count_at = f"new/metadata/files/{kind}/{fmt}" if kind else f"new/metadata/files/{fmt}"
            for e in readers:
                some = [(x, r["maker"]) for r in found if (x := given(r, e, kind)) is not None]
                if len(some) < FEWEST:
                    continue
                mean, low, high = interval(*zip(*some, strict=True))
                made |= {f"{at}/{e}": mean, f"{at}/{e}/low": low, f"{at}/{e}/high": high, count_at: len(some)}
            for ours in OURS if kind else ():
                for other in (e for e in readers if e not in OURS):
                    both = [
                        (a - b, r["maker"])
                        for r in found
                        if (a := given(r, ours, kind)) is not None
                        and (b := given(r, other, kind)) is not None
                    ]
                    if len(both) < FEWEST or kind == "pinned-notes":
                        continue
                    mean, low, high = interval(*zip(*both, strict=True))
                    near = low if mean > 0 else -high
                    clear = near > 0 and near >= 0.05 * (high - low)  # a twentieth of the width from zero
                    pair = f"{at}/{ours}/minus-{other}"
                    made |= {f"{pair}/difference": mean, f"{pair}/low": low, f"{pair}/high": high}
                    made[f"claims/{pair}"] = ("ahead" if mean > 0 else "behind") if clear else "open"
        for name, unit in (("markup", ""), ("markup-tokens", "_tokens")):
            for e in readers:
                some = [r for r in texts if form(r, e, unit) is not None]
                made[f"new/{name}/{fmt}/{e}"] = sum(form(r, e, unit) for r in some) / len(some)
                rest, whole = (sum(r[f"{e}_{x}{unit}"] for r in some) for x in ("bare", "text"))
                made[f"new/{name}/{fmt}/{e}/all"] = 1 - rest / whole
                made[f"new/{name}/files/{fmt}"] = len(some)
    for name in (
        "metadata",
        "markup",
        "markup-tokens",
    ):  # each format alike; PyMuPDF4LLM reads PDF files alone
        for e in READERS:
            values = [made.get(f"new/{name}/{fmt}/{e}") for fmt in FORMATS]
            if None not in values:
                made[f"new/{name}/five/{e}"] = sum(values) / 5
    return made


def show(made):
    print(" " * 26 + "".join(f"{name:>12}" for name in READERS.values()))
    for kind in (*KINDS, None):
        for fmt in (*FORMATS, "five"):
            at = f"new/metadata/{kind}/{fmt}" if kind else f"new/metadata/{fmt}"
            line(made, at, kind or "all kinds", fmt)
    for name in ("markup", "markup-tokens"):
        for fmt in (*FORMATS, "five"):
            line(made, f"new/{name}/{fmt}", name, fmt)
    print({k: v for k, v in made.items() if k.endswith("files/five")})


def line(made, at, name, fmt):
    if f"{at}/doctwill" in made:
        cells = (f"{100 * made[f'{at}/{e}']:12.1f}" if f"{at}/{e}" in made else f"{'':12}" for e in READERS)
        print(f"{name:18}{fmt:8}" + "".join(cells))


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--check", type=Path, help="a file of published numbers to compare with")
    p.add_argument("--write", type=Path, help="write all values as JSON")
    a = p.parse_args(argv)
    made = count()
    show(made)
    if a.write:
        a.write.write_text(json.dumps(made, indent=1) + "\n", encoding="utf-8")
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
    for text in wrong[:20]:
        print(text)
    return bool(wrong)


if __name__ == "__main__":
    sys.exit(main())
