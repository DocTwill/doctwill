"""Separate local ingestion, projection and end-to-end challenge timings. No embedding or OCR."""

import argparse
import csv
import hashlib
import json
import statistics
import sys
import tempfile
import time
import zipfile
from collections import defaultdict
from pathlib import Path

import doctwill

BASE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BASE / "complete"))
import probes


def ms():
    return time.perf_counter_ns() / 1e6


def timer(out):
    records = []
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        with zipfile.ZipFile(BASE / "rules/matched.zip") as files:
            paths = []
            for name in files.namelist():
                if Path(name).name != name:
                    raise ValueError(name)
                p = root / name
                p.write_bytes(files.read(name))
                paths.append(p)
        for turn in range(4):
            for p in paths if turn % 2 == 0 else reversed(paths):
                t0 = ms()
                (d,) = doctwill.ingest(p)
                t1 = ms()
                layers = [layer for r in d.layered_records() for layer in r["layers"]]
                t2 = ms()
                if not d.chunks or len(layers) < len(d.chunks):
                    raise ValueError(p.name)
                fingerprint = hashlib.sha256(
                    json.dumps(layers, ensure_ascii=False, sort_keys=True).encode()
                ).hexdigest()
                if turn == 0:
                    continue
                records.append(
                    {
                        "test": "matched",
                        "name": p.name,
                        "round": turn,
                        "inputs": 1,
                        "checks": "",
                        "chunks": len(d.chunks),
                        "layers": len(layers),
                        "ingest_ms": round(t1 - t0, 5),
                        "layers_ms": round(t2 - t1, 5),
                        "elapsed_ms": round(t2 - t0, 5),
                        "hash": fingerprint,
                    }
                )
    for fn in (
        probes.continuation,
        probes.hierarchy,
        probes.language,
        probes.data_types,
        probes.dirty,
        probes.references,
        probes.packets,
        probes.figures,
    ):
        for turn in range(1, 4):
            with tempfile.TemporaryDirectory() as tmp:
                ledger = probes.Ledger()
                root = Path(tmp)
                t0 = ms()
                fn(root, ledger)
                cost = ms() - t0
                ledger.save(root)
                records.append(
                    {
                        "test": "challenge",
                        "name": fn.__name__,
                        "round": turn,
                        "inputs": "",
                        "checks": len(ledger.rows),
                        "chunks": "",
                        "layers": "",
                        "ingest_ms": "",
                        "layers_ms": "",
                        "elapsed_ms": round(cost, 5),
                        "hash": hashlib.sha256((root / "metrics.csv").read_bytes()).hexdigest(),
                    }
                )
    hashes = defaultdict(set)
    for r in records:
        hashes[r["name"]].add(r["hash"])
    if not all(len(s) == 1 for s in hashes.values()):
        raise ValueError("Drift between passes")
    with out.open("w") as f:
        w = csv.DictWriter(f, fieldnames=list(records[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(records)
    for k in ("ingest_ms", "layers_ms"):
        print(
            k,
            statistics.median(
                sum(r[k] for r in records if r["test"] == "matched" and r["round"] == n) for n in range(1, 4)
            ),
        )


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path)
    timer(cli.parse_args().out)
