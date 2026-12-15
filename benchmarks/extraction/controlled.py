"""Check known relationships before and after chunking using only the shipped archive."""

import argparse
import csv
import hashlib
import re
import sys
import zipfile
from collections import Counter
from pathlib import Path

import doctwill
from doctwill._native import count_tokens

BENCH = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BENCH / "cross_format"))
from fixtures import SCOPES, cases
from formats import IMAGES, supported_formats

ARCHIVE = BENCH / "rules/matched.zip"


def facts(text, labels):
    """Use the last section before a field and the adjacent value, never bag-of-words."""
    scope = None
    words = re.findall(r"[a-zA-Z0-9]+", text)
    for i, word in enumerate(words):
        if word in SCOPES:
            scope = word
        elif word in labels:
            j = i + 1
            if words[j : j + 1] == ["Value"]:
                j += 1
            if j < len(words) and words[j].isdigit():
                yield scope, word, words[j]


def body(doc):
    if doc.cad is None:
        return doc.content
    raw = doc.content.encode()
    return "\n".join(
        block["source"]["layer"] + "\n" + raw[block["start"] : block["end"]].decode()
        for block in doc.blocks
        if block["source"]["type"] == "cad"
    )


def run():
    truth = {k: {(section, f, v) for section, rows in groups for f, v in rows} for k, groups in cases()}
    expected_files = {f"{k}.{ext}" for k in truth for ext in (supported_formats() - set(IMAGES)) | {"dxfb"}}
    with zipfile.ZipFile(ARCHIVE) as z:
        names = z.namelist()
        if set(names) != expected_files or len(names) != len(expected_files):
            raise ValueError("Unexpected test matrix")
        sums = {name: hashlib.sha256(z.read(name)).hexdigest() for name in names}
        for size in (0, 2048, 4096):
            found = Counter()
            if size:
                docs = doctwill.ingest(ARCHIVE, **({} if size == 4096 else {"chunk_size": size}))
                inputs = ((d.path, d) for d in docs)
            else:
                inputs = ((name, doctwill.load_bytes(name, z.read(name))) for name in names)
            for name, doc in inputs:
                found[name] += 1
                domain, fmt = name.split(".")
                labels = {field for _, field, _ in truth[domain]}
                if size:
                    if doc.sha256 != sums[name]:
                        raise ValueError(name)
                    texts = []
                    for text, packet in doc.records():
                        if (
                            not packet["evidence"]
                            or packet["document"]["sha256"] != sums[name]
                            or count_tokens(text) > size
                        ):
                            raise ValueError((name, size))
                        texts.append(text)
                else:
                    texts = [body(doc)]
                actual = {f for t in texts for f in facts(t, labels)}
                yield {
                    "industry": domain,
                    "format": fmt,
                    "stage": "ingest" if size else "load",
                    "token_limit": size or "",
                    "status": doc.status if size else "ok",
                    "expected": len(truth[domain]),
                    "matched": len(truth[domain] & actual),
                    "extra": len(actual - truth[domain]),
                }
            if found != Counter(names):
                raise ValueError("Dropped or repeated file")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path)
    records = list(run())
    with cli.parse_args().out.open("w") as target:
        w = csv.DictWriter(target, fieldnames=list(records[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(records)
    for limit in ("", 2048, 4096):
        group = [r for r in records if r["token_limit"] == limit]
        print(
            limit or "load",
            len(group),
            {k: sum(r[k] for r in group) for k in ["matched", "expected", "extra"]},
        )
