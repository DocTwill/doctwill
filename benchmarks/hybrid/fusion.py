"""The order of the passages for one question, from the two searches and the reranker, and what the model gets."""

import re

import numpy as np

FIRST = 100  # passages of each search that count
K = 60  # reciprocal rank fusion
RERANKED = 30  # passages of the fused list that the reranker reads
BUDGET = 8_000  # characters that the model gets for a question, for every reader the same
BLANKS, DASHES = re.compile(r"[ \t\u00a0]{2,}"), re.compile(r"-{4,}")


def short(text):
    """A run of blanks as one blank and a run of four or more dashes as three. Some readers draw a table to an even
    width; without this their blanks would fill the budget."""
    return DASHES.sub("---", BLANKS.sub(" ", text))


def ranked(passages, scores, depth=FIRST):
    """The first `depth` different passages by score. A passage that stands twice, for its parts, counts with its best
    score; equal scores go to the earlier passage."""
    passages, scores = np.asarray(passages, np.int64), np.asarray(scores, np.float64)
    order = np.lexsort((passages, -scores))
    return list(dict.fromkeys(passages[order].tolist()))[:depth]


def fused(near, wordy):
    """Reciprocal rank fusion of the two lists, best first: the sum of 1 / (60 + rank) over the lists that hold a
    passage. Equal sums go to the better place in the list of the vectors, then in that of the words."""
    first, second = ({p: r for r, p in enumerate(x, 1)} for x in (near, wordy))
    sums = {p: sum(1 / (K + x[p]) for x in (first, second) if p in x) for p in dict.fromkeys([*near, *wordy])}
    far = len(near) + len(wordy) + 1
    return sorted(sums, key=lambda p: (-sums[p], first.get(p, far), second.get(p, far)))


def final(candidates, score):
    """The order that counts: the first RERANKED candidates by the reranker's score, where equal scores keep the order
    of the fusion, then the others as the fusion has them. `score` gives a passage's score."""
    return sorted(candidates[:RERANKED], key=lambda p: -score[p]) + list(candidates[RERANKED:])


def filled(texts, budget=BUDGET):
    """The first texts until `budget` characters are full, however many they are; the last one is cut where they end."""
    given = []
    for text in texts:
        if budget <= 0:
            break
        given.append(text[:budget])
        budget -= len(given[-1])
    return given
