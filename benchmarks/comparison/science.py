"""Compare original research PDFs, selecting by digest within each named journal before scoring."""

import argparse
import csv
import hashlib
import sys
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "domains/scientific"), str(HERE.parent / "engines")]
from compare import load_inputs, run_pass
from evaluate import parse_records, read_body
from papers import JOURNALS, inputs, measure
from shared import READERS


def select(pdfs, jats):
    choices = defaultdict(list)
    for f, w, path, xml in inputs(pdfs, jats):
        if w.get("journal") in JOURNALS:
            choices[w["journal"]].append((f, w, path, xml))
    for journal in sorted(choices):
        group = choices[journal]
        for f, w, path, xml in sorted(group, key=lambda item: item[0]["sha256"])[:2]:
            if (
                hashlib.sha256(path.read_bytes()).hexdigest() != f["sha256"]
                or hashlib.sha256(xml.read_bytes()).hexdigest() != w["sha256"]
            ):
                raise ValueError("Invalid input")
            yield path, xml, f["sha256"]


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("pdfs", "jats", "files", "output", "envs", "home"):
        cli.add_argument(key, type=Path)
    cli.add_argument("--offline", action="store_true")
    cli.add_argument("--score-only", action="store_true")
    a = cli.parse_args()
    a.tables = False
    warm = load_inputs(a.files, HERE.parent / "engines/warmup.jsonl")
    selected = list(select(a.pdfs, a.jats))
    if len(selected) != 10:
        raise ValueError("Expected two per journal")
    rows = []
    for engine in READERS:
        folder = a.output / engine
        if not a.score_only:
            run_pass(a, engine, 1, [p.resolve() for p, _, _ in selected], warm)
        results = {r["file"]: r for r in parse_records(folder)}
        if len(results) != len(selected):
            raise ValueError(engine)
        for pdf, xml, digest in selected:
            r = results[pdf.name]
            values, _ = measure(read_body(folder, r), xml)
            rows.append(
                {
                    "engine": engine,
                    "file": pdf.name,
                    "sha256": digest,
                    "status": r["status"],
                    "ms": r["ms"],
                    **values,
                }
            )
    with (a.output / "science.csv").open("w") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
