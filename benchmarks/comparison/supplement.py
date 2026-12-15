"""Rescore the entire OpenDocument family using the extra dependency. Retain primary outcomes."""

import argparse
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from full import load, one, records, save, summary

if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for arg in ("results", "refs", "dest"):
        cli.add_argument(arg, type=Path)
    a = cli.parse_args()
    files = [r for r in load(a.dest / "full-files.csv") if r["engine"] == "docling"]
    of = [r for r in files if r["format"] in {"ods", "odp", "odt"}]
    refs = {r["file"]: r for r in load(a.refs / "references.csv")}
    extra = records(a.results / "docling")
    if set(extra) != {v["file"] for v in of}:
        raise ValueError("Incomplete family")
    jobs = [(r, refs[r["file"]], {"docling": extra[r["file"]]}, a.results, a.refs, None, None) for r in of]
    with ProcessPoolExecutor(3) as pool:
        rows = [rs[0] for rs, _ in pool.map(one, jobs)]
    save(a.dest / "opendocument-rerun.csv", rows)
    updated = [r for r in files if r["file"] not in extra] + rows
    save(a.dest / "opendocument-sensitivity.csv", list(summary(updated)))
