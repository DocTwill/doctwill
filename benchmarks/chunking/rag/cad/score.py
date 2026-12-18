"""Evaluate the saved rankings and linked fields. This step alone reads answers.

A ranking over new texts (rank.py --ledger) carries source.json: its split, files, texts and the DocTwill build. Then
OUT gets identity.json (benchmarks/identity.py) beside files.csv, for the page.
"""

import argparse
import csv
import gzip
import hashlib
import json
import sqlite3
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from capture import packed
from evidence import DIMENSIONS, Evidence, literal, probe
from rank import READERS, database

MEASURES = (
    "questions",
    "handle_cited",
    "field_present",
    "typed_evidence",
    "linked_evidence",
    "linked_at_1",
    "linked_at_5",
    "literal",
    "literal_only",
    "literal_at_1",
    "literal_at_5",
    "supplementary_questions",
    "linked_with_layer",
    "linked_with_layer_at_1",
    "linked_with_layer_at_5",
)
STATUS = ("text", "native", "raw_echo", "metadata_only", "empty", "error", "not_applicable")
TIME = ("source_s", "prepare_s", "encode_s", "search_s")


def write(path, rows):
    with path.open("w", encoding="utf8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def load_bank(bundle):
    with database(bundle) as db:
        rows = defaultdict(dict)
        inventory = defaultdict(Counter)
        layers = defaultdict(set)
        db.row_factory = sqlite3.Row
        for row in db.execute(
            "SELECT q.id,q.file,q.kind,q.locator,q.question,q.answer FROM qa q JOIN "
            "documents d ON d.file=q.file WHERE d.format IN ('dxf','dxfb','dwg') ORDER BY q.file,q.id"
        ):
            q = dict(row)
            t = probe(q)
            fmt = q["file"].split(".")[-1]
            inventory[fmt, q["kind"], int(t is not None)][q["file"]] += 1
            if t and q["kind"] == "layer":
                layers[q["file"], t.key].add(q["answer"])
            rows[q["file"]][q["id"]] = (q, t)
    coverage = [
        {
            "format": fmt,
            "dimension": kind,
            "in_handle_scope": inside,
            "files": len(files),
            "questions": sum(files.values()),
        }
        for (fmt, kind, inside), files in sorted(inventory.items())
    ]
    return rows, coverage, {k: next(iter(v)) for k, v in layers.items() if len(v) == 1}


def evaluate(q, target, passages, ranks, index, layer):
    cited, present, typed, linked, joint = index.match(q, target, layer)
    exact = literal(q)

    def found(i):
        return q["answer"] in passages[i] and exact.search(passages[i]) is not None

    ranked_literal = [found(i) for i in ranks]
    retained = any(ranked_literal) or any(found(i) for i in range(len(passages)))
    metrics = (
        1,
        cited,
        present,
        typed,
        bool(linked),
        bool(linked.intersection(ranks[:1])),
        bool(linked.intersection(ranks)),
        retained,
        retained and not linked,
        bool(ranked_literal and ranked_literal[0]),
        any(ranked_literal),
        bool(layer),
        bool(joint),
        bool(joint.intersection(ranks[:1])),
        bool(joint.intersection(ranks)),
    )
    return Counter(dict(zip(MEASURES, map(int, metrics), strict=True))), sorted(linked), sorted(joint)


def run(bundle, rankings, out):
    bank, coverage, layers = load_bank(bundle)
    made = None
    if (rankings / "source.json").exists():
        made = json.loads((rankings / "source.json").read_text())
        chosen = set(made["files"])
        bank = {f: q for f, q in bank.items() if f in chosen}
    out.mkdir(parents=True, exist_ok=True)
    write(out / "inventory.csv", coverage)
    totals = defaultdict(Counter)
    times = defaultdict(Counter)
    files = []
    examples = {}
    seen = set()
    with (
        gzip.open(rankings / "rankings.jsonl.gz", "rt", encoding="utf-8") as inputs,
        gzip.open(rankings / "citations.jsonl.gz", "wt", encoding="utf-8", compresslevel=1) as proof,
    ):
        for n, line in enumerate(inputs, 1):
            batch = json.loads(line)
            name = batch["file"]
            fmt = name.rsplit(".", 1)[1]
            key = (batch["reader"], batch["representation"], fmt)
            if (key, name) in seen or name not in bank or set(batch["qids"]) != set(bank[name]):
                raise ValueError(f"Inconsistent ranking for {name}")
            seen.add((key, name))
            passages = batch["passages"]
            status = batch["status"]
            if status not in STATUS:
                raise ValueError(status)
            qids = batch["qids"]
            runtime = times[key]
            runtime.update(
                {
                    "files": 1,
                    f"{status}_files": 1,
                    "partial_files": int(batch["partial"]),
                    "passages": len(passages),
                    "bank_questions": len(qids),
                    "searched_questions": len(qids) if passages else 0,
                    **{k: batch[k] for k in TIME},
                }
            )
            index = Evidence(passages, status)
            counts = defaultdict(Counter)
            for uid, ranks in zip(qids, batch["ranks"], strict=True):
                q, t = bank[name][uid]
                if t is None:
                    continue
                layer = layers.get((name, t.key)) if q["kind"] != "layer" else None
                metrics, linked, joint = evaluate(q, t, passages, ranks, index, layer)
                counts[q["kind"]].update(metrics)
                counts["all"].update(metrics)
                proof.write(
                    packed(
                        {
                            "id": uid,
                            "reader": key[0],
                            "representation": key[1],
                            "source": name,
                            "locator": q["locator"],
                            "ranks": ranks,
                            "linked": linked,
                            "linked_with_layer": joint,
                            "literal": metrics["literal"],
                        }
                    )
                    + "\n"
                )
                sample = (*key, q["kind"])
                if linked and sample not in examples:
                    i = linked[0]
                    examples[sample] = {
                        "reader": key[0],
                        "representation": key[1],
                        "format": fmt,
                        "dimension": q["kind"],
                        "id": uid,
                        "file": name,
                        "locator": q["locator"],
                        "layout": t.key[0],
                        "handle": t.key[1],
                        "type": t.key[2],
                        "field": t.field,
                        "passage_zero_based": i,
                        "passage_sha256": hashlib.sha256(passages[i].encode()).hexdigest(),
                        "layer_corroborated": int(i in joint),
                    }
            for dim in ("all", *DIMENSIONS):
                result = totals[(*key, dim)]
                result.update(counts[dim])
                result["eligible_files"] += int(bool(counts[dim]["questions"]))
            files.append(
                {
                    "reader": key[0],
                    "representation": key[1],
                    "format": fmt,
                    "file": name,
                    "status": status,
                    "partial": int(batch["partial"]),
                    "passages": len(passages),
                    "bank_questions": len(qids),
                    **{k: counts["all"][k] for k in MEASURES},
                }
            )
            if n % 700 == 0:
                print(f"scored {n} reader/file combinations", flush=True)
    if len(seen) != (len(READERS) + 1) * len(bank):
        raise ValueError("Incomplete reader matrix")
    summary = []
    runtime = []
    for key, t in sorted(times.items()):
        base = dict(zip(("reader", "representation", "format"), key, strict=True))
        base["files"] = t["files"]
        row = {
            **base,
            **{f"{s}_files": t[f"{s}_files"] for s in STATUS},
            "partial_files": t["partial_files"],
            "passages": t["passages"],
            "bank_questions": t["bank_questions"],
            "searched_questions": t["searched_questions"],
            **{k: round(t[k], 6) for k in TIME},
        }
        runtime.append(row)
        for dim in ("all", *DIMENSIONS):
            count = totals[(*key, dim)]
            summary.append(
                {
                    **base,
                    "dimension": dim,
                    "eligible_files": count["eligible_files"],
                    **{k: count[k] for k in MEASURES},
                    **row,
                }
            )
    write(out / "summary.csv", summary)
    write(out / "timing.csv", runtime)
    write(out / "files.csv", files)
    if examples:
        write(out / "examples.csv", [examples[k] for k in sorted(examples)])
    (out / "encoder.json").write_bytes((rankings / "encoder.json").read_bytes())
    if made is not None:
        sys.path.insert(0, str(Path(__file__).resolve().parents[3]))
        import identity

        identity.write(
            out,
            "cad/score.py",
            made["split"],
            made["files"],
            corpus=made["corpus"],
            texts=made["texts"],
            doctwill=made["doctwill"],
            versions={"doctwill": made["capture"].get("version")},
            references={
                "drawing questions": bundle / "bank/qa.sqlite"
            },  # "bank" is the facet bank of facets/run.py
            rows="files.csv",
        )


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("bundle", type=Path)
    cli.add_argument("rankings", type=Path)
    cli.add_argument("out", type=Path)
    a = cli.parse_args()
    run(a.bundle, a.rankings, a.out)
