"""Exhaustive dense retrieval. No answers, labels, search prompts or target file names enter the encoder."""

import argparse
import sys
import time
from collections import defaultdict
from pathlib import Path

import mlx.core as mx
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import READERS, questions, rows, save


def exact(query, library, k=5):
    # Use exact dot products on unit vectors, with source order for tied boundaries.
    n = min(k, len(library))
    if not n:
        return np.full((len(query), k), -1, np.int32)
    result = []
    values = mx.array(np.ascontiguousarray(library))
    mx.eval(values)
    for start in range(0, len(query), 384):
        dot = mx.array(query[start : start + 384]) @ values.T
        order = mx.argsort(-dot, axis=1)[:, :n]
        result.append(np.array(order, dtype=np.int32))
    return np.pad(np.concatenate(result), ((0, 0), (0, k - n)), constant_values=-1)


def search(index, engine, qs):
    folder = index / engine
    docs = rows(folder / "documents.csv")
    labels = [r["file"] for r in docs]
    byfile = {f: i for i, f in enumerate(labels)}
    query_vectors = np.load(index / "queries.npy")
    if [q["id"] for q in qs] != (index / "query-ids.txt").read_text().splitlines():
        raise ValueError("Query set drift")
    selected = np.array([i for i, q in enumerate(qs) if q["file"] in byfile], np.int32)
    Q = query_vectors[selected]
    files = np.array([byfile[qs[i]["file"]] for i in selected], np.int32)
    matrix = np.memmap(folder / "vectors.f32", dtype="float32", mode="r").reshape(-1, 256)
    owner = np.load(folder / "owners.npy")
    assert len(matrix) == len(owner) and len(docs) == len(byfile)
    # Group by extension. Only the oracle-file diagnostic knows the target filename.
    by_format = defaultdict(list)
    by_doc = defaultdict(list)
    members = defaultdict(list)
    for i, doc in enumerate(docs):
        members[doc["format"]].append(i)
    for i, idx in enumerate(files):
        by_format[docs[idx]["format"]].append(i)
        by_doc[idx].append(i)
    times = []
    result = {"query": selected, "files": files}
    exact(Q[:2], matrix[:1024])
    for scope, groups in (("oracle", by_doc), ("format", by_format), ("global", {"*": np.arange(len(Q))})):
        out = np.full((len(selected), 5), -1, np.int32)
        clock = time.perf_counter()
        for key, idx in groups.items():
            t = time.perf_counter()
            if scope == "oracle":
                ref = docs[key]
                lo, n = int(ref["start"]), int(ref["n"])
                if n:
                    sims = Q[idx] @ matrix[lo : lo + n].T
                    order = np.argsort(-sims, axis=1, kind="stable")[:, :5]
                    out[idx, : order.shape[1]] = order + lo
            elif scope == "format":
                candidates = np.flatnonzero(np.isin(owner, members[key]))
                n = len(candidates)
                order = exact(Q[idx], matrix[candidates])
                if n:
                    out[idx] = np.where(order >= 0, candidates[order], -1)
            else:
                n = len(matrix)
                out[:] = exact(Q, matrix)
            dt = time.perf_counter() - t
            times.append(
                {
                    "engine": engine,
                    "scope": scope,
                    "group": key,
                    "queries": len(idx),
                    "chunks": n,
                    "search_ms": round(1000 * dt, 5),
                }
            )
        print(engine, scope, len(Q), len(matrix), round(time.perf_counter() - clock, 3), flush=True)
        result[scope] = out
    save(folder / "search.csv", times)
    np.savez_compressed(folder / "rank.npz", **result)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("index", type=Path)
    cli.add_argument("--engines", nargs="+", default=READERS)
    cli.add_argument("--wait", action="store_true")
    a = cli.parse_args()
    qs = questions(a.root)
    for name in a.engines:
        if a.wait:
            end = time.monotonic() + 1200
            while not (a.index / name / "index.json").exists() and time.monotonic() < end:
                time.sleep(3)
        search(a.index, name, qs)
