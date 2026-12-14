"""Offline title-to-document retrieval using only text from layout chunks."""

import argparse
import json
import math
from collections import Counter, defaultdict
from statistics import mean

from run import ROOT, files, read_output
from score import lookup, tokens


def ranks(run, names, queries, uploads):
    # Retain postings for title vocabulary only. Length normalization uses every token.
    terms = set().union(*queries.values())
    df = Counter()
    postings = defaultdict(list)
    lengths = {}
    for name in names:
        text = read_output(run, name)
        chunks = json.loads(text) if uploads else [text]
        lengths[name] = 0
        counts = Counter()
        for i in range(0, len(chunks), 1024):
            words = tokens("\n".join(chunks[i : i + 1024]), True)
            lengths[name] += len(words)
            counts.update(w for w in words if w in terms)
        df.update(counts.keys())
        for word, freq in counts.items():
            postings[word].append((name, freq))
    avg = mean(lengths.values())
    result = {}
    for name, query in queries.items():
        scores = Counter()
        for word in sorted(query):
            idf = math.log(1 + (len(names) - df[word] + 0.5) / (df[word] + 0.5))
            for doc, freq in postings[word]:
                scores[doc] += idf * freq * 2.2 / (freq + 1.2 * (0.25 + 0.75 * lengths[doc] / avg))
        # Resolve ties against the target to avoid arbitrary file ordering.
        result[name] = sum(v >= scores[name] for v in scores.values()) if scores[name] else None
    return result


def main():
    p = argparse.ArgumentParser()
    p.add_argument("candidate")
    p.add_argument("--base", default="layout010")
    p.add_argument("--uploads", action="store_true")
    args = p.parse_args()

    def fetch(run):
        if not args.uploads:
            return lookup(run)
        return {
            r["file"]: r
            for f in (ROOT / "evidence" / run).glob("client-*.jsonl")
            for r in map(json.loads, f.open())
            if r["file"].rsplit(".", 1)[-1] in {"pdf", "docx", "xlsx", "pptx"}
        }

    a, b = fetch(args.base), fetch(args.candidate)
    if len(a) != 760 or a.keys() != b.keys():
        raise ValueError("Expected two complete layout runs")
    names = sorted(k for k in a if a[k]["status"] == b[k]["status"] == "ok")
    titles = {r["file"]: frozenset(tokens(r["title"], False)) for r in files("all") if r["file"] in a}
    freq = Counter(titles.values())
    queries = {k: titles[k] for k in names if len(titles[k]) >= 3 and freq[titles[k]] == 1}
    rows = {k: {} for k in queries}
    for run in (args.base, args.candidate):
        results = ranks(run, names, queries, args.uploads)
        for name, rank in results.items():
            rows[name][run] = rank
        print(
            run,
            len(names),
            "indexed",
            len(rows),
            "queries",
            *[sum(r is not None and r <= n for r in results.values()) for n in (1, 5, 10)],
            "top 1/5/10",
            flush=True,
        )
    (ROOT / (args.candidate + "-ranks.json")).write_text(json.dumps(rows, indent=2))


if __name__ == "__main__":
    main()
