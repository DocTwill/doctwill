"""Join labels only after ranking. The answer reader never sees the gold answer or file ID."""

import argparse
import gzip
import json
import re
import sys
import time
import unicodedata
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import READERS, norm, questions, rows, save


def clean_answer(text):
    # Keep signs, decimal points, percentages and units. Only strip digit grouping separators.
    text = unicodedata.normalize("NFKC", text).casefold().replace("−", "-")
    return re.sub(r"\s+", "", re.sub(r"(?<=\d),(?=\d{3}\b)", "", text)).strip("。；;，, \t")


def token_f1(a, b):
    def pieces(text):
        return Counter(
            re.findall(
                r"[-+]?\d+(?:\.\d+)?%?|[\u3400-\u9fff]|[^\W\d_\u3400-\u9fff]+",
                re.sub(
                    r"(?<=\d),(?=\d{3}\b)",
                    "",
                    unicodedata.normalize("NFKC", text).casefold().replace("−", "-"),
                ),
            )
        )

    x, y = pieces(a), pieces(b)
    return round(2 * (x & y).total() / max(1, x.total() + y.total()), 6)


def answer(question, passages):
    """Deterministic extractive baseline. Return a bounded literal and its rank, or abstain."""
    match = re.search(r"\[\s*(?:\.{3}|…)\s*\]", question)
    if match:
        left = re.split('[“"「]', question[: match.start()])[-1].strip()
        right = re.split('[”"」]', question[match.end() :])[0].strip()
        before = left.split()[-4:]
        after = right.split()[:4]
        if before and after:

            def rx(words):
                return r"\s+".join(map(re.escape, words))

            pattern = re.compile(rx(before) + r"\s*(.{1,100}?)\s*" + rx(after), re.IGNORECASE | re.DOTALL)
            for rank, text in passages:
                if found := pattern.search(text):
                    return found[1].strip(), rank
    # Look up exact, explicit field names, never a learned reader or a gold label.
    keys = re.findall(r'[“「"]([^”」"]{2,90})[”」"]', question)
    if m := re.search(r"\b(?:for|of)\s+([A-Za-z][\w-]{1,48})(?:\s+in|\?|$)", question):
        keys.append(m[1])
    for key in reversed(keys):
        pattern = re.compile(
            re.escape(key) + r"[ \t]*[：:=|][ \t]*([^|;\n]{1,120})(?=$|[|;\n])", re.IGNORECASE
        )
        for rank, text in passages:
            if m := pattern.search(text):
                fragment = m[1].strip()
                if fragment and re.search(r"\w", fragment):
                    return fragment, rank
    # With no matching key return the best line with lexical evidence.
    terms = {x for x in norm(question).split() if len(x) > 2 or x.isnumeric()}
    best = 0
    answer_text = ""
    at = 0
    for rank, text in passages:
        for line in text.splitlines():
            line = line.strip()
            if not 1 <= len(line) <= 150:
                continue
            words = set(line.casefold().split())
            score = len(words & terms) / (len(words) + 4) ** 0.5
            if score > best:
                best = score
                answer_text = line
                at = rank
    return answer_text, at


def group_key(q):
    if q["origin"] == "agent":
        return "agent"
    if q["kind"].startswith("masked_") or q["kind"] == "cloze":
        return "masked"
    return "rule_direct"


