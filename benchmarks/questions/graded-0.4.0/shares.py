"""Add up the shares of right answers from the rows beside this file (Python 3.10 or later, nothing else needed).

    python benchmarks/questions/graded-0.4.0/shares.py            every set, both ways of asking
    python benchmarks/questions/graded-0.4.0/shares.py f pdf      set f, PDF files only

A row says for one question and one reader whether the reply was right. Shares are over the questions whose file holds
the answer; the few that ask for what a drawing does not show (apart=1) are left out, as on the page. Where one maker made more than a fifth of the files, the page shows the mean over makers instead: each maker
counts once. Both are printed here."""

import collections
import csv
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sets = [a for a in sys.argv[1:] if len(a) == 1] or [p.stem for p in sorted(HERE.glob("?.csv"))]
formats = [a for a in sys.argv[1:] if len(a) > 1]
for name in sets:
    groups = collections.defaultdict(list)
    for r in csv.DictReader(open(HERE / f"{name}.csv", encoding="utf-8", newline="")):
        if r["answer_in_file"] == "1" and r["apart"] == "0" and (not formats or r["format"] in formats):
            if r["reader"] != "PyMuPDF4LLM" or r["format"] == "pdf":  # it reads PDF files only
                groups[r["part"], r["given"], r["reader"]].append(r)
    for (part, given, reader), rows in groups.items():
        makers = collections.defaultdict(list)
        for r in rows:
            makers[r["maker"]].append(int(r["right"]))
        share = 100 * round(sum(int(r["right"]) for r in rows) / len(rows), 4)
        mean = 100 * round(sum(sum(m) / len(m) for m in makers.values()) / len(makers), 4)
        print(
            f"set {name} | {part:12} | {given:10} | {reader:17} | {len(rows):5} questions | {share:5.1f} % right | {mean:5.1f} % as a mean over {len(makers)} makers"
        )
