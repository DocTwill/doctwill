"""Measure comparable index work by suffix and rescore fresh native exports."""

import argparse
import collections
import gzip
import json
import sys
import time
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parents[1]
sys.path.insert(0, str(HERE))
from prepare import READERS, encode, load_model, questions, rows, save

sys.path.pop(0)


def evaluate(job):
    sys.path.insert(0, str(BASE / "comparison"))
    from full import one

    root, overlay, source, ref = job
    e = source["engine"]
    data = {**source, "sha": source["output_sha256"]}
    return one((data, ref, {e: data}, overlay, root / "refs", None, None))[0][0]


def rescore(root, overlay, dest):
    sys.path.insert(0, str(BASE / "comparison"))
    from full import summary

    files = rows(overlay / "documents.csv")
    refs = {r["file"]: r for r in rows(root / "refs/references.csv")}
    if len(files) != 6605 or {r["file"] for r in files} != set(refs):
        raise ValueError("Source cohort changed")
    with ProcessPoolExecutor(5) as pool:
        rs = list(pool.map(evaluate, [(root, overlay, r, refs[r["file"]]) for r in files]))
    save(dest / "candidate.csv", rs)
    save(dest / "candidate-summary.csv", list(summary(rs)))


def bench(items, model):
    total = 0
    before = time.perf_counter()
    for start in range(0, len(items), 2048):
        total += len(encode(model, items[start : start + 2048]))
    elapsed = time.perf_counter() - before
    if total != len(items):
        raise ValueError("Missing vectors")
    return round(elapsed, 6) if items else ""


def profile(root, index, model_path, dest, engines):

    model = load_model(model_path)
    queries = collections.defaultdict(list)
    for q in questions(root):
        queries[q["file"].split(".")[-1]].append(q["question"])
    encode(model, ["warm up"])
    time_q = {k: bench(texts, model) for k, texts in queries.items()}
    output = []
    for e in engines:
        folder = index / e
        data = rows(folder / "documents.csv")
        groups = collections.defaultdict(list)
        fields = collections.defaultdict(list)
        chunks = collections.defaultdict(float)
        with gzip.open(folder / "passages.jsonl.gz", "rt") as reader:
            for r in data:
                k = r["format"]
                groups[k].append(r)
                chunks[k] += float(r["chunk_plus_decode_ms"])
                fields[k].extend(json.loads(next(reader)) for _ in range(int(r["n"])))
            if next(reader, None) is not None:
                raise ValueError(e)
        for k, docs in sorted(groups.items()):
            values = fields[k]
            seconds = bench(values, model)
            output.append(
                {
                    "engine": e,
                    "format": k,
                    "files": len(docs),
                    "with_chunks": sum(int(r["n"]) > 0 for r in docs),
                    "decode_chunk_ms": round(chunks[k], 4),
                    "chunks": len(values),
                    "vector_bytes": len(values) * 256 * 4,
                    "index_embedding_s": seconds,
                    "queries": len(queries.get(k, [])),
                    "query_embedding_s": time_q.get(k, ""),
                }
            )
        print(e, len(data), sum(len(t) for t in fields.values()), flush=True)
        fields.clear()
        save(dest / "costs.csv", output)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for k in ("root", "dest"):
        cli.add_argument(k, type=Path)
    cli.add_argument("--overlay", type=Path)
    cli.add_argument("--index", type=Path)
    cli.add_argument("--model", type=Path)
    cli.add_argument("--engines", nargs="+", default=READERS)
    a = cli.parse_args()
    a.dest.mkdir(parents=True, exist_ok=True)
    if a.overlay:
        rescore(a.root, a.overlay, a.dest)
    if a.index:
        profile(a.root, a.index, a.model, a.dest, a.engines)
