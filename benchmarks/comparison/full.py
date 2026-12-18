"""Score every expected cell, including unavailable formats and unsigned text witnesses.

--split dev scores only the development files (the first hex character of the SHA-256 in 0123, as in claims/build.py):
the held-out texts of a new reading are not opened before the final switch. DEST gets identity.json beside the rows
(benchmarks/identity.py): the texts, the split, the files and the reference that they were made from. A record without
a time (rivals.py export keeps none) has none in the rows either.
"""

import argparse
import csv
import hashlib
import json
import os
import statistics
import sys
import zlib
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(BASE / "comparison"), str(BASE / "engines"), str(BASE / "domains/scientific"), str(BASE)]
os.environ.setdefault("CORPUS", str(BASE))
import identity
from evaluate import markdown_words, save, tokens
from papers import JOURNALS, measure
from shared import READERS

DEV = frozenset("0123")  # the development files, by the first hex character of the SHA-256
FAILED = ("error", "worker_error", "memory", "crash")  # a timeout is counted apart


def load(path):
    with path.open(newline="") as f:
        return list(csv.DictReader(f))


def records(folder):
    rows = {}
    for path in sorted(folder.glob("worker-*.jsonl")):
        for r in map(json.loads, path.read_text().splitlines()):
            if r["file"] in rows or r["engine"] != folder.name:
                raise ValueError(f"Wrong or duplicate measurement in {path}")
            rows[r["file"]] = r
    return rows


def blob(folder, name, digest):
    raw = zlib.decompress((folder / (name + ".z")).read_bytes())
    if hashlib.sha256(raw).hexdigest() != digest:
        raise ValueError("Corrupt output " + name)
    return raw.decode()


def time_of(r):
    """A record's time in ms, or "" where it has none (rivals.py export keeps no time)."""
    return "" if r.get("ms") is None else r["ms"]


def one(job):
    source, ref, observations, out, refs, paper, jats = job
    name = source["file"]
    words = tokens(blob(refs, name, ref["hash"]), False) if ref["reference"] == "ok" else []
    if len(words) != int(ref["expected"]):
        raise ValueError(name)
    source_counts = Counter(words)
    grams = Counter(zip(words, words[1:], words[2:], strict=False))
    number_counts = Counter(t for t in words if t.isascii() and t.isdigit() and len(t) > 1)
    result = []
    articles = []
    if paper:
        xml = jats / (paper["id"] + ".xml")
        if hashlib.sha256(xml.read_bytes()).hexdigest() != paper["sha256"]:
            raise ValueError(xml)
    for engine, r in observations.items():
        raw = blob(out / engine, name, r["sha"]) if r.get("status") == "ok" else ""
        row = {
            "engine": engine,
            "version": r.get("version", ""),
            "file": name,
            "format": source["format"],
            "group": source["group"],
            "status": r["status"],
            "error": r.get("error", ""),
            "ms": time_of(r),
            "chars": r.get("chars", ""),
            "output_sha256": r.get("sha", ""),
            "reference": ref["reference"],
            "expected": len(words),
        }
        metrics = [
            "reported",
            "matched",
            "order_matched",
            "order_expected",
            "number_expected",
            "number_matched",
            "recall",
            "precision",
            "f1",
            "order_recall",
        ]
        row.update(dict.fromkeys(metrics, ""))
        if words and r["status"] != "not_applicable":
            rendered = tokens(raw, False) if engine == "tika" else markdown_words(raw)
            found = Counter(rendered)
            hits = (source_counts & found).total()
            ordered = (grams & Counter(zip(rendered, rendered[1:], rendered[2:], strict=False))).total()
            row.update(
                reported=len(rendered),
                matched=hits,
                order_matched=ordered,
                order_expected=grams.total(),
                number_expected=number_counts.total(),
                number_matched=(number_counts & found).total(),
                recall=round(hits / len(words), 8),
                precision=round(hits / len(rendered), 8) if rendered else 0,
                f1=round(2 * hits / (len(rendered) + len(words)), 8),
                order_recall=round(ordered / grams.total(), 8) if grams else "",
            )
        if paper:
            values, _ = measure(raw, xml)
            articles.append(
                {
                    "engine": engine,
                    "id": paper["id"],
                    "scie": int(paper["journal"] in JOURNALS),
                    "status": r["status"],
                    "ms": time_of(r),
                    **values,
                }
            )
        result.append(row)
    return result, articles


