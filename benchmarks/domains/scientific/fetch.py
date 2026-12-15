"""Freeze independent JATS witnesses for the already-pinned original PDF corpus."""

import argparse
import hashlib
import json
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import urlopen

from lxml import etree

HERE = Path(__file__).resolve().parent
PDF = HERE.parents[1] / "complete/papers.jsonl"


def fetch(job):
    root, row = job
    pid = row["id"]
    url = row["url"].removesuffix(".pdf") + ".xml"
    f = root / (pid + ".xml")
    for i in range(3):
        try:
            if not f.exists():
                with urlopen(url, timeout=24) as response:
                    raw = response.read(12 << 20)
                if len(raw) >= 12 << 20:
                    raise ValueError("Oversize witness")
            else:
                raw = f.read_bytes()
            xml = etree.fromstring(raw, etree.XMLParser(resolve_entities=False, no_network=True))
            if xml.tag != "article":
                raise ValueError("Not JATS article")
            journal = xml.findtext("./front/journal-meta/journal-title-group/journal-title")
            if not f.exists():
                f.write_bytes(raw)
            return {
                "id": pid,
                "status": "ok",
                "journal": journal,
                "type": xml.get("article-type"),
                "sha256": hashlib.sha256(raw).hexdigest(),
            }
        except (OSError, ValueError, etree.XMLSyntaxError) as exc:
            if i == 2 or (isinstance(exc, HTTPError) and exc.code == 404):
                return {"id": pid, "status": type(exc).__name__}
            time.sleep(i + 1)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("--freeze", action="store_true")
    args = cli.parse_args()
    args.root.mkdir(exist_ok=True, parents=True)
    manifest = HERE / "witnesses.jsonl"
    sources = [row for row in map(json.loads, PDF.read_text().splitlines()) if row["status"] == "ready"]
    output = args.root / "observations.jsonl"
    with output.open("w") as f, ThreadPoolExecutor(8) as pool:
        for i, row in enumerate(pool.map(fetch, [(args.root, r) for r in sources]), 1):
            print(json.dumps(row, ensure_ascii=False), file=f, flush=True)
            if i % 100 == 0:
                print(i, flush=True)
    if args.freeze:
        with manifest.open("x") as target:
            target.write(output.read_text())
    if output.read_bytes() != manifest.read_bytes():
        raise ValueError("Changed independent witnesses")
