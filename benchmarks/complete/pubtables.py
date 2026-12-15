"""Input inventory and paired-page annotations for the public PubTables-v2 test partition."""

import argparse
import concurrent.futures
import hashlib
import json
import re
import tarfile
import time
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import urlopen

SOURCE = (
    "https://huggingface.co/datasets/kensho/PubTables-v2/resolve/aa575e798cb00a296925e2086addb3e3fd9a1903/"
)
PARTS = {
    "cross-page-table-pairs": "cca5825f9e10e3be784393ba7f2d3e17314c76de1efd0c25b35fc063ce36a8ad",
    "tables": "dfd10e0dc4cb3e92d0f521e8a135e6e96094d8e90e130fb3fe25c9fa31b3a3de",
}
LIMIT = 12 << 20


def digest(data):
    return hashlib.sha256(data).hexdigest()


def annotations(folder, kind, download=False):
    name = f"PubTables-v2_Full-Documents_test_{kind}.tar.gz"
    path = folder / name
    if download and not path.exists():
        with urlopen(SOURCE + name, timeout=60) as resp:
            raw = resp.read(16 << 20)
        if digest(raw) != PARTS[kind]:
            raise ValueError("Changed annotation file")
        path.write_bytes(raw)
    if digest(path.read_bytes()) != PARTS[kind]:
        raise ValueError("Annotation hash mismatch")
    with tarfile.open(path, mode="r:gz") as archive:
        for member in archive:
            if member.isfile() and member.name.endswith(".json"):
                doc = Path(member.name).stem.split("_")[0]
                if not re.fullmatch("PMC[0-9]+", doc) or member.size > 64 << 20:
                    raise ValueError("Invalid test member")
                yield doc, json.load(archive.extractfile(member))


def fetch(job):
    folder, doc, expected = job
    path = folder / (doc + ".pdf")
    url = f"https://pmc-oa-opendata.s3.amazonaws.com/{doc}.1/{doc}.1.pdf"
    item = {"id": doc, "url": url}
    for attempt in range(2):
        try:
            if path.exists():
                data = path.read_bytes()
            else:
                with urlopen(url, timeout=28) as response:
                    if int(response.headers.get("Content-Length", 0)) > LIMIT:
                        return dict(item, status="size")
                    data = response.read(LIMIT + 1)
            if len(data) > LIMIT:
                return dict(item, status="size")
            if not data.startswith(b"%PDF-") or b"%%EOF" not in data[-8192:]:
                return dict(item, status="invalid")
            sha = digest(data)
            if expected and sha != expected:
                raise ValueError("Unexpected PDF digest " + doc)
            if not path.exists():
                path.write_bytes(data)
            return dict(item, status="ready", sha256=sha, bytes=len(data))
        except (OSError, TimeoutError) as e:
            error = "http-" + str(e.code) if isinstance(e, HTTPError) else type(e).__name__
            if attempt or error in ("http-403", "http-404"):
                return dict(item, status=error)
            time.sleep(2)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument(
        "--freeze", action="store_true", help="Maintainer only. Create a new inventory before parsing."
    )
    p.add_argument("--jobs", type=int, default=5)
    a = p.parse_args()
    a.root.mkdir(parents=True, exist_ok=True)
    ids = sorted(dict(annotations(a.root, "cross-page-table-pairs", True)))
    if len(ids) != 878:
        raise ValueError("Unexpected test split")
    next(annotations(a.root, "tables", True))
    if a.freeze:
        expected = {i: None for i in ids}
    else:
        manifest = Path(__file__).with_name("papers.jsonl")
        rows = [json.loads(line) for line in manifest.read_text().splitlines()]
        if [r["id"] for r in rows] != ids:
            raise ValueError("Missing test sources")
        expected = {r["id"]: r["sha256"] for r in rows if r["status"] == "ready"}
    path = a.root / ("inventory.jsonl" if a.freeze else "downloaded.jsonl")
    with path.open("w") as f, concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
        for n, row in enumerate(pool.map(fetch, [(a.root, doc, sha) for doc, sha in expected.items()]), 1):
            print(json.dumps(row, sort_keys=True), file=f, flush=True)
            if not a.freeze and row["status"] != "ready":
                raise ValueError(row)
            if n % 50 == 0:
                print(n, flush=True)
    print("completed", n)


if __name__ == "__main__":
    main()
