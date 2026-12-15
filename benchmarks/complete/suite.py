"""One entry point for the challenge set and locally available external corpora."""

import argparse
import csv
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import doctwill

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
GENERATED = (
    "probes.csv",
    "metrics.csv",
    "tables.csv",
    "table_chunks.csv",
    "order.csv",
    "borderless.csv",
    "scale.csv",
)


def invoke(script, *args):
    print("Running", script, flush=True)
    env = os.environ.copy()
    env.pop("DOCTWILL_DWG2DXF", None)
    subprocess.run([sys.executable, str(HERE / script), *map(str, args)], check=True, env=env, cwd=ROOT)


def rows(path):
    with path.open(encoding="utf8", newline="") as f:
        return list(csv.DictReader(f))


def snapshot(path, record):
    target = HERE / "results" / path.name
    if record:
        target.parent.mkdir(exist_ok=True)
        shutil.copyfile(path, target)
    if not target.is_file() or rows(target) != rows(path):
        raise ValueError(f"Output differs from {target}. Inspect {path} before changing reference results.")


def field(root, output, record):
    oracle = ROOT / "target/debug/doctwill-cad-oracle"
    if not oracle.is_file():
        raise FileNotFoundError("Build the pinned CAD oracle as described in benchmarks/complete/README.md")
    with tempfile.TemporaryDirectory() as tmp:
        scratch = Path(tmp)
        for group in ("civil", "rich", "government"):
            dest = scratch / f"{group}.csv"
            invoke(
                "real.py",
                root / group,
                "--manifest",
                HERE / "manifests" / (group + ".jsonl"),
                "--output",
                dest,
                "--oracle",
                oracle,
            )
            shutil.copyfile(dest, output / dest.name)
        invoke("pages.py", root / "papers", output / "pairs.csv")
    source_ids = [
        r["file"].split(".")[0]
        for group in ("government", "rich", "civil")
        for r in rows(output / f"{group}.csv")
    ]
    evaluated = {r["paper"] for r in rows(output / "papers.csv")}
    for rec in map(json.loads, (HERE / "papers.jsonl").read_text().splitlines()):
        if rec["status"] == "ready":
            if rec["id"] not in evaluated:
                raise ValueError("Missing paper " + rec["id"])
            source_ids.append(rec["sha256"])
    if len(source_ids) != len(set(source_ids)):
        raise ValueError("Duplicate content across test sets")
    print("Distinct new sources", len(source_ids), flush=True)
    for name in ("rich.csv", "government.csv", "civil.csv", "pairs.csv", "papers.csv"):
        snapshot(output / name, record)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--field-data", type=Path)
    parser.add_argument("--record", action="store_true")
    a = parser.parse_args()
    output = a.out.resolve()
    if output.is_relative_to(HERE):
        raise ValueError("Choose a separate output folder")
    output.mkdir(exist_ok=True, parents=True)
    for script in ("grids", "probes", "scale"):
        invoke(script + ".py", output)
    for name in GENERATED:
        snapshot(output / name, a.record)
    if a.field_data:
        field(a.field_data.resolve(), output, a.record)
    print("Current challenge counts, including known misses")
    for r in rows(output / "metrics.csv"):
        if r["passed"] != r["expected"]:
            print(r["dimension"], r["metric"], r["passed"] + "/" + r["expected"])
    print("Reference replay complete", doctwill.__version__)


if __name__ == "__main__":
    main()
