"""Benchmark actual index passages, keeping packet citations separate from the lexical ranking."""

import argparse
import json
import sys
import zlib
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import doctwill

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE / "outline"))
from corpus import ROOT, rows, verified
from prepare import measure
from sizes import save, score, summary


def capture(job):
    root, dest, doc, size = job
    path = verified(root, doc)
    (item,) = doctwill.ingest(path, **({} if size == 4096 else {"chunk_size": size}))
    if item.sha256 != doc["sha256"] or not item.chunks:
        raise ValueError((doc["file"], item.status))
    chunks = []
    for text, packet in item.records():
        pages = sorted({e["page"] for e in packet["evidence"]})
        if len(pages) != 1 or measure(text) > size:
            raise ValueError((doc["file"], pages, measure(text)))
        titles = [
            r["title"]
            for r in packet.get("context_nodes", [])
            if r.get("kind") == "heading" and r.get("signal") != "source" and r.get("title")
        ]
        chunks.append({"text": text, "pages": pages, "inherited": titles})
    data = {"chunks": chunks, "budget": size, "prefixed": 0}
    (dest / "context" / (path.stem + ".z")).write_bytes(
        zlib.compress(json.dumps(data, ensure_ascii=False).encode(), 1)
    )
    return len(chunks)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path, help="outline corpus containing files/")
    cli.add_argument("out", type=Path)
    cli.add_argument("--jobs", type=int, default=4)
    args = cli.parse_args()
    docs = [d for d in rows(ROOT / "manifest.jsonl") if d["split"] != "qa"]
    jobs = []
    sizes = (256, 2048, 4096)
    for size in sizes:
        dest = args.out / f"size{size}"
        (dest / "context").mkdir(parents=True, exist_ok=True)
        if not (dest / "files").exists():
            (dest / "files").symlink_to((args.root / "files").resolve(), target_is_directory=True)
        jobs.extend((args.root, dest, doc, size) for doc in docs)
    with ProcessPoolExecutor(args.jobs) as pool:
        for i, n in enumerate(pool.map(capture, jobs), 1):
            if i % 25 == 0:
                print("captured", i, flush=True)
    results = []
    for cap in (8192, 32768):
        items = [
            r for size in sizes for r in score(args.out / f"size{size}", size, cap) if r["mode"] == "context"
        ]
        results.extend(summary(items))
        save(args.out / f"queries-{cap}.csv", items)
    save(args.out / "retrieval.csv", results)
