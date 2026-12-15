"""Question labels are read only at scoring. No search code is part of the library."""

import argparse
import csv
import json
import math
import re
import unicodedata
import zlib
from collections import Counter, defaultdict
from pathlib import Path
from statistics import mean

import numpy as np
from corpus import QA, ROOT, rows, sha, verified


def terms(text):
    return re.findall(r"[^\W_]+", text.casefold())


def evidence_tokens(text):
    text = unicodedata.normalize("NFKC", text).casefold()
    return Counter(terms(re.sub(r"(?<=\d),(?=\d{3}\b)", "", text)))


def vectors(root, mode, name, texts):
    with np.load(root / "vectors" / mode / (name + ".npz")) as data:
        if sha(json.dumps(texts, ensure_ascii=False).encode()) != str(data["digest"]):
            raise ValueError("Text / vector mismatch")
        if int(data.get("windowed", 0)) and int(data.get("pool_version", 0)) != 1:
            raise ValueError("Unverified window pooling")
        if int(data["truncated"]):
            raise ValueError("Embedding input truncated")
        return data["embeddings"]


def bm25(texts, queries):
    docs = [Counter(terms(s)) for s in texts]
    df = Counter(t for c in docs for t in c)
    n = len(docs)
    sizes = [sum(c.values()) for c in docs]
    avg = sum(sizes) / n or 1
    for query in queries:
        words = terms(query)
        idf = {w: math.log(1 + (n - df[w] + 0.5) / (df[w] + 0.5)) for w in words}
        yield [
            sum(
                idf[w] * 2.2 * tf / (tf + 1.2 * (0.25 + 0.75 * sizes[i] / avg))
                for w in words
                if (tf := doc[w])
            )
            for i, doc in enumerate(docs)
        ]


def evaluate(ranked, chunks, q, *, max_hits=5):
    tw = "code" in q
    if tw:
        pages = {q["page"]}
    else:
        pages = {e["evidence_page_num"] + 1 for e in q["evidence"]}
    guesses = [chunks[i] for i in ranked[:max_hits]]
    seen = set().union(*(g["pages"] for g in guesses))
    first = next((rank for rank, i in enumerate(ranked, 1) if pages.intersection(chunks[i]["pages"])), None)
    result = {
        "gold": " ".join(map(str, sorted(pages))),
        "predicted": " ".join(str(c["pages"][0]) for c in guesses),
        "any1": int(first == 1),
        "any5": int(bool(seen & pages)),
        "all5": int(pages <= seen),
        "recall5": len(pages & seen) / len(pages),
        "rr": 1 / first if first else 0.0,
        "multi": int(len(pages) > 1),
    }
    if tw:

        def exact(c):
            if q["page"] not in c["pages"]:
                return False

            def token(word, body):
                return re.search(
                    r"(?<![\da-zA-Z])" + re.escape(word) + r"(?![\da-zA-Z])", body, re.IGNORECASE
                )

            return bool(
                token(q["field"], c["text"])
                and token(q["code"], " ".join([*c.get("inherited", []), c["text"]]))
            )

        result.update(scoped1=int(bool(guesses) and exact(guesses[0])), scoped5=int(any(map(exact, guesses))))
    else:
        overlaps = []
        for e in q["evidence"]:
            gold = evidence_tokens(e["evidence_text"])
            scores = [
                (gold & evidence_tokens(c["text"])).total() / max(gold.total(), 1)
                for c in guesses
                if e["evidence_page_num"] + 1 in c["pages"]
            ]
            overlaps.append(max(scores, default=0.0))
        result.update(overlap5=mean(overlaps))
    return result


def run(root, split, mode):
    manifest = rows(ROOT / "manifest.jsonl")
    tw = split == "tw"
    questions = rows(
        ROOT / "taiwan.jsonl" if tw else verified(root, next(r for r in manifest if r["file"] == QA))
    )
    qvec = vectors(root, "queries", "taiwan" if tw else "finance", [q["question"] for q in questions])
    groups = defaultdict(list)
    for i, q in enumerate(questions):
        groups[q.get("doc_name", "twmig")].append(i)
    results = []
    total = 0
    for d in manifest:
        if d["split"] != split:
            continue
        name = Path(d["file"]).stem
        projection = {"context": "selective", "reviewed_context": "external"}.get(mode, mode)
        saved = json.loads(zlib.decompress((root / projection / (name + ".z")).read_bytes()))
        chunks = saved["chunks"]
        total += len(chunks)
        if not chunks:
            raise ValueError("Empty document")
        evidence_only = mode in {"context", "reviewed_context"}
        if projection in {"selective", "external"}:
            base = json.loads(zlib.decompress((root / "baseline" / (name + ".z")).read_bytes()))["chunks"]
            keys = ("text", "pages", "blocks", "cost")
            if len(base) != len(chunks) or any(
                x[k] != y[k] for x, y in zip(chunks, base, strict=True) for k in keys
            ):
                raise ValueError("Graph projection changed the primary evidence")
        texts = [c["text"] if evidence_only else c.get("index_text", c["text"]) for c in chunks]
        selected = groups[name]
        for c in chunks:
            if len(c["pages"]) != 1:
                raise ValueError("Ambiguous primary page")
        matrix = vectors(root, "baseline" if evidence_only else mode, name, texts)
        for ranker, scores in [
            ("e5", qvec[selected] @ matrix.T),
            ("bm25", bm25(texts, [questions[i]["question"] for i in selected])),
        ]:
            for i, sim in zip(selected, scores, strict=True):
                q = questions[i]
                result = evaluate(np.argsort(-np.asarray(sim), kind="stable"), chunks, q)
                if not all(1 <= int(n) <= saved["pages"] for n in result["gold"].split()):
                    raise ValueError("Invalid page")
                results.append(
                    dict(
                        split=split,
                        mode=mode,
                        ranker=ranker,
                        doc=name,
                        qid=q.get("financebench_id", str(i)),
                        **result,
                    )
                )
    for ranker in ("e5", "bm25"):
        sub = [r for r in results if r["ranker"] == ranker]
        print(
            split,
            mode,
            ranker,
            len(sub),
            total,
            " ".join(
                f"{key}={sum(r[key] for r in sub)}"
                for key in (["any1", "any5", "all5"] + (["scoped1", "scoped5"] if tw else []))
            ),
            "MRR",
            round(mean(r["rr"] for r in sub), 4),
            "overlap",
            round(mean(r.get("overlap5", 0) for r in sub), 4),
            "multi-all",
            sum(r["all5"] for r in sub if r["multi"]),
            "/",
            sum(r["multi"] for r in sub),
        )
    return results


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("modes", nargs="+")
    p.add_argument("--split", choices=["dev", "test", "tw", "all"], default="dev")
    p.add_argument("--dest", type=Path)
    a = p.parse_args()
    results = []
    for k in ["dev", "test", "tw"] if a.split == "all" else [a.split]:
        for mode in a.modes:
            results.extend(run(a.root, k, mode))
    if a.dest:
        with a.dest.open("w") as f:
            w = csv.DictWriter(
                f, fieldnames=dict.fromkeys(k for r in results for k in r), lineterminator="\n"
            )
            w.writeheader()
            w.writerows(results)
