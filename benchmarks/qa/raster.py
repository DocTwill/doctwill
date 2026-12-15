"""Independent source-image inspection. Machine-read candidates require verification."""

import argparse
import csv
import gzip
import hashlib
import io
import json
import re
import subprocess
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import pillow_heif
from PIL import Image

pillow_heif.register_heif_opener()

CODECS = {"webp", "tiff", "gif", "bmp", "jpeg", "png", "avif", "heic"}


def inspect(job):
    r, root, receipt = job
    src = root / "files" / r["file"]
    if hashlib.sha256(src.read_bytes()).hexdigest() != r["sha256"]:
        raise ValueError(src.name)
    with Image.open(src) as image:
        b = io.BytesIO()
        image.convert("RGB").save(b, format="PNG")
    output = subprocess.run(
        ["tesseract", "stdin", "stdout", "--psm", "6", "tsv"],
        input=b.getvalue(),
        timeout=45,
        capture_output=True,
        check=True,
    )
    rows = csv.DictReader(io.StringIO(output.stdout.decode()), delimiter="\t", quoting=csv.QUOTE_NONE)
    lines = {}
    for row in rows:
        if int(row["level"]) == 5 and row["text"].strip():
            key = tuple(row[k] for k in ("page_num", "block_num", "par_num", "line_num"))
            lines.setdefault(key, []).append(row)
    result = []
    log = []
    scope = ""

    def norm(v):
        return re.sub(r"[^a-z0-9]", "", v.lower())

    for parts in lines.values():
        s = " ".join(p["text"] for p in parts)
        left = min(int(p["left"]) for p in parts)
        top = min(int(p["top"]) for p in parts)
        right = max(int(p["left"]) + int(p["width"]) for p in parts)
        bottom = max(int(p["top"]) + int(p["height"]) for p in parts)
        box = f"pixels[{left},{top},{right},{bottom}]"
        log.append((box, s))
        if receipt:
            for key in ("company", "date", "total"):
                value = receipt.get(key)
                if not value or not norm(value) or norm(value) not in norm(s):
                    continue
                if key == "total" and (
                    "total" not in s.lower() or re.search(r"(?i)subtotal|before|exc[l.]|tax total", s)
                ):
                    continue
                if key == "total" and not re.search(r"(?<![0-9.])" + re.escape(value) + r"(?![0-9])", s):
                    continue
                prompts = {
                    "company": "Which business issued this receipt?",
                    "date": "What date is printed on the receipt?",
                    "total": "What final total appears on the receipt?",
                }
                result.append(
                    {
                        "file": src.name,
                        "kind": "receipt_" + key,
                        "question": prompts[key],
                        "answer": value,
                        "locator": box,
                        "origin": "rule",
                        "validation": "pixel OCR plus original SROIE annotation",
                    }
                )
        else:
            if s.lower().startswith("chapter "):
                scope = s
                continue
            match = re.fullmatch(r"([A-Za-z]+)\s+([0-9]{5})", s)
            if match and min(float(p["conf"]) for p in parts) >= 80:
                result.append(
                    {
                        "file": src.name,
                        "kind": "visual_field",
                        "question": ("In " + scope + ", " if scope else "")
                        + "what value is printed for "
                        + match[1]
                        + "?",
                        "answer": match[2],
                        "locator": box,
                        "origin": "rule",
                        "validation": "OCR candidate, not an independent OCR evaluation label",
                    }
                )
    counts = {}
    for item in result:
        counts[item["question"]] = counts.get(item["question"], 0) + 1
    return [r for r in result if counts[r["question"]] == 1], log


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("root", "extra", "dest"):
        cli.add_argument(key, type=Path)
    a = cli.parse_args()
    refs = {}
    for f in (a.extra / "scans").glob("*.*"):
        refs[hashlib.sha256(f.read_bytes()).hexdigest()] = json.loads(
            (a.extra / "public/receipt" / (f.stem + ".json")).read_text()
        )
    files = [
        r
        for r in map(json.loads, (a.root / "manifest.jsonl").read_text().splitlines())
        if r["format"] in CODECS
    ]
    with (
        ProcessPoolExecutor(4) as pool,
        gzip.open(a.dest / "raster.jsonl.gz", "wt") as f,
        (a.dest / "raster-audit.jsonl").open("w") as log,
    ):
        for r, (records, locations) in zip(
            files, pool.map(inspect, [(r, a.root, refs.get(r["sha256"])) for r in files]), strict=True
        ):
            for item in records:
                print(json.dumps(item, ensure_ascii=False), file=f)
            print(json.dumps({"file": r["file"], "lines": locations}), file=log)
