"""The text measures again, with the reference and every reader's output tokenized alike, beside the recorded rule.

  python -I benchmarks/claims/rescore.py OUT --doctwill RUN --ledger FULL [--split dev] [--jobs 6]

The recorded text measures (comparison/full.py; loop/score.py uses the same function) tokenize the reference with
`tokens(text, False)`, Tika's output the same way, and the output of every other reader with `markdown_words`
(engines/evaluate.py). `markdown_words` first removes link targets (`](https://...)`), a list of HTML tags and HTML
entities. That suits a reference that is the visible text of a page. Where the reference is the file's own source,
as it is for Markdown, a link target or a tag in the source stays in the reference but is removed from five readers'
output, and stays in Tika's.

Each file of the split is scored by three rules, for the five recorded readers (benchmark output/) and for DocTwill
(RUN/text, from read.py):

- `recorded`: the rule above, unchanged. Its values must equal the ledgers (FULL/full-files.csv of comparison/full.py
  over the same texts, RUN/scores.jsonl); every difference is counted, printed and kept in OUT/identity.json, from
  which the page says it.
- `markdown`: for Markdown files, the reference and every reader's output, Tika's included, go through
  `markdown_words`; other formats keep the recorded rule.
- `every`: the same for every format.

Writes OUT/files.csv (file, format, engine, rule and the measures), OUT/formats.csv (per engine, format and rule),
OUT/changes.md (each format and reader where a rule changes a total) and OUT/identity.json (benchmarks/identity.py).
"""

from __future__ import annotations

import argparse
import csv
import json
import os
import sys
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parent
sys.path[:0] = [str(BASE), str(BASE / "comparison"), str(BASE / "engines"), str(BASE / "domains/scientific")]
os.environ.setdefault("CORPUS", str(BASE))
READERS = ("tika", "xberg", "docling", "markitdown", "pymupdf4llm")
RULES = ("recorded", "markdown", "every")
DEV = frozenset("0123")
MEASURES = (
    "expected",
    "reported",
    "matched",
    "order_expected",
    "order_matched",
    "number_expected",
    "number_matched",
    "recall",
    "precision",
    "order_recall",
)


def words(text, reference, engine, fmt, rule):
    from evaluate import markdown_words, tokens

    if rule == "every" or (rule == "markdown" and fmt == "md"):
        return markdown_words(text)
    if reference or engine == "tika":
        return tokens(text, False)
    return markdown_words(text)


def measures(source, rendered):
    """The measures of comparison/full.py for one reference and one output, both already tokenized."""
    counts = Counter(source)
    grams = Counter(zip(source, source[1:], source[2:], strict=False))
    numbers = Counter(t for t in source if t.isascii() and t.isdigit() and len(t) > 1)
    found = Counter(rendered)
    hits = (counts & found).total()
    ordered = (grams & Counter(zip(rendered, rendered[1:], rendered[2:], strict=False))).total()
    return {
        "expected": len(source),
        "reported": len(rendered),
        "matched": hits,
        "order_expected": grams.total(),
        "order_matched": ordered,
        "number_expected": numbers.total(),
        "number_matched": (numbers & found).total(),
        "recall": round(hits / len(source), 8) if source else "",
        "precision": round(hits / len(rendered), 8) if rendered else 0,
        "order_recall": round(ordered / grams.total(), 8) if grams else "",
    }


def score_file(job):
    from full import blob

    name, fmt, ref, outputs = job
    reference_text = blob(Path(ref["refs"]), name, ref["hash"])
    texts = {
        engine: (blob(Path(folder), name, sha) if sha else "") for engine, (folder, sha) in outputs.items()
    }
    out = []
    for rule in RULES:
        source = words(reference_text, True, None, fmt, rule)
        if not source:
            continue
        for engine, text in texts.items():
            out.append(
                {
                    "file": name,
                    "format": fmt,
                    "engine": engine,
                    "rule": rule,
                    **measures(source, words(text, False, engine, fmt, rule)),
                }
            )
    return out


