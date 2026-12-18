"""Measure the retrieval flow a user runs, against the windows of the recorded readers on the same files.

A user calls doctwill.ingest(path), embeds the index text of every record, searches, and gives the evidence packets
it found to a model. This script repeats that flow on one split of the frozen corpus:

  python -I benchmarks/loop/rag.py ingest RUN [--split dev] [--jobs 4]     with the build under test
  python -I benchmarks/loop/rag.py score RUN [--natural FILE ...]          with chunking/rag/requirements.txt

ingest reads every file of the split with the default ingest() and stores, per packet, the index text that records()
yields and the evidence text packet["text"]. score embeds the index text with the fixed encoder of the retrieval
study and searches the fixed questions of the same split in four scopes: the whole split, the whole split without
XLSX and XLSM files and their questions (workbooks hold most of the vectors, so this shows what the other formats
gain), the files of the question's format, and the question's own file.

The main measure is the same for every reader. A hit is one embedded text, and each hit gives the model at most
1,600 characters, what blind.py gives per passage. A question counts at k = 1, 3 and 5 when the normalized answer
stands in what the first k hits of the right file give, each hit judged alone. A recorded reader's hit is one of its
256-word windows, cut at 1,600 characters. Ours is a unit (packet.units with --layers units) or a whole passage,
which gives its excerpt as a user hands it to a model: the names that its index text repeats (title, heading,
column names), then its own stretch of the passage, cut at 1,600 characters. k = 3 is the budget of blind.py.
With --given own, a hit gives its stretch alone, without the names: the count before units had excerpts. With
--given near, a hit gives the 1,600 characters of its passage around the unit, and a later hit in a passage that
an earlier hit gave from gives only text that no earlier hit gave, taken beside the unit; a hit that could only
repeat earlier text still takes its place. A reader's window gives the same under every rule. Result folders
scored before the excerpt was the default, without a `given` in their name, hold the near rule.

The earlier rule stays as a second block: the best vector of a passage ranks it, two units of one passage are one
place, a hit at k needs the answer anywhere in one of the first k passages, whole, and the budget gives the first
three places 1,600 characters each, around the unit that found the passage.

The recorded readers keep their windows and recorded vectors, plain and cleaned of table punctuation, and are
searched among the files of the same split, so every reader meets the same distractors. Natural questions
(qa/<lane>/dev.jsonl) are scored the same way when given.

With --rival-text ENGINE=FOLDER ... all five other readers use the panel's run.py text folders instead.
The study's projection changes only the embedded text. Both variants show the original 256-word windows.

Only the split that ingest read is scored. Design on the development split, which is the default.
"""

import argparse
import csv
import gzip
import hashlib
import json
import platform
import subprocess
import sys
import time
import zlib
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from contextlib import ExitStack
from pathlib import Path
from types import SimpleNamespace

BASE = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(BASE), str(BASE / "chunking/rag")]
from local_data import root

DEV = frozenset("0123")
SCOPES = ("global", "no-xlsx", "format", "oracle")
WORKBOOKS = frozenset({"xlsx", "xlsm"})  # left out of the scope "no-xlsx", files and questions
RIVALS = ("tika", "xberg", "docling", "markitdown", "pymupdf4llm", "doctwill8")
BUDGET = 3, 1600  # passages, characters each: what blind.py gives the answer model
DEPTH = 5
LAYERS = ("content", "scope", "detail", "relation")  # the kinds of packet.layers
FIRST = ("pdf", "docx", "pptx", "xlsx", "xlsm")  # the formats that the comparison with the readers is about


# ---------------------------------------------------------------- ingest, with the build under test


def in_split(name, split):
    return split == "all" or (name[0] in DEV) == (split == "dev")


def ingest_one(job):
    import doctwill

    path, out, options, layers = job
    record = {"file": path.name, "status": "error", "error": "", "ms": 0, "packets": 0, "warnings": 0}
    items = []
    start = time.perf_counter()
    try:
        for doc in doctwill.ingest(path, **options):
            record["status"] = doc.status
            record["warnings"] += len(doc.warnings)
            for index, packet in doc.records():
                item = {
                    "id": packet["id"],
                    "kind": packet.get("kind"),
                    "index": index,
                    "text": packet["text"],
                }
                if layers:
                    whole = [0, len(packet["text"])]
                    item["layers"] = [[x["kind"], x["text"], *x.get("span", whole)] for x in packet.layers]
                units = packet.units
                for u in units:
                    a, b = u.get("excerpt_span", u["span"])
                    if u.get("excerpt", packet["text"][a:b])[u.get("lead", 0) :] != packet["text"][a:b]:
                        raise ValueError(
                            f"the excerpt of {packet['id']} {u['id']} does not end with its stretch"
                        )
                    if not a <= u["span"][0] <= u["span"][1] <= b:
                        raise ValueError(f"the excerpt of {packet['id']} {u['id']} does not hold its span")
                names = [u["excerpt"][: u["lead"]] if u.get("lead") else "" for u in units]
                wide = [list(u.get("excerpt_span", u["span"])) for u in units]
                if len(units) > 1:
                    # [index text, start, end, names, excerpt start, excerpt end]; the last three only when needed.
                    item["units"] = [
                        [
                            u["text"],
                            *u["span"],
                            *([n] if n or w != u["span"] else []),
                            *([] if w == u["span"] else w),
                        ]
                        for u, n, w in zip(units, names, wide)
                    ]
                elif units and names[0]:
                    item["lead"] = names[0]
                items.append(item)
    except KeyboardInterrupt:
        raise
    except BaseException as e:  # noqa: BLE001 - a Rust panic is not an Exception, and every attempt is recorded
        record.update(status="error", error=f"{type(e).__name__}: {e}"[:200])
        items = []
    record["ms"] = round((time.perf_counter() - start) * 1000, 3)
    record["packets"] = len(items)
    record["text_chars"] = sum(len(i["text"]) for i in items)
    record["index_chars"] = sum(len(i["index"]) for i in items)
    data = "".join(json.dumps(i, ensure_ascii=False) + "\n" for i in items).encode()
    (out / (path.name + ".z")).write_bytes(zlib.compress(data, 3))
    return record