def summary(rows):
    groups = defaultdict(list)
    for r in rows:
        for field, key in [("group", r["group"]), ("format", r["format"]), ("all", "all")]:
            groups[r["engine"], field, key].append(r)
    for (engine, field, key), g in sorted(groups.items()):
        applicable = [r for r in g if r["status"] != "not_applicable"]
        timed = [float(r["ms"]) for r in applicable if r["ms"] != ""]
        scorable = [r for r in applicable if r["recall"] != ""]

        def avg(k, scorable=scorable):
            values = [float(r[k]) for r in scorable if r[k] != ""]
            return round(statistics.mean(values), 7) if values else ""

        yield {
            "engine": engine,
            "cohort": field,
            "key": key,
            "inputs": len(g),
            "attempted": len(applicable),
            "nonempty": sum(r["status"] == "ok" for r in g),
            "empty": sum(r["status"] == "empty" for r in g),
            "failed": sum(r["status"] in FAILED for r in g),
            "timeouts": sum(r["status"] == "timeout" for r in g),
            "scorable": len(scorable),
            "macro_recall": avg("recall"),
            "macro_precision": avg("precision"),
            "macro_f1": avg("f1"),
            "macro_order": avg("order_recall"),
            "number_matched": sum(int(r["number_matched"]) for r in scorable),
            "number_expected": sum(int(r["number_expected"]) for r in scorable),
            "median_ms": round(statistics.median(timed), 4) if timed else "",
            "p95_ms": round(statistics.quantiles(timed, n=100, method="inclusive")[94], 4)
            if len(timed) > 1
            else "",
            "sum_ms": round(sum(timed), 4),
        }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("data", "results", "refs", "jats", "dest"):
        cli.add_argument(key, type=Path)
    cli.add_argument("--jobs", type=int, default=5)
    cli.add_argument("--engines", nargs="+", choices=READERS, default=READERS)
    cli.add_argument("--split", choices=("all", "dev"), default="all", help="dev: the development files only")
    a = cli.parse_args()
    every = list(map(json.loads, (a.data / "manifest.jsonl").read_text().splitlines()))
    references = {r["file"]: r for r in load(a.refs / "references.csv")}
    if len({r["file"] for r in every}) != len(every) or {r["file"] for r in every} != references.keys():
        raise ValueError("Input set mismatch")
    files = [r for r in every if a.split == "all" or r["sha256"][0] in DEV]
    names = {r["file"] for r in files}
    witness = {
        r["id"]: r
        for r in map(json.loads, (BASE / "domains/scientific/witnesses.jsonl").read_text().splitlines())
    }
    papers = {
        r["sha256"]: witness[r["id"]]
        for r in map(json.loads, (BASE / "complete/papers.jsonl").read_text().splitlines())
        if r["status"] == "ready"
    }
    in_split = sum(r["sha256"] in papers for r in files)
    engines = {e: records(a.results / e) for e in a.engines}
    for e, obs in engines.items():
        expected = {k["file"] for k in every if k["file"].endswith(".pdf") or e != "pymupdf4llm"}
        if obs.keys() != expected or len({r["version"] for r in obs.values()}) != 1:
            raise ValueError(f"Invalid results for {e}, expected {len(expected)}, got {len(obs)}")
        engines[e] = {k: r for k, r in obs.items() if k in names}
    a.dest.mkdir(parents=True, exist_ok=True)
    tasks = [
        (
            r,
            references[r["file"]],
            {e: m.get(r["file"], {"status": "not_applicable"}) for e, m in engines.items()},
            a.results,
            a.refs,
            papers.get(r["sha256"]),
            a.jats,
        )
        for r in files
    ]
    rows = []
    papers = []
    with ProcessPoolExecutor(a.jobs) as pool:
        for i, (rs, ss) in enumerate(pool.map(one, tasks), 1):
            rows.extend(rs)
            papers.extend(ss)
            if i % 200 == 0:
                print(i, flush=True)
    if len(papers) != in_split * len(
        a.engines
    ):  # every paper of the files (849 in all of the frozen corpus, none in
        # a corpus of other files, such as the unseen set, whose data folder has no JATS) scored for every reader
        raise ValueError("Missing scientific papers")
    save(a.dest / "full-files.csv", rows)
    save(a.dest / "full-summary.csv", list(summary(rows)))
    if papers:
        save(a.dest / "full-papers.csv", papers)
    else:  # a split without a scientific paper
        (a.dest / "full-papers.csv").unlink(missing_ok=True)
    identity.write(
        a.dest,
        "full.py",
        a.split,
        names,
        corpus=identity.sha256(a.data / "manifest.jsonl"),
        texts=identity.texts(a.results),
        references={"references.csv": a.refs / "references.csv"},
        rows="full-files.csv",
    )