def single(job):
    engine, index, qs = job
    folder = index / engine
    result = np.load(folder / "rank.npz")
    docs = rows(folder / "documents.csv")
    owner = np.load(folder / "owners.npy")
    assert len(docs) == len({d["file"] for d in docs})
    with gzip.open(folder / "passages.jsonl.gz", "rt") as f:
        text = [json.loads(line) for line in f]
    assert len(text) == len(owner)
    bodies = [" " + norm(s) + " " for s in text]
    timings = rows(folder / "search.csv")
    locations = defaultdict(Counter)
    facts = defaultdict(Counter)
    scopes = ("format", "global", "oracle")
    ranks = {s: result[s] for s in scopes}
    last = -1
    with gzip.open(folder / "per-query.jsonl.gz", "wt", compresslevel=2) as ledger:
        for i, (qid, gold) in enumerate(zip(result["query"], result["files"], strict=True)):
            q = qs[qid]
            doc = docs[gold]
            assert doc["file"] == q["file"]
            fmt = doc["format"]
            if last != gold:
                start, n = int(doc["start"]), int(doc["n"])
                last = gold
            needle = " " + norm(q["answer"]) + " "
            available = any(needle in v for v in bodies[start : start + n])
            record = {"id": q["id"], "file": q["file"], "present": int(available)}
            for scope in scopes:
                top = [int(j) for j in ranks[scope][i] if j >= 0]
                if len(top) != len(set(top)):
                    raise ValueError("Repeated retrieval hit")
                if scope == "format" and any(docs[owner[k]]["format"] != fmt for k in top):
                    raise ValueError("Cross-format candidate")
                if scope == "oracle" and any(owner[k] != gold for k in top):
                    raise ValueError("File scope drift")
                source = next((r for r, k in enumerate(top, 1) if owner[k] == gold), 0)
                pos = next((r for r, k in enumerate(top, 1) if owner[k] == gold and needle in bodies[k]), 0)
                if pos and not available:
                    raise ValueError("Evidence outside parent")
                metrics = Counter(
                    questions=1,
                    available=int(available),
                    doc1=int(source == 1),
                    doc5=int(source > 0),
                    hit1=int(pos == 1),
                    hit3=int(0 < pos <= 3),
                    hit5=int(pos > 0),
                    rr=1 / pos if pos else 0.0,
                )
                record[scope] = [source, pos]
                if scope == "format":
                    t = time.perf_counter()
                    chosen, rank = answer(q["question"], [(j + 1, text[k]) for j, k in enumerate(top[:3])])
                    dt = (time.perf_counter() - t) * 1000
                    match = bool(chosen and clean_answer(chosen) == clean_answer(q["answer"]))
                    linked = bool(
                        match and rank and owner[top[rank - 1]] == gold and needle in bodies[top[rank - 1]]
                    )
                    metrics.update(
                        em=int(match),
                        supported_em=int(linked),
                        abstain=int(not chosen),
                        f1=token_f1(chosen, q["answer"]),
                        answer_ms=dt,
                    )
                    record.update(extractive=chosen, rank=rank, match=int(match), grounded=int(linked))
                for key in (fmt, "all"):
                    locations[scope, key].update(metrics)
                facts[scope, group_key(q)].update(metrics)
            print(json.dumps(record, ensure_ascii=False, separators=(",", ":")), file=ledger)
    outputs = []
    for dimension, bins in (("format", locations), ("origin", facts)):
        for (scope, key), vals in sorted(bins.items()):
            if key == "all" and vals["questions"] != len(result["query"]):
                raise ValueError("Incomplete run")
            diag = Counter()
            for r in timings:
                if r["scope"] != scope:
                    continue
                if dimension == "origin":
                    continue
                if scope == "oracle" and key != "all" and docs[int(r["group"])]["format"] != key:
                    continue
                if scope == "format" and key != "all" and r["group"] != key:
                    continue
                if scope == "global" and key != "all":
                    continue
                diag.update(ms=float(r["search_ms"]), count=int(r["queries"]))
            outputs.append(
                {
                    "engine": engine,
                    "scope": scope,
                    "dimension": dimension,
                    "name": key,
                    **{
                        k: vals[k] for k in ("questions", "available", "doc1", "doc5", "hit1", "hit3", "hit5")
                    },
                    "mrr5": round(vals["rr"] / vals["questions"], 7),
                    "search_ms_per_query": round(diag["ms"] / diag["count"], 7) if diag["count"] else "",
                    **{k: vals[k] if scope == "format" else "" for k in ("em", "supported_em", "abstain")},
                    "extract_f1": round(vals["f1"] / vals["questions"], 7) if scope == "format" else "",
                    "extract_ms_per_query": round(vals["answer_ms"] / vals["questions"], 6)
                    if scope == "format"
                    else "",
                }
            )
    save(folder / "quality.csv", outputs)
    print(engine, len(text), len(outputs), flush=True)
    return outputs


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for k in ("root", "index", "dest"):
        cli.add_argument(k, type=Path)
    cli.add_argument("--jobs", type=int, default=3)
    cli.add_argument("--engines", nargs="+", default=READERS)
    a = cli.parse_args()
    a.dest.mkdir(exist_ok=True, parents=True)
    qs = questions(a.root)
    with ProcessPoolExecutor(a.jobs) as pool:
        save(
            a.dest / "retrieval.csv",
            [item for subset in pool.map(single, [(e, a.index, qs) for e in a.engines]) for item in subset],
        )
