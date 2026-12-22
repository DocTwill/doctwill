"""Grade the replies of the answer model with the grader of our own run.

  python benchmarks/questions/score.py OUT

OUT is the folder that ask.py filled, with the receipts.jsonl of generate.py in it. It receives graded.csv (every reply
and its verdict), summary.csv (by format and by kind of question) and answers.md (the same as text). The grader is
benchmarks/answers/grade.py, byte for byte the one of our run: its hash is checked first. No model grades. Needs Python
3.12 or later and numpy, as ask.py does.

Printed is the share of right replies among the questions that the file answers. Apart from it stands how often the model
says that it cannot tell when the file holds no answer; a question for which the search found nothing counts as said.
"""

import argparse
import csv
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "answers"))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path, metavar="OUT")
    a = p.parse_args()

    import grade
    import grade_frozen

    grade_frozen.frozen()
    grade.save = grade_frozen.filled(grade.save)
    lists = [str(f) for f in sorted(HERE.rglob("files.jsonl"))]
    sys.argv = ["grade.py", str(a.out), "--makers", *lists]
    grade.main()

    with (a.out / "graded.csv").open(newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(f))
    print(
        f"\n{'reader':<20}{'search in':<16}{'right':>16}{'right with source':>20}{'no answer, said so':>20}"
    )
    for arm, scope in sorted({(r["arm"], r["scope"]) for r in rows}):
        mine = [r for r in rows if (r["arm"], r["scope"]) == (arm, scope)]
        held = [r for r in mine if r["answerable"] == "1"]
        right, cited = (sum(int(r[k]) for r in held) for k in ("correct", "correct_cited"))
        empty = [r for r in mine if r["answerable"] == "0"]
        said = sum(int(r["correct"]) for r in empty)
        where = {"known": "the right file", "global": "all files"}.get(scope, scope)
        n = max(1, len(held))
        print(
            f"{arm:<20}{where:<16}{f'{right} ({right / n:.1%})':>16}{f'{cited} ({cited / n:.1%})':>20}"
            f"{f'{said} of {len(empty)}':>20}"
        )


if __name__ == "__main__":
    main()
