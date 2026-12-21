"""Build the answer panel: natural questions, each engine's best passages, and blind requests in mixed order.

  python -I benchmarks/answers/panel.py OUT --natural QUESTIONS/*/dev.jsonl \
      --text RUN/text --ingest RUN_INGEST [--split dev] [--rag benchmarks/loop/rag.py]

For every question and every arm, the passages come from one engine's text and one search:

- `tika`, `xberg`, `docling`, `markitdown`, `pymupdf4llm`: the recorded text, cut into the 256-word windows of the
  retrieval study and found with the study's vectors; with `--rival-text ARM=FOLDER`, the text of a run.py text run
  instead (the readers' new texts, as the final page takes them), cut and encoded the same way.
- `doctwill`: the text of the build under test (read.py's `text/`), cut and encoded the same way.
- `doctwill-ingest`: what a user of `ingest()` gets, as `rag.py --layers units --given excerpt` measures it: the
  search units of the build's packets are encoded, and each of the first three units that a search finds gives its
  excerpt (the names that its index text repeats, then its own stretch of the packet), at most 1,600 characters.
  Before 17 December 2026 the arm encoded one index text per packet and gave the first 1,600 characters of the whole
  packet, wherever in it the answer stood (build.json: `ingest_given`).

A second folder of files that are not in the frozen corpus (dist/fresh) is added with --fresh FOLDER, --fresh-text
(run.py text over it: every reader's text, read with the settings of the timing run) and --fresh-ingest (ingest.py
over it). Its files are cut and encoded as the study cut the recorded text, and searched together with the corpus.

Two scopes: `global` searches every file of the split, `known` only the question's file. The model gets the first three
passages, each cut at 1,600 characters, with the unchanged system prompt of blind.py. A request carries the question
and the passages, nothing else: no file name, engine or answer. Requests of all arms are shuffled together. An arm
that has no passage for a question sends nothing; the grader counts that question as refused.

OUT receives tasks.jsonl (what is sent), control.jsonl (what each request was, kept here), questions.jsonl,
build.json and identity.json (benchmarks/identity.py: the texts, the build of DocTwill, the questions and the files
of the panel, for the page, which takes grade.py's graded.csv in OUT with it). Run the panel with `benchmarks/chunking/rag/generate.py OUT/tasks.jsonl OUT/receipts.jsonl`, then grade.py.

--without-document asks every question once with no document (arm and scope `none`, INSTRUCTION_ALONE): what the
model gets right there is known without a file, and the page reports that share and the main table also without
those questions. It needs no text, ingest or rag.py. The unseen set (qa/unseen) gets a panel of its own, never pooled
with other questions; its held.questions.jsonl is read with the answers beside it.
"""

from __future__ import annotations

import argparse
import functools
import hashlib
import importlib.util
import json
import random
import secrets
import subprocess
import sys
import time
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parent
RECORDED = ("tika", "xberg", "docling", "markitdown", "pymupdf4llm")
ARMS = ("doctwill", "doctwill-ingest", *RECORDED)
SCOPES = {"global": "global", "known": "oracle"}  # our name: rag.py's name
DEV = frozenset("0123")
INSTRUCTION = "只根據所附片段回答，回傳最短答案與片段編號，證據不足就回答無法判定"
# --without-document: no passage is attached, so the model answers from what it knows, in the same short form
INSTRUCTION_ALONE = "不附任何文件，只憑你已知的回答；回傳最短答案，不知道就回答無法判定"
BUDGET = (3, 1600)
IMAGE = {"jpeg", "png", "tiff", "bmp", "gif", "webp", "heic", "avif"}


def jsonl(path):
    """Records of a JSON-lines file. Only a newline ends a record: str.splitlines() would also cut at U+2028 and the
    other separators that JSON leaves raw inside strings."""
    return [json.loads(s) for s in Path(path).read_text(encoding="utf-8").split("\n") if s.strip()]


