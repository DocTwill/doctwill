"""What the model gets from the passages of one question, best first, until the budget is full.

Since rule 26 of claims/CONDITIONS-040.md that is every hit as the search returned it, whole and one after the other:
`Windows.given`. The rest of this file belongs to the rows made before that rule. There, text that two of the hits share
stands once, for every reader: `Windows.together` and `excerpts`.

Windows    chunking/rag/prepare.py takes 256 terms and goes on by 224, so a window and the next one of its file share 32.
           Where both are hits they become one text, at the place of the better one. The places of the windows in the
           file's text decide, no words are compared.
Excerpts   two hits of ingest() in one packet can overlap or be the same. `handed` joins them; it is the example that
           docs/ingestion.md gives to users, word for word.

The budget counts the joined text, so the next hit fills the room that the shared text leaves.
"""

import functools
import re

import fusion

TERM = re.compile(  # what prepare.chunks counts
    r"\d+(?:,\d{3}(?!\d))*|[\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]|[^\W\d_\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]+"
)
SIZE, STEP = 256, 224


def places(text):
    """[start, end) of every window that prepare.chunks cuts from this text, exactly as it stands."""
    terms = [found.start() for found in TERM.finditer(text)]
    ends = [(terms[i], terms[i + SIZE]) for i in range(0, len(terms) - SIZE, STEP)]
    if terms:
        ends.append((terms[len(ends) * STEP], len(text)))
    return [(start, start + len(text[start:end].rstrip())) for start, end in ends]


def together(kept, new):
    """The stretches (file, start, end) with one more, which is worse than they are: with those that it overlaps it
    becomes one, at the place of the best."""
    file, start, end = new
    same = [k for k in kept if k[0] == file and start < k[2] and k[1] < end]
    if not same:
        return [*kept, new]
    one = (file, min(start, *(k[1] for k in same)), max(end, *(k[2] for k in same)))
    return [one if k == same[0] else k for k in kept if k not in same[1:]]


class Windows:
    """The windows of a reader's texts, {file: text}: `files[p]` and `passages[p]` are those of window p. The texts are
    taken as they are (rule 26). `written` is only for the rows made before that rule: it takes a passage and gives it
    back with its blanks shortened (fusion.short)."""

    def __init__(self, texts, written=str):
        self.texts, self.written = texts, written
        self.stretches = [(f, a, b) for f in sorted(self.texts) for a, b in places(self.texts[f])]
        self.files = [file for file, _, _ in self.stretches]
        self.text = functools.lru_cache(100_000)(self._text)
        self.passages = [self._text(*stretch) for stretch in self.stretches]

    def _text(self, file, start, end):
        return self.written(self.texts[file][start:end])

    def given(self, hits, budget=fusion.BUDGET):
        """The texts for the model: these windows as they are, best first, and the file of each. The last one is cut
        where the budget ends."""
        texts = fusion.filled((self.passages[p] for p in hits), budget)
        return texts, [self.files[p] for p in hits[: len(texts)]]

    def together(self, hits, budget=fusion.BUDGET):
        """The same before rule 26: neighbours are one text at the place of the better one."""
        kept = []
        for p in hits:
            if sum(len(self.text(*k)) for k in kept) >= budget:
                break
            kept = together(kept, self.stretches[p])
        texts = fusion.filled([self.text(*k) for k in kept], budget)
        return texts, [file for file, _, _ in kept[: len(texts)]]


def handed(hits):
    """Join overlapping excerpts of one document, preserving the first hit order per packet."""
    found = {}
    for packet, unit in hits:
        found.setdefault(packet["id"], (packet, []))[1].append(unit)
    texts = []
    for packet, units in found.values():
        joined = []
        for unit in sorted(units, key=lambda u: u["excerpt_span"]):
            start, end = unit["excerpt_span"]
            if joined and start <= joined[-1][1]:
                joined[-1][1] = max(joined[-1][1], end)
                joined[-1][3] += unit["excerpt_source_ids"]
            else:
                joined.append([start, end, unit["excerpt"][: unit["lead"]], list(unit["excerpt_source_ids"])])
        order = [e["id"] for e in packet.get("evidence", ())]
        for a, b, names, cited in joined:
            texts.append((names + packet["text"][a:b], [key for key in order if key in cited]))
    return texts


def excerpts(hits, budget=fusion.BUDGET):
    """The texts for the model from hits of ingest(), best first: (file, packet, unit) each. The id of a packet counts
    within its document, so the file goes in front of it."""
    texts, taken = [], []
    for file, packet, unit in hits:
        if sum(map(len, texts)) >= budget:
            break
        taken.append(({**packet, "id": (file, packet["id"])}, unit))
        texts = [text for text, _ in handed(taken)]
    return fusion.filled(texts, budget)
