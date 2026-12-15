"""Build a local, indexed question bank and publish only coverage and fingerprints."""

import argparse
import csv
import gzip
import hashlib
import json
import sqlite3
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path

SOURCES = ("cad", "records", "visual", "office", "pdf", "sheets")


def normalized(text):
    return " ".join(unicodedata.normalize("NFKC", text).casefold().split())


def save(path, rows):
    with path.open("w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(rows)


def bundle(root, parts, dest, ledger):
    inventory = list(map(json.loads, (root / "manifest.jsonl").read_text().splitlines()))
    names = {v["file"] for v in inventory}
    if len(names) != len(inventory):
        raise ValueError("Duplicate inventory case")
    generated = defaultdict(list)
    for source in SOURCES:
        with gzip.open(parts / (source + ".jsonl.gz"), "rt") as stream:
            for line in stream:
                q = json.loads(line)
                if q["file"] not in names:
                    raise ValueError("Unknown file " + q["file"])
                if q["origin"] not in ("rule", "agent"):
                    raise ValueError(q["origin"])
                if not all(
                    isinstance(q.get(k), str) and q[k].strip()
                    for k in ("question", "answer", "kind", "locator")
                ):
                    raise ValueError((source, q["file"], "Empty question, answer, kind, or citation"))
                generated[q["file"]].append({**q, "source": source})
    dest.mkdir(exist_ok=True, parents=True)
    ledger.mkdir(exist_ok=True, parents=True)
    coverage = []
    kinds = Counter()
    excluded = Counter()
    dbfile = dest / "qa.sqlite"
    if dbfile.exists():
        raise ValueError("Choose a fresh output directory")
    db = sqlite3.connect(dbfile)
    db.executescript("""
    CREATE TABLE documents(file TEXT PRIMARY KEY, sha256 TEXT, format TEXT, cohort TEXT, questions INTEGER, agent INTEGER);
    CREATE TABLE qa(id TEXT PRIMARY KEY,file TEXT,origin TEXT,kind TEXT,question TEXT,answer TEXT,locator TEXT,metadata TEXT, FOREIGN KEY(file) REFERENCES documents(file));
    """)
    with gzip.GzipFile(str(dest / "questions.jsonl.gz"), "wb", compresslevel=6, mtime=0) as out:
        for f in inventory:
            name = f["file"]
            if hashlib.sha256((root / "files" / name).read_bytes()).hexdigest() != f["sha256"]:
                raise ValueError("Input changed " + name)
            selected = {}
            conflict = set()
            for q in sorted(generated[name], key=lambda r: r["origin"]):
                key = normalized(q["question"])
                if key in selected:
                    if normalized(q["answer"]) != normalized(selected[key]["answer"]):
                        conflict.add(key)
                    excluded["duplicate"] += 1
                    continue
                selected[key] = q
            for key in conflict:
                selected.pop(key)
                excluded["ambiguous"] += 1
            questions = list(selected.values())
            if len(questions) > 50:
                excluded["over_cap"] += len(questions) - 50
                questions = questions[:50]
            agents = sum(q["origin"] == "agent" for q in questions)
            gap_fills = sum(q["kind"].startswith("masked_") or q["kind"] == "cloze" for q in questions)
            negative = sum(q.get("scoring") == "negative_control" for q in questions)
            transferred = sum(q.get("source_jpeg") is not None and q["origin"] == "rule" for q in questions)
            db.execute(
                "INSERT INTO documents VALUES (?,?,?,?,?,?)",
                (name, f["sha256"], f["format"], f["group"], len(questions), agents),
            )
            checksum = hashlib.sha256()
            for q in questions:
                qid = hashlib.sha256((name + "\0" + q["question"]).encode()).hexdigest()
                result = {"id": qid, **q}
                encoded = (json.dumps(result, ensure_ascii=False, sort_keys=True) + "\n").encode()
                checksum.update(encoded)
                out.write(encoded)
                db.execute(
                    "INSERT INTO qa VALUES (?,?,?,?,?,?,?,?)",
                    (
                        qid,
                        name,
                        q["origin"],
                        q["kind"],
                        q["question"],
                        q["answer"],
                        q["locator"],
                        json.dumps(q, ensure_ascii=False, sort_keys=True),
                    ),
                )
                kinds[q["source"], q["origin"], q["kind"]] += 1
            coverage.append(
                {
                    "file": name,
                    "format": f["format"],
                    "cohort": f["group"],
                    "questions": len(questions),
                    "agent": agents,
                    "rule": len(questions) - agents,
                    "has_qa": int(bool(questions)),
                    "at_least_30": int(len(questions) >= 30),
                    "agent_30": int(agents >= 30),
                    "masked": gap_fills,
                    "without_masked_30": int(len(questions) - gap_fills >= 30),
                    "negative": negative,
                    "only_negative": int(bool(negative) and negative == len(questions)),
                    "transferred": transferred,
                    "zero": int(not questions),
                    "deficit": max(0, 30 - len(questions)),
                    "sha256_questions": checksum.hexdigest(),
                }
            )
    db.executescript(
        "CREATE INDEX by_file ON qa(file); CREATE INDEX by_origin ON qa(origin); CREATE INDEX by_kind ON qa(kind);"
    )
    db.commit()
    assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
    assert db.execute("SELECT COUNT(*) FROM qa").fetchone()[0] == sum(kinds.values())
    db.close()
    save(ledger / "coverage.csv", coverage)
    save(
        ledger / "kinds.csv",
        [{"source": s, "origin": o, "kind": k, "questions": n} for (s, o, k), n in sorted(kinds.items())],
    )
    rows = []
    for fmt in ["all", *sorted({f["format"] for f in inventory})]:
        group = [r for r in coverage if fmt == "all" or r["format"] == fmt]
        rows.append(
            {
                "format": fmt,
                "files": len(group),
                **{
                    k: sum(r[k] for r in group)
                    for k in (
                        "questions",
                        "agent",
                        "rule",
                        "has_qa",
                        "at_least_30",
                        "agent_30",
                        "masked",
                        "without_masked_30",
                        "negative",
                        "only_negative",
                        "transferred",
                        "zero",
                        "deficit",
                    )
                },
                "agent_files": sum(r["agent"] > 0 for r in group),
                "partial": sum(0 < r["questions"] < 30 for r in group),
            }
        )
    save(ledger / "formats.csv", rows)
    print("excluded", dict(excluded))
    print(rows[0])


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("root", "parts", "dest", "ledger"):
        cli.add_argument(key, type=Path)
    a = cli.parse_args()
    bundle(a.root, a.parts, a.dest, a.ledger)
