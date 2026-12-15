"""Compare two native PDF readers on pinned, original PDFs with an independent JATS scorer."""

from __future__ import annotations

import argparse
import csv
import hashlib
import html
import importlib.util
import random
import re
import statistics
import time
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCIENTIFIC = HERE.parents[2] / "domains" / "scientific"
METRICS = ("row", "visible_row", "numeric", "word", "title", "section", "figure", "table", "mention")
TABLE_TAG = re.compile(r"</?(?:table|tbody|thead|tfoot|tr|td|th|br)\b[^>]*>", re.IGNORECASE)


def split(digest):
    if not re.fullmatch("[a-f0-9]{64}", digest):
        raise ValueError("Expected a lowercase SHA-256 digest")
    return "development" if digest[0] in "0123" else "held_out"


def visible(text):
    return html.unescape(TABLE_TAG.sub(" ", text))


def scorer():
    # Import the existing scorer without requiring the repository root on PYTHONPATH.
    spec = importlib.util.spec_from_file_location("paper_scores", SCIENTIFIC / "papers.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def readers(path):
    import doctwill

    spec = importlib.util.spec_from_file_location("baseline._native", path)
    if not spec or not spec.loader:
        raise ValueError("Expected an unpacked baseline native Python extension")
    old = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(old)
    if old.Loader is doctwill.Loader or doctwill.Loader is not doctwill._native.Loader:
        raise ValueError("Expected two distinct native loaders")
    return old, doctwill._native


def initialize(path):
    global engines, measure
    engines = readers(path)
    measure = scorer().measure


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def measure_one(job):
    index, record, witness, pdf, xml = job
    digest = record["sha256"]
    if sha(pdf) != digest:
        raise ValueError(f"PDF hash mismatch for {pdf}")
    docs = {}
    for which in (index % 2, 1 - index % 2):
        start = time.perf_counter_ns()
        obj = engines[which].Loader().load(pdf)
        elapsed = (time.perf_counter_ns() - start) / 1e6
        docs[which] = (obj, elapsed)
    # The two readers have finished before the first read of the XML.
    if witness["status"] != "ok" or sha(xml) != witness["sha256"]:
        raise ValueError(f"Missing or changed witness for {xml}")
    items = []
    for which in range(2):
        doc, ms = docs[which]
        text = doc.content
        original = measure(text, xml)[0]
        rendered = visible(text)
        plain = measure(rendered, xml)[0] if rendered != text else original
        items.append(
            {
                "id": record["id"],
                "sha256": digest,
                "ms": ms,
                "ordered_table_pages": len(doc.metadata.get("ordered_table_pages", [])),
                "content_sha256": hashlib.sha256(text.encode()).hexdigest(),
                "native_tables": len(doc.tables),
                "numeric_review_unmatched": sum(
                    t["unmatched"] for t in doc.metadata.get("numeric_review", [])
                ),
                "visible_row_expected": plain["row_expected"],
                "visible_row_matched": plain["row_matched"],
                **original,
            }
        )
    return pair(index, *items)


def pair(index, old, new):
    if old["id"] != new["id"] or old["sha256"] != new["sha256"]:
        raise ValueError("Mismatched document identities")
    first = "baseline" if index % 2 == 0 else "candidate"
    row = {"id": old["id"], "sha256": old["sha256"], "split": split(old["sha256"]), "first": first}
    for name in METRICS:
        expected = name + "_expected"
        if old[expected] != new[expected]:
            raise ValueError(f"Changed denominator for {name}")
        row[expected] = old[expected]
        for side, data in [("baseline", old), ("candidate", new)]:
            row[f"{name}_{side}"] = data[name + "_matched"]
    for field in ("native_tables", "numeric_review_unmatched", "ordered_table_pages", "content_sha256", "ms"):
        row[f"{field}_baseline"] = old[field]
        row[f"{field}_candidate"] = new[field]
    return row


def save(path, rows):
    with path.open("w", encoding="utf-8", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def timing(partition, rows):
    times = [(float(r["ms_baseline"]), float(r["ms_candidate"])) for r in rows]

    def ratio(pairs):
        a, b = zip(*pairs, strict=True)
        return 100 * (sum(b) / sum(a) - 1)

    rng = random.Random(1)
    sample = sorted(ratio(rng.choices(times, k=len(times))) for _ in range(1000))
    stats = {"split": partition, "files": len(rows)}
    for i, which in enumerate(("baseline", "candidate")):
        values = [pair[i] for pair in times]
        stats[f"sum_ms_{which}"] = round(sum(values), 3)
        stats[f"median_ms_{which}"] = round(statistics.median(values), 3)
        stats[f"p95_ms_{which}"] = round(statistics.quantiles(values, n=100)[94], 3)
    stats.update(
        delta_pct=round(ratio(times), 3),
        bootstrap_low_pct=round(sample[25], 3),
        bootstrap_high_pct=round(sample[974], 3),
    )
    return stats


def summarize(directory):
    with (directory / "per-paper.csv").open(encoding="utf-8", newline="") as f:
        docs = list(csv.DictReader(f))
    if (
        not docs
        or len({r["sha256"] for r in docs}) != len(docs)
        or any(split(r["sha256"]) != r["split"] for r in docs)
    ):
        raise ValueError("Empty, duplicated or incorrectly split input")
    scores = []
    timings = []
    for partition in ("all", "development", "held_out"):
        rows = [r for r in docs if partition == "all" or r["split"] == partition]
        if not rows:
            continue
        timings.append(timing(partition, rows))
        for metric in METRICS:
            expected = [int(v[f"{metric}_expected"]) for v in rows]
            before = [int(v[f"{metric}_baseline"]) for v in rows]
            after = [int(v[f"{metric}_candidate"]) for v in rows]
            if any(
                not (0 <= a <= n and 0 <= b <= n) for n, a, b in zip(expected, before, after, strict=True)
            ):
                raise ValueError("Score outside denominator")
            scores.append(
                {
                    "split": partition,
                    "files": len(rows),
                    "metric": metric,
                    "expected": sum(expected),
                    "baseline": sum(before),
                    "candidate": sum(after),
                    "baseline_pct": round(100 * sum(before) / sum(expected), 4) if sum(expected) else "",
                    "candidate_pct": round(100 * sum(after) / sum(expected), 4) if sum(expected) else "",
                    "improved": sum(b > a for a, b in zip(before, after, strict=True)),
                    "regressed": sum(b < a for a, b in zip(before, after, strict=True)),
                }
            )
    save(directory / "summary.csv", scores)
    save(directory / "timing.csv", timings)


def run(args):
    pdfs = args.corpus / "corpus" / "files"
    tasks = []
    for i, (record, witness, _, xml) in enumerate(scorer().inputs(pdfs, args.corpus / "jats")):
        digest = record["sha256"]
        if not args.frozen and split(digest) != "development":
            continue
        tasks.append((i, record, witness, pdfs / (digest + ".pdf"), xml))
    print(
        "PDFs",
        len(tasks),
        "native SHA-256",
        *[sha(Path(m.__file__)) for m in readers(args.baseline)],
        flush=True,
    )
    with ProcessPoolExecutor(args.jobs, initializer=initialize, initargs=(args.baseline,)) as pool:
        records = list(pool.map(measure_one, tasks))
    args.output.mkdir(exist_ok=True, parents=True)
    save(args.output / "per-paper.csv", records)
    summarize(args.output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="mode", required=True)
    replay = commands.add_parser("run")
    replay.add_argument("corpus", type=Path, help="Bundle containing corpus/files and jats")
    replay.add_argument("baseline", type=Path, help="Path to the unpacked baseline _native extension")
    replay.add_argument("output", type=Path)
    replay.add_argument("--jobs", type=int, default=4)
    replay.add_argument(
        "--frozen", action="store_true", help="Evaluate all documents, including held-out hashes"
    )
    stats = commands.add_parser("summarize")
    stats.add_argument("output", type=Path)
    cli = parser.parse_args()
    if cli.mode == "run":
        run(cli)
    else:
        summarize(cli.output)
