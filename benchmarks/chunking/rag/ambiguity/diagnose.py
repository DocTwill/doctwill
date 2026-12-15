"""Post-hoc source ambiguity audit of frozen vector retrieval receipts."""

import argparse
import csv
import gzip
import hashlib
import json
import re
import sqlite3
import unicodedata
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

import numpy as np

READERS = ("doctwill", "docling", "markitdown", "pymupdf4llm", "tika", "xberg")
EXPECTED_IDS = "e12609bf418f3d2f8fd0c1d5ec2ff4f27302b4e60a7b97557fe7e09375e901d8"
COHORTS = {
    "real": {
        "government",
        "papers",
        "original",
        "fresh",
        "blind",
        "validation",
        "outline",
        "workbooks",
        "holdout",
    },
    "fixture": {"earlier-grids", "merged", "matched", "field-controls", "aligned"},
    "mixed": {"rich", "additional", "domain", "converted"},
}


def normalize(text):
    return " ".join(unicodedata.normalize("NFKC", text).casefold().split())


def fingerprint(text):
    return hashlib.sha256(text.encode("utf8")).digest()


def cohort(source):
    for label, groups in COHORTS.items():
        if source in groups:
            return label
    raise ValueError(f"Unclassified cohort {source}")


def overlap(prompt, answer, file):
    q, a = normalize(prompt), normalize(answer)
    literal = a in q
    dense_a = "".join(c for c in a if c.isalnum())
    dense_q = "".join(c for c in q if c.isalnum())
    compact = len(dense_a) >= 3 and dense_a in dense_q
    explicit_id = file.casefold() in q or bool(re.search("[0-9a-f]{64}", q))
    return literal, compact, explicit_id


@dataclass(frozen=True)
class Item:
    uid: str
    file: str
    fmt: str
    cohort: str
    origin: str
    raw: bytes
    prompt: bytes
    answer: bytes
    flags: tuple


def load(bank, index):
    order = (index / "query-ids.txt").read_text().splitlines()
    ids = set(order)
    if (
        len(order) != 98705
        or len(ids) != len(order)
        or fingerprint("\n".join(sorted(ids)) + "\n").hex() != EXPECTED_IDS
    ):
        raise ValueError("Expected the frozen 98,705 unique query IDs")
    rows = {}
    seen = set()
    with sqlite3.connect(bank.resolve().as_uri() + "?mode=ro", uri=True) as db:
        for uid, file, fmt, source, origin, kind, q, a in db.execute(
            "SELECT q.id,q.file,d.format,d.cohort,q.origin,q.kind,q.question,q.answer "
            "FROM qa q INNER JOIN documents d ON q.file=d.file"
        ):
            if uid not in ids:
                continue
            text = normalize(q)
            signature = (file, fingerprint(text))
            if not text or not normalize(a) or signature in seen or uid in rows:
                raise ValueError("Repeated source/prompt or invalid normalized bank row")
            seen.add(signature)
            label = (
                "agent"
                if origin == "agent"
                else ("masked" if kind.startswith("masked_") or kind == "cloze" else "rule_direct")
            )
            rows[uid] = Item(
                uid,
                file,
                fmt,
                cohort(source),
                label,
                fingerprint(q),
                signature[1],
                fingerprint(normalize(a)),
                overlap(q, a, file),
            )
    if set(rows) != ids:
        raise ValueError("Missing QA rows")
    return [rows[uid] for uid in order]


def group(items, scope):
    """Form the equivalence classes before any cohort split or reader filter."""
    if scope not in ("format", "global"):
        raise ValueError(scope)
    keys = {}
    answers = defaultdict(set)
    raw = defaultdict(set)
    ids = []
    for item in items:
        key = (item.fmt if scope == "format" else "", item.prompt)
        code = keys.setdefault(key, len(keys))
        ids.append(code)
        answers[code].add(item.answer)
        raw[code].add(item.raw)
    group_id = np.array(ids, dtype=np.int32)
    sizes = np.bincount(group_id)
    answer_types = np.array([len(answers[i]) for i in range(len(keys))])
    raw_types = np.array([len(raw[i]) for i in range(len(keys))])
    return group_id, sizes, answer_types, raw_types


