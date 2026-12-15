"""Use the reviewed JPEG answer set once. Explicitly mark byte-distinct re-encodings as transfers."""

import argparse
import gzip
import hashlib
import json
from collections import defaultdict
from pathlib import Path

import pillow_heif
from PIL import Image, ImageChops, ImageStat

HERE = Path(__file__).resolve().parent
pillow_heif.register_heif_opener()


def reviewed(extra):
    labels = defaultdict(list)
    for line in (HERE / "receipt-review.txt").read_text().splitlines():
        if not line.strip():
            continue
        key, locator, question, answer = line.split("|")
        labels[key].append((locator, question + "？", answer))
    sources = {}
    pins = {
        r["file"]: r["sha256"]
        for r in map(json.loads, (HERE.parent / "cross_format/sources.jsonl").read_text().splitlines())
        if r["set"] == "receipt"
    }
    for p in sorted((extra / "public/receipt").glob("*.jpg")):
        digest = hashlib.sha256(p.read_bytes()).hexdigest()
        if digest != pins[p.name]:
            raise ValueError(p)
        if p.stem in labels:
            sources[digest] = p
    if len(sources) != 22:
        raise ValueError("Expected 22 reviewed originals")
    derivatives = {}
    for p in (extra / "scans").iterdir():
        key = pins[p.stem + ".jpg"]
        derivatives[hashlib.sha256(p.read_bytes()).hexdigest()] = key
    return sources, derivatives, labels


def build(root, extra, qa):
    originals, variants, labels = reviewed(extra)
    with gzip.open(qa / "raster.jsonl.gz", "rt") as stream:
        for s in stream:
            q = json.loads(s)
            if q["file"].split(".")[0] not in variants:
                yield q
    for r in map(json.loads, (root / "manifest.jsonl").read_text().splitlines()):
        if r["sha256"] not in variants:
            continue
        source = variants[r["sha256"]]
        orig = originals[source]
        file = root / "files" / r["file"]
        if hashlib.sha256(file.read_bytes()).hexdigest() != r["sha256"]:
            raise ValueError(file)
        with Image.open(orig) as left, Image.open(file) as right:
            if left.size != right.size:
                raise ValueError("Dimensions changed")
            difference = ImageStat.Stat(ImageChops.difference(left.convert("L"), right.convert("L"))).mean[0]
        if difference > 6:
            raise ValueError((file, difference))
        for part, question, answer in labels[orig.stem]:
            yield {
                "file": r["file"],
                "kind": "receipt",
                "question": question,
                "answer": answer,
                "locator": "image/" + part,
                "origin": "agent" if source == r["sha256"] else "rule",
                "source_jpeg": source,
                "validation": "Agent reviewed original"
                if source == r["sha256"]
                else "Re-encoding transfer, no second manual review",
                "mean_luma_delta": round(difference, 5),
            }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("root", "extra", "qa"):
        cli.add_argument(key, type=Path)
    args = cli.parse_args()
    with gzip.open(args.qa / "visual.jsonl.gz", "wt") as output:
        for row in build(args.root, args.extra, args.qa):
            print(json.dumps(row, ensure_ascii=False), file=output)