def ingest(a):
    corpus = root() / "benchmark-0.2.0.dev7/corpus"
    cases = json_lines((corpus / "manifest.jsonl").read_text())
    cases = [c for c in cases if in_split(c["file"], a.split)]
    if a.formats:
        cases = [c for c in cases if c["format"] in set(a.formats.split(","))]
    if a.files:
        cases = [c for c in cases if c["file"].startswith(tuple(a.files.split(",")))]
    if not cases:
        raise SystemExit("No file matches")
    folder = a.run / "ingest"
    (folder / "packets").mkdir(parents=True, exist_ok=True)
    options = {} if a.chunk_size is None else {"chunk_size": a.chunk_size}
    start = time.perf_counter()
    jobs = [(corpus / "files" / c["file"], folder / "packets", options, a.layers) for c in cases]
    with ProcessPoolExecutor(a.jobs) as pool:  # largest first, so one slow file does not finish alone
        order = sorted(range(len(jobs)), key=lambda i: -cases[i]["bytes"])
        found = dict(zip(order, pool.map(ingest_one, [jobs[i] for i in order]), strict=True))
    formats = {c["file"]: c["format"] for c in cases}
    records = [{"format": formats[r["file"]], **r} for r in sorted(found.values(), key=lambda r: r["file"])]
    with (folder / "documents.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, list(records[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(records)
    import doctwill

    about = {
        **revision(),
        "doctwill": doctwill.__file__,
        "version": doctwill.__version__,
        "split": a.split,
        "formats": a.formats,
        "files": a.files,
        "options": options,
        "layers": a.layers,
        "documents": len(records),
        "python": platform.python_version(),
        "jobs": a.jobs,
        "seconds": round(time.perf_counter() - start, 1),
    }
    (folder / "run.json").write_text(json.dumps(about, indent=2) + "\n")
    statuses = Counter(r["status"] for r in records)
    print(
        f"{len(records)} files, {sum(r['packets'] for r in records):,} packets, {about['seconds']} s, {statuses}"
    )
    for r in records:
        if r["status"] == "error":
            print("  error", r["file"][:16], r["format"], r["error"])


def revision():
    def git(*args):
        here = str(Path(__file__).resolve().parent)
        return subprocess.run(
            ["git", "-C", here, *args], capture_output=True, text=True, check=False
        ).stdout.strip()

    return {"commit": git("rev-parse", "HEAD"), "modified": bool(git("status", "--porcelain", "-uno"))}


# ---------------------------------------------------------------- questions


def bank(split_files):
    """The fixed questions of the retrieval study whose file is in the split, with their recorded query vectors."""
    import numpy as np
    from prepare import questions

    study = root() / "rag-0.2.0.dev8/index"
    asked = questions(root() / "benchmark-0.2.0.dev7")
    if [q["id"] for q in asked] != (study / "query-ids.txt").read_text().splitlines():
        raise ValueError("Query set drift")
    chosen = [i for i, q in enumerate(asked) if q["file"] in split_files]
    vectors = np.load(study / "queries.npy", mmap_mode="r")
    items = [
        {
            "id": asked[i]["id"],
            "file": asked[i]["file"],
            "question": asked[i]["question"],
            "answers": [asked[i]["answer"]],
        }
        for i in chosen
    ]
    return items, np.ascontiguousarray(vectors[chosen])


def json_lines(text):
    """The records of a JSON-lines text. Only a newline ends one: str.splitlines() also cuts at U+2028 and U+0085,
    which a document's text may hold."""
    return [json.loads(line) for line in text.split("\n") if line.strip()]


def natural(paths, split_files):
    """Questions of the natural set. A file holds questions with answers, or a held.answers file beside it does."""
    items = []
    for path in paths:
        lines = json_lines(Path(path).read_text())
        answers = Path(path).with_name("held.answers.jsonl")
        if lines and "answer" not in lines[0]:
            if not answers.exists():
                raise ValueError(f"{path} has no answers")
            keyed = {r["id"]: r for r in json_lines(answers.read_text()) if r}
            lines = [{**keyed[r["id"]], **r} for r in lines]
        for r in lines:
            if r["file"] not in split_files or not r.get("answerable", True):
                continue
            items.append(
                {
                    "id": r["id"],
                    "file": r["file"],
                    "question": r["question"],
                    "answers": targets(r),
                    "type": r.get("type", ""),
                }
            )
    return [q for q in items if q["answers"]]


def targets(r):
    """What a passage must hold to answer: an answer form of four or more letters and digits, or a quoted
    piece of the source that contains a shorter one. A bare `4` or `yes` would be found anywhere."""
    from prepare import norm

    forms = [norm(f) for f in dict.fromkeys([r.get("answer") or "", *(r.get("accept") or [])])]
    forms = [f for f in forms if f]
    found = [f for f in forms if len(f.replace(" ", "")) >= 4]
    for evidence in r.get("evidence") or []:
        words = norm(evidence)
        if any(f" {f} " in f" {words} " for f in forms):
            found.append(words)
    return list(dict.fromkeys(found))


# ---------------------------------------------------------------- libraries of passages


class Library:
    """Passages in file order, the vectors that find them, and what a model would be given."""

    def __init__(
        self, name, files, texts, owners, parents, vectors, markup, sizes=None, spans=None, leads=None
    ):
        import numpy as np

        self.name = name
        self.files = files  # file index -> name
        self.texts = texts  # passage -> evidence text
        self.owners = np.asarray(owners, np.int32)  # passage -> file index
        self.parents = np.asarray(parents, np.int32)  # vector -> passage
        self.vectors = vectors
        self.markup = markup
        self.sizes = sizes  # vector -> characters embedded
        self.spans = spans  # vector -> [start, end) of the passage text that it stands for, if units
        self.leads = (
            leads  # vector -> the names that its excerpt repeats above that stretch, with the line break
        )
        self.ranges = (
            None  # vector -> [start, end) of the stretch that its excerpt gives, if wider than its span
        )
        self.own = False  # a unit gives only its excerpt (or its stretch, without leads), and each hit is judged alone
        self._body = {}
        self._cut = {}

    def centroids(self):
        """One vector per passage: the normalized mean of its vectors."""
        import numpy as np

        if not len(self.parents):
            return
        keep, slot = np.unique(self.parents, return_inverse=True)
        sums = np.zeros((len(keep), self.vectors.shape[1]), np.float64)
        np.add.at(sums, slot, self.vectors)
        sums /= np.maximum(np.linalg.norm(sums, axis=1, keepdims=True), 1e-12)
        self.vectors = sums.astype(np.float32)
        self.sizes = np.bincount(slot, weights=self.sizes, minlength=len(keep))
        self.parents = keep.astype(np.int32)
        self.spans = None  # one vector for a whole passage
        self.leads = None
        self.ranges = None

    def forget(self):
        self._body.clear()
        self._cut.clear()

    def view(self, k, a, b):
        """Characters [a, b) of passage k as the judge reads them."""
        from prepare import norm, text_clean

        text = self.texts[k][a:b]
        return " " + norm(text_clean(text, True) if self.markup else text) + " "

    def body(self, k, cut=False, vector=None):
        """The passage text, or what the model is given: the first BUDGET[1] characters, or for a unit
        that found it, the stretch of that many characters around the unit (with `own`, the unit's excerpt,
        or its stretch where it has no leads, cut at that many)."""
        from prepare import norm, text_clean

        cache = self._cut if cut else self._body
        unit = cut and vector is not None and self.spans is not None
        key = (k, vector) if unit else k
        if key not in cache:
            text = self.texts[k]
            if cut and unit:
                a, b = self.ranges[vector] if self.ranges is not None and self.leads else self.spans[vector]
                lead = self.leads[vector] if self.leads else ""
                text = (lead + text[a:b])[: BUDGET[1]] if self.own else stretch(text, a, b)
            elif cut:
                text = text[: BUDGET[1]]
            cache[key] = " " + norm(text_clean(text, True) if self.markup else text) + " "
        return cache[key]


def stretch(text, start, end, size=BUDGET[1]):
    """`size` characters of text around [start, end): the start of the stretch when it is longer."""
    if end - start >= size:
        return text[start : start + size]
    a = max(0, start - (size - (end - start)) // 2)
    b = min(len(text), a + size)
    return text[max(0, b - size) : b]


def give(length, start, end, taken=(), room=BUDGET[1]):
    """The characters that one more hit on [start, end) of a passage of `length` characters gives: at most `room`
    that no earlier hit gave (`taken`: sorted, disjoint [a, b) intervals), first the unit's own from its start,
    then the text beside it, half on each side as far as the passage allows. With nothing taken this is the
    stretch() around the unit. Returns sorted intervals, none when everything near is taken already."""
    free, at = [], 0
    for a, b in sorted(taken):
        if a > at:
            free.append((at, a))
        at = max(at, b)
    if at < length:
        free.append((at, length))
    out, left = [], room
    for a, b in free:
        lo, hi = max(a, start), min(b, end)
        if lo < hi and left:
            out.append((lo, lo + min(hi - lo, left)))
            left -= out[-1][1] - out[-1][0]
    before = [(a, min(b, start)) for a, b in free if a < start]
    after = [(max(a, end), b) for a, b in free if b > end]
    room_before = sum(b - a for a, b in before)
    room_after = sum(b - a for a, b in after)
    take_before = min(left // 2, room_before)
    take_after = min(left - take_before, room_after)
    take_before = min(left - take_after, room_before)
    for a, b in reversed(before):
        if take_before:
            n = min(b - a, take_before)
            out.append((b - n, b))
            take_before -= n
    for a, b in after:
        if take_after:
            n = min(b - a, take_after)
            out.append((a, a + n))
            take_after -= n
    return sorted(out)


def merge(intervals):
    """Sorted, disjoint intervals that cover the same characters; touching ones become one."""
    out = []
    for a, b in sorted(intervals):
        if out and a <= out[-1][1]:
            out[-1] = (out[-1][0], max(out[-1][1], b))
        else:
            out.append((a, b))
    return out


def layer_kinds(value):
    """`records` embeds the index text that records() yields, `units` the units of each passage (packet.units);
    otherwise a `+`-joined set of layer kinds or `all`, after `units+` the units and those layers too."""
    if value in ("records", "units"):
        return value
    units = value.startswith("units+")
    rest = value.removeprefix("units+")
    kinds = LAYERS if rest == "all" else tuple(dict.fromkeys(rest.split("+")))
    if not kinds or not set(kinds) <= set(LAYERS):
        raise argparse.ArgumentTypeError(
            f"records, units, all or a +-joined set of {', '.join(LAYERS)}, alone or after units+"
        )
    return "units+" * units + "+".join(k for k in LAYERS if k in kinds)


def native(run, files, model, cache, layers, excerpts=None):
    """The records() of every ingested file: index text to embed, packet text to cite. With layer kinds,
    every chosen layer of a packet is a vector, and a packet without any of them cannot be found. Units and
    layers carry the stretch of the packet text that they stand for; a layer without one stands for all of it.
    A unit's excerpt gives its names and the stretch [start, end) of its excerpt, stored after its names when it
    is wider than the unit. `excerpts` ({file: per packet, per unit [start, end, names]}) puts other excerpts in
    the place of the stored ones, for the same units and vectors."""
    names = {f: i for i, f in enumerate(files)}
    units = layers == "units" or layers.startswith("units+")
    kinds = None if layers in ("records", "units") else set(layers.removeprefix("units+").split("+"))
    texts, owners, inputs, parents, spans, leads, ranges = [], [], [], [], [], [], []
    for r in rows(run / "ingest/documents.csv"):
        if r["file"] not in names:
            continue
        data = zlib.decompress((run / "ingest/packets" / (r["file"] + ".z")).read_bytes()).decode()
        for n, item in enumerate(json_lines(data)):
            views = []
            if units:
                found = item.get("units") or [[item["index"], 0, len(item["text"]), item.get("lead", "")]]
                views = [u[0] for u in found]
                spans.extend((u[1], u[2]) for u in found)
                if excerpts is not None:
                    given = excerpts[r["file"]][n]
                    if len(given) != len(found):
                        raise ValueError(
                            f"{r['file']} packet {n}: {len(given)} excerpts for {len(found)} units"
                        )
                    ranges.extend((g[0], g[1]) for g in given)
                    leads.extend(g[2] for g in given)
                else:
                    ranges.extend((u[4], u[5]) if len(u) > 5 else (u[1], u[2]) for u in found)
                    leads.extend(u[3] if len(u) > 3 else "" for u in found)
            if kinds is None:
                views = views or [item["index"]]
            elif "layers" in item:
                chosen = [x for x in item["layers"] if x[0] in kinds]
                views += [x[1] for x in chosen]
                spans.extend(tuple(x[2:4]) if len(x) > 2 else (0, len(item["text"])) for x in chosen)
                ranges.extend(tuple(x[2:4]) if len(x) > 2 else (0, len(item["text"])) for x in chosen)
                leads.extend("" for _ in chosen)
            else:
                raise SystemExit("Embedding layers need a run read with `ingest --layers`")
            for view in views:
                inputs.append(view)
                parents.append(len(texts))
            texts.append(item["text"])
            owners.append(names[r["file"]])
    sizes = [len(t) for t in inputs]
    vectors = embed(model, inputs, cache)
    plain = layers == "records"
    library = Library(
        "native",
        files,
        texts,
        owners,
        parents,
        vectors,
        True,
        sizes,
        None if plain else spans,
        None if plain else leads,
    )
    library.ranges = None if plain else ranges
    return library


def windows(engine, variant, files):
    """A recorded reader's 256-word windows of the split's files and their recorded vectors."""
    import numpy as np

    study = root() / "rag-0.2.0.dev8"
    folder = study / "index" / engine
    vectors = np.memmap(
        (folder if variant == "plain" else study / "projections" / engine) / "vectors.f32",
        dtype="float32",
        mode="r",
    ).reshape(-1, 256)
    names = {f: i for i, f in enumerate(files)}
    keep = [
        (int(d["start"]), int(d["n"]), names[d["file"]])
        for d in rows(folder / "documents.csv")
        if d["file"] in names
    ]
    wanted = {}
    for start, n, owner in keep:
        for k in range(start, start + n):
            wanted[k] = owner
    texts, owners, chosen = [], [], []
    with gzip.open(folder / "passages.jsonl.gz", "rt") as f:
        for k, line in enumerate(f):
            if k in wanted:
                texts.append(json.loads(line))
                owners.append(wanted[k])
                chosen.append(k)
    matrix = (
        np.ascontiguousarray(vectors[np.asarray(chosen, np.int64)])
        if chosen
        else np.zeros((0, 256), np.float32)
    )
    return Library(f"{engine}:{variant}", files, texts, owners, range(len(texts)), matrix, False)


def embed(model, texts, cache):
    """Encode with a content-addressed cache, so a run that changes a few files encodes only those."""
    import numpy as np
    from prepare import encode

    keys = np.frombuffer(b"".join(hashlib.blake2b(t.encode(), digest_size=16).digest() for t in texts), "S16")
    known = np.zeros(0, "S16")
    if cache:
        cache.mkdir(parents=True, exist_ok=True)
        if (cache / "keys.bin").exists():
            known = np.fromfile(cache / "keys.bin", "S16")
    order = np.argsort(known, kind="stable")
    at = np.searchsorted(known[order], keys)
    hit = at < len(known)
    hit[hit] = known[order[at[hit]]] == keys[hit]
    slot = np.full(len(keys), -1, np.int64)
    slot[hit] = order[at[hit]]
    lost = np.flatnonzero(~hit)
    if len(lost):
        _, first = np.unique(keys[lost], return_index=True)
        first = lost[np.sort(first)]  # one text per missing key, in text order
        parts = [encode(model, [texts[i] for i in first[j : j + 4096]]) for j in range(0, len(first), 4096)]
        block = np.concatenate(parts)
        fresh = keys[first]
        rank = np.argsort(fresh, kind="stable")
        slot[lost] = len(known) + rank[np.searchsorted(fresh[rank], keys[lost])]
        if cache:
            with (cache / "vectors.f32").open("ab") as v, (cache / "keys.bin").open("ab") as kf:
                block.tofile(v)
                fresh.tofile(kf)
    if not len(keys):
        return np.zeros((0, 256), np.float32)
    if cache:
        stored = np.memmap(cache / "vectors.f32", dtype="float32", mode="r").reshape(-1, 256)
        return np.ascontiguousarray(stored[slot])
    return block[slot - len(known)]


# ---------------------------------------------------------------- search and score

SLICE = 1 << 17  # vectors compared at once: 128 MB of float32 at 256 dimensions
SCORES = 1 << 24  # scores held at once: 64 MB of float32
GPU = 20000  # above this many vectors the scores are computed with MLX


def top(query, vectors, parents, depth=DEPTH, members=None, found=False, hits=False):
    """Exact inner products. The best vector of a passage ranks it; ties go to the earlier vector. With
    `found`, also the vector that ranked each passage, and with `hits` as well the first `depth` vectors in
    score order, whatever passage they stand for.

    Only the vectors at `members` (ascending positions) are searched when it is given. Vectors are compared in
    slices and every query keeps its best candidates, so memory stays bounded for any number of vectors."""
    import numpy as np

    rows = np.arange(len(vectors)) if members is None else np.asarray(members, np.int64)
    n = len(rows)
    result = np.full((len(query), depth), -1, np.int32)
    chosen = np.full((len(query), depth), -1, np.int64)
    first = np.full((len(query), depth), -1, np.int64)

    def answer():
        return (result, chosen, first) if hits else (result, chosen) if found else result

    if not n or not len(query):
        return answer()
    owner = np.asarray(parents)[rows]
    single = len(np.unique(owner)) == n
    width = min(n, depth if single else max(64, depth * 8))
    size = min(n, SLICE)
    step = max(1, min(len(query), SCORES // size))
    best = np.full((len(query), width), -np.inf, np.float32)
    where = np.full((len(query), width), n, np.int64)
    mx = _mlx() if n > GPU else None
    for a in range(0, n, size):
        block = vectors[a : a + size] if members is None else vectors[rows[a : a + size]]
        block = mx.array(block) if mx else block
        for s in range(0, len(query), step):
            scores, cols = _candidates(query[s : s + step], block, width, mx)
            pool = np.concatenate([best[s : s + step], scores], axis=1)
            place = np.concatenate([where[s : s + step], cols + a], axis=1)
            order = np.lexsort((place, -pool), axis=1)[:, :width]
            best[s : s + step] = np.take_along_axis(pool, order, axis=1)
            where[s : s + step] = np.take_along_axis(place, order, axis=1)
        del block
    if mx:
        mx.clear_cache()
    for r in range(len(query)):
        near = where[r, :depth]
        near = near[near < n]
        first[r, : len(near)] = rows[near]
        seen = _first(where[r], owner, depth)
        if len(seen) < depth and width < n:
            parts = (vectors[rows[a : a + size]] @ query[r] for a in range(0, n, size))
            full = np.concatenate(list(parts))
            seen = _first(np.lexsort((np.arange(n), -full)), owner, depth)
        result[r, : len(seen)] = list(seen)
        chosen[r, : len(seen)] = rows[list(seen.values())]
    return answer()


def _first(order, owner, depth):
    """Passage -> position of its best vector, for the first `depth` passages in score order."""
    seen = {}
    for position in order.tolist():
        seen.setdefault(int(owner[position]), position)
        if len(seen) == depth:
            break
    return seen


def _mlx():
    import mlx.core as mx

    mx.set_cache_limit(1 << 30)
    return mx


def _candidates(query, block, width, mx):
    """The `width` best columns of every row of query @ block.T and their scores, by score and then column."""
    import numpy as np

    m = block.shape[0]
    dot = mx.array(query) @ block.T if mx else query @ block.T
    if width >= m:
        scores = np.array(dot)
        return scores, np.broadcast_to(np.arange(m), scores.shape)
    if mx:
        cols = mx.argpartition(-dot, kth=width - 1, axis=1)[:, :width]
        scores = mx.take_along_axis(dot, cols, axis=1)
        ties = mx.sum(dot >= mx.min(scores, axis=1, keepdims=True), axis=1)
        cols, scores, ties = np.array(cols).astype(np.int64), np.array(scores), np.array(ties)
    else:
        cols = np.argpartition(-dot, width - 1, axis=1)[:, :width]
        scores = np.take_along_axis(dot, cols, axis=1)
        ties = (dot >= scores.min(axis=1, keepdims=True)).sum(axis=1)
    for r in np.flatnonzero(ties > width).tolist():  # equal scores at the cut: the earliest columns win
        row = np.array(dot[r])
        cols[r] = np.lexsort((np.arange(m), -row))[:width]
        scores[r] = row[cols[r]]
    return scores, cols


def search(library, asked, query, fmt):
    """Rank passages for every question in each scope, with the vector that ranked each passage and the first
    vectors in score order. Only the known-file scope is told the file."""
    import numpy as np

    names = {f: i for i, f in enumerate(library.files)}
    gold = np.array([names[q["file"]] for q in asked], np.int32)
    owner = library.owners[library.parents] if len(library.parents) else np.zeros(0, np.int32)
    ranks, units, hits = {}, {}, {}
    file_format = np.array([fmt[f] for f in library.files])
    rest = ~np.isin(file_format, sorted(WORKBOOKS))
    order = np.argsort(owner, kind="stable")
    bounds = np.searchsorted(owner[order], np.arange(len(library.files) + 1))
    groups = {
        "global": [(np.arange(len(asked)), None)],
        "no-xlsx": [(np.flatnonzero(rest[gold]), np.flatnonzero(rest[owner]))],
        "format": [
            (np.flatnonzero(file_format[gold] == f), np.flatnonzero(file_format[owner] == f))
            for f in sorted(set(file_format[gold]))
        ],
        "oracle": [(np.flatnonzero(gold == g), order[bounds[g] : bounds[g + 1]]) for g in np.unique(gold)],
    }
    for scope in SCOPES:
        out = np.full((len(asked), DEPTH), -1, np.int32)
        via = np.full((len(asked), DEPTH), -1, np.int64)
        near = np.full((len(asked), DEPTH), -1, np.int64)
        for idx, members in groups[scope]:
            if len(idx):
                out[idx], via[idx], near[idx] = top(
                    query[idx], library.vectors, library.parents, members=members, found=True, hits=True
                )
        ranks[scope], units[scope], hits[scope] = out, via, near
    return gold, ranks, units, hits


def judge(library, asked, gold, ranks, units=None, fmt=None, hits=None):
    """Per question and scope: rank of the right file, rank of the first passage that holds an answer, budget
    hit, and the first k at which the answer stands in what the first k hits give (0: not within DEPTH).

    The budget hit is judged on what the model is given: for units, the stretch around the unit that found
    each passage. `hits` are the first vectors in score order; without them, the vectors that ranked the
    passages stand in. Questions are judged one file at a time, so only that file's normalized texts are kept.
    With `fmt`, a question on a workbook has no result (None) in the scope "no-xlsx"."""
    import numpy as np
    from prepare import norm

    by_file = defaultdict(list)
    for k, owner in enumerate(library.owners.tolist()):
        by_file[owner].append(k)
    # With units, what a model can be given from a file is the stretch around any of its units.
    given = defaultdict(list)
    if library.spans is not None:
        for v, k in enumerate(library.parents.tolist()):
            given[int(library.owners[k])].append((k, v))

    def holds(k, needles, cut=False, vector=None):
        body = library.body(k, cut, vector)
        return any(n in body for n in needles)

    def reached(near, g, needles):
        """The first k at which the answer stands in what the first k hits give."""
        taken = {}
        for j, v in enumerate(near, 1):
            k = int(library.parents[v])
            if library.owners[k] != g:
                continue  # a hit from another file takes its place and gives nothing that counts
            start, end = library.spans[v] if library.spans is not None else (0, len(library.texts[k]))
            if library.own:
                # Each hit alone, with what it gives only, as a window is.
                if holds(k, needles, True, v):
                    return j
                continue
            new = give(len(library.texts[k]), start, end, taken.get(k, ()))
            if not new:
                continue
            taken[k] = merge([*taken.get(k, ()), *new])
            if any(n in library.view(k, a, b) for a, b in taken[k] for n in needles):
                return j
        return 0

    def handed(near, found, via):
        """The characters that a reader is handed: by the first 1, 3 and 5 hits, each cut at BUDGET[1], where
        the hits of one passage merge into the stretches that they cover, each given once with its names; then
        by the budget's passages; then by the first 5 hits without that join. Without units, a hit gives the
        start of its passage."""
        out = []
        for k in (1, 3, 5):
            pieces = defaultdict(list)
            for v in near[:k]:
                p = int(library.parents[v])
                lead = library.leads[v] if library.spans is not None and library.leads else ""
                a, b = given_range(v, p)
                pieces[p].append((a, min(b, a + max(0, BUDGET[1] - len(lead))), len(lead)))
            total = 0
            for parts in pieces.values():
                merged = merge([(a, b) for a, b, _ in parts])
                total += sum(b - a for a, b in merged) + max(n for *_, n in parts) * len(merged)
            out.append(total)
        # The same five hits without the join: each excerpt whole, as a reader that does not join them reads it.
        alone = 0
        for v in near[:5]:
            p = int(library.parents[v])
            lead = library.leads[v] if library.spans is not None and library.leads else ""
            a, b = given_range(v, p)
            alone += min(BUDGET[1], len(lead) + b - a)
        shown = 0
        for p, v in zip(found[: BUDGET[0]], via, strict=False):
            v = v if v is not None else int(np.flatnonzero(library.parents == p)[0])
            lead = library.leads[v] if library.spans is not None and library.leads else ""
            a, b = given_range(v, p)
            shown += min(BUDGET[1], len(lead) + b - a)
        out.extend([shown, alone])
        return out

    def given_range(v, p):
        if library.spans is None:
            return 0, min(len(library.texts[p]), BUDGET[1])
        if library.ranges is not None and library.leads:
            return library.ranges[v]
        return library.spans[v]

    results = [None] * len(asked)
    current = None
    for i in np.argsort(gold, kind="stable").tolist():
        q = asked[i]
        needles = [f" {norm(a)} " for a in q["answers"] if norm(a)]
        g = int(gold[i])
        if g != current:
            library.forget()
            current = g
        own = by_file.get(g, [])
        record = {
            "id": q["id"],
            "available": int(any(holds(k, needles) for k in own)),
            "available_budget": int(
                any(holds(k, needles, True, v) for k, v in given[g])
                if library.spans is not None
                else any(holds(k, needles, True) for k in own)
            ),
        }
        # The characters that each scope hands out, beside its judgement: see handed().
        record["handed"] = {}
        for scope in SCOPES:
            if scope == "no-xlsx" and fmt is not None and fmt[q["file"]] in WORKBOOKS:
                record[scope] = None
                continue
            found = [int(k) for k in ranks[scope][i] if k >= 0]
            via = [int(v) for v in units[scope][i][: len(found)]] if units else [None] * len(found)
            right = [library.owners[k] == g for k in found]
            source = next((r for r, ok in enumerate(right, 1) if ok), 0)
            hit = next((r for r, (k, ok) in enumerate(zip(found, right), 1) if ok and holds(k, needles)), 0)
            shown = zip(found[: BUDGET[0]], right, via, strict=False)
            budget = int(any(ok and holds(k, needles, True, v) for k, ok, v in shown))
            near = hits[scope][i] if hits else units[scope][i] if units else ranks[scope][i]
            near = [int(v) for v in near if v >= 0]
            if not hits and not units:
                near = [int(np.flatnonzero(library.parents == k)[0]) for k in near]
            record[scope] = [source, hit, budget, reached(near, g, needles)]
            record["handed"][scope] = handed(near, found, via)
        results[i] = record
    library.forget()
    return results


def tally(results, asked, fmt):
    table = defaultdict(Counter)
    for q, r in zip(asked, results, strict=True):
        for name in (fmt[q["file"]], "all"):
            for scope in SCOPES:
                if r[scope] is None:
                    continue
                source, hit, budget, first = r[scope]
                table[scope, name].update(
                    questions=1,
                    available=r["available"],
                    available_budget=r["available_budget"],
                    doc5=source > 0,
                    hit1=hit == 1,
                    hit3=0 < hit <= 3,
                    hit5=hit > 0,
                    budget=budget,
                    given1=first == 1,
                    given3=0 < first <= 3,
                    given5=first > 0,
                )
    return table


# ---------------------------------------------------------------- reporting


def rows(path):
    with path.open(newline="") as f:
        return list(csv.DictReader(f))


def cost(run, fmt, library):
    """Vectors, embedded characters and evidence characters per file and format."""
    import numpy as np

    holder = library.owners[library.parents]
    count = np.bincount(holder, minlength=len(library.files))
    chars = np.bincount(holder, weights=library.sizes, minlength=len(library.files))
    names = {f: i for i, f in enumerate(library.files)}
    table = defaultdict(Counter)
    for r in rows(run / "ingest/documents.csv"):
        if r["file"] not in fmt:
            continue
        i = names[r["file"]]
        for name in (r["format"], "all"):
            table[name].update(
                files=1,
                vectors=int(count[i]),
                index_chars=int(chars[i]),
                text_chars=int(r.get("text_chars") or 0),
                ms=float(r["ms"]),
            )
    return table


def compared(baseline, variant):
    """The summary of an earlier run to compare with: a result folder, or a RUN scored the same way (its folder
    named `variant`), or else scored with the defaults."""
    for path in (baseline / "summary.csv", baseline / variant / "summary.csv", baseline / "rag/summary.csv"):
        if path.exists():
            return path
    raise SystemExit(f"--baseline {baseline}: no summary.csv of a scored run")


def score(a):
    from prepare import encode, load_model

    runs = text_runs(a.rival_text) if a.rival_text else {}
    about = json.loads((a.run / "ingest/run.json").read_text())
    split = about["split"]
    corpus = root() / "benchmark-0.2.0.dev7/corpus"
    manifest = json_lines((corpus / "manifest.jsonl").read_text())
    read = {r["file"] for r in rows(a.run / "ingest/documents.csv")}
    cases = [c for c in manifest if in_split(c["file"], split)]
    if about["formats"] or about["files"]:
        cases = [c for c in cases if c["file"] in read]
    elif {c["file"] for c in cases} != read:
        raise ValueError("ingest did not read the whole split")
    files = sorted(c["file"] for c in cases)
    fmt = {c["file"]: c["format"] for c in cases}
    sources = text_sources(runs, files) if runs else None
    encoder = a.encoder or root() / "rag-0.2.0.dev8/static"
    model = load_model(encoder) if not a.encoder else _model(encoder)
    sets = {}
    if not a.no_bank:
        asked, query = bank(set(files))
        if a.encoder:
            query = encode(model, [q["question"] for q in asked])
        sets["bank"] = (asked, query)
    if a.natural:
        asked = natural(a.natural, set(files))
        if asked:
            sets["natural"] = (asked, encode(model, [q["question"] for q in asked]))
    label = hashlib.sha256(str(Path(encoder).resolve()).encode()).hexdigest()[:12]
    cache = (a.cache / label) if a.cache else None
    variant = [f"layers={a.layers}"] if a.layers != "records" else []
    variant += [f"join={a.join}"] if a.join != "max" else []
    variant += [f"given={a.given}"] if a.given != "excerpt" else []
    variant += [f"encoder={Path(a.encoder).name}"] if a.encoder else []
    variant += [f"excerpts={Path(a.excerpts).name.removesuffix('.json.gz')}"] if a.excerpts else []
    out = a.run / "-".join(["rag", *variant])
    if a.baseline:
        a.baseline = compared(a.baseline, out.name)  # before the long work, not after it
    out.mkdir(parents=True, exist_ok=True)
    start = time.perf_counter()
    excerpts = None
    if a.excerpts:
        with gzip.open(a.excerpts, "rt") as f:
            excerpts = json.load(f)
    library = native(a.run, files, model, cache, a.layers, excerpts)
    if a.join == "centroid":
        library.centroids()
    library.own = a.given in ("excerpt", "own")
    if a.given != "excerpt":
        library.leads = None
    print(
        f"native: {len(library.texts):,} passages, {len(library.parents):,} vectors, {time.perf_counter() - start:.1f} s"
    )
    summary = []
    per_query = {}
    for name, (asked, query) in sets.items():
        gold, ranks, units, hits = search(library, asked, query, fmt)
        results = judge(library, asked, gold, ranks, units, fmt, hits)
        per_query[name] = results
        summary.extend(flatten(name, "native", tally(results, asked, fmt)))
    rival_rows = rivals(a, files, fmt, sets, model, split, label, sources)
    summary.extend(rival_rows)
    if sources:
        for row in summary:
            engine = row["reader"].partition(":")[0]
            row["source"] = "ingest" if engine == "native" else "run.py text"
            row["texts_sha256"] = sources["texts_sha256"].get(engine, "")
    with gzip.open(out / "per-query.jsonl.gz", "wt") as f:
        for name, results in per_query.items():
            for r in results:
                print(json.dumps({"set": name, **r}, separators=(",", ":")), file=f)
    with (out / "summary.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, list(summary[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(summary)
    spent = cost(a.run, fmt, library)
    report(summary, spent, a.baseline, out, split, a.given)
    if sources:
        search_identity(a, out, split, files, corpus, sets, sources, encoder)
    elif (out / "identity.json").is_file():
        # A recorded replay in the same output folder must not inherit a text run's provenance.
        record = out / "identity.json"
        if json.loads(record.read_text()).get("scorer") == "rag.py":
            record.unlink()
    print(f"\nmemory: {memory()}")


def memory():
    """Peak resident memory of this process and the peak that MLX held, if it ran."""
    import resource

    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    peak = peak if sys.platform == "darwin" else peak * 1024
    text = f"peak resident {peak / 2**30:.1f} GiB"
    if "mlx.core" in sys.modules:
        text += f", MLX peak {sys.modules['mlx.core'].get_peak_memory() / 2**30:.1f} GiB"
    return text


def _model(path):
    from model2vec import StaticModel

    return StaticModel.from_pretrained(path, normalize=True, force_download=False)


def flatten(name, reader, table):
    for (scope, fmt), c in sorted(table.items()):
        yield {
            "set": name,
            "reader": reader,
            "scope": scope,
            "format": fmt,
            **{
                k: int(c[k])
                for k in (
                    "questions",
                    "available",
                    "available_budget",
                    "doc5",
                    "hit1",
                    "hit3",
                    "hit5",
                    "budget",
                    "given1",
                    "given3",
                    "given5",
                )
            },
        }


def text_runs(given):
    """Use the panel's engine names and ordered shards, without falling back to recorded windows."""
    from answers import panel

    runs = panel.rival_texts(given)
    missing = [e for e in panel.RECORDED if e not in runs]
    if missing:
        raise SystemExit("--rival-text needs every reader, missing " + ", ".join(missing))
    return runs


def reader_texts(engine, folders, files):
    """Hash the effective texts of this split, including file ownership. Read only one engine at a time."""
    from answers import panel

    texts = panel.fresh_texts([Path(p) for p in folders], engine, set(files))
    digest = hashlib.sha256()
    for name, text in sorted(texts.items()):
        digest.update(name.encode() + b"\0" + hashlib.sha256(text.encode()).digest())
    return texts, digest.hexdigest()


def text_sources(runs, files):
    """Name the inputs even on a warm result cache, without keeping five libraries in memory."""
    import identity

    for engine, folders in runs.items():
        needed = {f for f in files if engine not in identity.PDF_ONLY or f.endswith(".pdf")}
        for folder in folders:
            status = folder / "text" / f"{engine}.csv"
            if not status.is_file():
                # run.py writes no CSV when a retry has no files to read.
                record = folder / "text/run.json"
                done = json.loads(record.read_text()) if record.is_file() else {}
                if done.get("files") == 0 and engine in done.get("engines", ()):
                    continue
                raise SystemExit(f"--rival-text: no text/{engine}.csv in {folder}")
            needed.difference_update(r["file"] for r in rows(status))
        if needed:
            raise SystemExit(f"--rival-text: {engine} has no status for {len(needed)} files of the split")
    hashes = {e: reader_texts(e, runs[e], files)[1] for e in runs}
    digest = hashlib.sha256(json.dumps(hashes, sort_keys=True).encode()).hexdigest()
    paths = {e: list(map(str, folders)) for e, folders in runs.items()}
    print(f"run.py text SHA-256 {digest}", flush=True)
    for engine, folders in paths.items():
        print(f"{engine} {hashes[engine]}: {', '.join(folders)}", flush=True)
    return {"rival_text": paths, "texts_sha256": hashes, "digest": digest}


def search_identity(a, out, split, files, corpus, sets, sources, encoder):
    """Bind the result to the input passages, effective reader texts and questions."""
    import identity

    build = identity.build(a.run / "ingest")
    wheel = a.run / "wheel.json"
    if wheel.is_file():
        build["native"] = json.loads(wheel.read_text())["native_sha256"]
        # extract.sh records the wheel beside the ingest and the commit in read.py's run.
        read = a.run.parent / "read"
        if (read / "run.json").is_file():
            paired = identity.build(read)
            if paired["native"] != build["native"]:
                raise SystemExit("The ingest wheel and read.py name different native modules")
            build = paired
    identity.write(
        out,
        "rag.py",
        split,
        files,
        corpus=identity.sha256(corpus / "manifest.jsonl"),
        texts=sources["digest"],
        doctwill=build,
        references={
            "rag.py": Path(__file__),
            "panel.py": BASE / "answers/panel.py",
            "prepare.py": BASE / "chunking/rag/prepare.py",
            "projection.py": BASE / "chunking/rag/projection.py",
            "search questions": hashlib.sha256(
                json.dumps({k: q for k, (q, _) in sets.items()}).encode()
            ).hexdigest(),
        },
        rows="summary.csv",
        checks={**sources, "encoder": str(encoder), "layers": a.layers, "given": a.given, "join": a.join},
    )


def rivals(a, files, fmt, sets, model, split, label, sources=None):
    """Cache the readers' windows per question set, keeping the recorded keys unchanged."""
    folder = a.rivals or a.run / "rag"
    found, todo = [], {}
    for name, (asked, query) in sets.items():
        inputs = [split, files, [q["id"] for q in asked], label, SCOPES, "equal hits"]
        if sources:
            inputs.extend(["run.py text", sources["digest"], asked])
        key = hashlib.sha256(json.dumps(inputs).encode()).hexdigest()[:16]
        path = folder / f"rivals-{name}-{key}.csv"
        if path.exists():
            found.extend({k: int(v) if v.isdigit() else v for k, v in r.items()} for r in rows(path))
        else:
            todo[name] = (asked, query, path)
    if not todo:
        return found
    fresh = defaultdict(list)
    folder.mkdir(parents=True, exist_ok=True)
    with ExitStack() as stack:
        ledgers = {
            n: stack.enter_context(gzip.open(p.with_suffix(".jsonl.gz"), "wt")) for n, (*_, p) in todo.items()
        }
        search_windows(a, files, fmt, model, todo, fresh, ledgers, sources, label)
    for name, (_, _, path) in todo.items():
        with path.open("w", newline="") as f:
            writer = csv.DictWriter(f, list(fresh[name][0]), lineterminator="\n")
            writer.writeheader()
            writer.writerows(fresh[name])
        found.extend(fresh[name])
    return found


def run_windows(engine, files, model, cache, sources):
    """Cut the same windows as the panel. Only the encoder sees the projected copy."""
    import prepare
    from answers import panel
    from projection import project

    texts, digest = reader_texts(engine, sources["rival_text"][engine], files)
    if digest != sources["texts_sha256"][engine]:
        raise SystemExit(f"{engine} texts changed during scoring")
    pairs = panel.text_windows(prepare, texts, engine != "tika")
    del texts
    api = SimpleNamespace(Library=Library, embed=embed)
    plain = panel.window_library(api, f"{engine}:plain", files, pairs, model, cache)
    del pairs
    yield plain
    vectors = embed(model, [project(text) for text in plain.texts], cache)
    yield Library(f"{engine}:cleaned", files, plain.texts, plain.owners, plain.parents, vectors, False)


def search_windows(a, files, fmt, model, todo, fresh, ledgers, sources=None, label=None):
    """Search every reader's windows, plain and cleaned, with each question set that has no cached result."""
    for engine in sources["rival_text"] if sources else RIVALS:
        start = time.perf_counter()
        if sources:
            libraries = run_windows(engine, files, model, a.cache / label if a.cache else None, sources)
        else:
            variants = ("plain",) if a.encoder else ("plain", "cleaned")
            libraries = (windows(engine, variant, files) for variant in variants)
        for library in libraries:
            if a.encoder and not sources:
                library.vectors = embed(model, library.texts, None)
            for name, (asked, query, _) in todo.items():
                gold, ranks, units, hits = search(library, asked, query, fmt)
                results = judge(library, asked, gold, ranks, units, fmt, hits)
                fresh[name].extend(flatten(name, library.name, tally(results, asked, fmt)))
                for r in results:
                    print(
                        json.dumps({"reader": library.name, **r}, separators=(",", ":")), file=ledgers[name]
                    )
            longer = sum(len(t) > BUDGET[1] for t in library.texts)
            print(
                f"{library.name}: {len(library.texts):,} windows, {longer:,} longer than {BUDGET[1]:,} characters, "
                f"{time.perf_counter() - start:.1f} s",
                flush=True,
            )
            start = time.perf_counter()


def show(best, metric):
    p = best.get(("plain", metric), (0, "-"))
    c = best.get(("cleaned", metric), (0, "-"))
    return f"{p[0]} {p[1][:6]}/{c[0]} {c[1][:6]}"


def order(key):
    """Sets, scopes in their order, then all formats, the five that the comparison is about, and the rest."""
    fmt = key[2]
    return key[0], SCOPES.index(key[1]), fmt != "all", FIRST.index(fmt) if fmt in FIRST else len(FIRST), fmt


def report(summary, spent, baseline, out, split, given="excerpt"):
    """Native flow against the best reader per scope and format: hits by the equal rule, then the earlier rule."""
    mine = {(r["set"], r["scope"], r["format"]): r for r in summary if r["reader"] == "native"}
    best = defaultdict(dict)
    for r in summary:
        if r["reader"] == "native":
            continue
        engine, variant = r["reader"].split(":")
        if engine == "doctwill8":
            continue
        for metric in ("given1", "given3", "given5", "hit5", "budget"):
            slot = best[r["set"], r["scope"], r["format"]]
            k = (variant, metric)
            if int(r.get(metric, -1)) > slot.get(k, (-1, ""))[0]:
                slot[k] = (int(r[metric]), engine)
    old = {}
    if baseline:
        old = {(r["set"], r["scope"], r["format"]): r for r in rows(baseline) if r["reader"] == "native"}

    def top_of(b, metric):
        return max((v[0] for (_, m), v in b.items() if m == metric), default=0)

    rule, given = {
        "excerpt": (
            "Excerpt",
            (
                f"a hit is one embedded text and gives its excerpt, the names that it repeats and then its own text, "
                f"at most {BUDGET[1]:,} characters, judged alone as a reader's window is"
            ),
        ),
        "own": (
            "Own text",
            (
                f"a hit is one embedded text and gives its own text only, without the names that it repeats, at "
                f"most {BUDGET[1]:,} characters, judged alone as a reader's window is"
            ),
        ),
        "near": (
            "Near",
            (
                f"a hit is one embedded text and gives at most {BUDGET[1]:,} characters of its passage around it; "
                f"a later hit in a passage gives only text that no earlier hit gave"
            ),
        ),
    }[given]
    print(
        f"\nsplit {split}. {rule} for a hit: {given}. @k: the answer stands in "
        f"what the first k hits of the right file give. best: the best reader per number, plain or cleaned "
        f"windows. no-xlsx: the whole split without {' and '.join(sorted(w.upper() for w in WORKBOOKS))} files "
        f"and their questions."
    )
    print(
        f"{'set':8}{'scope':9}{'format':7}{'asked':>7}{'avail':>7}{'@1':>7}{'@3':>7}{'@5':>7}"
        f"{'best @1':>9}{'best @3':>9}{'best @5':>9}  {'reader @3':10}"
    )
    for key in sorted(mine, key=order):
        r, b = mine[key], best.get(key, {})
        tops = [top_of(b, m) for m in ("given1", "given3", "given5")]
        mark = (
            " behind"
            if b and any(int(r[m]) < t for m, t in zip(("given1", "given3", "given5"), tops))
            else ""
        )
        by = max(((v[0], v[1]) for (_, m), v in b.items() if m == "given3"), default=(0, "-"))[1]
        delta = ""
        if key in old and "given3" in old[key]:
            o = old[key]
            delta = "  (" + ", ".join(
                f"{int(r[m]) - int(o[m]):+} {m[-1]}" for m in ("given1", "given3", "given5")
            )
            delta += ")"
        print(
            f"{key[0]:8}{key[1]:9}{key[2]:7}{r['questions']:7,}{r['available']:7,}{int(r['given1']):7,}"
            f"{int(r['given3']):7,}{int(r['given5']):7,}{tops[0]:9,}{tops[1]:9,}{tops[2]:9,}  {by[:10]:10}{mark}{delta}"
        )
    cut = {"excerpt": "the excerpt of", "own": "the own text of"}.get(given, "around")
    print(
        f"\nEarlier rule, by passage: hit@k: one of the first k passages holds an answer from the right file anywhere "
        f"in its text; two units of one passage are one place. budget: the first {BUDGET[0]} places cut at "
        f"{BUDGET[1]:,} characters, {cut} the unit that found "
        f"the passage."
    )
    print(
        f"{'set':8}{'scope':9}{'format':7}{'asked':>7}{'avail':>7}{'@1':>7}{'@3':>7}{'@5':>7}{'budget':>8}"
        f"{'best@5 plain/clean':>26}{'best budget plain/clean':>30}"
    )
    for key in sorted(mine, key=order):
        r = mine[key]
        b = best.get(key, {})
        mark = ""
        if b and (r["budget"] < top_of(b, "budget") or r["hit5"] < top_of(b, "hit5")):
            mark = " behind"
        delta = ""
        if key in old:
            o = old[key]
            delta = (
                f"  ({int(r['hit5']) - int(o['hit5']):+} @5, {int(r['budget']) - int(o['budget']):+} budget)"
            )
        print(
            f"{key[0]:8}{key[1]:9}{key[2]:7}{r['questions']:7,}{r['available']:7,}{r['hit1']:7,}{r['hit3']:7,}"
            f"{r['hit5']:7,}{r['budget']:8,}{show(b, 'hit5'):>26}{show(b, 'budget'):>30}{mark}{delta}"
        )
    print(
        f"\n{'format':8}{'files':>7}{'vectors':>10}{'per file':>10}{'index MB':>10}{'text MB':>10}{'vector MB':>11}{'ingest s':>10}"
    )
    lines = []
    for name, c in sorted(spent.items(), key=lambda kv: (kv[0] != "all", kv[0])):
        line = {
            "format": name,
            "files": c["files"],
            "vectors": c["vectors"],
            "index_chars": c["index_chars"],
            "text_chars": c["text_chars"],
            "vector_bytes": c["vectors"] * 256 * 4,
            "ingest_s": round(c["ms"] / 1000, 2),
        }
        lines.append(line)
        print(
            f"{name:8}{c['files']:7,}{c['vectors']:10,}{c['vectors'] / max(1, c['files']):10.1f}"
            f"{c['index_chars'] / 1e6:10.2f}{c['text_chars'] / 1e6:10.2f}{line['vector_bytes'] / 1e6:11.1f}{c['ms'] / 1000:10.1f}"
        )
    with (out / "cost.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, list(lines[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(lines)


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    steps = cli.add_subparsers(dest="step", required=True)
    first = steps.add_parser("ingest", help="read the split with doctwill.ingest()")
    first.add_argument("run", type=Path)
    first.add_argument("--split", choices=("dev", "held"), default="dev")
    first.add_argument("--formats", default="")
    first.add_argument("--files", default="", help="Comma-separated name prefixes, for a quick look only")
    first.add_argument("--jobs", type=int, default=4)
    first.add_argument(
        "--layers", action="store_true", help="also store every embedding layer of each packet"
    )
    first.add_argument("--chunk-size", type=int, help="ingest(chunk_size=...) instead of the default")
    second = steps.add_parser("score", help="embed, search and count hits")
    second.add_argument("run", type=Path)
    second.add_argument(
        "--natural", nargs="*", default=[], help="natural question files (qa/<lane>/dev.jsonl)"
    )
    second.add_argument("--no-bank", action="store_true", help="skip the fixed question bank")
    second.add_argument(
        "--layers",
        type=layer_kinds,
        default="records",
        help="records (default), units (packet.units), all, or layer kinds joined by +, e.g. content+detail, "
        "alone or after units+, e.g. units+scope",
    )
    second.add_argument(
        "--join",
        choices=("max", "centroid"),
        default="max",
        help="rank a passage by its best vector, or embed the mean of its vectors as one",
    )
    second.add_argument(
        "--given",
        choices=("excerpt", "own", "near"),
        default="excerpt",
        help="what a unit's hit gives, at most 1,600 characters: its excerpt, names and stretch (excerpt), its "
        "stretch alone (own), or the passage around it, joined with the passage's other hits (near)",
    )
    second.add_argument(
        "--excerpts",
        type=Path,
        help="gzipped JSON {file: per packet, per unit [start, end, names]}: other excerpts for the stored units",
    )
    second.add_argument(
        "--baseline", type=Path, help="an earlier scored RUN, or one of its result folders, to compare with"
    )
    second.add_argument("--cache", type=Path, help="folder of encoded index texts shared between runs")
    second.add_argument("--rivals", type=Path, help="folder that keeps the readers' results between runs")
    second.add_argument(
        "--rival-text",
        nargs="+",
        action="extend",
        default=[],
        metavar="ENGINE=FOLDER",
        help="run.py text folders for all five panel readers, in shard order, instead of recorded windows",
    )
    second.add_argument(
        "--encoder", type=Path, help="another local model2vec encoder; re-encodes every reader"
    )
    a = cli.parse_args()
    ingest(a) if a.step == "ingest" else score(a)


if __name__ == "__main__":
    main()
