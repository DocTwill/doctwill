"""Compare fixed top five and fixed reading budget, with the same E5 index across outline sources."""

import argparse
import csv
import json
import zlib
from collections import defaultdict
from pathlib import Path
from statistics import mean

import numpy as np
from corpus import QA, ROOT, rows, verified
from prepare import measure
from score import evaluate, vectors


def load(root, name, mode, budget):
    saved = json.loads(zlib.decompress((root / mode / (name + ".z")).read_bytes()))
    chunks = saved["chunks"]
    if saved["budget"] != budget or saved["prefixed"] or any(len(c["pages"]) != 1 for c in chunks):
        raise ValueError("Unexpected projection or page count")
    return chunks


def score(root, budget, cap):
    manifest = rows(ROOT / "manifest.jsonl")
    finance = rows(verified(root, next(r for r in manifest if r["file"] == QA)))
    probes = rows(ROOT / "taiwan.jsonl")
    docs = defaultdict(list)
    for name, labels in [("finance", finance), ("taiwan", probes)]:
        qvec = vectors(root, "queries", name, [q["question"] for q in labels])
        for i, q in enumerate(labels):
            docs[q.get("doc_name", "twmig")].append((q.get("financebench_id", str(i)), q, qvec[i]))
    for d in manifest:
        split = d["split"]
        if split == "qa":
            continue
        name = Path(d["file"]).stem
        rules = load(root, name, "context", budget)
        reviewed = load(root, name, "reviewed_context", budget)
        for r, h in zip(rules, reviewed, strict=True):
            if any(r[k] != h[k] for k in ("text", "blocks", "pages", "cost")):
                raise ValueError("Scope sources disagree on the primary evidence")
        matrix = vectors(root, "context", name, [c["text"] for c in rules])
        scores = np.array([vec for _, _, vec in docs[name]]) @ matrix.T
        order = np.argsort(-scores, kind="stable")
        base = [{**c, "inherited": []} for c in rules]
        for mode, chunks in [("baseline", base), ("context", rules), ("reviewed_context", reviewed)]:
            for (qid, q, _), ranked in zip(docs[name], order, strict=True):
                used = n = 0
                for idx in ranked:
                    c = chunks[idx]
                    size = measure("\n".join([*c["inherited"], c["text"]]))
                    if size + used > cap:
                        break
                    used += size
                    n += 1
                fixed = evaluate(ranked, chunks, q)
                bounded = evaluate(ranked[:n], chunks, q, max_hits=n)
                result = {
                    "budget": budget,
                    "split": split,
                    "mode": mode,
                    "doc": name,
                    "qid": qid,
                    "doc_chunks": len(chunks),
                    "multi": fixed["multi"],
                    "gold": fixed["gold"],
                    "top_pages": fixed["predicted"],
                    "any1": fixed["any1"],
                    "any5": fixed["any5"],
                    "all5": fixed["all5"],
                    "overlap5": fixed.get("overlap5", ""),
                    "scoped1": fixed.get("scoped1", ""),
                    "scoped5": fixed.get("scoped5", ""),
                    "cap": cap,
                    "used": used,
                    "hits": n,
                    "cap_pages": bounded["predicted"],
                    "cap_any": bounded["any5"],
                    "cap_all": bounded["all5"],
                    "cap_overlap": bounded.get("overlap5", ""),
                    "cap_scoped": bounded.get("scoped5", ""),
                }
                yield result


def summary(records):
    groups = defaultdict(list)
    for r in records:
        groups[r["budget"], r["split"], r["mode"]].append(r)
    for (budget, split, mode), items in sorted(groups.items()):
        row = {
            "budget": budget,
            "split": split,
            "mode": mode,
            "questions": len(items),
            "chunks": sum({v["doc"]: v["doc_chunks"] for v in items}.values()),
            "cap": items[0]["cap"],
        }
        for k in ("any1", "any5", "all5", "scoped1", "scoped5", "cap_any", "cap_all", "cap_scoped"):
            row[k] = sum(i[k] for i in items) if items[0][k] != "" else ""
        for k in ("overlap5", "cap_overlap", "hits", "used"):
            row["mean_" + k] = round(mean(i[k] for i in items), 5) if items[0][k] != "" else ""
        row["multi"] = sum(i["multi"] for i in items)
        for k in ("all5", "cap_all"):
            row["multi_" + k] = sum(i[k] for i in items if i["multi"])
        yield row


def save(path, items):
    with path.open("w") as f:
        w = csv.DictWriter(f, fieldnames=list(items[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(items)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("dest", type=Path)
    p.add_argument("budgets", type=int, nargs="+")
    p.add_argument("--cap", type=int, default=2048)
    a = p.parse_args()
    a.dest.mkdir(exist_ok=True, parents=True)
    results = []
    for budget in sorted(set(a.budgets)):
        results.extend(score(a.root / f"size{budget}", budget, a.cap))
    save(a.dest / "size-queries.csv", results)
    save(a.dest / "sizes.csv", list(summary(results)))
