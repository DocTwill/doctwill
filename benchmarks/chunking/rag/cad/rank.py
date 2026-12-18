"""Local, exact within-drawing search. No gold answers or locators are read here."""

import argparse
import csv
import gzip
import hashlib
import json
import os
import sqlite3
import sys
import time
import zlib
from collections import defaultdict
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from capture import FORMATS, LIMIT, packed
from evidence import classify, windows

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from prepare import encode
from prepare import load_model as weights

BASE = Path(__file__).resolve().parents[3]
READERS = ("doctwill", "docling", "markitdown", "pymupdf4llm", "tika", "xberg")
DEV = frozenset("0123")  # the development files, by the first hex character of the SHA-256


def identity():
    """benchmarks/identity.py."""
    if str(BASE) not in sys.path:
        sys.path.insert(0, str(BASE))
    import identity as module

    return module


def database(bundle):
    return sqlite3.connect((bundle / "bank/qa.sqlite").resolve().as_uri() + "?mode=ro", uri=True)


def top(queries, passages):
    if len(passages) == 0:
        return [[] for _ in queries]
    sims = queries @ passages.T
    # The original passage ordinal resolves exact score ties.
    ids = np.argsort(-sims, axis=1, kind="stable")[:, :5]
    return ids.tolist()


def frozen(bundle, entry, metadata):
    if entry["status"] not in ("ok", "empty"):
        return entry["status"], []
    blob = Path(entry.get("folder") or bundle / "output" / entry["engine"]) / (entry["file"] + ".z")
    if not blob.exists() and entry["status"] == "empty":
        return "empty", []
    raw = zlib.decompress(blob.read_bytes())
    if hashlib.sha256(raw).hexdigest() != entry["output_sha256"]:
        raise ValueError(f"Mismatched frozen reader output {blob}")
    text = raw.decode("utf-8")
    return classify(text, metadata), list(windows(text))


def read_log(ledger=None, run=None):
    """The answer of every reader for every drawing: the frozen study's ledger, or comparison/full.py's ledger FULL
    for the other readers and the DocTwill run RUN (read.py) for DocTwill, its texts in RUN/text."""
    path = (ledger / "full-files.csv") if ledger else BASE / "comparison/results/full-files.csv"
    with path.open(newline="") as f:
        found = {
            (r["file"], r["engine"]): r
            for r in csv.DictReader(f)
            if r["format"] in FORMATS and (run is None or r["engine"] != "doctwill")
        }
    if run is not None:
        with (run / "documents.csv").open(newline="") as f:
            for r in csv.DictReader(f):
                if r["format"] in FORMATS:
                    found[r["file"], "doctwill"] = {**r, "engine": "doctwill", "folder": str(run / "text")}
    return found


def source(bundle, capture, ledger, run, split, files):
    """What a ranking over the new texts was made from, for score.py's identity.json: the ledger must have been made
    from the texts of BUNDLE/output, and the native view captured by the build of the DocTwill run."""
    ident = identity()
    texts = ident.texts(bundle / "output")
    if ident.read(ledger, "full.py").get("texts") != texts:
        raise SystemExit(f"{ledger} was not made from the texts of {bundle / 'output'}")
    build = ident.build(run)
    made = json.loads((Path(capture).parent / "capture.json").read_text())
    if made.get("native_sha256") != build["native"]:
        raise SystemExit(
            f"The native view was captured by another build ({made.get('native_sha256', '?')[:12]}) than {run} "
            f"read with ({build['native'][:12] or 'unknown'})"
        )
    return {
        "split": split,
        "files": sorted(files),
        "corpus": ident.sha256(bundle / "corpus/manifest.jsonl"),
        "texts": texts,
        "doctwill": build,
        "capture": made,
    }


