"""Create independent text witnesses once for the full sweep, without looking at engine outputs."""

import argparse
import csv
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import zipfile
import zlib
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from lxml import html

BASE = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(BASE / "cross_format"), str(BASE / "realworld")]
os.environ.setdefault("CORPUS", str(BASE))
from real import alternative
from score import tokens
from sources import reference, spreadsheet

NON_TEXT = {"jpeg", "png", "tiff", "bmp", "gif", "heic", "avif", "webp", "dwg", "dxf", "dxfb"}


def raw(path, x, gov, fixed):
    ext = path.suffix[1:]
    if ext in ("html", "xhtml"):
        dom = html.fromstring(path.read_bytes(), parser=html.HTMLParser(encoding="utf-8", no_network=True))
        for node in dom.xpath("//style|//script|//head"):
            node.drop_tree()
        return dom.text_content()
    if ext == "xlsm":
        with zipfile.ZipFile(path) as z:
            return spreadsheet(z)[0]
    if ext in ("txt", "md", "eml", "odt", "odp", "tsv", "jsonl"):
        return alternative(path, x)
    if ext in ("rtf", "ppt", "pps"):
        if path.stem in fixed:
            src = fixed[path.stem]
            if src.suffix == ".pptx":
                return reference(src)[0]
            return alternative(src, x)
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp)
            subprocess.run(
                [
                    "soffice",
                    "-env:UserInstallation=" + (dest / "lo").as_uri(),
                    "--headless",
                    "--convert-to",
                    "pdf",
                    "--outdir",
                    tmp,
                    str(path),
                ],
                check=True,
                timeout=50,
                capture_output=True,
            )
            return reference(dest / (path.stem + ".pdf"))[0]
    return reference(path)[0]


def one(job):
    root, x, gov, fixed, dest, r = job
    path = root / "files" / r["file"]
    if hashlib.sha256(path.read_bytes()).hexdigest() != r["sha256"]:
        raise ValueError(path)
    result = {"file": r["file"], "reference": "not_text", "expected": 0, "hash": ""}
    if r["format"] in NON_TEXT:
        return result
    try:
        data = raw(path, x, gov, fixed).encode()
        n = len(tokens(data.decode(), False))
        if n:
            result.update(reference="ok", expected=n, hash=hashlib.sha256(data).hexdigest())
            (dest / (path.name + ".z")).write_bytes(zlib.compress(data, 1))
        else:
            result["reference"] = "empty"
    except Exception as exc:  # noqa: BLE001 - log unscorable sources
        result["reference"] = type(exc).__name__
    return result


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for arg in ("root", "extra", "gov", "dest"):
        cli.add_argument(arg, type=Path)
    cli.add_argument("--jobs", type=int, default=4)
    a = cli.parse_args()
    a.dest.mkdir(exist_ok=True, parents=True)
    cases = list(map(json.loads, (a.root / "manifest.jsonl").read_text().splitlines()))
    fixed = {}
    for r in map(json.loads, (BASE / "cross_format/sources.jsonl").read_text().splitlines()):
        if r["file"].endswith((".ppt", ".rtf")):
            p = a.extra / "public" / r["set"] / r["file"]
            if hashlib.sha256(p.read_bytes()).hexdigest() != r["sha256"]:
                raise ValueError(p)
            fixed[r["sha256"]] = p
    for p in (a.extra / "slides").glob("*.pps"):
        orig = a.gov / "files" / (p.stem + ".pptx")
        if hashlib.sha256(orig.read_bytes()).hexdigest() != p.stem:
            raise ValueError(orig)
        fixed[hashlib.sha256(p.read_bytes()).hexdigest()] = orig
    with (a.dest / "references.csv").open("w") as f, ProcessPoolExecutor(a.jobs) as pool:
        w = csv.DictWriter(f, fieldnames=["file", "reference", "expected", "hash"], lineterminator="\n")
        w.writeheader()
        for i, row in enumerate(
            pool.map(one, [(a.root, a.extra, a.gov, fixed, a.dest, r) for r in cases]), 1
        ):
            w.writerow(row)
            if i % 200 == 0:
                print(i, flush=True)
