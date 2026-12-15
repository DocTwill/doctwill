"""Independent PDF value probes, evaluated at document and downstream chunk level.

Only count source occurrences present in both Poppler and PyMuPDF. These are
lexical witnesses, not a substitute for annotated questions or rendered pages.
"""

import argparse
import json
import re
import unicodedata
from collections import Counter
from html import unescape

from run import ROOT, files, read_output
from score import TAGS, lookup

NUMBER = r"(?:[0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)(?:\.[0-9]+)?"
PATTERNS = {
    "date": re.compile(
        r"(?<![0-9])(?:[0-9]{2,4}\s*年\s*[0-9]{1,2}\s*月\s*[0-9]{1,2}\s*日|(?:19|20)[0-9]{2}[-/][01]?[0-9][-/][0-3]?[0-9])(?![0-9])"
    ),
    "identifier": re.compile(r"(?<![0-9.,])[0-9]{7,}(?![0-9]|[.,][0-9])"),
    "percent": re.compile(r"(?<![0-9.,+−-])[+−-]?" + NUMBER + r"\s*%"),
    "currency": re.compile(r"(?<![0-9+−-])[+−-]?\s*[$£€¥]\s*[+−-]?" + NUMBER + r"(?![0-9]|[.,][0-9])"),
    "numbered_label": re.compile(
        r"(?<![\w.,])([0-9]{1,3})[ \t]+([A-Z][a-zA-Z’'-]+)[ \t]+([a-zA-Z][a-zA-Z’'-]+)\b"
    ),
}


def cleaned(text):
    return unicodedata.normalize("NFKC", text).replace("−", "-").replace("’", "'")


def extract(text, markup=False):
    if markup:
        text = unescape(TAGS.sub(" ", text)).replace("**", "")
    text = cleaned(text)
    return {
        name: Counter(re.sub(r"\s+", "", m[0]).casefold() for m in pattern.finditer(text))
        for name, pattern in PATTERNS.items()
    }


def oracle():
    import pymupdf

    docs = {}
    for entry in files("all"):
        if entry["ext"] != "pdf":
            continue
        name = entry["file"]
        with pymupdf.open(ROOT / "files" / name) as pdf:
            via_fitz = extract("\n".join(page.get_text() for page in pdf))
        via_poppler = extract(read_output("witness", name))
        docs[name] = {k: dict(via_poppler[k] & via_fitz[k]) for k in PATTERNS}
    return docs


def rendered(run, name, uploads):
    if uploads:
        # A claim cannot be formed by splicing text from two different chunks.
        results = {k: Counter() for k in PATTERNS}
        for chunk in json.loads(read_output(run, name)):
            for k, v in extract(chunk, True).items():
                results[k].update(v)
        return results
    return extract(read_output(run, name), True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("candidate")
    p.add_argument("--before", default="span")
    p.add_argument("--reference", default="reference010")
    p.add_argument("--uploads", action="store_true")
    p.add_argument(
        "--fail-on-loss", action="store_true", help="Fail on any previously retained occurrence going missing"
    )
    args = p.parse_args()
    source = ROOT / "evidence" / "pdf-facts.json"
    if not source.exists():
        source.write_text(json.dumps(oracle(), ensure_ascii=False))
    docs = json.loads(source.read_text())
    names = {r["file"] for r in files("all") if r["ext"] == "pdf"}
    if names != docs.keys():
        raise ValueError("Witnesses do not cover this manifest")
    runs = (args.reference, args.before, args.candidate)
    # An explicit failure is a measured miss, while a missing journal or
    # corrupt output is an incomplete benchmark and must still fail loudly.
    failures = {}
    for run in set(runs):
        statuses = lookup(run) if not args.uploads else {}
        failures[run] = {
            key
            for key, row in statuses.items()
            if row["status"] in {"error", "timeout", "memory_limit", "crash"}
        }
    records = []
    for name, claims in docs.items():
        if not any(claims.values()):
            continue
        readings = [
            extract("") if name in failures[tag] else rendered(tag, name, args.uploads) for tag in runs
        ]
        for kind, values in claims.items():
            for value, n in values.items():
                counts = [min(n, c[kind][value]) for c in readings]
                records.append([name, kind, value, n, *counts])
    dst = ROOT / (args.candidate + "-facts.json")
    dst.write_text(
        json.dumps(
            {"runs": runs, "fields": ["file", "kind", "key", "source", *runs], "rows": records},
            ensure_ascii=False,
        )
    )
    for k in PATTERNS:
        group = [r for r in records if r[1] == k]
        print(
            k,
            len({r[0] for r in group}),
            [sum(r[i] for r in group) for i in range(3, 7)],
            "gains/losses",
            sum(max(0, r[6] - r[5]) for r in group),
            sum(max(0, r[5] - r[6]) for r in group),
            flush=True,
        )
    if args.fail_on_loss and any(r[6] < r[5] for r in records):
        raise SystemExit(f"At least one value lost relative to {args.before}. Inspect {dst.name}")


if __name__ == "__main__":
    main()
