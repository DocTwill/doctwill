"""Native extraction accuracy. The reference is selected before DocTwill is called."""

import argparse
import base64
import csv
import hashlib
import io
import json
import os
import subprocess
import sys
import zipfile
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from statistics import mean

import doctwill
import pillow_heif
from PIL import Image, ImageChops, ImageStat

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [
    str(Path(__file__).parent),
    str(ROOT / "realworld"),
    str(ROOT / "cross_format"),
    str(ROOT / "accuracy"),
]
os.environ.setdefault("CORPUS", str(ROOT))
from defaults import sources
from formats import IMAGES, supported_formats
from real import alternative
from score import tokens
from sources import reference, spreadsheet

pillow_heif.register_heif_opener()


def text_score(text, output):
    wanted = tokens(text, False)
    words = tokens(output, True)
    if not wanted:
        return None
    # Allow additional renderer labels. Sequence coverage is a separate constraint.
    w = Counter(wanted)
    got = Counter(words)
    matched = (w & got).total()
    triples = Counter(zip(wanted, wanted[1:], wanted[2:], strict=False))
    ordered = (triples & Counter(zip(words, words[1:], words[2:], strict=False))).total()
    return matched, w.total(), ordered, triples.total()


def witness(path, fmt, extra, gov):
    if fmt in ("txt", "md", "eml", "html", "odt", "odp", "rtf", "ppt", "tsv", "jsonl"):
        return alternative(path, extra)
    if fmt == "pps":
        p = gov / "files" / (path.stem + ".pptx")
        if hashlib.sha256(p.read_bytes()).hexdigest() != path.stem:
            raise ValueError("Deck changed")
        return reference(p)[0]
    if fmt == "xlsm":
        with zipfile.ZipFile(path) as z:
            return spreadsheet(z)[0]
    return reference(path)[0]


def pixels(doc, source):
    # Compare the same compressed bytes through independent decoders. Score every RGB channel.
    expected = source.width * source.height
    if len(doc.images) != 1:
        return 0, expected, None, None
    with Image.open(io.BytesIO(base64.b64decode(doc.images[0]["data"]))) as img:
        observed = img.convert("RGB")
    if observed.size != source.size:
        return 0, expected, None, None
    diff = ImageChops.difference(source, observed)
    x, y, z = diff.split()
    hist = ImageChops.lighter(x, ImageChops.lighter(y, z)).histogram()
    return sum(hist[:4]), expected, hist[0], round(mean(ImageStat.Stat(diff).mean), 5)


def audit(job):
    entry, extra, gov, oracle = job
    group, fmt, path, h = entry
    if hashlib.sha256(path.read_bytes()).hexdigest() != h:
        raise ValueError("File changed: " + path.name)
    unit = "pixels" if fmt in IMAGES else "geometry" if fmt in ("dxf", "dwg") else "tokens"
    rec = {"group": group, "format": fmt, "sha256": h, "unit": unit, "reference": "ok"}
    try:
        if unit == "pixels":
            with Image.open(path) as raster:
                ref = raster.convert("RGB")
        elif unit == "geometry":
            ref = json.loads(
                subprocess.check_output([oracle, str(path)], timeout=30, stderr=subprocess.DEVNULL)
            )
        else:
            ref = witness(path, fmt, extra, gov)
    except Exception as exc:  # noqa: BLE001 - no reference means no score
        rec["reference"] = type(exc).__name__
        ref = None
    try:
        doc = doctwill.load(path, extract_images=unit == "pixels")
        rec["read"] = "ok"
        rec["visible"] = int(bool(doc.content.strip()) if unit != "pixels" else bool(doc.images))
        rec["partial"] = int(bool(doc.metadata.get("incomplete")))
    except Exception as exc:  # noqa: BLE001 - retain failed sources in the denominator
        rec.update(read=type(exc).__name__, visible=0, partial=0)
        doc = None
    if ref is None:
        return rec
    if unit == "tokens":
        scores = text_score(ref, doc.content if doc else "")
        if not scores:
            rec["reference"] = "empty"
            return rec
        hit, n, order, t = scores
        rec.update(ordered=order, triples=t)
    elif unit == "geometry":
        import math

        from cad_audit import shapes

        if not ref:
            rec["reference"] = "empty"
            return rec
        actual = dict(shapes(doc.cad)) if doc and doc.cad else {}
        n = len(ref)
        hit = 0
        for handle, kind, layer, coordinates in ref:
            other = actual.get((handle, kind))
            if other and other[0] == layer and len(coordinates) == len(other[1]):
                hit += all(
                    len(a) == len(b)
                    and all(math.isclose(v, w, abs_tol=1e-6, rel_tol=1e-9) for v, w in zip(a, b, strict=True))
                    for a, b in zip(coordinates, other[1], strict=True)
                )
        rec["reported"] = len(actual)
    else:
        hit, n, exact, err = pixels(doc, ref) if doc else (0, ref.width * ref.height, 0, None)
        rec.update(exact_pixels=exact, mae=err)
    rec.update(matched=hit, expected=n, recall=round(hit / n, 8))
    return rec


def summary(rows):
    for ext in sorted(supported_formats()):
        group = [r for r in rows if r["format"] == ext]
        if not group:
            raise ValueError("Missing format " + ext)
        scored = [r for r in group if r.get("expected")]
        if not scored:
            raise ValueError("No independent reference available for " + ext)
        refs = sum(r["expected"] for r in scored)
        hits = sum(r["matched"] for r in scored)
        triples = sum(r.get("triples", 0) for r in scored)
        yield {
            "format": ext,
            "unit": group[0]["unit"],
            "files": len(group),
            "opened": sum(r["read"] == "ok" for r in group),
            "nonempty": sum(r["visible"] for r in group),
            "partial": sum(r["partial"] for r in group),
            "scorable": len(scored),
            "unscored": len(group) - len(scored),
            "matched": hits,
            "expected": refs,
            "mean_recall": round(mean(r["matched"] / r["expected"] for r in scored), 6),
            "micro_recall": round(hits / refs, 6),
            "full_recall": sum(r["matched"] == r["expected"] for r in scored),
            "order_recall": round(sum(r["ordered"] for r in scored) / triples, 6) if triples else "",
        }


def write(path, records):
    with path.open("w", newline="") as output:
        w = csv.DictWriter(
            output, fieldnames=list(dict.fromkeys(k for rec in records for k in rec)), lineterminator="\n"
        )
        w.writeheader()
        w.writerows(records)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("extra", type=Path)
    cli.add_argument("gov", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--jobs", type=int, default=4)
    cli.add_argument("--oracle", type=Path, default=Path("target/debug/doctwill-cad-oracle"))
    a = cli.parse_args()
    if not a.oracle.is_file():
        raise FileNotFoundError(a.oracle)
    a.out.mkdir(exist_ok=True, parents=True)
    items = list(sources(a.root, a.extra))
    with ProcessPoolExecutor(a.jobs) as pool:
        rows = []
        for i, r in enumerate(pool.map(audit, [(v, a.extra, a.gov, a.oracle.resolve()) for v in items]), 1):
            rows.append(r)
            if i % 100 == 0:
                print(i, flush=True)
    write(a.out / "files.csv", rows)
    write(a.out / "formats.csv", list(summary(rows)))
    print("Scored", len(rows), "inputs with", doctwill.__version__)
