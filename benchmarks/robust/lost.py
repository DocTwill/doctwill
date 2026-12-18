"""lost.py ROOT TAG [--before TAG] [--other ENGINE] : our reader on the damaged copies, beside another reader and an
earlier head of our own.

Our readings come from damaged:TAG, the other reader's from damaged:d6 (six readings; the first counts), and only the
first reading of each copy counts. Files of known.json are left out, as in the report. Holds no text of a document.

- Totals: words kept, copies that lose words (silent, told, refused), readings with invented words.
- Words still in the file: for every copy that both read and that has such words, the words lost are put by kind of
  damage, format and how (refused whole, ended, cut and told, cut and silent).
- The copies we refuse whole, by format, with our messages (numbers taken out) and what the other reader did.
- Readings with invented words (a word with no source, as in the report), by format and by damage, beside the other
  reader on the same copies.
- With --before TAG: each copy against the earlier head of our own: read now and refused before (with or without a
  notice), refused now and read before, another text; the words kept per format at both heads and by the other reader;
  and the copies read now and not before that have words, of any length, that the reading of the intact file lacks
  (new text: made up, or hidden in the intact file and shown now). --words prints those words, for a look only.
- With --table: only the totals and the words kept per format, at both heads and by the other reader, with the numbers
  of files and copies and how it is measured, in Markdown for a report; --label TAG=NAME names a head or the
  other reader.
"""

import argparse
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from robust import report, run

HOW = {
    "refused": "refused whole",
    "ended": "ended",
    "told": "cut, told",
    "counted": "cut, told",
    "log": "cut, silent",
    "silent": "cut, silent",
}


def first(root, spec, known):
    rows, _ = report.load(root, [spec], known)
    (one,) = rows.values()
    return {(r["doc"], r["kind"]): r for r in report.first(one)}


def witnessed(one):
    """The copies with words still in the file, as the report counts them."""
    return {
        x: r for x, r in one.items() if "expected" in r and r["kind"] != "concatenated" and r.get("intact")
    }


def compared(one):
    """The readings whose new words are judged, as the report counts them: not the concatenated copies, which hold a
    second file, as what the bytes say is no invention."""
    return {
        x: r
        for x, r in one.items()
        if r["status"] in run.READ and "new_words" in r and r["kind"] != "concatenated"
    }


def lost(r):
    return r["intact"] - r["saved"]


def invents(r):
    return r.get("new_words", {}).get("other", 0)


def said(r):
    return report.how(r) not in ("silent", "log")


def state(r):
    return "ended" if r["status"] in run.FATAL else "read" if r["status"] in run.READ else "refused"


def pct(part, whole):
    return f"{100 * part / whole:.1f} %" if whole else "-"


def totals(name, one):
    w, c = witnessed(one), compared(one)
    words = sum(r["intact"] for r in w.values())
    losing = Counter(
        "silent" if not said(r) else "told" if state(r) == "read" else "refused"
        for r in w.values()
        if lost(r)
    )
    made = [r for r in c.values() if invents(r)]
    states = Counter(state(r) for r in one.values())
    print(
        f"  {name:12} keeps {pct(words - sum(map(lost, w.values())), words):>7} of {words:9} words"
        f" | losing {sum(losing.values()):4} of {len(w):4}: silent {losing['silent']:3}, told {losing['told']:3},"
        f" refused {losing['refused']:4}"
        f" | invented {len(made):3} ({sum(not said(r) for r in made):3} silent) of {len(c):4} {pct(len(made), len(c)):>7}"
        f" | refused {states['refused']:4}, ended {states['ended']}"
    )


