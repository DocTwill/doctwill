"""Evaluate the first-pass Markdown and all repeat timings with deterministic metrics."""

import argparse
import csv
import hashlib
import html
import json
import re
import sys
import unicodedata
import zlib
from collections import Counter
from pathlib import Path
from statistics import mean, median, quantiles

from compare import ENGINES, HERE, load_inputs

sys.path.insert(0, str(HERE.parent / "realworld"))
from score import TAGS, TAGS_032, tokens
from sources import reference

# ![description](address of a picture): the address is no word of the page, and the description counts neither for nor
# against, whoever writes it (rule 24 of claims/CONDITIONS-040.md). By the rules of 0.3.2, whose list of marks is
# TAGS_032, both count.
PICTURE = re.compile(
    r"!\[(?:(?!!\[|\]\(|\n[ \t]*\n).){0,4000}\]"
    r"\((?:<[^<>\n]{0,8192}>|[^()\n]{0,8192}(?:\([^()\n]{0,4096}\)[^()\n]{0,4096}){0,8})\)",
    re.DOTALL,
)


def markdown_words(body, tags=TAGS):
    # An embedded link target is usually absent from the visible text.
    if tags is not TAGS_032:
        body = PICTURE.sub(" ", body)
    return tokens(
        re.sub(r"(?<=\])\((?:https?://|mailto:)[^()\n]{1,4096}\)", " ", body, flags=re.IGNORECASE), True, tags
    )


def quality(source, body):
    words = markdown_words(body)
    matched = (Counter(source) & Counter(words)).total()

    def grams(t):
        return Counter(zip(t, t[1:], t[2:]))

    ordered = (grams(source) & grams(words)).total()
    return {
        "recall": matched / len(source),
        "precision": matched / len(words) if words else 0,
        "token_f1": 2 * matched / (len(source) + len(words)),
        "triples": ordered / (len(source) - 2),
    }


def parse_records(folder):
    with (folder / "round1.jsonl").open() as stream:
        return [json.loads(line) for line in stream]


def read_body(folder, record):
    if record["status"] != "ok":
        return ""
    raw = zlib.decompress((folder / (record["file"] + ".z")).read_bytes())
    if hashlib.sha256(raw).hexdigest() != record["sha"]:
        raise ValueError("Changed output")
    return raw.decode()


