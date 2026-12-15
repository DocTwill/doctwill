"""Prepare blind source-stratified local generation requests. Never send IDs for gold files or answers."""

import argparse
import gzip
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import READERS, digest, questions, rows

INSTRUCTION = "只根據所附片段回答，回傳最短答案與片段編號，證據不足就回答無法判定"


def supplemental(qs):
    # Cover suffixes with no direct agent question. Fix five distinct source
    # files when possible, by input digest. Keep this panel out of the primary.
    covered = {q["file"].split(".")[-1] for q in qs if q["origin"] == "agent"}
    seen = {}
    for q in qs:
        fmt = q["file"].split(".")[-1]
        if fmt in covered:
            continue
        files = seen.setdefault(fmt, {})
        if len(files) < 5:
            files.setdefault(q["file"], q["id"])
    return {qid for files in seen.values() for qid in files.values()}


def make(index, engine, qs, scope="format", extra=False):
    folder = index / engine
    ranking = np.load(folder / "rank.npz")
    docs = rows(folder / "documents.csv")
    owner = np.load(folder / "owners.npy")
    plan = []
    wanted = set()
    order = {}
    more = supplemental(qs)
    for i, idx in enumerate(ranking["query"]):
        q = qs[idx]
        if extra and q["id"] not in more:
            continue
        if not extra and q["origin"] != "agent":
            continue
        hits = [int(k) for k in ranking[scope][i, :3] if k >= 0]
        wanted.update(hits)
        n = order.get(q["file"], 0)
        order[q["file"]] = n + 1
        plan.append((q, hits, n))
    chunks = {}
    with gzip.open(folder / "passages.jsonl.gz", "rt") as src:
        for i, s in enumerate(src):
            if i in wanted:
                chunks[i] = json.loads(s)
    for q, hits, n in plan:
        # Quote the evidence as data. No conversation history or tools.
        excerpts = [chunks[h][:1600] for h in hits]
        message = json.dumps(
            {"問題": q["question"], "片段": [{"編號": j + 1, "內容": s} for j, s in enumerate(excerpts)]},
            ensure_ascii=False,
            separators=(",", ":"),
        )
        rid = digest((engine + "\0" + q["id"]).encode())
        request = {
            "id": rid,
            "messages": [{"role": "system", "content": INSTRUCTION}, {"role": "user", "content": message}],
        }
        local = {
            "id": rid,
            "engine": engine,
            "order": n,
            "question_id": q["id"],
            "format": q["file"].split(".")[-1],
            "documents": [docs[owner[h]]["file"] for h in hits],
            "positions": hits,
            "passages": excerpts,
        }
        yield request, local


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for k in ("root", "index", "dest"):
        cli.add_argument(k, type=Path)
    cli.add_argument("--engines", nargs="+", default=READERS)
    cli.add_argument("--supplement", action="store_true")
    cli.add_argument("--scope", choices=("format", "oracle", "global"), default="format")
    a = cli.parse_args()
    a.dest.mkdir(exist_ok=True, parents=True)
    qs = questions(a.root)
    pairs = []
    for engine in a.engines:
        pairs.extend(make(a.index, engine, qs, scope=a.scope, extra=a.supplement))
        print(engine, len(pairs), flush=True)
    pairs.sort(key=lambda r: (r[1]["order"], r[0]["id"]))
    with (a.dest / "control.jsonl").open("w") as ledger, (a.dest / "tasks.jsonl").open("w") as output:
        for request, meta in pairs:
            print(json.dumps(meta, ensure_ascii=False), file=ledger)
            print(json.dumps(request, ensure_ascii=False), file=output)
    for name, keep in (("primary", lambda m: m["order"] == 0), ("secondary", lambda m: m["order"] > 0)):
        with (a.dest / (name + ".jsonl")).open("w") as f:
            for request, meta in pairs:
                if keep(meta):
                    print(json.dumps(request, ensure_ascii=False), file=f)