def words(ours, theirs, other):
    ours, theirs = witnessed(ours), witnessed(theirs)
    both = sorted(set(ours) & set(theirs))
    a, b = sum(lost(ours[x]) for x in both), sum(lost(theirs[x]) for x in both)
    print(f"\n{len(both)} copies with words still in the file that both read: we lose {a} words, {other} {b}")
    how, kinds, formats = Counter(), Counter(), Counter()
    groups = defaultdict(lambda: [0, 0, 0])
    for x in both:
        r, t = ours[x], theirs[x]
        mode = HOW[report.how(r)] if lost(r) else "kept all"
        how[mode] += lost(r)
        kinds[r["kind"]] += lost(r) - lost(t)
        formats[r["format"]] += lost(r) - lost(t)
        g = groups[r["kind"], r["format"], mode]
        g[0] += 1
        g[1] += lost(r)
        g[2] += lost(t)
    print("our lost words by how:", dict(how.most_common()))
    print(f"difference by damage: {kinds.most_common(8)}")
    print(f"difference by format: {formats.most_common(8)}")
    print(f"\ndamage, format, how: copies, we lose, {other} loses")
    for key, g in sorted(groups.items(), key=lambda kv: kv[1][2] - kv[1][1])[:20]:
        print(f"  {key[0]:22} {key[1]:6} {key[2]:14} {g[0]:5} {g[1]:8} {g[2]:8}")

    print("\ncopies refused whole, by format")
    refused = defaultdict(lambda: [0, set(), 0, 0, Counter(), Counter()])
    for x in both:
        r, t = ours[x], theirs[x]
        if report.how(r) != "refused":
            continue
        g = refused[r["format"]]
        g[0] += 1
        g[1].add(r["doc"])
        g[2] += lost(r)
        g[3] += lost(t)
        g[4][re.sub(r"\d+", "N", (r.get("message") or "")[:70])] += 1
        g[5][report.how(t) if lost(t) else "kept all"] += 1
    for fmt, g in sorted(refused.items(), key=lambda kv: kv[1][3] - kv[1][2]):
        print(
            f"{fmt}: {g[0]} copies of {len(g[1])} files; we lose {g[2]} words, {other} {g[3]}; {other}: {dict(g[5])}"
        )
        for message, n in g[4].most_common(3):
            print(f"  {n:4}  {message}")


def invented(ours, theirs, other):
    ours, theirs = compared(ours), compared(theirs)
    made = [x for x, r in ours.items() if invents(r)]
    both = set(ours) & set(theirs)
    print(
        f"\nreadings with invented words: we {len(made)} of {len(ours)}, {other} {sum(map(bool, map(invents, theirs.values())))}"
        f" of {len(theirs)}; on the {len(both)} copies both read: we {sum(bool(invents(ours[x])) for x in both)},"
        f" {other} {sum(bool(invents(theirs[x])) for x in both)}; on the copies where we invent, {other} invents on"
        f" {sum(x in theirs and bool(invents(theirs[x])) for x in made)} and reads {sum(x in theirs for x in made)}"
    )
    for name, key in (("format", "format"), ("damage", "kind")):
        groups = defaultdict(lambda: [0, 0, 0, 0, 0, 0])
        for x, r in ours.items():
            g = groups[r[key]]
            g[0] += 1
            if invents(r):
                g[1] += 1
                g[2] += not said(r)
                g[3] += invents(r)
            if x in theirs:
                g[4] += 1
                g[5] += bool(invents(theirs[x]))
        print(
            f"\nby {name}: our readings with invented words (silent) of those read, share of all ours, invented words;"
            f" {other} on the same copies"
        )
        for k, g in sorted(groups.items(), key=lambda kv: -kv[1][1]):
            if g[1] or g[5]:
                print(
                    f"  {k:22} {g[1]:4} ({g[2]:3}) of {g[0]:5} {pct(g[1], len(made)):>7} {g[3]:7}   {other} {g[5]:4} of {g[4]:5}"
                )
    gap = defaultdict(lambda: [0, 0, 0, 0])
    for x in both:
        g = gap[ours[x]["format"], ours[x]["kind"]]
        g[0] += 1
        g[1] += bool(invents(ours[x]))
        g[2] += bool(invents(ours[x])) and not said(ours[x])
        g[3] += bool(invents(theirs[x]))
    print(
        f"\nwhere we invent more than {other} on the same copies (format, damage): copies, we (silent), {other}"
    )
    for (fmt, kind), g in sorted(gap.items(), key=lambda kv: kv[1][3] - kv[1][1])[:15]:
        if g[1] > g[3]:
            print(f"  {fmt:8} {kind:22} {g[0]:4} {g[1]:4} ({g[2]:3}) {g[3]:4}")


