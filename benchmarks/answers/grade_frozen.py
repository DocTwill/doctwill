"""The way to run the frozen grade.py (decided on 17 December 2026). grade.py stays as it was frozen, byte for byte,
before the first final answer, and is never opened again; as written it cannot grade a real panel, so this runs it:

- it checks the grader's hash first (judge.grader_hash: grade.py, the reading of words that it imports, the gate, the
  model and its question), and the bytes of panel.py and judge.py, whose reading of the questions, the answers and the
  public files grade.py takes as it runs (FROZEN_FILES), and runs nothing else;
- it reads grade.py's arguments itself (checked()): an option given twice, shortened or unknown is refused, and grade.py
  gets each option once, with the values read here, since its argparse takes the last of an option given twice and a
  prefix for a whole option;
- it grades every panel (development, held-out, unseen) with the one table of makers that benchmarks/claims/makers.py
  wrote (`--makers DIST/runs/bench/makers-all/makers.jsonl`, checked by makers.py's load()), and refuses, with counts
  only, a question about a file that the table does not name, or one that carries a `maker` of its own that says
  otherwise (one_table()); after grading, and after the proof, each row of graded.csv must name its file's maker in
  that table (same_makers());
- it puts this folder on the path, which python -I leaves out and grade.py's import of panel needs (--natural);
- it gives grade.py's own save() rows that all hold the union of the rows' columns, in the order first seen: save()
  takes the columns of the first row, and the row of a request that was never sent (counted as refused) lacks
  `cited_ok`. Where every row holds the first row's columns, the file is the one that grade.py writes itself.

Every verdict is grade.py's own. --prove shows it on a graded panel: it runs grade.py itself, unpatched, on a copy of
the panel, takes the rows that grade.py computes (from its own graded.csv, or, where its save() stops on the columns,
from the frame of its main()), and checks that OUT/graded.csv holds the same rows in the same order, value for value.
It prints counts only.

  python -I benchmarks/answers/grade_frozen.py OUT --makers MAKERS [grade.py's other arguments]
  python -I benchmarks/answers/grade_frozen.py --prove OUT --makers MAKERS [the same arguments]
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import importlib.util
import itertools
import json
import shutil
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

import grade
import judge

FROZEN = "ac4dfa6dfc96e8e6086fee0f0e71df305ad303dee1814af48353abefe459ef48"  # benchmarks/claims/CONDITIONS-040.md
MAKERS_ROWS = (
    "22a1624f2dccf49142b91087cb94a0515af69e6b7b659857e960352082b6bbbe"  # makers.jsonl, CONDITIONS.md
)
FROZEN_FILES = {  # what grade.py imports as it runs, byte for byte as the frozen grader uses it (round 5 of the review)
    "panel.py": "999ef1f933a7d2c91e719f634809d214a3dd9dbeb0ba3fd9c14d61a05bf4a49b",
    "judge.py": "589e1e3fb6e1ea772d1b6b102393edc6f8f7b42c5b0b6ac531f4d0b6a9ccf152",
}
OPTIONS = {  # grade.py's options, as its --help gives them, and the values that each takes: 0 none, None one
    "--receipts": None,
    "--focus": "+",
    "--natural": "*",
    "--final": 0,
    "--makers": "*",
    "--judge": None,
    "--proof": None,
    "--lists": "*",
}
COLUMNS = (
    "dict contains fields not in fieldnames"  # csv's words when a row holds a column that the first row lacks
)


def frozen():
    """Refuse to run a grader that is not the frozen one, or with a panel.py or judge.py that is not the one it uses."""
    found = judge.grader_hash()
    if found != FROZEN:
        raise SystemExit(
            f"grade.py is not the frozen grader: its hash is {found}, the frozen one is {FROZEN}"
        )
    for name, sha in FROZEN_FILES.items():
        found = hashlib.sha256((HERE / name).read_bytes()).hexdigest()
        if found != sha:
            raise SystemExit(
                f"{name} is not the one that the frozen grader uses: its hash is {found}, that one's {sha}"
            )


def checked(argv):
    """grade.py's arguments as the runner passes them on (round 5 of the review): read here with no option shortened
    (allow_abbrev=False), none given twice and none unknown, then given to grade.py each once, with the values read here.
    grade.py's argparse takes the last of an option given twice and a prefix for a whole option, so the runner would
    otherwise check one table and grade.py grade with another."""
    words = [a.split("=", 1)[0] for a in argv if a.startswith("-")]
    unknown = sorted({w for w in words if w not in OPTIONS})
    twice = sorted({w for w in words if words.count(w) > 1})
    if unknown or twice:
        raise SystemExit(
            "grade_frozen.py takes each of grade.py's options once and whole: "
            f"{', '.join(unknown) or 'none'} unknown or shortened, {', '.join(twice) or 'none'} given twice"
        )
    parser = argparse.ArgumentParser(prog="grade_frozen.py", allow_abbrev=False, add_help=False)
    parser.add_argument("out")
    for name, n in OPTIONS.items():
        if n == 0:
            parser.add_argument(name, action="store_true")
        else:
            parser.add_argument(name, nargs=n)
    read = parser.parse_args(argv)
    passed = [read.out]
    for name, n in OPTIONS.items():
        value = getattr(read, name[2:])
        if n == 0 and value:
            passed.append(name)
        elif n != 0 and value is not None:
            passed += [name, *([value] if n is None else value)]
    dashed = sum(v.startswith("-") for v in passed[:1] + [v for v in passed[1:] if v not in OPTIONS])
    if dashed:
        raise SystemExit(f"grade_frozen.py takes no value that begins with a dash: {dashed} given")
    return passed


def option(argv, name):
    """The values that follow `name` in grade.py's arguments, up to the next option; None without it."""
    if name not in argv:
        return None
    return list(itertools.takewhile(lambda a: not a.startswith("--"), argv[argv.index(name) + 1 :]))


