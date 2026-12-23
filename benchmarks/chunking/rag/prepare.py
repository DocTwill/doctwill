"""Freeze eligibility before running readers. Index unmodified saved exports with one common chunker."""

import argparse
import csv
import gzip
import hashlib
import html
import json
import re
import sqlite3
import time
import unicodedata
import zlib
from pathlib import Path

import numpy as np

BASE = Path(__file__).resolve().parents[2]
READERS = ("doctwill", "tika", "xberg", "docling", "markitdown", "pymupdf4llm")
IMAGE = {"jpeg", "png", "tiff", "bmp", "gif", "webp", "heic", "avif"}
CAD = {"dwg", "dxf", "dxfb"}
WORD = re.compile(
    r"[0-9]+|[\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]|[^\W\d_\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]+",
    re.UNICODE,
)
TAGS = re.compile(
    r"</?(?:table|thead|tbody|th|tr|td|br|div|span|p|img|a|sup|sub|b|strong|em|i|h[1-6])\b[^>]{0,800}>"
    r"|<!--.{0,20000}?-->",
    re.IGNORECASE | re.DOTALL,
)
TAGS_032 = re.compile(  # as 0.3.2 and the versions before it were searched (rule 16 of claims/CONDITIONS-040.md)
    r"</?(?:table|thead|tbody|th|tr|td|br|div|span|p|img|a|sup|b|strong|em|i|h[1-6])\b[^>]{0,800}>|<!--.{0,500}?-->",
    re.IGNORECASE,
)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def rows(p):
    with p.open(newline="") as f:
        return list(csv.DictReader(f))


