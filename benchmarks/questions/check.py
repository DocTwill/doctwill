"""Check the question sets of this folder. Needs Python 3.10 or later and nothing else, and takes a few seconds.

  python benchmarks/questions/check.py                 the lists
  python benchmarks/questions/check.py --files DATA    the lists, and every file that fetch.py put into DATA/files

The lists are right when they are the published ones (SHA256SUMS), every question has one answer and a file in the index
of its set, no field is empty, no id and no file stands twice, and every file has an address or says why it has none.
"""

import argparse
import collections
import hashlib
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
MADE = "made by this benchmark"
# field: type; a field with "?" may be missing, and is missing rather than empty
QUESTION = {"id": str, "file": str, "format": str, "language": str, "type": str, "question": str}
ANSWER = {
    "id": str,
    "answerable": bool,
    "answer?": str,
    "accept?": list,
    "unit?": str,
    "unit_in_question?": bool,
    "needs?": str,
    "locator?": str,
    "evidence": list,
    "hops": int,
    "same_answer_in?": list,
}
FILE = {
    "file": str,
    "sha256": str,
    "format": str,
    "bytes": int,
    "source": str,
    "maker": str,
    "fetched?": str,
    "url?": str,
    "member?": str,
    "archive?": dict,
    "no_url?": str,
    "made_from?": dict,
    "questions": int,
}


def rows(path):
    return [json.loads(line) for line in path.read_text(encoding="utf-8").split("\n") if line]


def digest(path):
    found = hashlib.sha256()
    with path.open("rb") as stream:
        while part := stream.read(1 << 20):
            found.update(part)
    return found.hexdigest()


def fields(row, wanted):
    """What is wrong with the fields of one line."""
    known = {name.rstrip("?"): kind for name, kind in wanted.items()}
    for name in wanted:
        if not name.endswith("?") and name not in row:
            yield f"no field {name}"
    for name, value in row.items():
        if name not in known:
            yield f"unknown field {name}"
        elif type(value) is not known[name]:
            yield f"{name} is no {known[name].__name__}"
        elif value in ("", [], {}) or (isinstance(value, str) and not value.strip()):
            yield f"{name} is empty"
        elif isinstance(value, list) and not all(isinstance(v, str) and v.strip() for v in value):
            yield f"{name} has an empty entry"


def check_file(row):
    yield from fields(row, FILE)
    if not re.fullmatch(r"[0-9a-f]{64}", row["sha256"]) or row["file"] != f"{row['sha256']}.{row['format']}":
        yield "file is not the hash with the format as its ending"
    if row["bytes"] < 1:
        yield "no size"
    if ("url" in row) == ("no_url" in row):
        yield "needs an address, or the reason why it has none"
    if (row["source"] == MADE) == ("fetched" in row):
        yield "needs the day of the fetch unless it was made here"
    if "fetched" in row and not re.fullmatch(r"\d{4}-\d\d-\d\d", row["fetched"]):
        yield "fetched is no day"
    if "archive" in row and set(row["archive"]) not in ({"url", "offset", "length"}, {"url", "member"}):
        yield "the place in the archive is not complete"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--files", type=Path, metavar="DATA", help="a folder that fetch.py filled")
    a = p.parse_args()
    wrong = []

    def report(where, faults):
        wrong.extend(f"{where}: {fault}" for fault in faults)

    for line in (HERE / "SHA256SUMS").read_text(encoding="utf-8").splitlines():
        expected, name = line.split(maxsplit=1)
        if digest(HERE / name) != expected:
            report(name, ["not the published list (SHA256SUMS)"])

    common = rows(HERE / "files.jsonl")
    for r in common:
        report(f"files.jsonl {r['file'][:12]}", check_file(r))
    ids, listed = set(), {r["file"]: r for r in common}
    report("files.jsonl", ["a file stands twice"] if len(listed) != len(common) else [])
    print(f"{'set':<4}{'questions':>10}{'answerable':>12}{'on files':>10}{'files in the index':>20}")
    for folder in sorted(d for d in HERE.iterdir() if (d / "questions.jsonl").exists()):
        asked, told, own = (rows(folder / f"{n}.jsonl") for n in ("questions", "answers", "files"))
        name = folder.name
        index = {r["file"]: r for r in common + own}
        report(name, ["a file stands twice"] if len(index) != len(common) + len(own) else [])
        for r in own:
            report(f"{name}/files.jsonl {r['file'][:12]}", check_file(r))
        report(
            name,
            ["questions and answers differ"] if [q["id"] for q in asked] != [r["id"] for r in told] else [],
        )
        for q, r in zip(asked, told, strict=False):
            report(q["id"], fields(q, QUESTION))
            report(q["id"], fields(r, ANSWER))
            if q["id"] in ids:
                report(q["id"], ["the id stands twice"])
            ids.add(q["id"])
            if q["file"] not in index or not q["file"].endswith("." + q["format"]):
                report(q["id"], ["its file is not in the index"])
            if r["answerable"] != ("answer" in r) or (not r["answerable"] and "accept" in r):
                report(q["id"], ["needs an answer exactly when the file holds one"])
            if not set(r.get("same_answer_in", [])) <= set(index):
                report(q["id"], ["another file with the same answer is not in the index"])
        count = collections.Counter(q["file"] for q in asked)
        for r in own if name != "a" else common + own:
            if r["questions"] != count[r["file"]]:
                report(f"{name} {r['file'][:12]}", ["the number of questions is wrong"])
        listed.update({r["file"]: r for r in own})
        print(
            f"{name:<4}{len(asked):>10,}{sum(r['answerable'] for r in told):>12,}{len(count):>10,}{len(index):>20,}"
        )

    if a.files:
        good = 0
        for path in sorted((a.files / "files").iterdir()):
            row = listed.get(path.name)
            if row is None:
                report(path.name, ["is in no list"])
            elif path.stat().st_size != row["bytes"] or digest(path) != row["sha256"]:
                report(path.name, ["has another hash"])
            else:
                good += 1
        print(f"{good:,} files in {a.files / 'files'} have the listed hash")

    for fault in wrong[:40]:
        print("WRONG", fault)
    print(f"{len(wrong)} faults" if wrong else "everything is right")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
