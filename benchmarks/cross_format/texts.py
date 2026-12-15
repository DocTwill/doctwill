"""Deduplicate identical strings across budgets and formats before offline E5 inference."""

import argparse
import json
import zlib
from pathlib import Path


def dataset(root):
    for label in ["controlled", "real", "retry", "converted"]:
        if label == "retry" and not (root / "retry.json").is_file():
            continue
        for key in json.loads((root / (label + ".json")).read_text()):
            yield json.loads(zlib.decompress((root / "captured" / (key + ".z")).read_bytes()))


def prepare(root):
    texts = {}
    queries = {}
    for doc in dataset(root):
        for q in doc["queries"]:
            queries[q["q"]] = None
        for group in doc["chunks"].values():
            for text, index, _, _ in group:
                texts[text] = None
                texts[index] = None
    for role, values in [("queries", queries), ("passages", texts)]:
        print(role, len(values))
        (root / (role + ".json")).write_text(json.dumps(list(values), ensure_ascii=False))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    prepare(p.parse_args().root)
