"""Compare the readings of an intact file with each other. Nobody has the true text of these files.

A word counts as agreed if at least two readers that share no code give it, as often as the second of them gives it.
What an engine lacks of the agreed words is its loss, and words that no other reader has are its own. Both are signals
to look at, not verdicts: two readers can share an error, and an engine may leave something out on purpose.

agree.py ROOT SUITE TAG           writes SUITE/agree-TAG.jsonl, one row for each file and engine
agree.py ROOT SUITE TAG ENGINE    prints what this engine lacks, the worst first (--own: the words it has alone)
agree.py ROOT SUITE TAG --agreed-for ENGINE --out FILE.jsonl.gz
                                  every agreed word of every file, counted, as the families other than ENGINE's give it
TAG may join runs: f1+f2:doctwill takes every engine from reads-f1, then DocTwill from reads-f2 instead.
"""

from __future__ import annotations

import argparse
import gzip
import html
import json
import re
import sys
import unicodedata
from collections import Counter
from multiprocessing import Pool
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases, run

# Readers that stand on the same library for a format have one vote together.
FAMILY = {
    ("0.1.1", None): "doctwill",
    ("docling", "pptx"): "markitdown",
    ("docling", "xlsx"): "markitdown",
    ("docling", "xlsm"): "markitdown",
}


def family(engine, fmt):
    return FAMILY.get((engine, None)) or FAMILY.get((engine, fmt)) or engine


def clean(text):
    """The text without its markup: emphasis inside a word, pictures, addresses of links, tags, escapes.

    Two spellings of one character are the same here: a ligature and its letters, a mathematical letter and the plain one.
    """
    text = re.sub(r"!\[[^\]\n]*\]\([^)\n]*\)", " ", text)
    text = re.sub(r"\]\([^)\n]*\)", "] ", text)
    text = re.sub(r"\[\^\w+\]:?", " ", text)
    text = re.sub(r"\*+|~~|\\(?=[^\w\s])", "", text)
    text = re.sub(r"</?(?:b|i|u|s|em|strong|sub|sup|span|mark|del|ins)\b[^<>\n]{0,200}>", "", text)
    text = re.sub(r"</?[a-zA-Z!][^<>\n]{0,200}>", " ", text)
    text = re.sub(r"Unnamed: \d+|\(cid:\d+\)", " ", text)
    text = unicodedata.normalize("NFKC", html.unescape(text))
    return re.sub(r"[\u00ad\u200b-\u200f\u202a-\u202e\u2060-\u2069\ufeff]", "", text)


def words(text):
    """Numbers are left out: one reader gives the stored value, another the rounded one that a sheet shows."""
    return Counter(
        w for w in run.tokens(clean(text)) if re.search(r"[^\W\d_]", w) and (len(w) > 1 or not w.isascii())
    )


def places(lacking, have, text):
    """What became of the words that are lacking: {kind: Counter}.

    cut:       the letters are there in a row. The word was torn apart, or joined to its neighbour.
    backwards: the letters are there in the opposite order.
    fewer:     the word is there, but not as often: one passage is missing, or a line that each page repeats.
    gone:      nowhere in the reading. Words of three letters or less are only "fewer" or "gone": they are in any text.
    """
    letters = re.sub(r"[\W_]+", "", clean(text))
    kinds = {k: Counter() for k in ("cut", "backwards", "fewer", "gone")}
    for word, n in lacking.items():
        if len(word) > 3:
            for kind, form in (("cut", word), ("backwards", word[::-1])):
                extra = letters.count(form) - (have[word] if kind == "cut" or form == word else 0)
                if n and extra > 0:
                    kinds[kind][word] = min(n, extra)
                    n -= kinds[kind][word]
        if n:
            kinds["fewer" if have[word] else "gone"][word] = n
    return kinds


def source_code(fmt, text):
    """Some engines return the file as it is when they have no reader for it. That is no reading, and no vote."""
    return (
        fmt == "rtf"
        and text.lstrip().startswith("{\\rtf")
        or fmt == "dxf"
        and bool(re.match(r"\s*\d+\s*\n\s*\w", text))
    )


def agreement(read, mine, fmt):
    """The words of each family but `mine` ({family: Counter}), and the words that two of them give, as often as the
    second of them gives each."""
    votes = {}
    for other, found in read.items():
        if found is not None and family(other, fmt) != mine:
            name = family(other, fmt)
            votes[name] = votes.get(name, Counter()) | found
    agreed = Counter()
    for word in set().union(*votes.values()) if len(votes) > 1 else ():
        second = sorted((v[word] for v in votes.values()), reverse=True)[1]
        if second:
            agreed[word] = second
    return votes, agreed


def readings(texts, rows):
    """{engine: Counter of its words, or None when it gave no text} and {engine: text}."""
    fmt = rows[0]["format"]
    read, texts_read = {}, {}
    for r in rows:
        text = (texts / r["text_sha"]).read_text("utf-8") if r["status"] in run.READ else None
        read[r["engine"]] = None if text is None or source_code(fmt, text) else words(text)
        texts_read[r["engine"]] = text or ""
    return read, texts_read


