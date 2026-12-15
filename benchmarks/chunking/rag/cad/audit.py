"""Check the frozen proof ledger, derive per-file timing statistics and random-ranking references."""

import argparse
import csv
import gzip
import hashlib
import json
import math
import statistics
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from score import write


def random_hit(n, m, k):
    """Chance that a uniformly random set of k passages has at least one of m targets."""
    if not 0 <= m <= n or k < 0:
        raise ValueError((n, m, k))
    k = min(k, n)
    if n - m < k:
        return 1.0
    return 1.0 - math.prod((n - m - j) / (n - j) for j in range(k))


def stats(label, values):
    ordered = sorted(values)
    return {
        f"{label}_total_s": round(sum(ordered), 6) if ordered else "",
        f"{label}_median_ms": round(statistics.median(ordered) * 1000, 6) if ordered else "",
        f"{label}_p95_ms": round(ordered[math.ceil(len(ordered) * 0.95) - 1] * 1000, 6) if ordered else "",
    }


def timing(key, entries, seconds_per_query):
    active = [e for e in entries if e["status"] != "not_applicable"]
    row = {
        "reader": key[0],
        "representation": key[1],
        "format": key[2],
        "files": len(entries),
        "attempted_files": len(active),
        "nonempty_files": sum(e["n"] > 0 for e in active),
        "bank_questions": sum(e["q"] for e in entries),
        "searched_questions": sum(e["q"] for e in active if e["n"]),
    }
    stages = ("source", "prepare", "encode", "search")
    for stage in stages:
        row.update(stats(stage, [e[stage + "_s"] for e in active]))
    combined = [sum(e[stage + "_s"] for stage in stages) for e in active]
    row.update(stats("pipeline", combined))
    row.update(
        stats(
            "pipeline_with_query",
            [t + e["q"] * seconds_per_query for t, e in zip(combined, active, strict=True)],
        )
    )
    return row


def check(folder, out):
    with (out / "files.csv").open(newline="") as stream:
        files = {(r["reader"], r["representation"], r["file"]): r for r in csv.DictReader(stream)}
    with (out / "examples.csv").open(newline="") as stream:
        examples = defaultdict(list)
        for r in csv.DictReader(stream):
            examples[r["reader"], r["representation"], r["file"]].append(r)
    enc = json.loads((out / "encoder.json").read_text())
    summaries = defaultdict(list)
    chance = defaultdict(Counter)
    observed = defaultdict(Counter)
    sets = {}
    with (
        gzip.open(folder / "citations.jsonl.gz", "rt", encoding="utf8") as proof,
        gzip.open(folder / "rankings.jsonl.gz", "rt", encoding="utf8") as batches,
    ):
        for line in batches:
            batch = json.loads(line)
            name = batch["file"]
            view = (batch["reader"], batch["representation"])
            key = (*view, name)
            entry = files.pop(key)
            n = len(batch["passages"])
            ids = batch["qids"]
            if (
                ids != sets.setdefault(name, ids)
                or len(set(ids)) != len(ids)
                or len(ids) != int(entry["bank_questions"])
                or n != int(entry["passages"])
            ):
                raise ValueError(f"Changed passage or question set for {name}")
            ranks = dict(zip(ids, batch["ranks"], strict=True))
            for row in ranks.values():
                if len(row) != min(n, 5) or len(set(row)) != len(row) or any(not 0 <= i < n for i in row):
                    raise ValueError(f"Invalid retrieval ranks for {name}")
            size = int(entry["questions"])
            summary = Counter()
            checked = set()
            for _ in range(size):
                item = json.loads(next(proof))
                if (item["reader"], item["representation"], item["source"]) != key:
                    raise ValueError("Misaligned proof")
                qid = item["id"]
                if qid in checked or ranks[qid] != item["ranks"]:
                    raise ValueError(qid)
                checked.add(qid)
                links = set(item["linked"])
                if not set(item["linked_with_layer"]) <= links or any(not 0 <= i < n for i in links):
                    raise ValueError("Bad citation ordinals")
                if links and batch["status"] in {"raw_echo", "metadata_only"}:
                    raise ValueError("Raw or metadata text received semantic credit")
                summary["linked_evidence"] += bool(links)
                summary["linked_at_1"] += bool(links.intersection(ranks[qid][:1]))
                summary["linked_at_5"] += bool(links.intersection(ranks[qid]))
                summary["linked_with_layer"] += bool(item["linked_with_layer"])
                summary["random_at_1"] += random_hit(n, len(links), 1)
                summary["random_at_5"] += random_hit(n, len(links), 5)
            for field in ("linked_evidence", "linked_at_1", "linked_at_5", "linked_with_layer"):
                if summary[field] != int(entry[field]):
                    raise ValueError(f"Unreconciled {field} for {name}")
            for witness in examples.pop(key, []):
                text = batch["passages"][int(witness["passage_zero_based"])]
                if (
                    hashlib.sha256(text.encode()).hexdigest() != witness["passage_sha256"]
                    or witness["id"] not in checked
                ):
                    raise ValueError("Citation mismatch")
            summary["questions"] = size
            summary["nontrivial_questions"] = size if n > 5 else 0
            summary["nontrivial_at_5"] = summary["linked_at_5"] if n > 5 else 0
            for group in (entry["format"], "all"):
                index = (*view, group)
                chance[index].update(summary)
                observed[index]["files"] += 1
                observed[index]["eligible_files"] += bool(size)
                summaries[index].append(
                    {k: batch[k] for k in ("status", "source_s", "prepare_s", "encode_s", "search_s")}
                    | {"q": len(ids), "n": n}
                )
        if next(proof, None) or files or examples:
            raise ValueError("Trailing proof, missing files or unchecked samples")
    if len(sets) != enc["files"] or sum(map(len, sets.values())) != enc["queries"]:
        raise ValueError("Bank count changed")
    latency = [timing(k, v, enc["query_encode_s"] / enc["queries"]) for k, v in sorted(summaries.items())]
    write(out / "latency.csv", latency)
    rows = []
    for key, counts in sorted(chance.items()):
        row = {"reader": key[0], "representation": key[1], "format": key[2], **observed[key]}
        for field in (
            "questions",
            "linked_evidence",
            "linked_at_1",
            "linked_at_5",
            "linked_with_layer",
            "random_at_1",
            "random_at_5",
            "nontrivial_questions",
            "nontrivial_at_5",
        ):
            row[field] = round(counts[field], 6)
        rows.append(row)
    write(out / "random.csv", rows)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("rankings", type=Path)
    cli.add_argument("out", type=Path)
    args = cli.parse_args()
    check(args.rankings, args.out)
