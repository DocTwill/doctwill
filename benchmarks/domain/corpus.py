"""Freeze file identities and validate separate documents in isolated Python workers."""

import argparse
import csv
import hashlib
import json
import subprocess
import sys
from collections import Counter
from pathlib import Path
from urllib.parse import urlsplit
from urllib.request import urlopen

HERE = Path(__file__).resolve().parent


def fetch(path, record):
    source = urlsplit(record["url"])
    if source.scheme != "https" or source.netloc not in {
        "raw.githubusercontent.com",
        "arxiv.org",
        "www.legislation.gov.uk",
        "www.rfc-editor.org",
    }:
        raise ValueError("Unexpected origin")
    if record["size"] > 32 << 20:
        raise ValueError("Unexpected download size")
    with urlopen(record["url"], timeout=45) as r:
        data = r.read(record["size"] + 1)
    if len(data) != record["size"] or hashlib.sha256(data).hexdigest() != path.stem:
        raise ValueError(f"Source changed for {path.name}")
    with path.open("xb") as dest:
        dest.write(data)


def check(path):
    import doctwill

    sheet = path.suffix in (".xlsx", ".xlsm")
    options = {"include_workflows": True} if sheet else {}
    doc = doctwill.load(path, **options)
    graph = doctwill.read_layout(path, **options)
    chunks = graph.chunks(512)
    ids = {b.id for b in graph.blocks}
    wf = doc.metadata.get("workflows", {})
    return {
        "status": "ok" if doc.content.strip() and chunks else "empty",
        "chunks": len(chunks),
        "over_budget": sum(len(c.text) > 512 for c in chunks),
        "uncited": sum(not c.sources or not c.block_ids or not set(c.block_ids) <= ids for c in chunks),
        "dangling": sum(e["source"] not in ids or e["target"] not in ids for e in graph.relations),
        "warnings": len(doc.warnings),
        "partial": int(bool(doc.metadata.get("incomplete") or wf.get("partial"))),
        "tables": len(doc.tables),
        "sheets": len(doc.metadata.get("sheet_names", [])),
        "vba": wf.get("vba", ""),
        "procedures": len(wf.get("procedures", [])),
        "controls": len(wf.get("controls", [])),
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("mode", choices=["fetch", "audit", "one"])
    args = p.parse_args()
    if args.mode == "one":
        print(json.dumps(check(args.root)))
        return
    records = list(map(json.loads, (HERE / "sources.jsonl").read_text().splitlines()))
    if len({r["file"].split(".")[0] for r in records}) != len(records):
        raise ValueError("duplicate input")
    results = []
    for record in records:
        path = args.root / record["set"] / record["file"]
        if path.name != record["file"] or record["set"] not in {"frozen", "fresh"}:
            raise ValueError("Invalid path")
        if args.mode == "fetch" and not path.exists():
            path.parent.mkdir(parents=True, exist_ok=True)
            fetch(path, record)
        if hashlib.sha256(path.read_bytes()).hexdigest() != path.stem:
            raise ValueError(f"Input changed: {path.name}")
        if args.mode == "audit":
            try:
                r = subprocess.run(
                    [sys.executable, "-I", __file__, str(path), "one"],
                    capture_output=True,
                    timeout=50,
                    check=True,
                )
                result = json.loads(r.stdout)
            except (subprocess.SubprocessError, ValueError) as error:
                result = {"status": type(error).__name__}
            results.append({"set": record["set"], "file": path.name, **result})
    if results:
        with (args.root / "coverage.csv").open("w", newline="") as stream:
            writer = csv.DictWriter(
                stream, fieldnames=dict.fromkeys(k for r in results for k in r), lineterminator="\n"
            )
            writer.writeheader()
            writer.writerows(results)
        print(Counter(r["status"] for r in results))


if __name__ == "__main__":
    main()
