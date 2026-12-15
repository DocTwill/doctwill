"""Replay one public RAG call across every file, with no model, tuning or retries by the caller."""

import argparse
import csv
import hashlib
import inspect
import json
from collections import Counter
from concurrent.futures import ProcessPoolExecutor, as_completed
from pathlib import Path

import doctwill

BASE = Path(__file__).resolve().parents[1]


def entries(path):
    return list(map(json.loads, path.read_text().splitlines()))


def sources(root, extra=None):
    for group in ("government", "rich", "civil"):
        for r in entries(BASE / "complete/manifests" / (group + ".jsonl")):
            yield group, r["ext"], root / group / "files" / r["file"], r["sha256"]
    for r in entries(BASE / "complete/papers.jsonl"):
        if r["status"] == "ready":
            yield "papers", "pdf", root / "papers" / (r["id"] + ".pdf"), r["sha256"]
    if extra:
        for manifest in ("sources.jsonl", "markdown.jsonl"):
            for r in entries(BASE / "cross_format" / manifest):
                if r["set"] == "receipt":
                    continue
                p = extra / "public" / r["set"] / r["file"]
                yield "additional", p.suffix[1:], p, r["sha256"]
        decks = (BASE / "extraction/decks.txt").read_text().splitlines()
        if len(set(decks)) != 10:
            raise ValueError("Expected ten different source decks")
        for name in decks:
            p = extra / "slides" / (name + ".pps")
            yield "converted", "pps", p, hashlib.sha256(p.read_bytes()).hexdigest()
        originals = [
            v
            for v in entries(BASE / "cross_format/sources.jsonl")
            if v["set"] == "receipt" and v["file"].endswith(".jpg")
        ]
        codecs = ("avif", "bmp", "gif", "heic", "jpeg", "png", "tiff", "webp")
        if len(originals) != 24:
            raise ValueError("Expected 24 original receipts")
        for row in originals:
            raw = extra / "public/receipt" / row["file"]
            if hashlib.sha256(raw.read_bytes()).hexdigest() != row["sha256"]:
                raise ValueError("Receipt changed")
        for name in sorted(Path(row["file"]).stem + "." + ext for row in originals for ext in codecs):
            p = extra / "scans" / name
            yield "scans", p.suffix[1:], p, hashlib.sha256(p.read_bytes()).hexdigest()


def run(job):
    from doctwill._native import count_tokens

    size, (group, fmt, path, digest) = job
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise ValueError("Changed source " + path.name)
    fields = [
        "chunks",
        "empty",
        "uncited",
        "over",
        "peak",
        "warnings",
        "omitted_packets",
        "omitted_nodes",
        "clipped",
        "fragments",
        "incomplete",
        "distinct",
        "split",
        "missing_context",
    ]
    result = dict(
        group=group,
        format=fmt,
        sha256=digest,
        budget=size,
        status="exception",
        error="",
        **dict.fromkeys(fields, 0),
    )
    sizes = Counter()
    try:
        default = inspect.signature(doctwill.ingest).parameters["chunk_size"].default
        (doc,) = doctwill.ingest(path, **({} if size == default else {"chunk_size": size}))
        if doc.sha256 is not None and doc.sha256 != digest:
            raise AssertionError("incorrect digest")
        result.update(chunks=len(doc.chunks), warnings=len(doc.warnings))
        for text, packet in doc.records():
            n = count_tokens(text)
            result["peak"] = max(result["peak"], n)
            result["over"] += int(n > size)
            result["empty"] += not text.strip()
            result["uncited"] += not packet.get("evidence") or packet["document"]["sha256"] != digest
            sizes.update({e["id"] for e in packet["evidence"]})
            result["omitted_packets"] += bool(packet.get("context_omitted"))
            result["omitted_nodes"] += packet.get("context_omitted", 0)
            result["missing_context"] += "context_nodes" not in packet
            limits = packet.get("limitations", [])
            result["clipped"] += any(t.startswith("incomplete evidence") for t in limits)
            result["fragments"] += "partial record" in limits
            result["incomplete"] += bool(
                limits or packet.get("context_omitted") or "context_nodes" not in packet
            )
        result.update(status=doc.status, distinct=len(sizes), split=sum(v > 1 for v in sizes.values()))
    except Exception as exc:  # noqa: BLE001 - count failures escaping the public result contract
        result["error"] = type(exc).__name__
    return result


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--extra", type=Path)
    cli.add_argument("--jobs", type=int, default=4)
    cli.add_argument("--group", nargs="+")
    cli.add_argument("--sizes", type=int, nargs="+", default=[2048, 4096])
    args = cli.parse_args()
    cases = [job for job in sources(args.root, args.extra) if not args.group or job[0] in args.group]
    cases.sort(key=lambda job: job[2].stat().st_size, reverse=True)
    if not cases:
        raise ValueError("No inputs")
    with ProcessPoolExecutor(args.jobs) as pool:
        # Each candidate gets the exact same bytes in an independent public call.
        work = [pool.submit(run, (size, job)) for job in cases for size in args.sizes]
        results = []
        with args.out.with_suffix(".progress").open("w") as progress:
            for i, future in enumerate(as_completed(work), 1):
                result = future.result()
                results.append(result)
                progress.write(json.dumps(result) + "\n")
                if i % 100 == 0:
                    progress.flush()
                    print(i, flush=True)
    with args.out.open("w") as f:
        writer = csv.DictWriter(f, fieldnames=list(results[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(sorted(results, key=lambda r: (r["format"], r["sha256"], r["budget"])))
    print("documents", len(cases), "observations", len(results))
