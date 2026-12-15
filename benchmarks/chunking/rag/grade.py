"""Grade returned answers separately from retrieval. Export counts and hashes, never prompts."""

import argparse
import hashlib
import json
import re
import statistics
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import norm, questions, save
from retrieve_score import clean_answer, token_f1

CITE = re.compile(
    r"""(?:[,，;；、\n]\s*(?:片段(?:編號)?\s*[:：]?\s*)?[\[【(（#]?|[\[【(（]\s*(?:片段\s*)?|[ \t]+片段\s*)([123])[\]】)）]?[。.]?\s*$"""
)


def decode(text):
    value = text.strip()
    if "無法判定" in value or "无法判定" in value or not value:
        return "", 0
    match = CITE.search(value)
    if not match:
        return value, 0
    return value[: match.start()].strip().rstrip("，,；;"), int(match[1])


def lines(p):
    with p.open(encoding="utf8") as f:
        return list(map(json.loads, f))


def grade(root, work, include):
    bank = {q["id"]: q for q in questions(root)}
    for candidate in ["base", "new", "known"] if include else ["base"]:
        part = work / "final" if candidate == "new" else work
        if candidate == "known":
            output = lines(work / "oracle/known-receipts.jsonl")
        elif candidate == "new":
            output = lines(part / "candidate-receipts.jsonl")
        else:
            output = lines(part / "blind/primary-receipts.jsonl") + lines(part / "extra/extra-receipts.jsonl")
        receipts = {r["id"]: r for r in output}
        assert len(receipts) == len(output) == {"base": 724, "new": 129, "known": 97}[candidate]
        ids = set()
        for which in ("oracle",) if candidate == "known" else ("blind", "extra"):
            tasks = lines(part / which / "primary.jsonl")
            meta = {r["id"]: r for r in lines(part / which / "control.jsonl") if r["order"] == 0}
            assert set(meta) == {r["id"] for r in tasks}
            for task in tasks:
                rid = task["id"]
                if rid in ids:
                    raise ValueError("Duplicate inference")
                ids.add(rid)
                record = meta[rid]
                q = bank[record["question_id"]]
                resp = receipts[rid]
                assert resp["model"] == "qwen3.8-flash-next-unsloth-ud-iq4_xs"
                text = resp["text"]
                answer, rank = decode(text)
                places = record["documents"]
                spans = record["passages"]
                assert json.loads(task["messages"][1]["content"])["問題"] == q["question"]
                assert [t["內容"] for t in json.loads(task["messages"][1]["content"])["片段"]] == spans
                target = " " + norm(q["answer"]) + " "
                evidence = [
                    i + 1
                    for i, (f, s) in enumerate(zip(places, spans, strict=True))
                    if f == q["file"] and target in " " + norm(s) + " "
                ]
                em = int(bool(answer) and clean_answer(answer) == clean_answer(q["answer"]))
                success = resp["finish"] == "stop"
                yield {
                    "panel": {"blind": "agent", "extra": "supplement", "oracle": "known"}[which],
                    "engine": record["engine"],
                    "format": record["format"],
                    "question_id": q["id"],
                    "model": resp["model"],
                    "finish": resp["finish"],
                    "response_sha256": hashlib.sha256(text.encode()).hexdigest(),
                    "inputs": len(places),
                    "evidence": int(bool(evidence)),
                    "valid": int(success),
                    "refused": int(not answer and success),
                    "em": em,
                    "f1": token_f1(answer, q["answer"]),
                    "cited": int(0 < rank <= len(places)),
                    "correct_citation": int(rank in evidence),
                    "grounded": int(rank in evidence and em),
                    "prompt_tokens": resp.get("usage", {}).get("prompt_tokens", 0),
                    "completion_tokens": resp.get("usage", {}).get("completion_tokens", 0),
                    "ms": resp["ms"],
                }
        assert ids == set(receipts)


def summary(items):
    groups = defaultdict(list)
    for row in items:
        for key in ("all", row["format"]):
            groups[row["panel"], row["engine"], key].append(row)
    for (panel, engine, fmt), group in sorted(groups.items()):
        times = [r["ms"] for r in group]
        yield {
            "panel": panel,
            "engine": engine,
            "format": fmt,
            "n": len(group),
            **{
                key: sum(r[key] for r in group)
                for key in (
                    "evidence",
                    "valid",
                    "refused",
                    "em",
                    "cited",
                    "correct_citation",
                    "grounded",
                    "prompt_tokens",
                    "completion_tokens",
                )
            },
            "f1": round(statistics.mean(r["f1"] for r in group), 6),
            "mean_ms": round(statistics.mean(times), 3),
            "median_ms": round(statistics.median(times), 3),
            "p95_ms": round(statistics.quantiles(times, n=100, method="inclusive")[94], 3)
            if len(times) > 1
            else "",
        }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("root", "work", "dest"):
        cli.add_argument(key, type=Path)
    cli.add_argument("--candidate", action="store_true")
    a = cli.parse_args()
    records = list(grade(a.root, a.work, a.candidate))
    a.dest.mkdir(parents=True, exist_ok=True)
    save(a.dest / "inferences.csv", records)
    save(a.dest / "generation.csv", list(summary(records)))
