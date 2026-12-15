"""Run pixel-to-OCR once, independent of the six readers. Shared input control, not a reader score."""

import argparse
import gzip
import json
import re
import sys
import time
import unicodedata
from collections import defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[1] / "qa")]
from prepare import load_model, save

CODECS = {"webp", "tiff", "gif", "bmp", "jpeg", "png", "avif", "heic"}


def decode(job):
    from raster import inspect

    row, root = job
    start = time.perf_counter()
    _, lines = inspect((row, root, None))
    return {
        "file": row["file"],
        "format": row["format"],
        "text": "\n".join(s for _, s in lines),
        "ms": round((time.perf_counter() - start) * 1000, 5),
    }


def has_literal(answer, text):
    def fold(value):
        return " ".join(unicodedata.normalize("NFKC", value).casefold().replace("−", "-").split())

    pattern = r"(?<![\w.+-])" + re.escape(fold(answer)) + r"(?![\w.]|,\d)"
    return bool(re.search(pattern, fold(text)))


def run(data, model_dir, dest, root):

    model = load_model(model_dir)
    records = list(map(json.loads, data.open()))
    labels = defaultdict(list)
    with gzip.open(root / "bank/questions.jsonl.gz", "rt") as f:
        for q in map(json.loads, f):
            if q["kind"] == "receipt" and q["source"] == "visual":
                labels[q["file"]].append(q)
    model.encode(["warm up"])
    summary = []
    for fmt in sorted(CODECS):
        files = [r for r in records if r["format"] == fmt]
        docs = [r for r in files if r["file"] in labels]
        assert len(docs) == 22 and len(files) == 34
        queries = [q for r in docs for q in labels[r["file"]]]
        sources = {r["file"]: r["text"] for r in docs}
        start = time.perf_counter()
        vecs = model.encode([r["text"] for r in docs], max_length=None, normalize=True)
        mid = time.perf_counter()
        qs = model.encode([q["question"] for q in queries], max_length=None, normalize=True)
        later = time.perf_counter()
        order = np.argsort(-(qs @ vecs.T), axis=1, kind="stable")
        end = time.perf_counter()
        hit1 = hit5 = literal = 0
        for q, indices in zip(queries, order, strict=True):
            name = q["file"]
            if has_literal(q["answer"], sources[name]):
                literal += 1
                hit1 += int(docs[indices[0]]["file"] == name)
                hit5 += int(name in {docs[i]["file"] for i in indices[:5]})
        summary.append(
            {
                "format": fmt,
                "images": len(files),
                "receipts": len(docs),
                "questions": len(queries),
                "literal": literal,
                "hit1": hit1,
                "hit5": hit5,
                "decode_ocr_ms": round(sum(v["ms"] for v in docs), 3),
                "all_image_ms": round(sum(v["ms"] for v in files), 3),
                "encode_ms": round((mid - start) * 1e3, 3),
                "query_encode_ms": round((later - mid) * 1e3, 3),
                "rank_ms": round((end - later) * 1e3, 4),
            }
        )
    save(dest, summary)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--model", type=Path)
    a = cli.parse_args()
    if a.model:
        run(a.out / "transcripts.jsonl", a.model, a.out / "images.csv", a.root)
    else:
        cases = [
            r for r in map(json.loads, (a.root / "corpus/manifest.jsonl").open()) if r["format"] in CODECS
        ]
        a.out.mkdir(exist_ok=True, parents=True)
        with ProcessPoolExecutor(4) as pool, (a.out / "transcripts.jsonl").open("w") as f:
            for result in pool.map(decode, [(v, a.root / "corpus") for v in cases]):
                print(json.dumps(result), file=f)