def load_csv(path):
    with open(path, newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--doctwill", type=Path, required=True, help="read.py run, scored by loop/score.py")
    p.add_argument(
        "--ledger", type=Path, required=True, help="comparison/full.py's folder over the same texts"
    )
    p.add_argument("--split", choices=("dev", "all"), default="dev")
    p.add_argument("--jobs", type=int, default=6)
    a = p.parse_args()
    import identity
    from full import records
    from local_data import root

    data = root() / "benchmark-0.2.0.dev7"
    texts = identity.texts(data / "output")
    if identity.read(a.ledger, "full.py").get("texts") != texts:
        raise SystemExit(f"{a.ledger} was not made from the texts of {data / 'output'}")
    manifest = [json.loads(s) for s in (data / "corpus/manifest.jsonl").read_text().split("\n") if s.strip()]
    files = {c["file"]: c["format"] for c in manifest if a.split == "all" or c["file"][0] in DEV}
    references = {r["file"]: r for r in load_csv(data / "refs/references.csv")}
    recorded = {e: records(data / "output" / e) for e in READERS}
    ours = {r["file"]: r for r in load_csv(a.doctwill / "documents.csv") if r["file"] in files}
    if ours.keys() != files.keys():
        raise SystemExit(f"{a.doctwill} read {len(ours)} of the {len(files)} files of the split")
    jobs = []
    for name, fmt in sorted(files.items()):
        ref = references[name]
        if ref["reference"] != "ok":
            continue
        outputs = {}
        for e in READERS:
            r = recorded[e].get(name)
            if r is None or r.get("status") == "not_applicable":
                continue
            outputs[e] = (str(data / "output" / e), r["sha"] if r.get("status") == "ok" else "")
        mine = ours[name]
        outputs["doctwill"] = (
            str(a.doctwill / "text"),
            mine["output_sha256"] if mine["status"] == "ok" else "",
        )
        jobs.append((name, fmt, {**ref, "refs": str(data / "refs")}, outputs))
    with ProcessPoolExecutor(a.jobs) as pool:
        rows = [row for part in pool.map(score_file, jobs, chunksize=8) for row in part]
    a.out.mkdir(parents=True, exist_ok=True)
    with (a.out / "files.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, ["file", "format", "engine", "rule", *MEASURES], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)

    # The recorded rule must give the recorded values.
    ledger = {
        (r["file"], r["engine"]): r
        for r in load_csv(a.ledger / "full-files.csv")
        if r["file"] in files and r["engine"] in READERS
    }
    scored = {}
    if (a.doctwill / "scores.jsonl").exists():
        for s in (a.doctwill / "scores.jsonl").read_text().split("\n"):
            if s.strip():
                r = json.loads(s)
                scored[r["file"]] = r["text"]
    differ = Counter()
    checked = 0
    for r in rows:
        if r["rule"] != "recorded":
            continue
        if r["engine"] == "doctwill":
            old = scored.get(r["file"])
            pairs = [] if old is None else [("number_matched", old.get("number_matched"))]
            if old is not None and old.get("recall") is not None:
                pairs.append(("recall", old["recall"]))
        else:
            old = ledger.get((r["file"], r["engine"]))
            pairs = (
                []
                if old is None
                else [(k, old[k]) for k in ("matched", "number_matched", "reported", "recall")]
            )
        for key, value in pairs:
            checked += 1
            if value in ("", None) or abs(float(value) - float(r[key])) > 1e-6:
                differ[r["engine"], key] += 1
    print(
        f"recorded rule against the ledgers: {checked} values checked, {sum(differ.values())} differ {dict(differ)}"
    )
    identity.write(
        a.out,
        "rescore.py",
        a.split,
        [job[0] for job in jobs],
        corpus=identity.sha256(data / "corpus/manifest.jsonl"),
        texts=texts,
        doctwill=identity.build(a.doctwill),
        references={"references.csv": data / "refs/references.csv"},
        rows="files.csv",
        checks={"recorded_rule_checked": checked, "recorded_rule_differ": sum(differ.values())},
    )

    totals = defaultdict(lambda: defaultdict(float))
    for r in rows:
        t = totals[r["engine"], r["format"], r["rule"]]
        t["files"] += 1
        for k in ("number_expected", "number_matched", "matched", "expected", "reported"):
            t[k] += r[k]
        t["recall_sum"] += float(r["recall"] or 0)
        t["precision_sum"] += float(r["precision"] or 0)
        t["order_sum"] += float(r["order_recall"] or 0) if r["order_recall"] != "" else 0
        t["order_files"] += r["order_recall"] != ""
    out_rows = []
    for (engine, fmt, rule), t in sorted(totals.items()):
        out_rows.append(
            {
                "engine": engine,
                "format": fmt,
                "rule": rule,
                "files": int(t["files"]),
                "recall": round(t["recall_sum"] / t["files"], 6),
                "precision": round(t["precision_sum"] / t["files"], 6),
                "order_recall": round(t["order_sum"] / t["order_files"], 6) if t["order_files"] else "",
                "number_matched": int(t["number_matched"]),
                "number_expected": int(t["number_expected"]),
            }
        )
    with (a.out / "formats.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, list(out_rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(out_rows)
    by = {(r["engine"], r["format"], r["rule"]): r for r in out_rows}
    lines = [
        "| format | reader | rule | recall | precision | order | numbers |",
        "|---|---|---|---:|---:|---:|---:|",
    ]
    changed = 0
    for engine, fmt, rule in sorted(by):
        if rule == "recorded":
            continue
        new, old = by[engine, fmt, rule], by[engine, fmt, "recorded"]
        keys = ("recall", "precision", "order_recall", "number_matched", "number_expected")
        if all(new[k] == old[k] for k in keys):
            continue
        changed += 1

        def pair(k, new=new, old=old):
            return f"{old[k]} → {new[k]}" if old[k] != new[k] else f"{new[k]}"

        lines.append(
            f"| {fmt} | {engine} | {rule} | {pair('recall')} | {pair('precision')} | {pair('order_recall')} | "
            f"{old['number_matched']}/{old['number_expected']} → {new['number_matched']}/{new['number_expected']} |"
        )
    (a.out / "changes.md").write_text("\n".join(lines) + "\n")
    print(f"{changed} (reader, format, rule) totals change")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