def makers_rule():
    """benchmarks/claims/makers.py, loaded by its path."""
    spec = importlib.util.spec_from_file_location("claims_makers", HERE.parent / "claims/makers.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def jsonl(path):
    return [json.loads(x) for x in Path(path).read_text(encoding="utf-8").splitlines() if x.strip()]


def one_table(argv):
    """One table of makers for every panel (decided on 17 December 2026, before any held-out score): `--makers`
    names one table, makers.jsonl as benchmarks/claims/makers.py wrote it beside its record (makers.load()), every
    question of the panel and of --natural asks about a file that it names, and no question carries a `maker` of its
    own that says otherwise (grade.py would take that one). Refuses with counts only: nothing of a question is
    printed."""
    tables = option(argv, "--makers")
    if not tables or len(tables) != 1 or Path(tables[0]).name != "makers.jsonl":
        raise SystemExit(
            "give --makers once, with the makers.jsonl that benchmarks/claims/makers.py wrote: one table of makers "
            "for every panel"
        )
    record, rows = makers_rule().load(Path(tables[0]).parent)
    if "--final" in argv and record["makers"] != MAKERS_ROWS:
        raise SystemExit(
            f"{tables[0]} is not the table of makers recorded in CONDITIONS.md: the final panels are graded with it"
        )
    maker = {r["file"]: r["maker"] for r in rows}
    questions = jsonl(Path(argv[0]) / "questions.jsonl")
    for path in option(argv, "--natural") or []:
        questions += jsonl(path)
    missing = sum(q["file"] not in maker for q in questions)
    other = sum(bool(q.get("maker")) and q["maker"] != maker.get(q["file"]) for q in questions)
    if missing or other:
        raise SystemExit(
            f"{missing:,} of the {len(questions):,} questions ask about a file that {tables[0]} does not name, and "
            f"{other:,} carry a maker of their own that says otherwise: every panel is graded with makers.py's one "
            "table"
        )
    return len(questions)


def same_makers(argv):
    """Each row of OUT/graded.csv names its file's maker in the one table: stops at the first that does not, whatever
    the arguments were. Names no file."""
    _, rows = makers_rule().load(Path(option(argv, "--makers")[0]).parent)
    maker = {r["file"]: r["maker"] for r in rows}
    with (Path(argv[0]) / "graded.csv").open(newline="") as f:
        for i, r in enumerate(csv.DictReader(f), 1):
            if r.get("maker", "") != maker.get(r["file"]):
                raise SystemExit(
                    f"row {i} of graded.csv gives its file another maker than makers.py's one table"
                )


def filled(own):
    """grade.py's own save, given rows that all hold the union of the rows' columns (a missing one is empty, as
    csv writes it)."""

    def save(path, rows, *more, **named):
        rows = list(rows)
        names = list(dict.fromkeys(k for r in rows for k in r))
        return own(path, [{k: r.get(k, "") for k in names} for r in rows], *more, **named)

    return save


def run(argv):
    argv = checked(argv)
    frozen()
    one_table(argv)
    grade.save = filled(grade.save)
    sys.argv = [str(HERE / "grade.py"), *argv]
    grade.main()
    same_makers(argv)


def cell(value):
    """A value as csv writes it."""
    return "" if value is None else str(value)


def computed(argv):
    """The rows of graded.csv and of summary.csv as grade.py itself, unpatched, computes them on a copy of the panel
    argv[0], and how they were taken."""
    out = Path(argv[0])
    with tempfile.TemporaryDirectory(dir=out.parent, prefix=f".{out.name}-prove-") as tmp:
        copy = Path(tmp) / out.name
        shutil.copytree(out, copy)
        before = sys.argv
        sys.argv = [str(HERE / "grade.py"), str(copy), *argv[1:]]
        try:
            grade.main()
        except ValueError as e:
            if COLUMNS not in str(e):
                raise
            tb = e.__traceback__
            while tb is not None and tb.tb_frame.f_code is not grade.main.__code__:
                tb = tb.tb_next
            if tb is None or "graded" not in tb.tb_frame.f_locals:
                raise
            graded, proof = tb.tb_frame.f_locals["graded"], tb.tb_frame.f_locals.get("proof")
            summary = [
                {**s, "main_grader": proof["main"] if proof else "rules"} for s in grade.summarise(graded)
            ]
            return (
                [{k: cell(v) for k, v in r.items()} for r in graded],
                [{k: cell(v) for k, v in r.items()} for r in summary],
                "its save() stopped",
            )
        finally:
            sys.argv = before
        with (copy / "graded.csv").open(newline="") as f, (copy / "summary.csv").open(newline="") as g:
            return (
                list(csv.DictReader(f)),
                list(csv.DictReader(g)),
                "it wrote graded.csv and summary.csv itself",
            )


def same_rows(name, written, rows):
    """Refuses where the rows of `name` differ from grade.py's own, value for value."""
    if len(written) != len(rows):
        raise SystemExit(f"{name} holds {len(written)} rows, grade.py itself computes {len(rows)}")
    for i, (mine, theirs) in enumerate(zip(written, rows), 1):
        wrong = sorted(k for k, v in theirs.items() if mine.get(k) != v)
        wrong += sorted(k for k in set(mine) - set(theirs) if mine[k])
        if wrong:
            raise SystemExit(f"row {i} of {name} differs from grade.py's own in {', '.join(wrong)}")


def prove(argv):
    argv = checked(argv)
    frozen()
    one_table(argv)
    rows, summary, how = computed(argv)
    for name, theirs in (("graded.csv", rows), ("summary.csv", summary)):
        with (Path(argv[0]) / name).open(newline="") as f:
            same_rows(name, list(csv.DictReader(f)), theirs)
    same_makers(argv)
    print(
        f"graded.csv: {len(rows):,} rows and summary.csv: {len(summary):,} rows, value for value those that grade.py "
        f"itself computes ({how})"
    )


def main():
    argv = sys.argv[1:]
    if argv[:1] == ["--prove"]:
        prove(argv[1:])
    else:
        run(argv)


if __name__ == "__main__":
    main()
