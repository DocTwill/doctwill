"""End-to-end loader audit, including failed inputs and explicit local OCR recovery."""

import argparse
import csv
import hashlib
import json
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def records(path):
    return [json.loads(s) for s in path.read_text().splitlines()]


def readable(doc):
    # Image dimension markers and placeholders are not transcriptions.
    return any(
        b["kind"] != "image" and doc.content.encode()[b["start"] : b["end"]].strip() for b in doc.blocks
    )


def audit(path, language):
    import doctwill

    record = {"status": "error", "chars": 0, "partial": 0, "ocr": "", "error": ""}
    try:
        doc = doctwill.load(path)
        record["status"] = "ok" if readable(doc) else "empty"
        record["chars"] = len(doc.content.strip()) if record["status"] == "ok" else 0
        record["partial"] = int(bool(doc.metadata.get("incomplete")))
        if record["status"] == "empty" and language:
            try:
                ocr = doctwill.load(path, ocr="tesseract", languages=language)
                record["ocr"] = language if readable(ocr) else "empty"
                record["chars"] = len(ocr.content.strip()) if record["ocr"] == language else 0
                record["partial"] = int(bool(ocr.metadata.get("incomplete")))
            except Exception as exc:  # noqa: BLE001 - preserve all loader failures in the denominator
                record["ocr"] = "error"
                record["error"] = f"{type(exc).__name__} {str(exc)[:160]}"
    except Exception as exc:  # noqa: BLE001 - preserve all loader failures in the denominator
        record["error"] = f"{type(exc).__name__} {str(exc)[:160]}"
    return record


def one(job):
    group, path, sha, language = job
    data = hashlib.sha256(path.read_bytes()).hexdigest()
    if data != sha:
        raise ValueError("Changed input " + path.name)
    item = {"set": group, "sha256": data, "format": path.suffix[1:].lower()}
    try:
        proc = subprocess.run(
            [sys.executable, "-I", __file__, str(path), "--one", "--language", language],
            check=True,
            timeout=180,
            capture_output=True,
        )
        item.update(json.loads(proc.stdout))
    except (subprocess.SubprocessError, ValueError) as exc:
        item.update(status="worker_error", error=type(exc).__name__)
    return item


def inputs(args):
    here = Path(__file__).resolve().parents[1]
    for r in records(here / "accuracy/cad-inputs.jsonl"):
        yield "cad", args.cad / r["group"] / r["file"], r["sha256"], ""
    for r in records(here / "domain/sources.jsonl"):
        yield "domain", args.domain / r["set"] / r["file"], Path(r["file"]).stem, ""
    for r in records(here / "accuracy/lookup-inputs.jsonl"):
        yield "energy", args.cad / "holdout" / r["file"], Path(r["file"]).stem, ""
    for r in records(Path(__file__).with_name("sources.jsonl")):
        if r["set"] == "receipt" and r["file"].endswith(".json"):
            continue
        f = args.root / "public" / r["set"] / r["file"]
        yield r["set"], f, r["sha256"], "eng" if f.suffix == ".jpg" else ""
    corpus = records(args.corpus / "manifest.jsonl")
    if len(corpus) != 1000:
        raise ValueError("Expected the complete public corpus")
    for r in corpus:
        language = (
            "chi_tra+eng"
            if r["collection"] == "TW"
            else "cym+eng"
            if r["collection"] in {"UK", "GB"}
            else "eng"
        )
        yield "public", args.corpus / "files" / r["file"], r["sha256"], language if r["ext"] == "pdf" else ""


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    for flag in ("cad", "domain", "corpus", "output"):
        parser.add_argument("--" + flag, type=Path)
    parser.add_argument("--one", action="store_true")
    parser.add_argument("--language", default="")
    parser.add_argument("--jobs", type=int, default=4)
    args = parser.parse_args()
    if args.one:
        print(json.dumps(audit(args.root, args.language)))
    else:
        counts = Counter()
        with ThreadPoolExecutor(args.jobs) as pool, args.output.open("w") as f:
            w = csv.DictWriter(
                f,
                fieldnames=["set", "sha256", "format", "status", "chars", "partial", "ocr", "error"],
                lineterminator="\n",
            )
            w.writeheader()
            for i, r in enumerate(pool.map(one, inputs(args)), 1):
                w.writerow(r)
                counts[r["status"], r.get("ocr", "")] += 1
                if i % 100 == 0:
                    f.flush()
                    print(i, counts, flush=True)
        print(counts)