def rank(bundle, capture, folder, out, ledger=None, run=None, split="all"):
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["TOKENIZERS_PARALLELISM"] = "false"
    observations = read_log(ledger, run)
    started = time.perf_counter()
    model = weights(folder)
    load = time.perf_counter() - started
    with database(bundle) as db:
        index = defaultdict(list)
        questions = []
        for file, uid, query in db.execute(
            "SELECT q.file,q.id,q.question FROM qa q JOIN documents d ON q.file=d.file "
            "WHERE d.format IN ('dxf','dxfb','dwg') ORDER BY q.file,q.id"
        ):
            index[file].append((uid, len(questions)))
            questions.append(query)
        files = {f for (f,) in db.execute("SELECT file FROM documents WHERE format IN ('dxf','dxfb','dwg')")}
    if len(files) != 841 or len(questions) != 22413:
        raise ValueError("Wrong corpus or bank")
    files = {f for f in files if split == "all" or f[0] in DEV}
    lacking = {(f, e) for f in files for e in READERS} - set(observations)
    if lacking and ledger:  # a reader given no drawing has no row: it was not given the file
        lacking = {(f, e) for f, e in lacking if any(k[1] == e for k in observations)}
    if lacking:
        raise ValueError(f"Wrong run ledger: {len(lacking)} answers of the split are missing")
    made = source(bundle, capture, ledger, run, split, files) if ledger else None
    started = time.perf_counter()
    vectors = encode(model, questions)
    query_s = time.perf_counter() - started
    seen = set()
    out.mkdir(parents=True, exist_ok=True)
    with (
        gzip.open(capture, "rt", encoding="utf8") as stream,
        gzip.open(out / "rankings.jsonl.gz", "wt", encoding="utf8", compresslevel=1) as result,
    ):
        for counter, line in enumerate(stream, 1):
            native = json.loads(line)
            file = native["file"]
            if file not in files and split != "all":
                continue
            if file not in files or file in seen:
                raise ValueError(f"Unexpected or repeated source {file}")
            seen.add(file)
            qids = [q[0] for q in index[file]]
            queries = vectors[[q[1] for q in index[file]]]
            for name in (*READERS, "structured"):
                t = time.perf_counter()
                if name == "structured":
                    reader = "doctwill"
                    representation = "native"
                    blocks = native["records"]
                    status = "error" if native.get("error") else ("native" if blocks else "empty")
                    source_s = native["load_s"]
                    prepare = native["project_s"]
                    partial = native["partial"]
                else:
                    reader = name
                    representation = "text"
                    entry = observations.get((file, reader), {"status": "not_applicable", "ms": ""})
                    status, blocks = frozen(bundle, entry, native["metadata"])
                    prepare = time.perf_counter() - t
                    source_s = float(entry["ms"] or 0) / 1000
                    partial = False
                if any(len(p) > LIMIT for p in blocks):
                    raise ValueError("Passage cap exceeded")
                if blocks:
                    t = time.perf_counter()
                    matrix = encode(model, blocks)
                    encode_s = time.perf_counter() - t
                    t = time.perf_counter()
                    ranks = top(queries, matrix)
                    search_s = time.perf_counter() - t
                else:
                    encode_s = search_s = 0.0
                    ranks = [[] for _ in queries]
                result.write(
                    packed(
                        {
                            "reader": reader,
                            "representation": representation,
                            "file": file,
                            "status": status,
                            "partial": partial,
                            "source_s": source_s,
                            "prepare_s": prepare,
                            "encode_s": encode_s,
                            "search_s": search_s,
                            "qids": qids,
                            "passages": blocks,
                            "ranks": ranks,
                        }
                    )
                    + "\n"
                )
            if counter % 50 == 0:
                print(f"ranked {counter}/{len(files)}", flush=True)
    if files != seen:
        raise ValueError("Missing native input")
    if made is not None:
        (out / "source.json").write_text(json.dumps(made, indent=1) + "\n")
    (out / "encoder.json").write_text(
        json.dumps(
            {
                "model": "minishlab/potion-multilingual-128M",
                "dimensions": 256,
                "files": len(files),
                "queries": len(questions),
                "checkpoint_and_load_s": load,
                "query_encode_s": query_s,
                "max_chars": LIMIT,
            },
            indent=2,
        )
        + "\n"
    )


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("bundle", type=Path)
    cli.add_argument("capture", type=Path)
    cli.add_argument("model", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument(
        "--ledger", type=Path, help="comparison/full.py's folder over the texts of BUNDLE/output"
    )
    cli.add_argument("--doctwill", type=Path, help="the DocTwill run (read.py) whose text is ranked")
    cli.add_argument("--split", choices=("dev", "all"), default="all")
    a = cli.parse_args()
    if bool(a.ledger) != bool(a.doctwill) or (a.split != "all" and not a.ledger):
        cli.error("--ledger and --doctwill go together; --split needs them")
    rank(a.bundle, a.capture, a.model, a.out, a.ledger, a.doctwill, a.split)
