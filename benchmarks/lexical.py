"""Benchmark-only term matching. Stable ties use the input order."""

import math
import re
from collections import Counter


def terms(text):
    return re.findall(r"[^\W_]+", text.casefold())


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


def rank(texts, queries):
    for scores in bm25(texts, queries):
        yield sorted(range(len(scores)), key=scores.__getitem__, reverse=True)