def heads(now, before):
    both = sorted(set(now) & set(before))
    moves = Counter((state(before[x]), state(now[x])) for x in both)
    print(
        f"\nagainst the earlier head, {len(both)} copies:",
        ", ".join(f"{a} -> {b} {n}" for (a, b), n in moves.most_common()),
    )
    up = [x for x in both if state(before[x]) != "read" and state(now[x]) == "read"]
    w = witnessed(now)
    print(
        f"read now, not before: {len(up)}; with a notice {sum(said(now[x]) for x in up)}, without {sum(not said(now[x]) for x in up)};"
        f" with invented words {sum(bool(invents(now[x])) for x in up)};"
        f" words still in the file kept {sum(w[x]['saved'] for x in up if x in w)} of {sum(w[x]['intact'] for x in up if x in w)}"
    )
    for fmt, n in Counter(now[x]["format"] for x in up).most_common(12):
        told = sum(said(now[x]) for x in up if now[x]["format"] == fmt)
        print(f"  {fmt:8} {n:4} read, {told:4} with a notice")
    same = [x for x in both if state(before[x]) == state(now[x]) == "read"]
    print(
        f"read on both: {len(same)}, another text {sum(before[x].get('text_sha') != now[x].get('text_sha') for x in same)}"
    )
    return up


def formats(now, before, theirs, other):
    """Words still in the file that are kept, per format: the earlier head, this one and the other reader."""

    def kept(one):
        got = defaultdict(lambda: [0, 0])
        for r in witnessed(one).values():
            got[r["format"]][0] += r["saved"]
            got[r["format"]][1] += r["intact"]
        return got

    a, b, t = kept(before), kept(now), kept(theirs)
    print(f"\nwords still in the file that are kept, per format: before, now, {other}")
    for fmt in sorted(b, key=lambda f: -b[f][1]):
        print(f"  {fmt:8} {pct(*a[fmt]):>8} {pct(*b[fmt]):>8} {pct(*t[fmt]):>8}   ({b[fmt][1]} words)")


def shown(root, now, up, words=False):
    """The copies read now and not before, against the reading of the intact file of the same head: every word that
    the intact reading lacks, of any length (a short number too). Such a word is new text: made up, or hidden in the
    intact file and shown now."""
    store = root / "damaged/cache/texts/cache"
    found = Counter()
    for x in up:
        r, good = now[x], now.get((x[0], "good"))
        if not good or good["status"] not in run.READ or r["status"] not in run.READ:
            continue
        intact = set(run.tokens((store / good["text_sha"]).read_text(errors="replace")))
        new = Counter(
            w for w in run.tokens((store / r["text_sha"]).read_text(errors="replace")) if w not in intact
        )
        if new:
            found[r["format"]] += 1
            if words:
                print(
                    f"  {r['format']:6} {r['kind']:16} {r['doc'][:8]} {sum(new.values()):5} new: {' '.join(w[:20] for w, _ in new.most_common(12))}"
                )
    print(
        f"copies read now and not before with words that the intact reading lacks (any length): {found.total()} of"
        f" {len(up)}, by format {dict(found.most_common())}"
    )


