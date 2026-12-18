"""heads.py ROOT SUITE BEFORE NOW [--engine ENGINE] : what changed in one reader's readings of a suite from one head
to the next.

For every input read at both tags (the first reading), whether it ends the same and gives the same text: same text,
same text with other notices, another text, read now and refused before, refused now and read before, ended. A healthy
file must read the same; a damaged one may read better. By format, with the words of the inputs whose text changed.
Holds no text of a document: counts, and the digests of the first inputs of each change.
"""

import argparse
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from robust import cases, report, run


def readings(root, suite, tag, engine):
    rows = []
    for path in sorted((root / suite / f"reads-{tag}").glob(f"{engine}.*.jsonl")):
        rows += cases.load(path)
    if not rows:
        raise SystemExit(f"no readings of {engine} in {suite}/reads-{tag}")
    report.unsupported(rows)
    return {(r["doc"], r["kind"]): r for r in report.first(rows)}


def state(r):
    return "ended" if r["status"] in run.FATAL else "read" if r["status"] in run.READ else "refused"


def change(a, b):
    sa, sb = state(a), state(b)
    if sa != sb:
        return f"{sa} -> {sb}"
    if sa != "read":
        return f"{sa} both"
    if a.get("text_sha") != b.get("text_sha"):
        return "another text"
    if a.get("notices") != b.get("notices") or a.get("status") != b.get("status"):
        return "same text, other notices"
    return "same text"


def main():
    p = argparse.ArgumentParser()
    p.add_argument("root", type=Path)
    p.add_argument("suite")
    p.add_argument("before")
    p.add_argument("now")
    p.add_argument("--engine", default="doctwill")
    args = p.parse_args()
    a = readings(args.root, args.suite, args.before, args.engine)
    b = readings(args.root, args.suite, args.now, args.engine)
    both = sorted(set(a) & set(b))
    heads = (
        {r.get("revision") or r.get("version") for r in a.values()},
        {r.get("revision") or r.get("version") for r in b.values()},
    )
    print(
        f"{args.suite}, {args.engine}: {len(both)} inputs read at {args.before} {sorted(heads[0])} and {args.now} {sorted(heads[1])}"
        f" (only before {len(set(a) - set(b))}, only now {len(set(b) - set(a))})"
    )
    changes = Counter()
    formats = defaultdict(Counter)
    words = defaultdict(lambda: [0, 0])
    first = defaultdict(list)
    for x in both:
        c = change(a[x], b[x])
        changes[c] += 1
        if c != "same text":
            formats[a[x]["format"]][c] += 1
            first[c].append(x[0][:12] + ("" if x[1] == "good" else f" {x[1]}"))
        if c == "another text":
            words[a[x]["format"]][0] += a[x].get("words", 0)
            words[a[x]["format"]][1] += b[x].get("words", 0)
    for c, n in changes.most_common():
        print(f"  {c:26} {n:6}")
    if formats:
        print("\nby format, the changes:")
        for fmt, got in sorted(formats.items(), key=lambda kv: -kv[1].total()):
            more = (
                f"; another text: {words[fmt][0]} words before, {words[fmt][1]} now" if fmt in words else ""
            )
            print(f"  {fmt:8} " + ", ".join(f"{c} {n}" for c, n in got.most_common()) + more)
        print("\nthe first inputs of each change:")
        for c, got in first.items():
            print(f"  {c}: {', '.join(got[:6])}")


if __name__ == "__main__":
    main()
