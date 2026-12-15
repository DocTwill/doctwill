"""Compare native text with existing independent witnesses, separately from retrieval."""

import csv
import hashlib
import sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from statistics import mean

import doctwill

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "realworld"))
from run import ROOT, files, read_output
from score import tokens


def compare(r):
    p = ROOT / "files" / r["file"]
    if hashlib.sha256(p.read_bytes()).hexdigest() != r["sha256"]:
        raise ValueError("Changed source")
    try:
        reference = Counter(tokens(read_output("witness", p.name), False))
    except FileNotFoundError:
        reference = Counter()
    raw = doctwill.load(p)
    data = Counter(tokens(raw.content, True))
    matched = (data & reference).total()
    n = reference.total()
    return (p.stem, r["ext"], n, matched, matched / n if n else None)


if __name__ == "__main__":
    with ProcessPoolExecutor(4) as pool:
        results = list(pool.map(compare, files("all")))
    with Path(sys.argv[1]).open("w") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["sha", "format", "reference_tokens", "found", "recall"])
        w.writerows(results)
    scorable = [r[-1] for r in results if r[-1] is not None]
    print(len(scorable), mean(scorable))
