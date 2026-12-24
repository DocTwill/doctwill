"""Grade the replies of the answer model as in our own run.

  python benchmarks/questions/score.py OUT [--search new]
  python benchmarks/questions/score.py OUT --answers FOLDER
  python benchmarks/questions/score.py OUT --votes VOTES.csv

OUT is the folder that ask.py filled, with the receipts.jsonl of generate.py in it.

Without --answers and --votes a fixed program grades. OUT receives graded.csv (every reply and its verdict), summary.csv
(by format and by kind of question) and answers.md (the same as text). The grader is benchmarks/answers/grade.py, byte
for byte the one of our run: its hash is checked first. No model grades. Say --search new where ask.py was told so: the
program knows the numbers of three passages only, and the new search gives more. So each reply first loses the number of
its passage, by clean() of benchmarks/answers/three_graders.py, and gets the number 1; OUT/receipts-cleaned.jsonl keeps
what the program read. "right with source" is then not told.

--answers writes the replies into FOLDER, one file for each reader, as three_graders.py reads them. No reply is graded.
--votes counts by the verdicts of three language models, the votes.csv that three_graders.py wrote.

Printed is the share of right replies among the questions that the file answers. Apart from it stands how often the model
says that it cannot tell when the file holds no answer; a question for which the search found nothing counts as said.
Needs Python 3.12 or later and numpy, as ask.py does.
"""

import argparse
import csv
import json
import sys
import unicodedata
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "answers"))
FORMATS = ("pdf", "docx", "pptx", "xlsx", "xlsm")


def jsonl(path):
    return [json.loads(line) for line in path.read_text(encoding="utf-8").split("\n") if line.strip()]


def write(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8") as f:
        f.writelines(json.dumps(r, ensure_ascii=False) + "\n" for r in rows)
    return path


def cleaned(out):
    """The replies without the numbers of their passages, for a program that knows three of them; refusals as they are."""
    import grade
    from three_graders import clean

    passages = {c["id"]: len(c["passages"]) for c in jsonl(out / "control.jsonl")}
    rows = jsonl(out / "receipts.jsonl")
    for r in rows:
        text = r["text"]
        refusal = any(words in unicodedata.normalize("NFKC", text) for words in grade.REFUSAL)
        if text.strip() and not refusal:
            r["text"] = clean(text, passages[r["id"]]) + ", 1"
    return write(out / "receipts-cleaned.jsonl", rows)


def program(out, new):
    """The fixed program's verdicts, a row for each request."""
    import grade
    import grade_frozen

    grade_frozen.frozen()
    if not new and any(len(c["passages"]) > 3 for c in jsonl(out / "control.jsonl")):
        raise SystemExit(f"{out} has requests with more than three passages: say --search new")
    grade.save = grade_frozen.filled(grade.save)
    lists = [str(f) for f in sorted(HERE.rglob("files.jsonl"))]
    receipts = ["--receipts", str(cleaned(out))] if new else []
    sys.argv = ["grade.py", str(out), *receipts, "--makers", *lists]
    grade.main()
    with (out / "graded.csv").open(newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


def answers(out, folder):
    """What three_graders.py reads: a line for each request, in one file for each reader."""
    questions = {q["id"]: q for q in jsonl(out / "questions.jsonl")}
    replies = {r["id"]: r["text"] for r in jsonl(out / "receipts.jsonl")}
    files = defaultdict(list)
    for c in jsonl(out / "control.jsonl"):
        q = questions[c["question_id"]]
        held = bool(q.get("answerable", True))
        files[c["arm"]].append(
            {
                "id": c["id"],
                "question_id": q["id"],
                "question": q["question"],
                "expected_answer": q["answer"] if held else None,
                "accepted_forms": q.get("accept") or [],
                "unit": q.get("unit"),
                "answerable": held,
                "files_given": c["documents"],
                "reply": replies[c["id"]] if c["sent"] else "",
                "refused": not c["sent"],
            }
        )
    for reader, rows in files.items():
        print(f"{len(rows):,} answers in {write(folder / f'{reader}.jsonl', rows)}")


def voted(out, votes):
    """The verdicts of two of three, a row for each request in the form of graded.csv."""
    with votes.open(newline="", encoding="utf-8") as f:
        verdict = {r["id"]: r["verdict"] for r in csv.DictReader(f)}
    rows = []
    for c in jsonl(out / "control.jsonl"):
        said = verdict[c["id"]] if c["sent"] else "refused"
        right = said == "right" or (said == "refused" and not c["answerable"])
        rows.append(
            {k: c[k] for k in ("arm", "scope", "format")}
            | {"answerable": str(int(c["answerable"])), "correct": str(int(right))}
        )
    return rows


def table(rows, source):
    """Print the shares; `source` says whether the numbers of the passages were graded, too."""
    print(
        f"\n{'reader':<20}{'search in':<16}{'right':>16}"
        + (f"{'right with source':>20}" if source else "")
        + f"{'no answer, said so':>20}"
    )
    for arm, scope in sorted({(r["arm"], r["scope"]) for r in rows}):
        mine = [r for r in rows if (r["arm"], r["scope"]) == (arm, scope)]
        held = [r for r in mine if r["answerable"] == "1"]
        empty = [r for r in mine if r["answerable"] == "0"]
        said = sum(int(r["correct"]) for r in empty)
        where = {"known": "the right file", "global": "all files"}.get(scope, scope)
        line = f"{arm:<20}{where:<16}"
        for column, width in (("correct", 16), ("correct_cited", 20))[: 1 + source]:
            right = sum(int(r[column]) for r in held)
            line += f"{f'{right} ({right / max(1, len(held)):.1%})':>{width}}"
        print(line + f"{f'{said} of {len(empty)}':>20}")
        if not source:
            by = {f: [int(r["correct"]) for r in held if r["format"] == f] for f in FORMATS}
            print("    " + ", ".join(f"{f} {sum(v)} of {len(v)}" for f, v in by.items() if v))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path, metavar="OUT")
    what = p.add_mutually_exclusive_group()
    what.add_argument("--search", choices=("first", "new"), default="first", help="the one given to ask.py")
    what.add_argument("--answers", type=Path, metavar="FOLDER", help="write what three_graders.py reads")
    what.add_argument("--votes", type=Path, metavar="VOTES.csv", help="count by the verdicts of three models")
    a = p.parse_args()
    if a.answers:
        answers(a.out, a.answers)
    elif a.votes:
        table(voted(a.out, a.votes), False)
    else:
        table(program(a.out, a.search == "new"), a.search == "first")


if __name__ == "__main__":
    main()
