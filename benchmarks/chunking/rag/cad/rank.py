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

BASE = Path(__file__).resolve().parents[3]
READERS = ("doctwill", "docling", "markitdown", "pymupdf4llm", "tika", "xberg")
CHECKPOINT = {
    "model.safetensors": "14b5eb39cb4ce5666da8ad1f3dc6be4346e9b2d601c073302fa0a31bf7943397",
    "tokenizer.json": "19f1909063da3cfe3bd83a782381f040dccea475f4816de11116444a73e1b6a1",
    "config.json": "595e4cab2093732efd5dbe084fd5c1826b5eea693b73b4c1fd971672867d2e54",
}


def database(bundle):
    return sqlite3.connect((bundle / "bank/qa.sqlite").resolve().as_uri() + "?mode=ro", uri=True)


def weights(folder):
    from model2vec import StaticModel

    for name, expected in CHECKPOINT.items():
        with (folder / name).open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() != expected:
                raise ValueError("Unexpected checkpoint file " + name)
    return StaticModel.from_pretrained(folder, max_length=None, normalize=True, force_download=False)


def encode(model, texts):
    out = np.asarray(model.encode(texts, max_length=None, normalize=True), dtype=np.float32)
    if out.shape != (len(texts), 256) or not np.isfinite(out).all():
        raise ValueError("Invalid encoder result")
    return out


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
    blob = bundle / "output" / entry["engine"] / (entry["file"] + ".z")
    if not blob.exists() and entry["status"] == "empty":
        return "empty", []
    raw = zlib.decompress(blob.read_bytes())
    if hashlib.sha256(raw).hexdigest() != entry["output_sha256"]:
        raise ValueError(f"Mismatched frozen reader output {blob}")
    text = raw.decode("utf-8")
    return classify(text, metadata), list(windows(text))


def read_log():
    with (BASE / "comparison/results/full-files.csv").open(newline="") as f:
        return {(r["file"], r["engine"]): r for r in csv.DictReader(f) if r["format"] in FORMATS}


def rank(bundle, capture, folder, out):
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["TOKENIZERS_PARALLELISM"] = "false"
    observations = read_log()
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
    if len(files) != 841 or len(questions) != 22413 or len(observations) != len(files) * len(READERS):
        raise ValueError("Wrong corpus, bank or run ledger")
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
                    entry = observations[file, reader]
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
    a = cli.parse_args()
    rank(a.bundle, a.capture, a.model, a.out)
