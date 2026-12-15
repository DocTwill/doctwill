"""DocTwill-only representation ablation. All three policies share one parsed document and one answer key."""

import argparse
import csv
import sys
import time
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import encode, load_model, norm, questions, rows, save


def setup(model, queries):
    global encoder, query_matrix

    encoder = load_model(model)
    query_matrix = np.load(queries, mmap_mode="r")
    encode(encoder, ["warm up"])


def one(job):
    import doctwill

    p, items = job
    modes = ("content", "detail", "all")
    stats = {k: Counter() for k in modes}
    start = time.perf_counter()
    (doc,) = doctwill.ingest(p)
    stop = time.perf_counter()
    if doc.sha256 and doc.sha256 != p.stem:
        raise ValueError("Changed input")
    targets = [" " + norm(answer) + " " for i, answer in items]
    q = query_matrix[[i for i, _ in items]]
    n = len(doc.chunks)
    scores = {k: np.full((len(q), n), -np.inf, np.float32) for k in modes}
    matches = [[] for _ in items]
    vectors = Counter()
    batch = []
    build = search = projection = 0

    def flush():
        nonlocal build, search
        if not batch:
            return
        t = time.perf_counter()
        matrix = encode(encoder, [s for _, _, s in batch])
        m = time.perf_counter()
        sim = matrix @ q.T
        for mode in modes:
            owners = []
            idx = []
            for i, (parent, kind, _) in enumerate(batch):
                if kind == "content" or mode == "all" or mode == kind:
                    owners.append(parent)
                    idx.append(i)
            if idx:
                vectors[mode] += len(idx)
                np.maximum.at(scores[mode].T, np.array(owners), sim[idx])
        build += m - t
        search += time.perf_counter() - m
        batch.clear()

    for j, packet in enumerate(doc.chunks):
        t = time.perf_counter()
        layers = packet.layers
        projection += time.perf_counter() - t
        body = " " + norm(packet["text"]) + " "
        for i, target in enumerate(targets):
            if target in body:
                matches[i].append(j)
        for layer in layers:
            batch.append((j, layer["kind"], layer["text"]))
            if len(batch) == 2048:
                flush()
    flush()
    for mode in modes:
        for score, eligible in zip(scores[mode], matches, strict=True):
            if not eligible:
                continue
            t = time.perf_counter()
            ids = np.argsort(-score, kind="stable")[:5]
            search += time.perf_counter() - t
            stats[mode]["hit1"] += int(ids[0] in eligible)
            stats[mode]["hit5"] += int(any(k in eligible for k in ids))
    return {
        "file": p.name,
        "format": p.suffix[1:],
        "status": doc.status,
        "questions": len(q),
        "available": sum(bool(v) for v in matches),
        "parents": n,
        **{
            k + "_" + stat: (vectors[k] if stat == "vectors" else stats[k][stat])
            for k in modes
            for stat in ("vectors", "hit1", "hit5")
        },
        "ingest_ms": round((stop - start) * 1000, 5),
        "projection_ms": round(projection * 1000, 5),
        "embedding_ms": round(build * 1000, 5),
        "joint_search_ms": round(search * 1000, 5),
    }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for k in ("root", "model", "index", "dest"):
        cli.add_argument(k, type=Path)
    cli.add_argument("--jobs", type=int, default=5)
    a = cli.parse_args()
    labels = questions(a.root)
    if [r["id"] for r in labels] != (a.index / "query-ids.txt").read_text().splitlines():
        raise ValueError("Query drift")
    by_file = defaultdict(list)
    for i, r in enumerate(labels):
        by_file[r["file"]].append((i, r["answer"]))
    tasks = [(a.root / "corpus/files" / k, v) for k, v in by_file.items()]
    tasks.sort(key=lambda t: -t[0].stat().st_size)
    a.dest.mkdir(exist_ok=True, parents=True)
    output = a.dest / "native-files.csv"
    results = rows(output) if output.exists() else []
    existing = {r["file"] for r in results}
    with (
        ProcessPoolExecutor(a.jobs, initializer=setup, initargs=(a.model, a.index / "queries.npy")) as pool,
        output.open("a") as f,
    ):
        futures = [pool.submit(one, t) for t in tasks if t[0].name not in existing]
        from concurrent.futures import as_completed

        writer = None
        for future in as_completed(futures):
            r = future.result()
            if not writer:
                writer = csv.DictWriter(f, fieldnames=list(r), lineterminator="\n")
                if not results:
                    writer.writeheader()
            results.append(r)
            writer.writerow(r)
            if len(results) % 100 == 0:
                f.flush()
                print(len(results), flush=True)
    results = rows(output)
    assert len(results) == len(by_file) == len({r["file"] for r in results})
    save(output, sorted(results, key=lambda r: r["file"]))
    groups = []
    for fmt in ["all", *sorted({r["format"] for r in results})]:
        subset = [v for v in results if fmt == "all" or v["format"] == fmt]
        groups.append(
            {
                "format": fmt,
                "files": len(subset),
                **{
                    k: round(sum(float(r[k]) for r in subset), 4)
                    if k.endswith("_ms")
                    else sum(int(r[k]) for r in subset)
                    for k in list(results[0])[3:]
                },
            }
        )
    save(a.dest / "native.csv", groups)
