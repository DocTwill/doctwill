"""Fresh local native reader pass. Preserve failures and record content digests for a paired replay."""

import argparse
import csv
import hashlib
import json
import time
import zlib
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import doctwill


def read(job):
    root, dest, label, r = job
    src = root / "corpus/files" / r["file"]
    if hashlib.sha256(src.read_bytes()).hexdigest() != r["sha256"]:
        raise ValueError(r["file"])
    rec = {
        "engine": label,
        "version": doctwill.__version__,
        "file": src.name,
        "group": r["group"],
        "format": r["format"],
        "status": "ok",
        "error": "",
        "ms": 0,
        "output_sha256": "",
        "row_pages": 0,
        "spacers": 0,
    }
    start = time.perf_counter()
    try:
        doc = doctwill.load(src)
        body = doc.content
        elapsed = time.perf_counter() - start
        if not body.strip():
            rec["status"] = "empty"
    except (ValueError, OSError, RuntimeError) as e:
        elapsed = time.perf_counter() - start
        rec.update(status="error", error=type(e).__name__)
        body = ""
    rec["ms"] = round(elapsed * 1000, 6)
    if rec["status"] == "ok":
        if src.suffix in (".pdf", ".xlsm", ".xlsx"):
            meta = doc.metadata
            rec["row_pages"] = len(meta.get("ordered_table_pages", ()))
            rec["spacers"] = len(meta.get("linked_row_spacers", ()))
        data = body.encode()
        rec["output_sha256"] = hashlib.sha256(data).hexdigest()
        (dest / label / (src.name + ".z")).write_bytes(zlib.compress(data, 1))
    return rec


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("dest", type=Path)
    cli.add_argument("--label", default="doctwill8")
    cli.add_argument("--jobs", type=int, default=6)
    args = cli.parse_args()
    cases = list(map(json.loads, (args.root / "corpus/manifest.jsonl").read_text().splitlines()))
    (args.dest / args.label).mkdir(parents=True, exist_ok=True)
    groups = sorted(cases, key=lambda r: r["format"] not in ("xlsm", "xlsx"))
    answers = {}
    with ProcessPoolExecutor(args.jobs) as pool:
        for i, row in enumerate(pool.map(read, [(args.root, args.dest, args.label, v) for v in groups]), 1):
            answers[row["file"]] = row
            if i % 250 == 0:
                print(i, flush=True)
    if len(cases) != 6605 or len(answers) != len(cases):
        raise ValueError("Input drift")
    with (args.dest / "documents.csv").open("w") as f:
        w = csv.DictWriter(f, fieldnames=list(row), lineterminator="\n")
        w.writeheader()
        w.writerows(answers[r["file"]] for r in cases)
    print("complete", doctwill.__version__, flush=True)
