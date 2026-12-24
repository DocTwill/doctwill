"""Add up the shares of right answers from the rows beside this file. Needs Python 3.10 or later and nothing else.

    python benchmarks/questions/graded-0.4.0-search2/shares.py            all questions together, then every set
    python benchmarks/questions/graded-0.4.0-search2/shares.py f          set f, format by format
    python benchmarks/questions/graded-0.4.0-search2/shares.py macros     formulas and macros, all sets, then each
    python benchmarks/questions/graded-0.4.0-search2/shares.py f "merged cells"

    --grader=jev   counts with the verdicts of one grader alone: jev, hydrogen, qwen, or program for the fixed program
    --first        the first search, from ../graded-0.4.0, on the questions that stand here; the program graded it

Without --grader a reply is right when two of the three language models Jev, Hydrogen and Qwen call it right.

Only questions that the file answers count. The main number is that of all questions together: in each of the five
formats PDF, Word, PowerPoint, Excel and Excel with macros every question counts once, then the mean of the five,
without the questions on macros and on merged cells. The number of a single set is the mean of the five formats, too;
there each maker counts once in Excel with macros, and wherever one maker made more than a fifth of a format's files.
In the questions about formulas and macros each maker counts once, also over all sets. PyMuPDF4LLM reads PDF files
only."""

import csv
import sys
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIVE = ("pdf", "docx", "pptx", "xlsx", "xlsm")
FIRST = "--first" in sys.argv
GRADER = next((a.removeprefix("--grader=") for a in sys.argv if a.startswith("--grader=")), "")
if GRADER not in ("", "jev", "hydrogen", "qwen", "program"):
    sys.exit(f"no grader {GRADER}: jev, hydrogen, qwen or program")
if FIRST and GRADER not in ("", "program"):
    sys.exit("the first search was graded by the fixed program alone")


def read(name):
    """The rows of a set, or with --first those of the first search on the same questions."""
    with open(HERE / f"{name}.csv", encoding="utf-8", newline="") as f:
        rows = list(csv.DictReader(f))
    if FIRST:
        asked = {r["question"] for r in rows}
        with open(HERE.parent / "graded-0.4.0" / f"{name}.csv", encoding="utf-8", newline="") as f:
            rows = [r for r in csv.DictReader(f) if r["question"] in asked]
    return rows


def right(row):
    """1 or 0 for a question that the file answers."""
    if GRADER in ("jev", "hydrogen", "qwen"):
        return int(row[GRADER] == "right")
    return int(row["program_right" if GRADER and not FIRST else "right"])


def mean(values):
    return sum(values) / len(values)


def share(rows, block):
    """The share of right answers of one reader in one format, or in a block of its own."""
    if block == "merged cells":
        return mean([right(r) for r in rows])
    files = {r["file"]: r["maker"] for r in rows}
    if rows[0]["format"] == "xlsm" or max(Counter(files.values()).values()) > len(files) / 5:
        makers = defaultdict(list)
        for r in rows:
            makers[r["maker"]].append(right(r))
        return mean([mean(m) for m in makers.values()])
    return mean([right(r) for r in rows])


def shares(name, block="values"):
    """{(files, reader): {format: share}} of a set; "five" is the mean of the five formats."""
    cells = defaultdict(list)
    for r in read(name):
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


def together_macros(names):
    """The questions about formulas and macros of all sets as one: each maker counts once."""
    cells = defaultdict(lambda: defaultdict(list))
    for name in names:
        for r in read(name):
            if r["answerable"] == "1" and r["apart"] == "0" and r["block"] == "macros":
                cells[r["files"], r["reader"]][r["maker"]].append(right(r))
    return {who: {"macros": mean([mean(m) for m in makers.values()])} for who, makers in cells.items()}


def together(names):
    """The same for all sets as one: in each of the five formats every question counts once."""
    cells = defaultdict(lambda: defaultdict(list))
    for name in names:
        for r in read(name):
            if (
                r["answerable"] == "1"
                and r["apart"] == "0"
                and r["block"] == "values"
                and r["format"] in FIVE
            ):
                cells[r["files"], r["reader"]][r["format"]].append(right(r))
    found = {who: {form: mean(cells[who][form]) for form in FIVE} for who in cells if who[1] != "PyMuPDF4LLM"}
    return {who: {**by, "five": mean(list(by.values()))} for who, by in found.items()}


def show(who, by):
    files, reader = who
    print(
        f"{files + ' files':11} {reader:17} " + "  ".join(f"{form} {100 * x:.1f}" for form, x in by.items())
    )


def main():
    words = [a for a in sys.argv[1:] if not a.startswith("--")]
    sets = [a for a in words if len(a) == 1]
    block = next((a for a in words if len(a) > 1), "values")
    names = sorted(p.stem for p in HERE.glob("?.csv"))
    if not sets and (block == "values" or block == "macros" and not FIRST):
        print("all questions together" if block == "values" else "all questions about formulas and macros")
        for who, by in (together if block == "values" else together_macros)(names).items():
            show(who, by)
    for name in sets or names:
        print(f"\nset {name}" + ("" if block == "values" else f", {block}"))
        for who, by in shares(name, block).items():
            found = by if sets or block != "values" else {form: x for form, x in by.items() if form == "five"}
            if found:
                show(who, found)


if __name__ == "__main__":
    main()