def save(p, items):
    with p.open("w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(items[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(items)


def text_clean(text, markup):
    if markup:
        text = re.sub(r"(?<=\])\((?:https?://|mailto:)[^()\n]{1,4096}\)", "", text)
        text = html.unescape(TAGS.sub(" ", text))
    return unicodedata.normalize("NFKC", text)


def norm(text):
    return " ".join(
        WORD.findall(re.sub(r"(?<=\d),(?=\d{3}\b)", "", unicodedata.normalize("NFKC", text).casefold()))
    )


def chunks(text, markup):
    # Cut visible text on normalized term boundaries, keeping punctuation and case for the answerer.
    visible = text_clean(text, markup)
    term = re.compile(
        r"\d+(?:,\d{3}(?!\d))*|[\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]|[^\W\d_\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]+"
    )
    pending = []
    for match in term.finditer(visible):
        pending.append(match.start())
        if len(pending) == 257:
            yield visible[pending[0] : pending[-1]].strip()
            del pending[:224]
    if pending:
        yield visible[pending[0] :].strip()


def questions(root):
    # Import IDs only. The archived reference-only eligibility list is shared between engines.
    ids = {r["question_id"] for r in rows_subset(root / "bank/literal-probes.csv", "doctwill")}
    with sqlite3.connect((root / "bank/qa.sqlite").resolve().as_uri() + "?mode=ro", uri=True) as db:
        results = []
        for qid, name, origin, kind, prompt, answer, loc in db.execute(
            "SELECT id,file,origin,kind,question,answer,locator FROM qa ORDER BY file,id"
        ):
            if qid not in ids:
                continue
            assert digest((name + "\0" + prompt).encode()) == qid
            results.append(
                {
                    "id": qid,
                    "file": name,
                    "origin": origin,
                    "kind": kind,
                    "question": prompt,
                    "answer": answer,
                    "locator": loc,
                }
            )
        ordered = digest("\n".join(q["id"] for q in results).encode())
        if (
            len(results) != 98705
            or len(results) != len(ids)
            or ordered != "81a0aa05fd506a85b9f8c554d565649b85ee2380fcaa5a71aa26aca6cfcc96a7"
        ):
            raise ValueError("Question bank changed")
        return results


def rows_subset(path, engine):
    with path.open(newline="") as f:
        for r in csv.DictReader(f):
            if r["engine"] == engine:
                yield r


def load_model(path):
    from model2vec import StaticModel

    manifest = Path(__file__).with_name("model.sha256")
    for entry in manifest.read_text().splitlines():
        expected, name = entry.split()
        with (path / name).open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
                raise ValueError(f"Unexpected encoder {name}")
    return StaticModel.from_pretrained(path, normalize=True, max_length=None, force_download=False)


def encode(model, texts):
    vectors = np.asarray(model.encode(texts, max_length=None, normalize=True), dtype=np.float32)
    if not np.isfinite(vectors).all() or vectors.shape != (len(texts), 256):
        raise ValueError("Invalid embedding")
    return vectors


def index(model, root, dest, engine, records, overlay=None):
    folder = dest / engine
    folder.mkdir(exist_ok=True)
    receipts = []
    owner = []
    buffer = []
    t_total = time.perf_counter()
    with (
        (folder / "vectors.f32").open("wb") as embeddings,
        gzip.open(folder / "passages.jsonl.gz", "wt", compresslevel=1) as output,
    ):

        def flush():
            if not buffer:
                return
            t = time.perf_counter()
            array = encode(model, buffer)
            spent = time.perf_counter() - t
            array.tofile(embeddings)
            buffer.clear()
            return spent

        elapsed = 0.0
        for i, row in enumerate(records):
            name = row["file"]
            start = len(owner)
            ts = time.perf_counter()
            status = row["status"]
            if status == "ok" and row["format"] not in IMAGE:
                if overlay:
                    raw = zlib.decompress((overlay / engine / (name + ".z")).read_bytes())
                    if digest(raw) != row["output_sha256"]:
                        raise ValueError(name)
                else:
                    raw = zlib.decompress((root / "output" / engine / (name + ".z")).read_bytes())
                    if digest(raw) != row["output_sha256"]:
                        raise ValueError(name)
                passages = list(chunks(raw.decode(), engine != "tika"))
            else:
                passages = []
            ms = round((time.perf_counter() - ts) * 1000, 4)
            for text in passages:
                if not text:
                    continue
                owner.append(i)
                buffer.append(text)
                output.write(json.dumps(text, ensure_ascii=False) + "\n")
                if len(buffer) == 2048:
                    elapsed += flush()
            receipts.append(
                {
                    "file": name,
                    "format": row["format"],
                    "engine": engine,
                    "status": status,
                    "parse_ms": row["ms"],
                    "chunk_plus_decode_ms": ms,
                    "start": start,
                    "n": len(owner) - start,
                }
            )
            if (i + 1) % 500 == 0:
                print(engine, i + 1, len(owner), round(elapsed, 2), flush=True)
        elapsed += flush() or 0.0
    np.save(folder / "owners.npy", np.asarray(owner, np.int32))
    save(folder / "documents.csv", receipts)
    dt = {
        "engine": engine,
        "files": len(records),
        "chunks": len(owner),
        "embed_s": elapsed,
        "prepare_s": time.perf_counter() - t_total,
    }
    (folder / "index.json").write_text(json.dumps(dt))
    print(dt, flush=True)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for k in ("root", "model", "dest"):
        cli.add_argument(k, type=Path)
    cli.add_argument("--engines", nargs="+", default=READERS)
    cli.add_argument("--overlay", type=Path)
    args = cli.parse_args()
    args.dest.mkdir(exist_ok=True, parents=True)
    model = load_model(args.model)
    qs = questions(args.root)
    cohort = "\n".join(q["id"] for q in qs)
    (args.dest / "query-ids.txt").write_text(cohort)
    print("frozen", len(qs), sum(q["origin"] == "agent" for q in qs), digest(cohort.encode()), flush=True)
    start = time.perf_counter()
    query_vectors = np.concatenate(
        [encode(model, [q["question"] for q in qs[i : i + 2048]]) for i in range(0, len(qs), 2048)]
    )
    timing = time.perf_counter() - start
    np.save(args.dest / "queries.npy", query_vectors)
    (args.dest / "query-time.json").write_text(json.dumps({"embed_s": timing, "queries": len(qs)}))
    for engine in args.engines:
        if args.overlay:
            rs = rows(args.overlay / "documents.csv")
        else:
            rs = [
                r
                for r in rows_subset(BASE / "comparison/results/full-files.csv", engine)
                if r["status"] != "not_applicable"
            ]
        if len(rs) != (2016 if engine == "pymupdf4llm" else 6605):
            raise ValueError(engine)
        index(model, args.root, args.dest, engine, rs, args.overlay)
