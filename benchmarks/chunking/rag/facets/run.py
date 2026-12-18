"""Replay a source-side bank through six frozen, digest-checked text exports.

The readers are those of the ledger (comparison/full.py's full-files.csv): every file of the bank in the split has a
row of each of them. --split dev takes the development files only (the first hex character of the SHA-256 in 0123),
as a ledger of full.py --split dev holds them. OUT gets identity.json beside the rows (benchmarks/identity.py): the
texts, the split, the files and the bank that they were made from.
"""

from __future__ import annotations

import argparse
import csv
import gzip
import hashlib
import importlib.util
import io
import json
import statistics
import zlib
from collections import defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

if not __package__:  # run as a script, also under python -I, which puts no script folder on the path
    import sys

    sys.path.insert(0, str(Path(__file__).resolve().parent))
try:
    from .evidence import Match, with_plain, with_shown
    from .probes import FORMATS, ROOT
except ImportError:
    from evidence import Match, with_plain, with_shown
    from probes import FORMATS, ROOT

ENGINES = ("doctwill", "docling", "markitdown", "xberg", "tika", "pymupdf4llm")
DEV = frozenset("0123")  # the development files, by the first hex character of the SHA-256


def identity():
    """benchmarks/identity.py, by its path."""
    spec = importlib.util.spec_from_file_location("bench_identity", ROOT / "benchmarks/identity.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def score(job):
    root, probe, observations = job
    name = probe["file"]
    facets = with_plain(probe["facets"])
    output = []
    for measurement in observations:
        engine = measurement["engine"]
        status = measurement["status"]
        observed = {}
        if status == "ok" and facets:
            path = Path(measurement.get("export", root / "output")) / engine / (name + ".z")
            data = zlib.decompress(path.read_bytes())
            if hashlib.sha256(data).hexdigest() != measurement["output_sha256"]:
                raise ValueError(path)
            observed = Match(facets).run(data.decode(), probe["format"])
        for facet, items in sorted(facets.items()):
            count = observed.get(facet)
            state = status
            if status == "ok":
                state = "observable" if count is not None else "unobservable"
            output.append(
                {
                    "engine": engine,
                    "version": measurement["version"],
                    "format": probe["format"],
                    "cohort": probe["cohort"],
                    "facet": facet,
                    "file": name,
                    "group": probe["group"],
                    "state": state,
                    "facts": len(items),
                    "matched": count if count is not None else "",
                    "ms": measurement["ms"],
                }
            )
    return output


def ratio(num, denom):
    return round(num / denom, 6) if denom else ""


def summary(key, rows):
    engine, version, fmt, cohort, facet = key
    counts = defaultdict(int)
    for row in rows:
        counts[row["state"]] += row["facts"]
    total = sum(counts.values())
    success = sum(int(r["matched"] or 0) for r in rows)
    failures = sum(
        n
        for state, n in counts.items()
        if state not in {"observable", "unobservable", "not_applicable", "empty"}
    )
    applicable = [r for r in rows if r["state"] != "not_applicable"]
    times = [float(r["ms"]) for r in applicable if r["ms"] != ""]
    ok = [
        float(r["ms"]) for r in applicable if r["state"] in {"observable", "unobservable"} and r["ms"] != ""
    ]
    return {
        "engine": engine,
        "version": version,
        "format": fmt,
        "cohort": cohort,
        "facet": facet,
        "files": len(rows),
        "facts": total,
        "observable_files": sum(r["state"] == "observable" for r in rows),
        "observable_facts": counts["observable"],
        "matched": success,
        "missed": counts["observable"] - success,
        "unsupported": counts["not_applicable"],
        "unobservable": counts["unobservable"],
        "empty": counts["empty"],
        "errors": failures,
        "observable_recall": ratio(success, counts["observable"]),
        "end_to_end_recall": ratio(success, total - counts["not_applicable"]),
        "macro_recall": ratio(sum(int(r["matched"] or 0) / r["facts"] for r in applicable), len(applicable)),
        "timed_files": len(times),
        "median_ms": round(statistics.median(times), 4) if times else "",
        "p95_ms": round(statistics.quantiles(times, n=100, method="inclusive")[94], 4)
        if len(times) > 1
        else "",
        "total_ms": round(sum(times), 4) if times else "",
        "files_per_s": ratio(len(times) * 1000, sum(times)),
        "successful_files": len(ok),
        "successful_median_ms": round(statistics.median(ok), 4) if ok else "",
    }


def write(handle, items):
    if not items:
        return
    writer = csv.DictWriter(handle, list(items[0]), lineterminator="\n")
    writer.writeheader()
    writer.writerows(items)


def shown_forms(path):
    """{file: forms of its header_row_value facts} of claims/shown.py's shown.jsonl.gz, or {} without one."""
    if path is None:
        return {}
    with gzip.open(path, "rt", encoding="utf-8") as f:
        return {r["file"]: r["forms"] for r in map(json.loads, f)}


def generate(root, bank, measurements, dest, jobs, overlay=None, overlay_csv=None, split="all", shown=None):
    """`shown`: claims/shown.py's shown.jsonl.gz; with it every workbook file's table rows are matched once more,
    each cell as shown or as stored (facet header_row_shown)."""
    forms = shown_forms(shown)
    observed = defaultdict(dict)
    with measurements.open() as f:
        for row in csv.DictReader(f):
            if row["format"] not in FORMATS or (split == "dev" and row["file"][0] not in DEV):
                continue
            by_engine = observed[row["file"]]
            if row["engine"] in by_engine:
                raise ValueError(row["file"])
            by_engine[row["engine"]] = row
    readers = {e for found in observed.values() for e in found}
    with gzip.open(bank, "rt") as f:
        probes = [p for p in map(json.loads, f) if split == "all" or p["file"][0] in DEV]
    if len(probes) != len(observed) or {p["file"] for p in probes} != set(observed):
        raise ValueError("source and timing inventories differ")
    candidate = {}
    if overlay is not None or overlay_csv is not None:
        if not overlay or not overlay_csv or dest.resolve() == (Path(__file__).parent / "results").resolve():
            raise ValueError("Use --overlay, --overlay-csv and a dedicated --out for paired subsets")
        with overlay_csv.open() as f:
            for row in csv.DictReader(f):
                name = row["file"]
                if row["format"] not in FORMATS:
                    continue
                if (
                    name in candidate
                    or name not in observed
                    or row["engine"] in ENGINES
                    or row["engine"] in readers
                    or Path(row["engine"]).name != row["engine"]
                ):
                    raise ValueError(name)
                if any(row[k] != observed[name][min(readers)][k] for k in ("format", "group")):
                    raise ValueError(name)
                candidate[name] = {**row, "export": overlay}
        if not candidate or len({r["engine"] for r in candidate.values()}) != 1:
            raise ValueError("Require a single, non-empty overlay engine")
        probes = [p for p in probes if p["file"] in candidate]
    work = []
    manifest = []
    for p in probes:
        src = observed[p["file"]]
        if set(src) != readers or any(
            p["group"] != r["group"] or p["format"] != r["format"] for r in src.values()
        ):
            raise ValueError(p["file"])
        if forms:
            p = {**p, "facets": with_shown(p["facets"], forms.get(p["file"]))}
        facets = p["facets"]
        manifest.append(
            {
                "file": p["file"],
                "format": p["format"],
                "cohort": p["cohort"],
                "group": p["group"],
                "qa": p["qa"],
                "dimensions": len(facets),
                "facts": sum(map(len, facets.values())),
                "fact_sha256": hashlib.sha256(json.dumps(facets, sort_keys=True).encode()).hexdigest(),
            }
        )
        work.append(
            (root, p, [src[k] for k in sorted(readers)] + ([candidate[p["file"]]] if candidate else []))
        )
    dest.mkdir(parents=True, exist_ok=True)
    groups = defaultdict(list)
    records = []
    with ProcessPoolExecutor(jobs) as pool:
        for n, output in enumerate(pool.map(score, work, chunksize=2), 1):
            if n % 250 == 0:
                print(n, flush=True)
            for row in output:
                records.append(row)
                groups[tuple(row[k] for k in ("engine", "version", "format", "cohort", "facet"))].append(row)
    with (dest / "inventory.csv").open("w", newline="") as f:
        write(f, manifest)
    with (
        (dest / "files.csv.gz").open("wb") as f,
        gzip.GzipFile(filename="", fileobj=f, mode="wb", mtime=0) as g,
        io.TextIOWrapper(g, encoding="utf-8", newline="") as stream,
    ):
        write(stream, records)
    with (dest / "facets.csv").open("w", newline="") as f:
        write(f, [summary(k, rows) for k, rows in sorted(groups.items())])
    print(len(probes), "files,", len(records), "file/engine/facet cases,", len(groups), "strata")
    ident = identity()
    manifest_path = Path(root) / "corpus/manifest.jsonl"
    ident.write(
        dest,
        "facets/run.py",
        "part" if candidate else split,
        [
            p["file"] for p in probes if with_plain(p["facets"])
        ],  # a file without a facet has nothing to score: no row
        corpus=ident.sha256(manifest_path) if manifest_path.exists() else None,
        texts=ident.texts(Path(root) / "output"),
        references={"bank": bank, **({"shown forms": shown} if shown else {})},
        rows="files.csv.gz",
    )


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("bank", type=Path)
    cli.add_argument(
        "--measurements", type=Path, default=ROOT / "benchmarks/comparison/results/full-files.csv"
    )
    cli.add_argument("--out", type=Path, default=Path(__file__).parent / "results")
    cli.add_argument("--jobs", type=int, default=5)
    cli.add_argument("--overlay", type=Path)
    cli.add_argument("--overlay-csv", type=Path)
    cli.add_argument("--split", choices=("dev", "all"), default="all")
    cli.add_argument(
        "--shown", type=Path, help="claims/shown.py's shown.jsonl.gz: cells as shown or as stored"
    )
    args = cli.parse_args()
    generate(
        args.root,
        args.bank,
        args.measurements,
        args.out,
        args.jobs,
        args.overlay,
        args.overlay_csv,
        args.split,
        args.shown,
    )