def table(heads, theirs, other):
    """Markdown for a report: the totals and the words kept per format at each head of ours and by the other reader,
    with the numbers of files and copies. heads: [(name, readings)], the last one is the head the numbers of copies
    come from."""
    last = heads[-1][1]
    copies = [x for x in last if x[1] != "good"]
    print(
        f"{len(copies):,} damaged copies of {len({x[0] for x in last}):,} published test files in"
        f" {len({r['format'] for r in last.values()})} formats, {len({x[1] for x in copies})} kinds of damage; first"
        " readings.\n"
    )
    print(
        "| reader | copies with words still in the file | words still in the file | kept | copies that lose words:"
        " silent / told / refused | readings with invented words (silent) | copies refused |"
    )
    print("|---|--:|--:|--:|--:|--:|--:|")
    for name, one in heads + [(other, theirs)]:
        w, c = witnessed(one), compared(one)
        words = sum(r["intact"] for r in w.values())
        losing = Counter(
            "silent" if not said(r) else "told" if state(r) == "read" else "refused"
            for r in w.values()
            if lost(r)
        )
        made = [r for r in c.values() if invents(r)]
        print(
            f"| {name} | {len(w):,} | {words:,} | {pct(words - sum(map(lost, w.values())), words)} |"
            f" {losing['silent']} / {losing['told']} / {losing['refused']} |"
            f" {len(made)} ({sum(not said(r) for r in made)}) of {len(c):,} | {sum(state(r) == 'refused' for r in one.values()):,} |"
        )

    def kept(one):
        got = defaultdict(lambda: [0, 0, 0])
        for r in witnessed(one).values():
            g = got[r["format"]]
            g[0] += r["saved"]
            g[1] += r["intact"]
            g[2] += 1
        return got

    per = [kept(one) for _, one in heads + [(other, theirs)]]
    files, damaged = defaultdict(set), Counter()
    for x in copies:
        files[last[x]["format"]].add(x[0])
        damaged[last[x]["format"]] += 1
    print("\nWords still in the file that are kept, per format:\n")
    print(
        "| format | files | damaged copies | with words still in the file | words still in the file | "
        + " | ".join(name for name, _ in heads)
        + f" | {other} |"
    )
    print("|---|--:|--:|--:|--:|" + "--:|" * (len(heads) + 1))
    for fmt in sorted(per[-2], key=lambda f: -per[-2][f][1]):
        print(
            f"| {fmt} | {len(files[fmt])} | {damaged[fmt]} | {per[-2][fmt][2]} | {per[-2][fmt][1]:,} | "
            + " | ".join(pct(g[fmt][0], g[fmt][1]) for g in per)
            + " |"
        )
    print("""
How it is measured. Each copy is a published test file of the open half with one kind of damage. The words still in
the file are the words of a reader's own reading of the intact file that the damaged bytes still hold. A copy keeps the
share of them that its reading has; a refused copy keeps none. A copy that loses words is told when a notice says that
text may be missing, or when it is refused; otherwise it is silent. An invented word is a word of the reading that is
neither in the reading of the intact file nor in the bytes of the copy. Each reader is judged against its own reading of
the intact file, so the words still in the file differ between readers. Concatenated copies hold two files and are not
counted for words kept nor for invented words: what the bytes of a copy say is no invention.""")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("root", type=Path)
    p.add_argument("tag")
    p.add_argument("--before", help="tag of an earlier head of our reader on the damaged copies")
    p.add_argument("--other", default="tika")
    p.add_argument(
        "--words",
        action="store_true",
        help="print the new words of each copy read now (for a look, not for a report)",
    )
    p.add_argument("--table", action="store_true", help="print only the tables for a report, in Markdown")
    p.add_argument(
        "--label", action="append", default=[], metavar="TAG=NAME", help="the name of a head in --table"
    )
    args = p.parse_args()
    known = set(json.loads((args.root / "foreign/known.json").read_text()))
    ours = first(args.root, f"damaged:{args.tag}:doctwill", known)
    theirs = first(args.root, f"damaged:d6:{args.other}", known)
    before = first(args.root, f"damaged:{args.before}:doctwill", known) if args.before else None
    if args.table:
        label = dict(x.split("=", 1) for x in args.label)
        named = ([(label.get(args.before, args.before), before)] if before else []) + [
            (label.get(args.tag, args.tag), ours)
        ]
        return table(named, theirs, label.get(args.other, args.other))
    print("totals (first readings):")
    if before:
        totals(f"before {args.before}", before)
    totals(f"now {args.tag}", ours)
    totals(args.other, theirs)
    words(ours, theirs, args.other)
    invented(ours, theirs, args.other)
    if before:
        up = heads(ours, before)
        formats(ours, before, theirs, args.other)
        shown(args.root, ours, up, args.words)


if __name__ == "__main__":
    main()
