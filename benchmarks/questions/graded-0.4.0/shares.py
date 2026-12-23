"""Add up the shares of right answers from the rows beside this file. Needs Python 3.10 or later and nothing else.

    python benchmarks/questions/graded-0.4.0/shares.py            the main number of every set and of all together
    python benchmarks/questions/graded-0.4.0/shares.py f          set f, format by format
    python benchmarks/questions/graded-0.4.0/shares.py f macros   its questions about formulas and macros
    python benchmarks/questions/graded-0.4.0/shares.py f "merged cells"

Only questions that the file answers count. The main number of a set is the mean of the five formats PDF, Word,
PowerPoint, Excel and Excel with macros, without the questions on macros. In Excel with macros, and wherever one maker
made more than a fifth of a format's files, each maker counts once. Each question about merged cells counts alike.
All sets together: in each format every question counts once, also in Excel with macros; then the mean of the five.
PyMuPDF4LLM reads PDF files only."""

import csv
import sys
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIVE = ("pdf", "docx", "pptx", "xlsx", "xlsm")


def mean(values):
    return sum(values) / len(values)


def share(rows, block):
    """The share of right answers of one reader in one format, or in a block of its own."""
    if block == "merged cells":
        return mean([int(r["right"]) for r in rows])
    files = {r["file"]: r["maker"] for r in rows}
    if rows[0]["format"] == "xlsm" or max(Counter(files.values()).values()) > len(files) / 5:
        makers = defaultdict(list)
        for r in rows:
            makers[r["maker"]].append(int(r["right"]))
        return mean([mean(m) for m in makers.values()])
    return mean([int(r["right"]) for r in rows])


def shares(name, block="values"):
    """{(files, reader): {format: share}} of a set; "five" is the mean of the five formats."""
    cells = defaultdict(list)
    with open(HERE / f"{name}.csv", encoding="utf-8", newline="") as f:
        for r in csv.DictReader(f):
            counts = r["answerable"] == "1" and r["apart"] == "0" and r["block"] == block
            if counts and (r["reader"] != "PyMuPDF4LLM" or r["format"] == "pdf"):
                cells[r["files"], r["reader"], r["format"]].append(r)
                if block == "merged cells":
                    cells[r["files"], r["reader"], "all"].append(r)
    found = defaultdict(dict)
    for (files, reader, form), rows in cells.items():
        found[files, reader][form] = share(rows, block)
    for by in found.values():
        if block == "values" and all(form in by for form in FIVE):
            by["five"] = mean([by[form] for form in FIVE])
    return dict(found)


def together(names):
    """The same for all sets as one: in each of the five formats every question counts once."""
    cells = defaultdict(lambda: defaultdict(list))
    for name in names:
        with open(HERE / f"{name}.csv", encoding="utf-8", newline="") as f:
            for r in csv.DictReader(f):
                if (
                    r["answerable"] == "1"
                    and r["apart"] == "0"
                    and r["block"] == "values"
                    and r["format"] in FIVE
                ):
                    cells[r["files"], r["reader"]][r["format"]].append(int(r["right"]))
    found = {who: {form: mean(cells[who][form]) for form in FIVE} for who in cells if who[1] != "PyMuPDF4LLM"}
    return {who: {**by, "five": mean(list(by.values()))} for who, by in found.items()}


def main():
    sets = [a for a in sys.argv[1:] if len(a) == 1]
    block = next((a for a in sys.argv[1:] if len(a) > 1), "values")
    names = sorted(p.stem for p in HERE.glob("?.csv"))
    for name in sets or names:
        for (files, reader), by in shares(name, block).items():
            shown = by if sets or block != "values" else {form: x for form, x in by.items() if form == "five"}
            if shown:
                line = "  ".join(f"{form} {100 * x:.1f}" for form, x in shown.items())
                print(f"set {name}, {files} files: {reader:17} {line}")
    if not sets and block == "values":
        for (files, reader), by in together(names).items():
            line = "  ".join(f"{form} {100 * x:.1f}" for form, x in by.items())
            print(f"all sets, {files} files: {reader:17} {line}")


if __name__ == "__main__":
    main()
