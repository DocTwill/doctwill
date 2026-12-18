"""Ingest the files of a second source folder with the build under test, in the layout of rag.py ingest.

  python -I benchmarks/answers/ingest.py OUT --corpus ~/code/doctwill/dist/fresh [--split dev] --rag RAG

rag.py ingest reads only the frozen corpus. For a folder of other files, such as dist/fresh, this script calls rag.py's
own `ingest_one` on every file of the split and writes OUT/ingest/ as rag.py does (documents.csv, packets/, run.json),
so panel.py searches both alike. Run it with the Python of the build under test, as rag.py ingest is run.
"""

from __future__ import annotations

import argparse
import csv
import importlib.util
import json
import platform
import sys
import time
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parent
DEV = frozenset("0123")


def by_path(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--corpus", type=Path, required=True, help="Folder with files/ and sources.jsonl")
    p.add_argument("--split", choices=("dev", "all"), default="dev")
    p.add_argument(
        "--rag",
        type=Path,
        required=True,
        help="the rag.py of the build: git show COMMIT:benchmarks/loop/rag.py > FILE",
    )
    a = p.parse_args()
    rows = by_path("speed_run", BASE / "speed/run.py").source_rows(a.corpus)
    rows = sorted((r for r in rows if a.split == "all" or r["sha256"][0] in DEV), key=lambda r: r["file"])
    if not rows:
        raise SystemExit("No file in the split")
    rag = by_path("rag", a.rag)
    folder = a.out / "ingest"
    (folder / "packets").mkdir(parents=True, exist_ok=True)
    start = time.perf_counter()
    records = []
    for r in rows:
        record = rag.ingest_one((a.corpus / "files" / r["file"], folder / "packets", {}, False))
        records.append({"format": r["format"], **record})
    with (folder / "documents.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, list(records[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(records)
    import doctwill

    about = {
        **rag.revision(),
        "doctwill": doctwill.__file__,
        "version": doctwill.__version__,
        "corpus": str(a.corpus),
        "split": a.split,
        "formats": None,
        "files": None,
        "options": {},
        "layers": False,
        "documents": len(records),
        "python": platform.python_version(),
        "jobs": 1,
        "seconds": round(time.perf_counter() - start, 1),
    }
    (folder / "run.json").write_text(json.dumps(about, indent=2) + "\n")
    print(
        f"{len(records)} files, {sum(r['packets'] for r in records):,} packets, {Counter(r['status'] for r in records)}"
    )


if __name__ == "__main__":
    main()