def partitions(items, scope):
    group_id, sizes, answers, raw = group(items, scope)
    classes = defaultdict(list)
    flagged = {x.prompt for x in items if any(x.flags)}
    for i, x in enumerate(items):
        for dim, name in [
            ("all", "all"),
            ("cohort", x.cohort),
            ("format", x.fmt),
            ("origin", x.origin),
            ("leak_screen", "flagged" if x.prompt in flagged else "clear"),
        ]:
            classes[dim, name].append(i)
    selected = sizes[group_id]
    duplicate = selected > 1
    categories = {
        "all": np.ones(len(items), dtype=bool),
        "unique": ~duplicate,
        "repeated": duplicate,
        "same_answer": duplicate & (answers[group_id] == 1),
        "conflicting": answers[group_id] > 1,
    }
    for (dim, name), indices in sorted(classes.items()):
        base = np.asarray(indices, dtype=np.int32)
        for cls, mask in categories.items():
            keep = base[mask[base]]
            if len(keep) == 0:
                continue
            yield dim, name, cls, keep, group_id[keep], sizes, raw


def parse_ranks(pair):
    if (
        not isinstance(pair, list)
        or len(pair) != 2
        or any(type(x) is not int or not 0 <= x <= 5 for x in pair)
    ):
        raise ValueError("Expected first file and answer ranks, 1..5 or 0 for a miss")
    a, b = pair
    if b and not (0 < a <= b):
        raise ValueError("A supported answer cannot rank ahead of the first correct source")
    return a, b


def receipts(items, index, reader):
    lookup = {x.uid: i for i, x in enumerate(items)}
    data = np.full((len(items), 6), -1, dtype=np.int8)
    folder = index / reader
    with gzip.open(folder / "per-query.jsonl.gz", "rt", encoding="utf8") as stream:
        for line in stream:
            r = json.loads(line)
            i = lookup.get(r["id"])
            if i is None or items[i].file != r["file"] or data[i, 0] != -1:
                raise ValueError("Unknown, wrong-file or repeated query receipt")
            data[i] = (*parse_ranks(r["format"]), *parse_ranks(r["global"]), *parse_ranks(r["oracle"]))
    expected = np.array([reader != "pymupdf4llm" or x.fmt == "pdf" for x in items])
    if not np.array_equal(data[:, 0] != -1, expected):
        raise ValueError(f"Incomplete query receipt coverage for {reader}")
    return data


def summarize(group_ids, ranks):
    """Weight each prompt equally and each distinct annotated file equally within a prompt."""
    unique, inverse, sizes = np.unique(group_ids, return_inverse=True, return_counts=True)
    n = len(unique)
    m = len(group_ids)
    if not n:
        raise ValueError("Empty cohort")
    metrics = {"questions": m, "prompts": n}
    for j, field in enumerate(("file5", "hit5", "oracle5")):
        hits = ranks[:, j] > 0
        per_prompt = np.bincount(inverse, weights=hits, minlength=n)
        metrics[field] = int(hits.sum())
        metrics["macro_" + field] = round(float(np.mean(per_prompt / sizes)), 8)
        if field == "hit5":
            metrics["prompts_all_targets_hit5"] = int((per_prompt == sizes).sum())
            metrics["prompts_any_target_hit5"] = int((per_prompt > 0).sum())
    return metrics


def diagnose(items, data, reader):
    for scope, start in (("format", 0), ("global", 2)):
        for dim, name, category, keep, group_ids, sizes, raw in partitions(items, scope):
            applicable = data[keep, 0] >= 0
            if not applicable.any():
                continue
            idx = keep[applicable]
            codes = group_ids[applicable]
            selected = data[idx][:, [start, start + 1, 5]]
            stats = summarize(codes, selected)
            groups = np.unique(codes)
            yield {
                "reader": reader,
                "scope": scope,
                "dimension": dim,
                "name": name,
                "ambiguity": category,
                **stats,
                "prompts_with_variants": int((raw[groups] > 1).sum()),
                "prompts_over_five_sources": int((sizes[groups] > 5).sum()),
                "max_sources": int(sizes[groups].max()),
            }


