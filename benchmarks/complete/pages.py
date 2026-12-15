"""Cross-page evidence and a separate, fixed continuation heuristic on labeled papers."""

import argparse
import csv
import hashlib
import itertools
import json
import re
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import doctwill
from pubtables import annotations

MARKER = re.compile(r"(?im)^\s*[*#_ ]*(?:supplementary\s+)?table\s*([A-Z]?\d+[a-z]?)\b([^\n]{0,60})")
CONTINUED = re.compile(r"\b(?:cont(?:inued|inuation|['’]?d)?\.?)\b", re.IGNORECASE)


def continuation(previous, current):
    """A candidate rule. Use only numbered table captions on consecutive pages."""
    ids = {m[1].casefold() for m in MARKER.finditer(previous)}
    return any(m[1].casefold() in ids and CONTINUED.search(m[2]) for m in MARKER.finditer(current))


def inspect(job):
    root, r, pairs = job
    pid = r["id"]
    filename = root / (pid + ".pdf")
    if hashlib.sha256(filename.read_bytes()).hexdigest() != r["sha256"]:
        raise ValueError(pid)
    pages = {}
    table_pages = set()
    links = set()
    kinds = {}
    signals = {}
    status = "ok"
    try:
        graph = doctwill.read_layout(filename)
        blocks = {b.id: b for b in graph.blocks}
        for b in graph.blocks:
            page = b.source.get("page")
            if not page:
                continue
            pages.setdefault(page, []).append(b.text)
            if b.kind == "table" and not b.attributes.get("table_fragment"):
                table_pages.add(page)
        for edge in graph.relations:
            left = blocks[edge["source"]]
            right = blocks[edge["target"]]
            if left.kind == right.kind == "table" and left.source.get("page") and right.source.get("page"):
                if edge["type"] != "continues":
                    continue
                key = tuple(sorted((left.source["page"], right.source["page"])))
                links.add(key)
                kinds[key] = sum(1 for block in (left, right) if not block.attributes.get("table_fragment"))
                signals[key] = edge.get("signal", "")
        for c in graph.chunks(512, graph_aided=True):
            locations = sorted(
                {
                    s["page"]
                    for k, s in zip(c.block_ids, c.sources, strict=True)
                    if blocks[k].kind == "table" and s.get("page")
                }
            )
            links.update(itertools.pairwise(locations))
    except (ValueError, KeyError, OSError, RuntimeError) as e:
        status = type(e).__name__
        links.clear()
    result = []
    for pair in pairs:
        a, b = (int(pair[k].rsplit("_", 1)[1]) + 1 for k in ("page_A", "page_B"))
        first, second = ("\n".join(pages.get(page, [])) for page in (a, b))
        result.append(
            [
                pid,
                a,
                b,
                int(pair["label"]),
                status,
                int(bool(first.strip() and second.strip())),
                int(a in table_pages and b in table_pages),
                int((a, b) in links),
                int(continuation(first, second)),
                kinds.get((a, b), ""),
                signals.get((a, b), ""),
            ]
        )
    return result, [
        pid,
        status,
        len(pairs),
        sum(1 for v in pages.values() if any(s.strip() for s in v)),
        len(table_pages),
    ]


def run(root, out, jobs=4):
    gold = dict(annotations(root, "cross-page-table-pairs"))
    manifest = [json.loads(s) for s in (Path(__file__).with_name("papers.jsonl")).read_text().splitlines()]
    if sorted(gold) != [r["id"] for r in manifest]:
        raise ValueError("Paper set does not match ground truth")
    tasks = [(root, r, gold[r["id"]]) for r in manifest if r["status"] == "ready"]
    with (
        ProcessPoolExecutor(jobs) as pool,
        out.open("w") as f,
        out.with_name("papers.csv").open("w") as ledger,
    ):
        files = csv.writer(ledger, lineterminator="\n")
        files.writerow(["paper", "status", "pairs", "text_pages", "table_pages"])
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(
            [
                "paper",
                "first",
                "second",
                "truth",
                "status",
                "both_text",
                "both_tables",
                "graph_link",
                "caption_candidate",
                "native_endpoints",
                "signal",
            ]
        )
        for i, (rows, info) in enumerate(pool.map(inspect, tasks), 1):
            files.writerow(info)
            writer.writerows(rows)
            if i % 100 == 0:
                print(i, flush=True)
    with out.open() as f:
        rows = list(csv.DictReader(f))
    if len(rows) != sum(len(t[2]) for t in tasks):
        raise ValueError("Dropped page pairs")
    print("papers", len(tasks), "pairs", len(rows), "read status by pair", Counter(r["status"] for r in rows))
    for k in ("both_text", "both_tables", "graph_link", "caption_candidate"):
        print(k, sorted(Counter((r["truth"], r[k]) for r in rows).items()))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--jobs", type=int, default=4)
    a = cli.parse_args()
    run(a.root, a.out, a.jobs)
