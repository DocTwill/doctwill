"""Exploratory index-only punctuation ablation. Freeze passage boundaries and visible evidence."""

import argparse
import gzip
import json
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import READERS, encode, load_model, questions, rows, save

# Nothing is removed from the evidence a downstream reader would receive.
DECORATION = re.compile(r'(?m)^[ \t]*\|(?:[ \t]*:?-{3,}:?[ \t]*\|)+[ \t]*$|(?<!\\)\||\*{2}|["{}\[\]`]+')


def project(s):
    return DECORATION.sub(" ", s)


def run(root, model, index, scratch, engine):
    from retrieve_score import single
    from search import search

    scratch = scratch / engine
    name = "projection"
    source = index / engine
    folder = scratch / name
    folder.mkdir(parents=True, exist_ok=False)
    for p in (
        index / "query-ids.txt",
        index / "queries.npy",
        source / "passages.jsonl.gz",
        source / "owners.npy",
        source / "documents.csv",
    ):
        target = scratch if p.parent == index else folder
        (target / p.name).symlink_to(p.resolve())
    encoder = load_model(model)
    encode(encoder, ["warm up"])
    stats = []
    with gzip.open(folder / "passages.jsonl.gz", "rt") as f, (folder / "vectors.f32").open("wb") as dest:
        for r in rows(folder / "documents.csv"):
            items = [json.loads(next(f)) for _ in range(int(r["n"]))]
            start = time.perf_counter()
            projected = [project(s) for s in items]
            elapsed = time.perf_counter() - start
            before = time.perf_counter()
            for i in range(0, len(items), 2048):
                encode(encoder, projected[i : i + 2048]).tofile(dest)
            duration = time.perf_counter() - before
            stats.append(
                {
                    "format": r["format"],
                    "chunks": len(items),
                    "changed": sum(a != b for a, b in zip(items, projected, strict=True)),
                    "projection_ms": elapsed * 1000,
                    "encode_write_ms": duration * 1000,
                }
            )
        if next(f, None) is not None:
            raise ValueError("Unconsumed text")
    assert (folder / "vectors.f32").stat().st_size == (source / "vectors.f32").stat().st_size
    qs = questions(root)
    search(scratch, name, qs)
    measures = single((name, scratch, qs))
    base = {(r["scope"], r["name"]): r for r in rows(source / "quality.csv") if r["dimension"] == "format"}
    summary = []
    for r in measures:
        if r["dimension"] != "format":
            continue
        fmt = r["name"]
        ref = base[r["scope"], fmt]
        if int(ref["questions"]) != r["questions"] or int(ref["available"]) != r["available"]:
            raise ValueError("Changed eligibility")
        matches = [s for s in stats if fmt == "all" or s["format"] == fmt]
        summary.append(
            {
                "scope": r["scope"],
                "format": fmt,
                "questions": r["questions"],
                "available": r["available"],
                "before": ref["hit5"],
                "after": r["hit5"],
                "before_doc5": ref["doc5"],
                "after_doc5": r["doc5"],
                "search_ms_per_query": r["search_ms_per_query"],
                **{
                    key: round(sum(s[key] for s in matches), 4)
                    for key in ("chunks", "changed", "projection_ms", "encode_write_ms")
                },
            }
        )
    save(scratch / "projection.csv", summary)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("root", "model", "index", "scratch"):
        parser.add_argument(key, type=Path)
    parser.add_argument("--engine", choices=(*READERS, "doctwill8"))
    parser.add_argument("--combine", type=Path, help="Combine finished runs into this result folder")
    args = parser.parse_args()
    if args.combine:
        combined = []
        for engine in ("doctwill8", *READERS):
            items = rows(args.scratch / engine / "projection.csv")
            if len(items) != (6 if engine == "pymupdf4llm" else 72):
                raise ValueError("Incomplete projection")
            combined.extend({"engine": engine, **r} for r in items)
        save(args.combine / "projection.csv", combined)
    elif args.engine:
        run(args.root, args.model, args.index, args.scratch, args.engine)
    else:
        parser.error("Select --engine for a replay or --combine for the aggregate")
