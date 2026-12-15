"""Paired cosine retrieval, by unique parent. Hold fixed primary evidence and labels."""

import argparse
import csv
import json
import sys
import time
from collections import defaultdict
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from voyage import connect, identity

MODES = {
    "content": {"content"},
    "scope": {"content", "scope"},
    "detail": {"content", "detail"},
    "relation": {"content", "relation"},
    "all": {"content", "scope", "detail", "relation"},
}


def save(path, items):
    with path.open("w") as f:
        w = csv.DictWriter(f, fieldnames=list(items[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(items)


def rank(dots, parents, n):
    # Collapse before top-k and break ties by the input order of the parent.
    scores = np.full(n, -np.inf, dtype=np.float32)
    np.maximum.at(scores, parents, dots)
    return np.argsort(-scores, kind="stable")


def evaluate(doc, db):
    group, name = doc["group"], doc["name"]
    chunks = doc["chunks"]
    qs = doc["questions"]
    if len({(c["file"], c["id"]) for c in chunks}) != len(chunks):
        raise ValueError("Repeated chunk ID")
    items = [(i, k, t) for i, c in enumerate(chunks) for k, t in c["layers"]]

    def vector(role, text):
        data = db.execute("SELECT vec FROM vectors WHERE key=?", (identity(role, text),)).fetchone()
        if data is None:
            raise ValueError(f"Missing embedding for {name}")
        return np.frombuffer(data[0], np.float32)

    queries = np.stack([vector("query", q["query"]) for q in qs])
    docs = (
        np.stack([vector("document", t) for _, _, t in items]) if items else np.empty((0, 2048), np.float32)
    )
    for mode, kinds in MODES.items():
        if group == "shared" and mode != "content":
            continue
        idx = [i for i, (_, k, _) in enumerate(items) if k in kinds]
        parents = np.asarray([items[i][0] for i in idx], dtype=np.int32)
        matrix = docs[idx]
        for i, (q, query) in enumerate(zip(qs, queries, strict=True)):
            times = []
            for _ in range(4):
                start = time.perf_counter_ns()
                order = rank(matrix @ query, parents, len(chunks))
                times.append((time.perf_counter_ns() - start) / 1e6)
            targets = set(q["targets"])
            first = next((n for n, j in enumerate(order, 1) if j in targets), 0)

            def success(indices, q=q, targets=targets):
                if "pages" in q:
                    return int(set(q["pages"]) <= {p for j in indices for p in chunks[j]["pages"]})
                return int(any(j in targets for j in indices))

            yield {
                "group": group,
                "case": name,
                "qid": i,
                "mode": mode,
                "cluster": q.get("doc", name),
                "chunks": len(chunks),
                "vectors": len(idx),
                "reachable": success(order),
                "top1": success(order[:1]),
                "top5": success(order[:5]),
                "first": first,
                "rr": round(1 / first, 7) if first else 0.0,
                "top_indices": " ".join(map(str, order[:5])),
                "search_ms": round(float(np.median(times[1:])), 6),
            }


def summary(all_rows):
    groups = defaultdict(list)
    baseline = {}
    for row in all_rows:
        bucket = row["group"]
        case = row["case"]
        if row["mode"] == "content":
            baseline[bucket, case, row["qid"]] = row
        groups[bucket, case, row["mode"]].append(row)
        if bucket != "shared":
            groups[bucket, "all", row["mode"]].append(row)
    for (group, case, mode), rows in sorted(groups.items()):
        indexes = {r["case"]: r for r in rows}
        deltas = [r["top5"] - baseline[group, r["case"], r["qid"]]["top5"] for r in rows]
        yield {
            "group": group,
            "case": case,
            "mode": mode,
            "questions": len(rows),
            "chunks": sum(r["chunks"] for r in indexes.values()),
            "vectors": sum(r["vectors"] for r in indexes.values()),
            "reachable": sum(r["reachable"] for r in rows),
            "top1": sum(r["top1"] for r in rows),
            "top5": sum(r["top5"] for r in rows),
            "mrr": round(float(np.mean([r["rr"] for r in rows])), 6),
            "won5": deltas.count(1),
            "lost5": deltas.count(-1),
            "search_p50_ms": round(float(np.median([r["search_ms"] for r in rows])), 6),
        }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("cache", type=Path)
    cli.add_argument("dest", type=Path)
    cli.add_argument("inputs", type=Path, nargs="+")
    a = cli.parse_args()
    a.dest.mkdir(exist_ok=True, parents=True)
    rows = []
    with connect(a.cache) as db:
        for folder in a.inputs:
            for p in sorted(folder.glob("*.json")):
                rows.extend(evaluate(json.loads(p.read_text()), db))
    save(a.dest / "queries.csv", rows)
    save(a.dest / "summary.csv", list(summary(rows)))
