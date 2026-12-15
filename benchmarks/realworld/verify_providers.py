"""Recheck generated live OCR receipts and write an anonymized summary. No API calls."""

import argparse
import csv
import hashlib
import json
from pathlib import Path

from provider_e2e import CASES, CASES_TO_RUN, MODELS, compact, fixture, score


def check(root):
    rows = []
    hashes = {}
    for name in MODELS:
        directory = root / name
        for case in CASES_TO_RUN:
            file = directory / (case + ".json")
            receipt = json.loads(file.read_text())
            body = file.with_suffix(".md").read_text()
            chunks = json.loads((directory / (case + "-chunks.json")).read_text())
            calls = receipt["attempts"]
            expected = len(CASES[case])
            data = fixture(case)
            digest = hashlib.sha256(data).hexdigest()
            png = calls[0]["png_sha256"]
            raw_count = sum(v in body for _, v in CASES[case])
            checks = score(case, body)
            pairs = sum(
                any(
                    compact(k) in compact(line) and compact(v) in compact(line)
                    for chunk in chunks
                    for line in chunk.splitlines()
                )
                for k, v in CASES[case]
            )
            if not (
                receipt["provider"] == name
                and receipt["case"] == case
                and receipt["sha256"] == digest
                and hashes.setdefault(case, png) == png
                and receipt["passed"]
                and receipt["cache_ok"]
                and receipt["transport_ok"]
                and checks["matched"] == receipt["matched"] == pairs == expected
                and receipt["routes"] == ["ocr"]
                and receipt["ocr"]["calls"] == 1
                and not receipt["incomplete"]
                and receipt["tokens"]["total_tokens"] > 0
                and calls
                and all(a.get("answered") for a in calls)
                and 0 < receipt["peak_tokens"] <= 256
            ):
                raise ValueError(f"Verify {name}/{case} against the recorded response")
            rows.append(
                {
                    "provider": name,
                    "model": receipt["model"],
                    "case": case,
                    "auth": receipt["auth"],
                    "pdf_sha256": digest,
                    "png_sha256": png,
                    "answered": len(calls),
                    "expected": expected,
                    "literal": raw_count,
                    "normalized": checks["matched"],
                    "contiguous_nfkc": checks["contiguous"],
                    "label_value_rows": pairs,
                    "cache_hit": receipt["cache_ok"],
                    "peak_chunk_tokens": receipt["peak_tokens"],
                    "seconds": receipt["elapsed_s"],
                    "input_tokens": receipt["tokens"]["input_tokens"],
                    "output_tokens": receipt["tokens"]["output_tokens"],
                }
            )
    return rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    rows = check(args.root)
    with args.dest.open("w", newline="", encoding="utf-8") as f:
        writer = csv.DictWriter(f, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    print(
        len(rows),
        "cases verified",
        sum(row["literal"] for row in rows),
        "literal",
        sum(row["label_value_rows"] for row in rows),
        "normalized in the expected row",
    )
