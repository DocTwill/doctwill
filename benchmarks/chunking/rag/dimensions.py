"""Attribute the same ranked results to raw-source question types. No second search or answer tuning."""

import argparse
import gzip
import json
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import READERS, questions, rows, save


def breakdown(root, index, results):
    labels = {q["id"]: q for q in questions(root)}
    kinds = defaultdict(Counter)
    times = {
        (r["engine"], r["name"]): r
        for r in rows(results / "retrieval.csv")
        if r["scope"] == "format" and r["dimension"] == "format"
    }
    for engine in (*READERS, "doctwill8"):
        seen = set()
        with gzip.open(index / engine / "per-query.jsonl.gz", "rt") as f:
            for row in map(json.loads, f):
                item = labels[row["id"]]
                if row["id"] in seen or row["file"] != item["file"]:
                    raise ValueError("Repeated or missing source")
                seen.add(row["id"])
                suffix = item["file"].split(".")[-1]
                data = kinds[(engine, suffix, item["origin"], item["kind"])]
                for name in ("format", "oracle", "global"):
                    file_rank, rank = row[name]
                    data[name + "_file5"] += int(bool(file_rank))
                    data[name + "_hit1"] += int(rank == 1)
                    data[name + "_hit5"] += int(bool(rank))
                data.update(
                    questions=1, available=row["present"], exact=row["match"], grounded=row["grounded"]
                )
        expected = {key for key, q in labels.items() if engine != "pymupdf4llm" or q["file"].endswith(".pdf")}
        if expected != seen:
            raise ValueError(engine)
    return [
        {
            "engine": e,
            "format": f,
            "origin": o,
            "kind": k,
            **v,
            "format_batch_ms_per_query": times[e, f]["search_ms_per_query"],
        }
        for (e, f, o, k), v in sorted(kinds.items())
    ]


def combine(dest, index):
    rows_all = rows(dest / "candidate-summary.csv") + rows(
        Path(__file__).resolve().parents[2] / "comparison/results/full-summary.csv"
    )
    costs = {(r["engine"], r["format"]): r for r in rows(dest / "costs.csv")}
    retrieval = {
        (r["engine"], r["name"], r["scope"]): r
        for r in rows(dest / "retrieval.csv")
        if r["dimension"] == "format"
    }
    answers = {
        (r["engine"], r["format"]): r
        for r in rows(dest / "generation.csv")
        if r["panel"] != "known" and r["format"] != "all"
    }
    for summary in rows_all:
        if summary["cohort"] != "format":
            continue
        e, f = summary["engine"], summary["key"]
        cost = costs.get((e, f), {})
        rag = retrieval.get((e, f, "format"), {})
        gen = answers.get((e, f), {})
        if rag and (not cost or int(cost["queries"]) != int(rag["questions"])):
            raise ValueError("Coverage mismatch")
        if gen and not rag:
            raise ValueError("Generation missing retrieval cohort")
        row = {
            "engine": e,
            "format": f,
            "environment": "macOS" if e == "doctwill8" else "EC2",
            **{k: v for k, v in summary.items() if k not in ("cohort", "key", "engine")},
            **{
                k: cost.get(k, "")
                for k in (
                    "chunks",
                    "with_chunks",
                    "vector_bytes",
                    "decode_chunk_ms",
                    "index_embedding_s",
                    "query_embedding_s",
                )
            },
            "qa": rag.get("questions", ""),
            "available": rag.get("available", ""),
            **{
                mode + "_" + k: retrieval.get((e, f, mode), {}).get(k, "")
                for mode in ("format", "global", "oracle")
                for k in ("doc5", "hit1", "hit3", "hit5", "mrr5", "search_ms_per_query")
            },
            **{k: rag.get(k, "") for k in ("em", "supported_em", "extract_f1", "extract_ms_per_query")},
            **{
                "gen_" + k: gen.get(k, "")
                for k in ("panel", "n", "evidence", "em", "grounded", "refused", "f1", "median_ms", "p95_ms")
            },
        }
        if not int(row["attempted"]):
            state = "out_of_scope"
        elif f in ("dwg", "dxf", "dxfb"):
            state = "see_cad"
        elif f in ("webp", "bmp", "png", "jpeg", "avif", "heic", "gif", "tiff"):
            state = "ocr_control"
        elif not int(row["scorable"]):
            state = "no_text_reference"
        elif not rag:
            state = "no_eligible_question"
        else:
            state = "measured"
        row["rag_status"] = state
        yield row


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for k in ("root", "index", "dest"):
        cli.add_argument(k, type=Path)
    a = cli.parse_args()
    save(a.dest / "question-types.csv", breakdown(a.root, a.index, a.dest))
    save(a.dest / "matrix.csv", list(combine(a.dest, a.index)))
