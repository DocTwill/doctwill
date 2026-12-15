"""Check emitted HTML reference destinations independently using lxml.

Run: python benchmarks/extraction/xref_audit.py CROSS_ROOT DOMAIN_ROOT OUTPUT.csv
CROSS_ROOT/public/rfc contains the pinned RFC HTML files from cross_format/fetch.py.
DOMAIN_ROOT/{frozen,fresh} contains the domain/corpus.py sources. The audit
verifies each source hash, then requires a local href, one authored destination
and a matching alphanumeric label prefix in the independently parsed DOM.
Counts describe emitted edges, including repeated links, not exhaustive recall.
No model, OCR, network request or external resource resolution is used.
"""

import argparse
import csv
import hashlib
import json
import re
from collections import defaultdict
from pathlib import Path
from urllib.parse import unquote

import doctwill
from lxml import html

ROOT = Path(__file__).resolve().parents[1]


def key(text):
    display = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", text)
    return "".join(c for c in display.casefold() if c.isalnum())


def audit(path, sha):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != sha:
        raise ValueError("Changed source " + path.name)
    dom = html.fromstring(data, parser=html.HTMLParser(encoding="UTF-8", no_network=True))
    ids = defaultdict(list)
    links = set()
    for node in dom.iter():
        dest = node.get("id") or (node.get("name") if node.tag == "a" else None)
        if dest:
            ids[dest].append(node)
        if node.tag == "a" and node.get("href", "").startswith("#"):
            links.add(unquote(node.get("href")[1:]))
    graph = doctwill.read_layout(path)
    if graph.digest != sha:
        raise ValueError("Changed during audit")
    blocks = {b.id: b for b in graph.blocks}
    edges = matched = 0
    for e in graph.relations:
        if e["type"] != "xref":
            continue
        edges += 1
        dest = e["reference"]
        nodes = ids[dest]
        label = key(blocks[e["target"]].text)
        if (
            dest in links
            and len(nodes) == 1
            and label
            and key(nodes[0].text_content()).startswith(label)
            and e["mention"] in blocks[e["source"]].text
        ):
            matched += 1
    return path.name, sha, edges, matched


def inputs(cross, domain):
    for name, root in (("cross_format", cross / "public"), ("domain", domain)):
        for entry in map(json.loads, (ROOT / name / "sources.jsonl").read_text().splitlines()):
            path = root / entry["set"] / entry["file"]
            if path.suffix in (".html", ".xhtml") and (name == "domain" or entry["set"] == "rfc"):
                yield path, entry.get("sha256", path.stem)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("cross", type=Path)
    cli.add_argument("domain", type=Path)
    cli.add_argument("out", type=Path)
    a = cli.parse_args()
    rows = [audit(path, sha) for path, sha in inputs(a.cross, a.domain)]
    with a.out.open("w", newline="", encoding="utf8") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(("file", "sha256", "edges", "aligned"))
        w.writerows(rows)
    print(
        len(rows),
        "files,",
        sum(r[2] > 0 for r in rows),
        "with links,",
        sum(r[3] for r in rows),
        "aligned of",
        sum(r[2] for r in rows),
    )
