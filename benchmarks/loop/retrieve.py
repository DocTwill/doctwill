"""Measure exact vector retrieval for a run of read.py on the fixed 98,705 questions.

  python -I benchmarks/loop/retrieve.py RUN [--project module.py]

Files whose text did not change reuse the recorded dev8 vectors, so a run takes about 90 seconds and 7 GB of memory.
--project loads a Python file with project(text, format) -> text. It changes only what the encoder reads. Passages,
evidence, questions and labels stay fixed. RUN receives index/ and retrieval.csv. Install chunking/rag/requirements.txt.
"""

import argparse
import csv
import fcntl
import gzip
import importlib.util
import json
import sys
import time
import zlib
from collections import Counter, defaultdict
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(BASE), str(BASE / "chunking/rag")]
import numpy as np
from local_data import root
from prepare import IMAGE, chunks, digest, encode, load_model, questions, rows, save
from retrieve_score import single
from search import search

SCOPES = ("format", "global", "oracle")


def projector(path):
    if not path:
        return None
    spec = importlib.util.spec_from_file_location("projector", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.project


def passages(run, record):
    if record["status"] != "ok":
        return []
    raw = zlib.decompress((run / "text" / (record["file"] + ".z")).read_bytes())
    if digest(raw) != record["output_sha256"]:
        raise ValueError("Changed output " + record["file"])
    return [t for t in chunks(raw.decode(), True) if t]


def build(run, recorded, folder, model, project):
    """Write the index in the recorded document order. Read only the files that changed."""
    old = np.memmap(recorded / "vectors.f32", dtype="float32", mode="r").reshape(-1, 256)
    before = {r["file"]: r for r in rows(BASE / "chunking/rag/results/candidate.csv")}
    after = {r["file"]: r for r in rows(run / "documents.csv")}
    owners, receipts, changed = [], [], 0
    with (
        gzip.open(recorded / "passages.jsonl.gz", "rt") as source,
        gzip.open(folder / "passages.jsonl.gz", "wt", compresslevel=1) as target,
        (folder / "vectors.f32").open("wb") as vectors,
    ):
        for i, d in enumerate(rows(recorded / "documents.csv")):
            stored = [next(source) for _ in range(int(d["n"]))]
            start, n, status = int(d["start"]), len(stored), d["status"]
            new, was = after.get(d["file"]), before[d["file"]]
            fresh = new and (new["status"], new["output_sha256"]) != (was["status"], was["output_sha256"])
            if fresh:
                changed += 1
                status = new["status"]
                texts = [] if d["format"] in IMAGE else passages(run, new)
                stored, n = [json.dumps(t, ensure_ascii=False) + "\n" for t in texts], len(texts)
            elif project:
                texts = [json.loads(line) for line in stored]
            if fresh or project:
                read = [project(t, d["format"]) for t in texts] if project else texts
                if read:
                    encode(model, read).tofile(vectors)
            else:
                np.asarray(old[start : start + n]).tofile(vectors)
            target.writelines(stored)
            receipts.append({**d, "engine": "run", "status": status, "start": len(owners), "n": n})
            owners.extend([i] * n)
        if next(source, None) is not None:
            raise ValueError("Unused recorded passages")
    np.save(folder / "owners.npy", np.asarray(owners, np.int32))
    save(folder / "documents.csv", receipts)
    summary = {"engine": "run", "files": len(receipts), "chunks": len(owners)}
    (folder / "index.json").write_text(json.dumps(summary))
    return changed, len(owners), len(old)


def hits(path):
    with gzip.open(path, "rt") as f:
        return {r["id"]: r for r in map(json.loads, f)}


def compare(old, new):
    recorded = [r for r in rows(BASE / "chunking/rag/results/retrieval.csv") if r["dimension"] == "format"]
    for scope in SCOPES:
        table = defaultdict(Counter)
        for key, b in old.items():
            x, y = (int(r[scope][1] > 0) for r in (b, new[key]))
            split = "dev" if b["file"][0] in "0123" else "held"
            for name in (b["file"].rsplit(".", 1)[-1], "all"):
                table[name].update(
                    questions=1, baseline=x, candidate=y, gained=y > x, lost=x > y, **{split: y - x}
                )
        for name, c in sorted(table.items()):
            rivals = [
                (int(r["hit5"]), r["engine"])
                for r in recorded
                if r["scope"] == scope and r["name"] == name and not r["engine"].startswith("doctwill")
            ]
            best, reader = max(rivals, default=(0, "-"))
            yield {
                "scope": scope,
                "format": name,
                **{
                    k: int(c[k])
                    for k in ("questions", "baseline", "candidate", "gained", "lost", "dev", "held")
                },
                "best": best,
                "reader": reader,
            }


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("run", type=Path)
    cli.add_argument("--project", type=Path)
    a = cli.parse_args()
    study = root() / "rag-0.2.0.dev8"
    index = a.run / "index"
    folder = index / "run"
    folder.mkdir(parents=True, exist_ok=True)
    for name in ("queries.npy", "query-ids.txt"):
        if not (index / name).exists():
            (index / name).symlink_to(study / "index" / name)
    with (root() / "runs/.retrieval.lock").open("w") as gate:
        fcntl.flock(gate, fcntl.LOCK_EX)  # two searches at once would not fit in memory
        model = load_model(study / "static")
        encode(model, ["warm up"])
        start = time.perf_counter()
        recorded = study / "index/doctwill8"
        changed, total, before = build(a.run, recorded, folder, model, projector(a.project))
        seconds = time.perf_counter() - start
        print(f"{changed} changed files, {total:,} passages, baseline {before:,}, indexed in {seconds:.1f} s")
        asked = questions(root() / "benchmark-0.2.0.dev7")
        search(index, "run", asked)
        single(("run", index, asked))
    result = list(compare(hits(recorded / "per-query.jsonl.gz"), hits(folder / "per-query.jsonl.gz")))
    with (a.run / "retrieval.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, list(result[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(result)
    print("Questions answered in the top five. dev and held show the change on each side of the split.")
    for r in result:
        print(
            f"{r['scope']:7}{r['format']:7}{r['questions']:7,}{r['baseline']:8,} -> {r['candidate']:6,}"
            f"  +{r['gained']} -{r['lost']}  dev {r['dev']:+} held {r['held']:+}  best {r['best']:,} {r['reader']}"
        )


if __name__ == "__main__":
    main()
