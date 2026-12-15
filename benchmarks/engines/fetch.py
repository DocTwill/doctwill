"""Retrieve only allow-listed public documents and require the exact frozen hashes."""

import argparse
import hashlib
import json
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("files", type=Path)
    p.add_argument("--merged", action="store_true", help="Fetch only the public Office merge corpus")
    args = p.parse_args()
    args.files.mkdir(parents=True, exist_ok=True)
    os.environ["CORPUS"] = str(args.files.parent)
    sys.path.insert(0, str(HERE.parent / "realworld"))
    from collect import fetch, safe

    missing = []
    count = 0
    for name in ("merged/public",) if args.merged else ("public", "warmup"):
        for row in map(json.loads, (HERE / (name + ".jsonl")).read_text().splitlines()):
            count += 1
            digest = row["sha256"]
            path = args.files / row["file"]
            if path.parent != args.files or path.name != digest + "." + row["ext"] or not safe(row["url"]):
                raise ValueError("Invalid source in manifest")
            if path.exists():
                if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
                    raise ValueError(f"Local input changed: {path.name}")
                continue
            _, body = fetch(row)
            if not body or hashlib.sha256(body).hexdigest() != digest:
                missing.append(path.name)
                continue
            with path.open("xb") as out:
                out.write(body)
    if missing:
        raise SystemExit(f"Missing or changed sources. No substitutions were made. {missing}")
    print(f"Verified all {count} inputs.")


if __name__ == "__main__":
    main()
