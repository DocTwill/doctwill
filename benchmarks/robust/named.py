"""named.py ROOT NAMED SPEC... [--known KNOWN] [--top N --out CSV] : the share of the agreed words that each reader
leaves out without a word (the silent share of report.py: silent, or told only in the log; DXF out), over all files of
a suite, without the files named in NAMED, and over those alone.

NAMED holds the SHA-256 digests of files whose names were handed on to be repaired: one digest per line, or a CSV with
a column "sha256". A reading made after such repairs is no blind number on the named files; on the other files it
still is one, and the number to compare it with is the share of the first reading over the same files, not over all.
--top N writes to CSV the N files where one reader (--engine, ours by default) leaves out the most agreed words without
a word, by weight, each marked when it was named. Holds no text of a document unless --words: counts, digests and the
addresses of the published files.
"""

import argparse
import csv
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from robust import report, run


def digests(path):
    lines = path.read_text().splitlines()
    if lines and "sha256" in lines[0].split(","):
        return {row["sha256"]: row.get("rank", "yes") for row in csv.DictReader(lines)}
    return {line.strip(): "yes" for line in lines if line.strip()}


def silent(a, r):
    return a["lacking"] if r["status"] in run.READ and report.how(r) in ("silent", "log") else 0


def cell(pairs):
    agreed = sum(a["agreed"] for a, _ in pairs)
    lost = sum(silent(a, r) for a, r in pairs)
    return f"{lost} / {agreed} = {lost / agreed:.2%}" if agreed else "–"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("root", type=Path)
    p.add_argument("named", type=Path)
    p.add_argument("runs", nargs="+", help="SUITE:TAG or SUITE:TAG:ENGINE,ENGINE, as for report.py")
    p.add_argument(
        "--known", type=Path, help="known.json of outside.py: files we worked with before, left out"
    )
    p.add_argument("--engine", default="doctwill")
    p.add_argument("--top", type=int, default=0)
    p.add_argument("--out", type=Path)
    p.add_argument("--words", action="store_true", help="add ten of the words left out to each row of --out")
    args = p.parse_args()
    named = digests(args.named)
    known = set(json.loads(args.known.read_text())) if args.known else set()
    rows, origin = report.load(args.root, args.runs, known)
    agreed, used = report.agreements(args.root, rows, origin, args.runs)
    for suite, name in used.items():
        print(f"{suite}: agreement {name}")
    print("suite | reader | reading | all files | without the named | the named alone")
    found = []
    for (suite, engine), pairs in sorted(agreed.items()):
        pairs = [(a, r) for a, r in pairs if r["format"] not in report.RAW]
        rest = [(a, r) for a, r in pairs if a["sha"] not in named]
        alone = [(a, r) for a, r in pairs if a["sha"] in named]
        tag, version = origin[suite, engine]
        print(f"{suite} | {engine} | {tag} {version} | {cell(pairs)} | {cell(rest)} | {cell(alone)}")
        if engine == args.engine:
            found += [(silent(a, r), suite, a, r) for a, r in pairs if silent(a, r)]
    if not (args.top and args.out):
        return
    found.sort(key=lambda x: (-x[0], -x[2]["agreed"]))
    sources = {}
    for suite in {s for _, s, _, _ in found}:
        with open(args.root / suite / "sources.jsonl") as lines:
            for line in lines:
                s = json.loads(line)
                sources[s["sha256"]] = s
    with open(args.out, "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(
            [
                "rank",
                "suite",
                "project",
                "file",
                "format",
                "agreed words",
                "left out without a word",
                "share",
                "named before (rank)",
                "sha256",
                "where",
            ]
            + (["ten of them"] if args.words else [])
        )
        for i, (lost, suite, a, r) in enumerate(found[: args.top], 1):
            s = sources.get(a["sha"], {})
            w.writerow(
                [
                    i,
                    suite,
                    a["project"],
                    s.get("path", ""),
                    a["format"],
                    a["agreed"],
                    lost,
                    f"{lost / a['agreed']:.1%}",
                    named.get(a["sha"], ""),
                    a["sha"],
                    s.get("url", ""),
                ]
                + ([" ".join(a["lost"][:10])] if args.words else [])
            )
    total, top = sum(x[0] for x in found), sum(x[0] for x in found[: args.top])
    print(
        f"{args.engine}: {len(found)} files leave out {total} agreed words without a word; the first {args.top} hold "
        f"{top} ({top / total:.0%}), {sum(1 for x in found[: args.top] if x[2]['sha'] in named)} of them named; {args.out}"
    )


if __name__ == "__main__":
    main()