def exact_audit(items, data, reader):
    """Identical input text within a search scope cannot select two different files at one rank."""
    for scope, j in (("format", 0), ("global", 2)):
        groups = defaultdict(list)
        for x, rank in zip(items, data[:, j], strict=True):
            if rank >= 0:
                groups[x.raw, x.fmt if scope == "format" else ""].append(int(rank))
        shared = [g for g in groups.values() if len(g) > 1]
        collisions = sum(len({a for a in ranks if a}) != sum(a != 0 for a in ranks) for ranks in shared)
        yield {
            "reader": reader,
            "scope": scope,
            "exact_prompts": len(groups),
            "repeated_prompts": len(shared),
            "repeated_queries": sum(map(len, shared)),
            "max_target_hits_one_ranking": sum(min(len(g), 5) for g in shared),
            "rank_collisions": collisions,
        }


def reconcile(rows, path):
    """Independently reconcile original totals, never edit the upstream receipts."""
    by_key = {(r["scope"], r["dimension"], r["name"]): r for r in rows if r["ambiguity"] == "all"}
    checks = 0
    with path.open(newline="", encoding="utf8") as stream:
        for record in csv.DictReader(stream):
            scope = record["scope"]
            dim = "all" if record["name"] == "all" else record["dimension"]
            if dim not in {"all", "origin", "format"}:
                continue
            row = by_key[("format" if scope == "oracle" else scope, dim, record["name"])]
            if (
                row["questions"] != int(record["questions"])
                or row["oracle5" if scope == "oracle" else "hit5"] != int(record["hit5"])
                or (scope != "oracle" and row["file5"] != int(record["doc5"]))
            ):
                raise ValueError(f"Original score mismatch for {scope}, {dim}, {record['name']}")
            checks += 1
    if not checks:
        raise ValueError("No upstream measurements found")
    return checks


def write(path, rows):
    with path.open("w", encoding="utf8", newline="") as stream:
        w = csv.DictWriter(stream, fieldnames=list(rows[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(rows)


def run(bank, index, out, candidate):
    if candidate:
        marker = index.parent / "results8/retrieval.csv"
        if not marker.is_file() or not marker.stat().st_size:
            raise ValueError("Candidate retrieval is still pending")
    items = load(bank, index)
    report = []
    counts = []
    exact = []
    for reader in READERS + (("doctwill8",) if candidate else ()):
        values = receipts(items, index, reader)
        rows = list(diagnose(items, values, reader))
        checks = reconcile(rows, index / reader / "quality.csv")
        exact.extend(exact_audit(items, values, reader))
        print(reader, checks, flush=True)
        report.extend(rows)
        counts.append(
            {"reader": reader, "receipts": int((values[:, 0] >= 0).sum()), "upstream_rows_checked": checks}
        )
    out.mkdir(parents=True, exist_ok=True)
    write(out / "summary.csv", [r for r in report if r["dimension"] != "format"])
    write(out / "formats.csv", [r for r in report if r["dimension"] == "format"])
    write(out / "checks.csv", counts)
    write(out / "exact.csv", exact)
    flagged = {x.prompt for x in items if any(x.flags)}
    flags = {
        "id_set_sha256": EXPECTED_IDS,
        "questions": len(items),
        "files": len({x.file for x in items}),
        "answer_substring": sum(x.flags[0] for x in items),
        "answer_alphanumeric": sum(x.flags[1] for x in items),
        "source_hash": sum(x.flags[2] for x in items),
        "any_overlap": sum(any(x.flags) for x in items),
        "flagged_prompts": len(flagged),
        "flagged_rows": sum(x.prompt in flagged for x in items),
    }
    (out / "screen.json").write_text(json.dumps(flags, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("bank", type=Path)
    cli.add_argument("index", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--candidate", action="store_true")
    a = cli.parse_args()
    run(a.bank, a.index, a.out, a.candidate)