def by_path(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def fresh_texts(runs, engine, files):
    """file -> text of one reader for the files it read (status ok) in run.py text runs, in their order: a later
    run's answer for a file stands in the place of an earlier one (a second reading alone, --again), as rivals.py
    export takes them."""
    import csv

    answers = {}
    for run in [runs] if isinstance(runs, Path) else runs:
        status = run / "text" / f"{engine}.csv"
        if not status.exists():
            continue
        with status.open(newline="") as f:
            answers.update({r["file"]: (run, r["status"]) for r in csv.DictReader(f) if r["file"] in files})
    return {
        name: (run / "text" / engine / (name + ".txt")).read_text(encoding="utf-8")
        for name, (run, status) in sorted(answers.items())
        if status == "ok"
    }


def text_windows(prepare, texts, markup):
    """(file, window) pairs, cut as the retrieval study cut each reader's recorded text: Markdown readers with their
    markup removed, Tika as plain text; image files give none."""
    out = []
    for name in sorted(texts):
        if name.rsplit(".", 1)[-1] in IMAGE:
            continue
        out += [(name, w) for w in prepare.chunks(texts[name], markup) if w]
    return out


@functools.cache
def projector():
    """Index-only punctuation projection of benchmarks/chunking/rag/projection.py."""
    return by_path("rag_projection", BASE / "chunking/rag/projection.py").project


def window_library(rag, name, files, pairs, model, cache, project=None):
    owner = {f: i for i, f in enumerate(files)}
    texts = [w for _, w in pairs]
    encoded = [project(w) for w in texts] if project is not None else texts
    vectors = rag.embed(model, encoded, cache)
    return rag.Library(name, files, texts, [owner[f] for f, _ in pairs], range(len(texts)), vectors, False)


def load_rag(path):
    spec = importlib.util.spec_from_file_location("rag", path)
    module = importlib.util.module_from_spec(spec)
    sys.modules["rag"] = module
    spec.loader.exec_module(module)
    return module


def second_files(lane):
    """Question id -> the other files of the lane that give the same answer: `same_answer_in` of verify/clear.jsonl,
    where the lane's second reader names them (a hit from them is from a right file). Only that field is read."""
    path = lane / "verify/clear.jsonl"
    if not path.exists():
        return {}
    named = {}
    for r in jsonl(path):
        files = r.get("same_answer_in")
        if files:
            named[r["id"]] = [files] if isinstance(files, str) else list(files)
    return named


def natural(paths, split_files, final=False):
    """Every question of the natural set whose file is in the split, answerable or not. Held-out questions are read
    only for the final run; their answers may lie in a `held.answers.jsonl` beside them, as rag.py reads them."""
    found = []
    for path in paths:
        path = Path(path)
        if not final and (path.name.startswith("held") or "verify" in path.parts):
            raise SystemExit(f"{path} is held out: only dev.jsonl may be used before the final run")
        lines = jsonl(path)
        if lines and "answer" not in lines[0] and "answerable" not in lines[0]:
            answers = path.with_name("held.answers.jsonl")
            if not answers.exists():
                raise SystemExit(f"{path} has no answers")
            keyed = {r["id"]: r for r in jsonl(answers)}
            lines = [{**keyed[r["id"]], **r} for r in lines]
        others = second_files(path.parent)
        for q in lines:
            if q["file"] in split_files:
                more = {"same_answer_in": others[q["id"]]} if q["id"] in others else {}
                found.append({**q, **more, "lane": path.parent.name})
    ids = [q["id"] for q in found]
    if len(ids) != len(set(ids)):
        raise SystemExit("Duplicate question ids")
    return found


def doctwill_windows(rag, prepare, text_dirs, files, model, cache, project=None):
    """The build's text, cut into the study's 256-word windows and encoded with the study's encoder."""
    texts, owners = [], []
    for i, name in enumerate(files):
        if name.rsplit(".", 1)[-1] in IMAGE:
            continue  # the study indexed no image text, for any reader
        stored = next((d / (name + ".z") for d in text_dirs if (d / (name + ".z")).exists()), None)
        if stored is None:
            continue  # empty or failed: read.py stores text only for files that gave some
        for window in prepare.chunks(zlib.decompress(stored.read_bytes()).decode(), True):
            if window:
                texts.append(window)
                owners.append(i)
    encoded = [project(w) for w in texts] if project is not None else texts
    vectors = rag.embed(model, encoded, cache)
    return rag.Library("doctwill:windows", files, texts, owners, range(len(texts)), vectors, False)


def merged(rag, libraries):
    """One library from the libraries of several ingest runs (the development and the held-out files, or shards), with
    the spans, leads and widened stretches (ranges) of their units where they have them."""
    import numpy as np

    if len(libraries) == 1:
        return libraries[0]
    widened = [getattr(lib, "ranges", None) is not None for lib in libraries]
    if any(widened) and not all(widened):
        raise SystemExit(
            "Some ingest runs carry their units' widened stretches (ranges) and others do not: read them with one rag.py"
        )
    texts, owners, parents, vectors, sizes, spans, leads, ranges = [], [], [], [], [], [], [], []
    for lib in libraries:
        parents.append(np.asarray(lib.parents, np.int64) + len(texts))
        texts += lib.texts
        owners.append(lib.owners)
        vectors.append(lib.vectors)
        sizes.append(np.asarray(lib.sizes if lib.sizes is not None else [], np.float64))
        spans += list(getattr(lib, "spans", None) or [])
        leads += list(getattr(lib, "leads", None) or [])
        ranges += list(
            getattr(lib, "ranges", None) or []
        )  # offsets in the unit's own passage: they stay as they are
    first = libraries[0]
    extra = {"spans": spans, "leads": leads or None} if getattr(first, "spans", None) is not None else {}
    library = rag.Library(
        first.name,
        first.files,
        texts,
        np.concatenate(owners),
        np.concatenate(parents),
        np.concatenate(vectors),
        first.markup,
        np.concatenate(sizes),
        **extra,
    )
    if all(widened) and extra:
        library.ranges = ranges
    return library


def given_stretch(library, v):
    """[start, end) of the packet that the unit v gives, taken as rag.py's body() takes it for --given excerpt: since
    rag's cf9fa45 the unit's span widened with the lines around it (ranges), where the units carry it and names, else
    its own span. test_answers ties the two: a panel request gives what body() gives, and what ingest() gives a user."""
    if getattr(library, "ranges", None) is not None and library.leads:
        return library.ranges[v]
    return library.spans[v]


def excerpt(library, v):
    """What a user hands the model for the unit v that a search found (rag.py --given excerpt, ingest()'s
    unit['excerpt']): the names that its index text repeats, then its stretch of the packet, at most BUDGET[1]
    characters. Each hit gives its own excerpt, as rag.py judges each hit alone for --given excerpt: nothing joins."""
    a, b = given_stretch(library, v)
    lead = library.leads[v] if library.leads else ""
    return (lead + library.texts[int(library.parents[v])][a:b])[: BUDGET[1]]


def rival_texts(given):
    """{arm: [run.py text folders]} from ARM=FOLDER pairs: a reader's texts may lie in several runs (shards)."""
    found = {}
    for pair in given:
        arm, _, folder = pair.partition("=")
        if arm not in RECORDED or not folder:
            raise SystemExit(f"--rival-text takes ARM=FOLDER with ARM one of {', '.join(RECORDED)}: {pair}")
        found.setdefault(arm, []).append(Path(folder))
    return found


def message_key(messages):
    """The exact text a request sends; two requests with the same key get the same answer at temperature 0."""
    body = json.dumps(messages, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(body.encode()).hexdigest()


def earlier_answers(folders):
    """Receipts of earlier panels, keyed by the exact messages of their requests. A request answered twice with
    different texts is left out, so only a repeatable answer is reused."""
    found, clash = {}, set()
    for folder in folders:
        receipts = (
            {r["id"]: r for r in jsonl(folder / "receipts.jsonl")}
            if (folder / "receipts.jsonl").exists()
            else {}
        )
        for task in jsonl(folder / "tasks.jsonl"):
            receipt = receipts.get(task["id"])
            if receipt is None or receipt.get("finish") != "stop":
                continue
            key = message_key(task["messages"])
            if key in found and found[key]["text"] != receipt["text"]:
                clash.add(key)
            found.setdefault(key, receipt)
    return {k: v for k, v in found.items() if k not in clash}


def reuse_only(a):
    """--reuse-only: every request of OUT that has no receipt yet gets the receipt of an identical earlier request,
    marked as reused; build.json counts what is left to send. Safe to repeat."""
    tasks = jsonl(a.out / "tasks.jsonl")
    path = a.out / "receipts.jsonl"
    have = {r["id"] for r in jsonl(path)} if path.exists() else set()
    known = earlier_answers(a.reuse)
    reused = 0
    with path.open("a") as receipts:
        for task in tasks:
            old = None if task["id"] in have else known.get(message_key(task["messages"]))
            if old is not None:
                print(
                    json.dumps({**old, "id": task["id"], "reused": True}, ensure_ascii=False), file=receipts
                )
                reused += 1
    answered = {r["id"]: r for r in jsonl(path)}
    build = json.loads((a.out / "build.json").read_text())
    build["reuse"] = list(dict.fromkeys([*(build.get("reuse") or []), *(str(f) for f in a.reuse)]))
    build["reused_receipts"] = sum(bool(r.get("reused")) for r in answered.values())
    build["requests_to_send"] = sum(t["id"] not in answered for t in tasks)
    (a.out / "build.json").write_text(json.dumps(build, indent=1) + "\n")
    print(f"{reused} receipts reused now; {build['requests_to_send']} requests to send")


def alone_requests(asked, salt):
    """One request per question, with nothing but the question (INSTRUCTION_ALONE): arm and scope `none`."""
    requests = []
    for q in asked:
        rid = hashlib.sha256(f"{salt}\0none\0none\0{q['id']}".encode()).hexdigest()
        control = {
            "id": rid,
            "arm": "none",
            "scope": "none",
            "question_id": q["id"],
            "file": q["file"],
            "format": q.get("format") or q["file"].rsplit(".", 1)[-1].lower(),
            "lane": q["lane"],
            "source": "none",
            "type": q.get("type", ""),
            "answerable": q.get("answerable", True),
            "documents": [],
            "passages": [],
            "sent": True,
        }
        message = json.dumps({"問題": q["question"]}, ensure_ascii=False, separators=(",", ":"))
        task = {
            "id": rid,
            "messages": [
                {"role": "system", "content": INSTRUCTION_ALONE},
                {"role": "user", "content": message},
            ],
        }
        requests.append((task, control))
    return requests


def alone_panel(a):
    """--without-document: every question of --natural once, with no document. The unseen set is never pooled with
    other questions; a held-out question of the corpus is read only for the final run."""
    started = time.perf_counter()
    unseen = ["unseen" in Path(x).resolve().parts for x in a.natural]
    if any(unseen) and not all(unseen):
        raise SystemExit("The unseen set has a panel of its own: never pool its questions with others")
    files = {q["file"] for x in a.natural for q in jsonl(x)}
    asked = natural(a.natural, files, final=all(unseen) or a.split == "all")
    if not asked:
        raise SystemExit("No question")
    a.out.mkdir(parents=True, exist_ok=True)
    details = {"arms": ["none"], "instruction": INSTRUCTION_ALONE, "unseen": all(unseen)}
    write_panel(a, asked, alone_requests(asked, secrets.token_hex(16)), started, details)


def git(*args):
    done = subprocess.run(["git", "-C", str(HERE), *args], capture_output=True, text=True, check=False)
    return done.stdout.strip()


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--natural", nargs="+", type=Path, help="the question files (all but --reuse-only)")
    p.add_argument("--text", type=Path, nargs="+", help="text/ of read.py runs of the build")
    p.add_argument("--ingest", type=Path, nargs="+", help="rag.py ingest runs of the same build")
    p.add_argument("--split", choices=("dev", "all"), default="dev")
    p.add_argument("--fresh", type=Path, help="a second source folder: files/ and sources.jsonl")
    p.add_argument(
        "--fresh-text",
        type=Path,
        nargs="*",
        default=[],
        help="run.py text runs over --fresh, in order: a later run's answer for a file stands (Docling's own runs)",
    )
    p.add_argument("--fresh-ingest", type=Path, nargs="*", default=[], help="ingest.py over --fresh")
    p.add_argument(
        "--rag",
        type=Path,
        help="the rag.py of the build, which no branch of this track holds: "
        "git show COMMIT:benchmarks/loop/rag.py > FILE (build.json keeps its path and SHA-256)",
    )
    p.add_argument("--cache", type=Path, help="Encoded windows shared between builds")
    p.add_argument(
        "--rival-text",
        nargs="*",
        default=[],
        help="ARM=FOLDER: a run.py text run of a recorded reader, to take instead of its recorded windows (repeatable "
        "per arm for shards)",
    )
    p.add_argument("--arms", nargs="+", choices=ARMS, default=list(ARMS))
    p.add_argument(
        "--index",
        choices=("cleaned", "plain"),
        default="cleaned",
        help="Index text for windowed readers (DocTwill load() and all rivals): cleaned removes table punctuation "
        "via projection.py (default); plain encodes raw windows. Passage texts handed to the model stay unchanged.",
    )
    p.add_argument("--seed", type=int, default=20261216)
    p.add_argument(
        "--reuse",
        type=Path,
        nargs="*",
        default=[],
        help="earlier panel folders: a request whose messages are identical gets their receipt instead of a new call",
    )
    p.add_argument(
        "--reuse-only",
        action="store_true",
        help="build nothing: give the requests of the panel OUT the receipts of identical requests of --reuse, where "
        "the receipts are kept (the model's answers stay on one machine; a panel built on another gets them so)",
    )
    p.add_argument(
        "--without-document",
        action="store_true",
        help="ask every question once with no document: what the model knows without a file",
    )
    a = p.parse_args()
    if a.reuse_only:
        if not a.reuse:
            p.error("--reuse-only needs --reuse")
        return reuse_only(a)
    if not a.natural:
        p.error("--natural is needed")
    if bool(a.fresh) != bool(a.fresh_text) or bool(a.fresh) != bool(a.fresh_ingest):
        p.error("--fresh, --fresh-text and --fresh-ingest go together")
    if (a.out / "receipts.jsonl").exists() and a.out.resolve() not in {f.resolve() for f in a.reuse}:
        raise SystemExit(
            f"{a.out} holds receipts of an earlier build: pass it to --reuse, or build in a new folder"
        )
    if a.without_document:
        return alone_panel(a)
    if not (a.rag and a.text and a.ingest):
        p.error("--rag, --text and --ingest are needed, unless --without-document")
    rag = load_rag(a.rag)
    import prepare  # on sys.path through rag.py

    root = rag.root()
    corpus = root / "benchmark-0.2.0.dev7/corpus"
    manifest = jsonl(corpus / "manifest.jsonl")
    cases = [c for c in manifest if a.split == "all" or c["file"][0] in DEV]
    files = sorted(c["file"] for c in cases)
    fmt = {c["file"]: c["format"] for c in cases}
    fresh = []
    if a.fresh:
        rows = by_path("speed_run", BASE / "speed/run.py").source_rows(a.fresh)
        fresh = sorted(r["file"] for r in rows if a.split == "all" or r["sha256"][0] in DEV)
        if set(fresh) & set(files):
            raise SystemExit("A file of --fresh is in the frozen corpus")
        fmt.update({r["file"]: r["format"] for r in rows if r["file"] in set(fresh)})
        files = sorted(files + fresh)
    asked = natural(a.natural, set(files), final=a.split == "all")
    if not asked:
        raise SystemExit("No question in the split")
    read = {r["file"] for run in [*a.ingest, *a.fresh_ingest] for r in rag.rows(run / "ingest/documents.csv")}
    if read != set(files):
        raise SystemExit(f"The ingest runs read {len(read)} files, the split has {len(files)}")
    model = prepare.load_model(root / "rag-0.2.0.dev8/static")
    query = prepare.encode(model, [q["question"] for q in asked])
    a.out.mkdir(parents=True, exist_ok=True)
    started = time.perf_counter()
    libraries = {}
    rivals = rival_texts(a.rival_text)
    project = projector() if a.index == "cleaned" else None
    for arm in a.arms:
        if arm == "doctwill":
            libraries[arm] = doctwill_windows(rag, prepare, a.text, files, model, a.cache, project=project)
        elif arm == "doctwill-ingest":
            libraries[arm] = merged(
                rag,
                [rag.native(run, files, model, a.cache, "units") for run in [*a.ingest, *a.fresh_ingest]],
            )
        elif arm in rivals:  # the reader's new texts, read with the settings of the final page
            texts = {}
            for folder in rivals[arm]:
                texts.update(fresh_texts(folder, arm, set(files)))
            pairs = text_windows(prepare, texts, arm != "tika")
            libraries[arm] = window_library(rag, arm, files, pairs, model, a.cache, project=project)
        else:
            libraries[arm] = rag.windows(arm, a.index, files)
        if fresh and arm != "doctwill-ingest":
            # DocTwill's windows come from its Markdown, like those of the other Markdown readers
            pairs = text_windows(prepare, fresh_texts(a.fresh_text, arm, set(fresh)), arm != "tika")
            libraries[arm] = merged(
                rag,
                [
                    libraries[arm],
                    window_library(rag, f"{arm}:fresh", files, pairs, model, a.cache, project=project),
                ],
            )
        print(f"{arm}: {len(libraries[arm].texts):,} passages", flush=True)
    salt = secrets.token_hex(16)
    fresh_set = set(fresh)
    requests = []
    for arm, library in libraries.items():
        found = rag.search(
            library, asked, query, fmt
        )  # (gold, ranks) or, since units, (gold, ranks, units, hits)
        ranks = found[1]
        units = arm == "doctwill-ingest" and len(found) > 3 and getattr(library, "spans", None) is not None
        if arm == "doctwill-ingest" and not units:
            raise SystemExit(
                "The ingest() arm needs the units of rag.py --layers units (a rag.py with search hits)"
            )
        for scope, theirs in SCOPES.items():
            for i, q in enumerate(asked):
                if units:  # the first units in score order, each giving its excerpt
                    found_units = [int(v) for v in found[3][theirs][i] if v >= 0][: BUDGET[0]]
                    hits = [int(library.parents[v]) for v in found_units]
                    passages = [excerpt(library, v) for v in found_units]
                else:
                    hits = [int(k) for k in ranks[theirs][i, : BUDGET[0]] if k >= 0]
                    passages = [library.texts[k][: BUDGET[1]] for k in hits]
                rid = hashlib.sha256(f"{salt}\0{arm}\0{scope}\0{q['id']}".encode()).hexdigest()
                control = {
                    "id": rid,
                    "arm": arm,
                    "scope": scope,
                    "question_id": q["id"],
                    "file": q["file"],
                    "format": q["format"],
                    "lane": q["lane"],
                    "source": "fresh" if q["file"] in fresh_set else "corpus",
                    "type": q.get("type", ""),
                    "answerable": q.get("answerable", True),
                    "documents": [library.files[int(library.owners[k])] for k in hits],
                    "passages": passages,
                    "sent": bool(passages),
                }
                message = json.dumps(
                    {
                        "問題": q["question"],
                        "片段": [{"編號": j + 1, "內容": s} for j, s in enumerate(passages)],
                    },
                    ensure_ascii=False,
                    separators=(",", ":"),
                )
                task = {
                    "id": rid,
                    "messages": [
                        {"role": "system", "content": INSTRUCTION},
                        {"role": "user", "content": message},
                    ],
                }
                requests.append((task, control))
    details = {
        "rag": str(a.rag),
        "rag_sha256": hashlib.sha256(a.rag.read_bytes()).hexdigest(),
        "arms": list(libraries),
        "passages": {arm: len(lib.texts) for arm, lib in libraries.items()},
        "text": [str(t) for t in a.text],
        "fresh": {
            "folder": str(a.fresh) if a.fresh else None,
            "files": len(fresh),
            "text": [str(t) for t in a.fresh_text] or None,
            "ingest": [str(t) for t in a.fresh_ingest],
            "questions": sum(q["file"] in fresh_set for q in asked),
        },
        "ingest": [str(t) for t in a.ingest],
        "ingest_runs": [json.loads((run / "ingest/run.json").read_text()) for run in a.ingest],
        "ingest_given": "units, excerpt",  # before 17 December 2026: one index text per packet, its first 1,600 characters
        "window_index": a.index,
        "rival_text": {arm: [str(f) for f in folders] for arm, folders in rivals.items()},
    }
    ident = by_path("bench_identity", BASE / "identity.py")
    builds = [ident.build(t.parent) for t in a.text]
    if any(b != builds[0] for b in builds):
        raise SystemExit("The read.py runs of --text name other builds of DocTwill")
    made = {
        "corpus": ident.sha256(corpus / "manifest.jsonl"),
        "texts": ident.texts(root / "benchmark-0.2.0.dev7/output"),
        "doctwill": builds[0],
    }
    write_panel(a, asked, requests, started, details, made)


def write_panel(a, asked, requests, started, details, made=None):
    """Shuffle the requests, give each one that an earlier panel already sent its receipt, and write OUT; `made` is
    what the passages came from (the manifest, the texts and DocTwill's build) for identity.json."""
    random.Random(a.seed).shuffle(requests)
    sent = [(t, c) for t, c in requests if c["sent"]]
    known = earlier_answers(a.reuse)
    reused = 0
    if known:
        with (a.out / "receipts.jsonl").open("w") as receipts:
            for task, _ in sent:
                old = known.get(message_key(task["messages"]))
                if old is not None:
                    print(
                        json.dumps({**old, "id": task["id"], "reused": True}, ensure_ascii=False),
                        file=receipts,
                    )
                    reused += 1
    with (a.out / "tasks.jsonl").open("w") as tasks, (a.out / "control.jsonl").open("w") as control:
        for task, meta in requests:
            print(json.dumps(meta, ensure_ascii=False), file=control)
            if meta["sent"]:
                print(json.dumps(task, ensure_ascii=False), file=tasks)
    with (a.out / "questions.jsonl").open("w") as f:
        for q in asked:
            print(json.dumps(q, ensure_ascii=False), file=f)
    build = {
        "commit": git("rev-parse", "HEAD"),
        "modified": bool(git("status", "--porcelain", "-uno")),
        "split": a.split,
        "natural": [str(x) for x in a.natural],
        "questions": len(asked),
        "questions_sha256": hashlib.sha256("\n".join(sorted(q["id"] for q in asked)).encode()).hexdigest(),
        "answerable": sum(q.get("answerable", True) for q in asked),
        "requests": len(requests),
        "sent": len(sent),
        "not_sent": len(requests) - len(sent),
        "seed": a.seed,
        "budget": list(BUDGET),
        "seconds": round(time.perf_counter() - started, 1),
        "reuse": [str(f) for f in a.reuse],
        "reused_receipts": reused,
        "requests_to_send": len(sent) - reused,
        **details,
    }
    (a.out / "build.json").write_text(json.dumps(build, indent=1) + "\n")
    ident = by_path("bench_identity", BASE / "identity.py")
    made = made or {}
    questions = hashlib.sha256("".join(sorted(ident.sha256(x) for x in a.natural)).encode()).hexdigest()
    ident.write(
        a.out,
        "panel.py",
        "unseen" if details.get("unseen") else a.split,
        {q["file"] for q in asked},
        corpus=made.get("corpus"),
        texts=made.get("texts"),
        doctwill=made.get("doctwill"),
        references={"questions": questions, **({"rag.py": Path(a.rag)} if made else {})},
        rows="graded.csv",
    )
    print(json.dumps(build, indent=1))
    print(
        f"\nSend: python -I benchmarks/chunking/rag/generate.py {a.out / 'tasks.jsonl'} {a.out / 'receipts.jsonl'}"
    )


if __name__ == "__main__":
    main()
