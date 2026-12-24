"""Vectors of texts kept by the hash of the text, and the exact search over them.

A folder of vectors holds parts NAME.keys (blake2b-128 of a text, 16 bytes a row), NAME.part (which part of the text a
row is) and NAME.f16 (the vectors in 16 bits). So a text is encoded once, however many readers give it, and several
machines can each fill a folder of their own. A text over the model's limit has one row for each of its parts.
"""

import hashlib
from pathlib import Path

import numpy as np

KEY = np.dtype("V16")
MOST = (1 << 24) - 1  # passages in one index


def key(text):
    return hashlib.blake2b(text.encode("utf-8", "surrogatepass"), digest_size=16).digest()


def keys(texts):
    return np.frombuffer(b"".join(key(t) for t in texts), KEY)


def parts(ids, limit, end):
    """The token ids of a text as parts of at most `limit` tokens that together hold every token; the end mark `end`,
    which the tokenizer adds to a text, closes each of them."""
    body = ids[:-1] if ids and ids[-1] == end else ids
    room = limit - 1
    return [[*body[a : a + room], end] for a in range(0, max(1, len(body)), room)]


class Writer:
    """Adds rows to one part of a folder."""

    def __init__(self, folder, name, width):
        folder = Path(folder)
        folder.mkdir(parents=True, exist_ok=True)
        self.files = [(folder / f"{name}.{x}").open("ab") for x in ("f16", "part", "keys")]
        self.width = width

    def add(self, keys, part, vectors):
        if vectors.shape != (len(keys), self.width) or not np.isfinite(vectors).all():
            raise ValueError("Invalid vectors")
        rows = (
            vectors.astype(np.float16).tobytes(),
            np.asarray(part, np.int32).tobytes(),
            b"".join(bytes(k) for k in keys),
        )
        for file, data in zip(self.files, rows):
            file.write(data)
            file.flush()

    def close(self):
        for file in self.files:
            file.close()


class Store:
    """All folders below `folder` as one table. A row that two of them hold counts once."""

    def __init__(self, folder, width):
        self.width, self.maps, self.start = width, [], [0]
        names, part = [np.zeros(0, KEY)], [np.zeros(0, np.int32)]
        for f in sorted(Path(folder).rglob("*.keys")):
            k, p = np.fromfile(f, KEY), np.fromfile(f.with_suffix(".part"), np.int32)
            data = f.with_suffix(".f16")
            n = min(
                len(k), len(p), data.stat().st_size // (2 * width)
            )  # a run that was cut off may lack the end
            if n:
                names.append(k[:n])
                part.append(p[:n])
                self.maps.append(np.memmap(data, np.float16, "r", shape=(n, width)))
                self.start.append(self.start[-1] + n)
        k, p = np.concatenate(names), np.concatenate(part)
        halves = np.frombuffer(k.tobytes(), ">u8").reshape(-1, 2)
        order = np.lexsort((np.arange(len(k)), p, halves[:, 1], halves[:, 0]))
        again = np.zeros(len(k), bool)
        again[1:] = (k[order][1:] == k[order][:-1]) & (p[order][1:] == p[order][:-1])
        self.order = order[~again]
        self.sorted = k[self.order]

    def missing(self, keys):
        """Which of these texts have no vector."""
        return ~np.isin(np.asarray(keys, KEY), self.sorted)

    def rows(self, keys):
        """For every part of every text: its row in the table, and the place of the text in `keys` (ascending)."""
        keys = np.asarray(keys, KEY)
        a = np.searchsorted(self.sorted, keys, "left")
        n = np.searchsorted(self.sorted, keys, "right") - a
        if (n == 0).any():
            raise SystemExit(f"{int((n == 0).sum()):,} texts have no vector")
        at = np.repeat(np.arange(len(keys)), n)
        inside = np.arange(n.sum()) - np.repeat(np.cumsum(n) - n, n)
        return self.order[a[at] + inside], at

    def take(self, rows):
        found = np.empty((len(rows), self.width), np.float16)
        for data, start in zip(self.maps, self.start):
            here = (rows >= start) & (rows < start + len(data))
            found[here] = data[rows[here] - start]
        return found


def sortable(scores, passages):
    """Integers that sort by score and, where scores are equal, put the earlier passage first."""
    bits = np.ascontiguousarray(scores, np.float32).view(np.int32).astype(np.int64)
    return (np.where(bits < 0, -(bits & 0x7FFFFFFF), bits) << 24) + (MOST - passages)


def nearest(questions, vectors, at, passages, depth, block=1 << 16, some=256):
    """The first `depth` of `passages` passages for every question and their scores, by exact inner products: a passage
    counts with the best of its vectors, and equal scores go to the earlier one. `at` names the passage of each vector,
    ascending; every passage has a vector."""
    if passages > MOST:
        raise SystemExit("Too many passages for one index")
    depth = min(depth, passages)
    first = np.searchsorted(at, np.arange(passages))
    ends = np.append(first, len(at))
    found = np.zeros((len(questions), depth), np.int64)
    scores = np.zeros((len(questions), depth), np.float32)
    for q in range(0, len(questions), some):
        asked = np.asarray(questions[q : q + some], np.float32)
        order, best = np.zeros((len(asked), 0), np.int64), np.zeros((len(asked), 0), np.float32)
        for low in range(0, passages, block):
            high = min(low + block, passages)
            every = asked @ np.asarray(vectors[ends[low] : ends[high]], np.float32).T
            each = np.maximum.reduceat(every, first[low:high] - ends[low], axis=1)
            place = sortable(each, np.arange(low, high))
            n = min(depth, high - low)
            top = np.argpartition(place, high - low - n, axis=1)[:, high - low - n :]
            order = np.hstack([order, np.take_along_axis(place, top, 1)])
            best = np.hstack([best, np.take_along_axis(each, top, 1)])
            keep = np.argsort(-order, axis=1)[:, :depth]
            order, best = np.take_along_axis(order, keep, 1), np.take_along_axis(best, keep, 1)
        found[q : q + some], scores[q : q + some] = MOST - (order & MOST), best
    return found, scores
