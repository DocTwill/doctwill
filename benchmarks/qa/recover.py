"""Check searchable answer spans. No answer generation, model evaluation or parser-derived ground truth."""

import argparse
import csv
import math
import os
import sqlite3
import sys
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(BASE / "comparison"), str(BASE / "engines")]
os.environ.setdefault("CORPUS", str(BASE))
from full import READERS, blob, load, markdown_words, records, save, tokens


def phrase(words):
    return " " + " ".join(words) + " "


def find_candidates(source, questions):
    # A literal is a weak witness. Restrict this diagnostic to unique, sufficiently
    # long verbatim targets independently present in the original reference.
    out = []
    seen = set()
    for key, query, answer, origin, kind in questions:
        answer_words = tokens(answer, False)
        if len("".join(answer_words)) < 4:
            continue
        label = phrase(answer_words)
        if label in seen or label in phrase(tokens(query, False)) or source.count(label) != 1:
            continue
        seen.add(label)
        out.append((key, tokens(query, False), label, origin, kind))
    return out


def matches(data, queries):
    # Each loader receives identical downstream lexical processing.
    # Tied nonzero scores retain document order. No matching term means no hit.
    words = {w for _, q, *_ in queries for w in q}
    passages = [data[i : i + 256] for i in range(0, len(data), 224)]
    total = len(passages)
    postings = defaultdict(list)
    avg = sum(map(len, passages)) / max(1, total)
    for i, passage in enumerate(passages):
        lengths = 1.2 * (0.25 + 0.75 * len(passage) / avg)
        for word, n in Counter(w for w in passage if w in words).items():
            postings[word].append((i, n * 2.2 / (n + lengths)))
    bodies = [phrase(p) for p in passages]
    whole = phrase(data)
    for qid, question, needle, origin, kind in queries:
        scores = defaultdict(float)
        for word in question:
            hits = postings[word]
            weight = math.log(1 + (total - len(hits) + 0.5) / (len(hits) + 0.5))
            for i, v in hits:
                scores[i] += v * weight
        top = sorted(scores, key=lambda i: (-scores[i], i))[:5]
        first = next((j for j, i in enumerate(top, 1) if needle in bodies[i]), 0)
        yield (qid, origin, kind, int(needle in whole), int(first == 1), int(first > 0))


def one(job):
    name, source, results, refs, root, questions = job
    cases = []
    if source["reference"] == "ok":
        witness = phrase(tokens(blob(refs, name, source["hash"]), False))
        cases = find_candidates(witness, questions)
    summary = []
    audit = []
    for engine, row in results.items():
        if not cases:
            continue
        body = blob(root / engine, name, row["sha"]) if row["status"] == "ok" else ""
        data = tokens(body, False) if engine == "tika" else markdown_words(body)
        for qid, origin, kind, retained, first, five in matches(data, cases):
            audit.append((engine, qid, origin, kind, retained, first, five))
    for mode in ("all", "agent", "masked", "rule_direct"):
        for engine in results:
            selected = [
                r
                for r in audit
                if r[0] == engine
                and (
                    mode == "all"
                    or (mode == "agent" and r[2] == "agent")
                    or (
                        mode == "masked"
                        and r[2] == "rule"
                        and (r[3].startswith("masked_") or r[3] == "cloze")
                    )
                    or (
                        mode == "rule_direct"
                        and r[2] == "rule"
                        and not (r[3].startswith("masked_") or r[3] == "cloze")
                    )
                )
            ]
            if not selected and mode != "all":
                continue
            summary.append(
                {
                    "engine": engine,
                    "file": name,
                    "mode": mode,
                    "eligible": len(selected),
                    "retained": sum(v[4] for v in selected),
                    "top1": sum(v[5] for v in selected),
                    "top5": sum(v[6] for v in selected),
                }
            )
    return summary, audit


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for arg in ("database", "root", "refs", "dest"):
        cli.add_argument(arg, type=Path)
    cli.add_argument("--jobs", type=int, default=6)
    a = cli.parse_args()
    a.dest.mkdir(exist_ok=True, parents=True)
    with sqlite3.connect(a.database.as_uri() + "?mode=ro", uri=True) as db:
        names = [row[0] for row in db.execute("SELECT file FROM documents ORDER BY file")]
        refs = {r["file"]: r for r in load(a.refs / "references.csv")}
        outputs = {e: records(a.root / e) for e in READERS}
        tasks = []
        for name in names:
            data = {e: r[name] for e, r in outputs.items() if e != "pymupdf4llm" or name.endswith(".pdf")}
            questions = db.execute(
                "SELECT id,question,answer,origin,kind FROM qa WHERE file=? ORDER BY rowid", (name,)
            ).fetchall()
            tasks.append((name, refs[name], data, a.refs, a.root, questions))
    totals = defaultdict(Counter)
    rows = []
    with (a.database.parent / "literal-probes.csv").open("w") as f, ProcessPoolExecutor(a.jobs) as pool:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["engine", "question_id", "origin", "kind", "retained", "top1", "top5"])
        for i, (selected, detail) in enumerate(pool.map(one, tasks), 1):
            w.writerows(detail)
            rows.extend(selected)
            for r in selected:
                t = totals[r["engine"], r["mode"]]
                t["attempted"] += 1
                t["files_with_probe"] += int(r["eligible"] > 0)
                for k in ("eligible", "retained", "top1", "top5"):
                    t[k] += r[k]
            if i % 300 == 0:
                print(i, flush=True)
    save(a.dest / "literal-by-file.csv", rows)
    save(a.dest / "literal.csv", [{"engine": k[0], "mode": k[1], **v} for k, v in sorted(totals.items())])
