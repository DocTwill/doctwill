"""Fetch the optional, checksum-pinned public workbook set. No document is uploaded."""

import argparse
import hashlib
import json
from pathlib import Path
from urllib.request import urlopen

HERE = Path(__file__).resolve().parent


def sources(root, *, download=False):
    if download:
        root.mkdir(parents=True, exist_ok=True)
    for line in (HERE / "public.jsonl").read_text().splitlines():
        r = json.loads(line)
        f = root / r["file"]
        if f.name != r["file"] or not r["url"].startswith("https://"):
            raise ValueError("Invalid manifest entry")
        if not f.exists() and download:
            with urlopen(r["url"], timeout=90) as stream:
                raw = stream.read(r["bytes"] + 1)
            if len(raw) != r["bytes"] or hashlib.sha256(raw).hexdigest() != f.stem:
                raise ValueError("Changed file " + f.name)
            f.write_bytes(raw)
        if not f.exists() or hashlib.sha256(f.read_bytes()).hexdigest() != f.stem:
            raise ValueError("Missing or changed file " + f.name)
        yield f


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    files = list(sources(p.parse_args().root, download=True))
    print("Verified", len(files), "workbooks")