def save(path, rows):
    with path.open("w", encoding="utf-8", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def evaluate(args):
    files = load_inputs(args.files, HERE / "public.jsonl")
    refs = {}
    for path in files:
        body, _ = reference(path)
        refs[path.name] = tokens(body, False)
    manifest = list(map(json.loads, (HERE / "public.jsonl").read_text().splitlines()))
    for info in manifest:
        if len(refs[info["file"]]) != info["source_tokens"]:
            raise ValueError("Source token count changed. Check Poppler and lxml versions.")
    results = []
    init = []
    by_format = []
    timings = []
    for engine in args.engines:
        folder = args.output / "measured" / engine
        expected = {name for name in refs if engine != "pymupdf4llm" or name.endswith(".pdf")}
        passes = []
        for i in range(1, args.rounds + 1):
            setup = json.loads((folder / f"init{i}.json").read_text())
            init.append(
                {
                    "engine": engine,
                    "version": setup["version"],
                    "round": i,
                    "import_ms": setup["setup_ms"],
                    "ready_s": setup["ready_s"],
                }
            )
            records = list(map(json.loads, (folder / f"round{i}.jsonl").read_text().splitlines()))
            index = {r["file"]: r for r in records}
            if len(index) != len(records) or index.keys() != expected:
                raise ValueError(f"Incomplete {engine} round {i}")
            passes.append(index)
            timings.extend(records)
        samples = []
        for name in sorted(expected):
            rows = [r[name] for r in passes]
            text = read_body(folder, rows[0])
            samples.append(
                {
                    "engine": engine,
                    "file": name,
                    "ext": name.split(".")[-1],
                    "nonempty": int(all(r["status"] == "ok" for r in rows)),
                    "repeatable": int(len({(r["status"], r.get("sha")) for r in rows}) == 1),
                    "median_ms": median(r["ms"] for r in rows),
                    **quality(refs[name], text),
                }
            )
        results.extend(samples)
        for fmt in ["all", "pdf", "docx", "pptx", "xlsx"]:
            group = [r for r in samples if fmt == "all" or r["ext"] == fmt]
            if not group or (fmt == "all" and engine == "pymupdf4llm"):
                continue
            times = [r["median_ms"] for r in group]
            keys = [r["file"] for r in group]
            run_times = [sum(p[k]["ms"] for k in keys) / 1000 for p in passes]
            summary = {
                "engine": engine,
                "version": setup["version"],
                "format": fmt,
                "files": len(group),
                "nonempty": sum(r["nonempty"] for r in group),
                "repeatable": sum(r["repeatable"] for r in group),
                "seconds": median(run_times),
                "min_s": min(run_times),
                "max_s": max(run_times),
                "p50_ms": median(times),
                "p95_ms": quantiles(times, n=100, method="inclusive")[94],
                "recall_pct": 100 * mean(r["recall"] for r in group),
                "order_pct": 100 * mean(r["triples"] for r in group),
                "pdf_f1_pct": 100 * mean(r["token_f1"] for r in group) if fmt == "pdf" else "",
                "peak_rss_mib": max(r["peak_mib"] for p in passes for r in p.values())
                if fmt == "all" or engine == "pymupdf4llm"
                else "",
            }
            by_format.append(summary)
            if fmt in ["all", "pdf"]:
                print(
                    engine, fmt, *[round(v, 3) if type(v) is float else v for v in list(summary.values())[3:]]
                )
    # Also compare engines on the intersection, excluding a document
    # for everyone when any multi-format reader refused it.
    common = {p.name for p in files}
    for engine in args.engines:
        if engine != "pymupdf4llm":
            common.intersection_update(r["file"] for r in results if r["engine"] == engine and r["nonempty"])
    matched = []
    for engine in args.engines:
        if engine == "pymupdf4llm" or not common:
            continue
        g = [r for r in results if r["engine"] == engine and r["file"] in common]
        batch = [
            sum(r["ms"] for r in timings if r["engine"] == engine and r["file"] in common and r["round"] == i)
            / 1000
            for i in range(1, args.rounds + 1)
        ]
        matched.append(
            {
                "engine": engine,
                "shared": len(g),
                "median_batch_s": median(batch),
                "recall_pct": 100 * mean(v["recall"] for v in g),
                "order_pct": 100 * mean(v["triples"] for v in g),
            }
        )
    args.dest.mkdir(exist_ok=True, parents=True)
    if matched:
        save(args.dest / "shared.csv", matched)
    save(args.dest / "quality.csv", results)
    save(args.dest / "initialization.csv", init)
    save(args.dest / "by-format.csv", by_format)
    save(
        args.dest / "timings.csv",
        [
            {
                k: r.get(k, "")
                for k in ("engine", "file", "round", "status", "chars", "ms", "peak_mib", "sha", "error")
            }
            for r in timings
        ],
    )


def table_result(markdown, case):
    # Normalize layout syntax, not row or column order. A line containing
    # multiple regions cannot establish which region owns a quoted amount.
    plain = unicodedata.normalize("NFKC", html.unescape(markdown))
    plain = re.sub(r"(?i)<br\s*/?>", " ", plain)
    plain = re.sub(r"(?i)</tr\s*>", "\n", plain)
    plain = re.sub(r"<[^>\n]+>", " ", plain)
    plain = re.sub(r"(?<=\d),(?=\d{3}\b)", "", plain)
    plain = re.sub(r"[\t *|]+", " ", plain)
    number = re.compile(r"(?<![\d.])[-+]?\d+\.\d+%?(?![\d.])")
    values = Counter(number.findall(plain))
    labels = [row[0] for row in case["data"]]
    lines = [(line, number.findall(line)) for line in plain.splitlines()]
    source = Counter(v.replace(",", "") for row in case["data"] for v in row[1:])
    together = 0
    rows = 0
    for label, *fields in case["data"]:
        cells = [v.replace(",", "") for v in fields]
        candidates = [nums for line, nums in lines if label in line and sum(k in line for k in labels) == 1]
        together += max(((Counter(ns) & Counter(cells)).total() for ns in candidates), default=0)
        rows += cells in candidates
    return {
        "expected": source.total(),
        "found": (values & source).total(),
        "same_row": together,
        "rows": len(labels),
        "complete_ordered_rows": rows,
    }


def aligned(args):
    entries = {
        r["file"]: r for r in map(json.loads, (args.aligned / "manifest.jsonl").read_text().splitlines())
    }
    load_inputs(args.aligned / "files", args.aligned / "manifest.jsonl")
    rows = []
    for engine in args.engines:
        folder = args.output / "aligned" / engine
        records = parse_records(folder)
        if len(records) != len(entries) or {r["file"] for r in records} != entries.keys():
            raise ValueError(engine)
        for record in records:
            key = record["file"]
            fields = table_result(read_body(folder, record), entries[key])
            rows.append({"engine": engine, "file": key, **fields})
        print(engine, {k: sum(r[k] for r in rows if r["engine"] == engine) for k in fields})
    save(args.dest / "tables.csv", rows)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("files", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("dest", type=Path)
    p.add_argument("--engines", nargs="+", choices=(*ENGINES, "tika"), default=ENGINES)
    p.add_argument("--rounds", type=int, default=3)
    p.add_argument("--aligned", type=Path)
    params = p.parse_args()
    evaluate(params)
    if params.aligned:
        aligned(params)