def agreed_for(job):
    texts, sha, rows, engine = job
    fmt = rows[0]["format"]
    votes, agreed = agreement(readings(texts, rows)[0], family(engine, fmt), fmt)
    return {
        "sha256": sha,
        "format": fmt,
        "project": rows[0]["project"],
        "voters": sorted(votes),
        "agreed": dict(agreed.most_common()),
    }


def compare(job):
    texts, sha, rows = job
    fmt = rows[0]["format"]
    read, texts_read = readings(texts, rows)
    out = []
    for row in rows:
        votes, agreed = agreement(read, family(row["engine"], fmt), fmt)
        have = read[row["engine"]]
        lacking = agreed - (have or Counter())
        kept = have is not None and len(votes) > 1
        kinds = places(lacking, have or Counter(), texts_read[row["engine"]])
        alone = (
            Counter({w: n for w, n in have.items() if not any(w in v for v in votes.values())})
            if kept
            else Counter()
        )
        out.append(
            dict(
                sha=sha,
                doc=row["doc"],
                project=row["project"],
                format=fmt,
                engine=row["engine"],
                text_sha=row.get("text_sha"),
                size=row["size"],
                status=row["status"],
                told=bool(row.get("incomplete")),
                left_out=row.get("left_out"),
                voters=len(votes),
                agreed=agreed.total(),
                lacking=lacking.total(),
                words=have.total() if kept else 0,
                alone=alone.total(),
                lost=[w for w, _ in lacking.most_common(25)],
                **{k: v.total() for k, v in kinds.items()},
                which={k: [w for w, _ in v.most_common(25)] for k, v in kinds.items() if v},
                own=[w for w, _ in alone.most_common(25)],
                said=row.get("message") or row.get("notices", [])[:3],
            )
        )
    return out


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("root", type=Path)
    p.add_argument("suite")
    p.add_argument("tag")
    p.add_argument("engine", nargs="?")
    p.add_argument("--own", action="store_true")
    p.add_argument("--kind", choices=["cut", "backwards", "fewer", "gone"], help="only losses of this kind")
    p.add_argument(
        "--least", type=float, default=0.02, help="share of the words from which a file is printed"
    )
    p.add_argument("--formats")
    p.add_argument("--agreed-for", metavar="ENGINE")
    p.add_argument("--out", type=Path)
    args = p.parse_args()
    suite = args.root / args.suite
    target = suite / f"agree-{args.tag.replace(':', '-').replace(',', '-')}.jsonl"
    files = {}
    for spec in args.tag.split("+") if not args.engine else ():
        tag, *only = spec.split(":")
        for path in sorted((suite / f"reads-{tag}").glob("*.jsonl")):
            for row in cases.load(path):
                if only and row["engine"] not in only[0].split(","):
                    continue
                if args.formats and row["format"] not in args.formats.split(","):
                    continue
                if row["kind"] == "good" and row["repeat"] == 0 and row["threads"] == 1:
                    files.setdefault(row["sha"], {})[row["engine"]] = row
    if args.agreed_for:
        with Pool() as pool, gzip.open(args.out, "wt", encoding="utf-8") as out:
            work = (
                (suite / "cache/texts/cache", k, list(v.values()), args.agreed_for)
                for k, v in sorted(files.items())
            )
            for row in pool.imap(agreed_for, work, 16):
                print(json.dumps(row, ensure_ascii=False), file=out)
        return
    if not args.engine:
        with Pool() as pool, target.open("w") as out:
            work = ((suite / "cache/texts/cache", k, list(v.values())) for k, v in files.items())
            for rows in pool.imap(compare, work, 16):
                for row in rows:
                    print(json.dumps(row, ensure_ascii=False), file=out)
        return
    source = {r["sha256"]: r for r in cases.load(suite / "sources.jsonl")}
    part, whole, names = ("alone", "words", "own") if args.own else (args.kind or "lacking", "agreed", "lost")
    rows = [
        r | ({"lost": r["which"].get(args.kind, [])} if args.kind else {})
        for r in cases.load(target)
        if r["engine"] == args.engine
        and r[whole]
        and r[part] >= args.least * r[whole]
        and r[part]
        and (not args.formats or r["format"] in args.formats.split(","))
    ]
    rows.sort(
        key=lambda r: (r["status"] in run.READ and not r["told"] and not r["left_out"], r[part]), reverse=True
    )
    print(len(rows), "files")
    for r in rows:
        path = source[r["sha"]]["path"].rsplit("/", 1)[-1]
        how = (
            r["status"]
            if r["status"] not in run.READ
            else "told"
            if r["told"]
            else "counted"
            if r["left_out"]
            else "silent"
        )
        print(
            f"{r['format']} {r['sha'][:8]} {r['size']}B {how} {r[part]}/{r[whole]} ({r[part] / r[whole]:.0%}) "
            f"{r['project']}: {path} | {str(r['said'])[:120]} | {' '.join(r[names][:14])[:170]}"
        )


if __name__ == "__main__":
    main()
