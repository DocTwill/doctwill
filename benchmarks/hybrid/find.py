"""The search of the second question test for one reader: two searches, their fusion and a reranker.

    order = find(passages, owners, files, asked, encoder, reranker, work)

passages  the reader's passages as texts, in the order of its files
owners    the file of each passage, a place in `files`
asked     the questions: records with `question` and `file`
encoder   the folder of harrier-oss-v1-0.6b, reranker that of Qwen3-Reranker-4B (README.md names the commits)
work      a folder that keeps vectors and scores, so that a run that stopped goes on where it was

order["known"][i] and order["global"][i] are the places of the passages for question i, best first: `known` ranks the
passages of the question's own file, `global` those of all files. The two searches give the first 100 passages each: by
the inner product with the question's vector, and by BM25. Reciprocal rank fusion joins them, and the reranker orders
the first 30 of the joined list; the others follow as the fusion has them.
"""

import hashlib
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bm25
import fusion
import models
import vectors

SCOPES = ("known", "global")


def encoded(texts, encoder, folder, say=print, block=8192):
    """The vectors of the texts: those that the folder lacks are made first, each different text once."""
    width = json.loads((Path(encoder) / "config.json").read_text())["hidden_size"]
    names = vectors.keys(texts)
    store = vectors.Store(folder, width)
    lacking = np.flatnonzero(store.missing(names))
    lacking = lacking[np.sort(np.unique(names[lacking], return_index=True)[1])]
    if len(lacking):
        tok, model = models.tokenizer(encoder), models.Model(encoder)
        end = tok.encode("x").ids[-1]
        out = vectors.Writer(folder, f"run-{len(store.maps):03}", width)
        for a in range(0, len(lacking), block):
            mine = lacking[a : a + block]
            cut = [
                vectors.parts(e.ids, models.LIMIT, end) for e in tok.encode_batch([texts[i] for i in mine])
            ]
            out.add(
                [names[i].tobytes() for i, c in zip(mine, cut) for _ in c],
                [n for c in cut for n in range(len(c))],
                model.vectors([p for c in cut for p in c]),
            )
            say(f"encoded {a + len(mine):,} of {len(lacking):,} texts")
        out.close()
        store = vectors.Store(folder, width)
    rows, at = store.rows(names)
    return store.take(rows), at


def asked_vectors(questions, encoder):
    tok, form = models.tokenizer(encoder), models.instruction(encoder)
    return models.Model(encoder).vectors([tok.encode(form + q).ids for q in questions])


def candidates(passages, owners, files, asked, query, held, at):
    """For both ways and every question the joined list of the two searches, best first."""
    owners, place = np.asarray(owners), {f: i for i, f in enumerate(files)}
    near, score = vectors.nearest(query, held, at, len(passages), fusion.FIRST)
    numbers = bm25.vocabulary([q["question"] for q in asked])
    index = bm25.Index(*bm25.count(passages, numbers), numbers)
    joined = {scope: [] for scope in SCOPES}
    for i, q in enumerate(asked):
        own = np.flatnonzero(owners == place[q["file"]])
        mine = np.flatnonzero(np.isin(at, own))
        wordy, points = index.scores(q["question"])
        here = np.isin(wordy, own)
        lists = {
            "known": ((at[mine], held[mine].astype(np.float32) @ query[i]), (wordy[here], points[here])),
            "global": ((near[i], score[i]), (wordy, points)),
        }
        for scope, (by_vector, by_words) in lists.items():
            joined[scope].append(fusion.fused(fusion.ranked(*by_vector), fusion.ranked(*by_words)))
    return joined


def judged(pairs, reranker, file, say=print, block=4096):
    """The reranker's score of every (question, passage); a pair over the limit counts with its best part. `file` keeps
    them under the hash of the pair."""
    file, known = Path(file), {}
    name = {
        p: hashlib.blake2b("\0".join(p).encode("utf-8", "surrogatepass"), digest_size=16).hexdigest()
        for p in pairs
    }
    if file.exists():
        for line in file.read_text().splitlines():
            key, score = line.split()
            known[key] = float(score)
    lacking = [p for p in name if name[p] not in known]
    if lacking:
        tok, model = models.tokenizer(reranker), models.Model(reranker, reranker=True)
        yes, no = tok.token_to_id("yes"), tok.token_to_id("no")
        with file.open("a") as out:
            for a in range(0, len(lacking), block):
                cut = [models.pair(tok, *p) for p in lacking[a : a + block]]
                scores, start = model.scores([ids for c in cut for ids in c], yes, no), 0
                for p, c in zip(lacking[a : a + block], cut):
                    known[name[p]] = float(scores[start : start + len(c)].max())
                    out.write(f"{name[p]} {known[name[p]]!r}\n")
                    start += len(c)
                out.flush()
                say(f"reranked {min(a + block, len(lacking)):,} of {len(lacking):,} pairs")
    return {p: known[name[p]] for p in name}


def find(passages, owners, files, asked, encoder, reranker, work, say=print):
    work = Path(work)
    work.mkdir(parents=True, exist_ok=True)
    held, at = encoded(passages, encoder, work / "vectors", say)
    query = asked_vectors([q["question"] for q in asked], encoder)
    joined = candidates(passages, owners, files, asked, query, held, at)
    first = {scope: [found[: fusion.RERANKED] for found in lists] for scope, lists in joined.items()}
    pairs = [
        (q["question"], passages[p])
        for lists in first.values()
        for q, found in zip(asked, lists)
        for p in found
    ]
    score = judged(pairs, reranker, work / "scores.txt", say)
    return {
        scope: [
            fusion.final(found, {p: score[q["question"], passages[p]] for p in found[: fusion.RERANKED]})
            for q, found in zip(asked, lists)
        ]
        for scope, lists in joined.items()
    }
