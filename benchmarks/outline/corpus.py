"""Pin original PDFs and isolate document-only graph capture from question scoring."""

import argparse
import hashlib
import json
import zlib
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from urllib.parse import quote
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parent
SHA = "cc39aeb4afdf33909ee1412188bf89035950c2eb"
BASE = "https://raw.githubusercontent.com/patronus-ai/financebench/" + SHA
MIG = "https://www.einvoice.nat.gov.tw/static/ptl/ein_upload/download/5340.pdf"
QA = "financebench_open_source.jsonl"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def split(company):
    return "dev" if int(sha(("outline-v1:" + company).encode()), 16) % 4 == 0 else "test"


def rows(path):
    return list(map(json.loads, path.read_text(encoding="utf-8").splitlines()))


def freeze(root):
    """Freeze membership by publisher identity only. All questions from the same issuer stay together."""
    questions = rows(root / "files" / QA)
    docs = {}
    for q in questions:
        name = q["doc_name"] + ".pdf"
        item = {"file": name, "split": split(q["company"]), "url": BASE + "/pdfs/" + quote(name)}
        assert docs.setdefault(name, item) == item
        assert all(e["doc_name"] == q["doc_name"] for e in q["evidence"])
    assert len(docs) == 84 and len(questions) == 150
    docs["twmig.pdf"] = {"file": "twmig.pdf", "split": "tw", "url": MIG}
    docs[QA] = {"file": QA, "split": "qa", "url": BASE + "/data/" + QA}
    for f, d in docs.items():
        data = (root / "files" / f).read_bytes()
        if f.endswith(".pdf"):
            assert data.startswith(b"%PDF-")
        d["sha256"] = sha(data)
    with (ROOT / "manifest.jsonl").open("x") as out:
        for name in sorted(docs):
            print(json.dumps(docs[name], sort_keys=True), file=out)


def verified(root, r):
    path = root / "files" / r["file"]
    if path.name != r["file"] or sha(path.read_bytes()) != r["sha256"]:
        raise ValueError(r["file"])
    return path


def fetch(root, r):
    dest = root / "files" / r["file"]
    if dest.name != r["file"]:
        raise ValueError("Bad source path")
    if not dest.exists():
        with urlopen(r["url"], timeout=90) as f:
            data = f.read()
        if sha(data) != r["sha256"]:
            raise ValueError("Publisher file has changed")
        dest.write_bytes(data)
    return verified(root, r)


def capture(job):
    import doctwill
    import pymupdf

    root, r = job
    path = verified(root, r)
    with pymupdf.open(path) as pdf:
        toc = pdf.get_toc()
        count = pdf.page_count
    graph = doctwill.read_layout(path)
    if graph.digest != r["sha256"]:
        raise ValueError("Graph digest mismatch")
    result = {"toc": toc, "pages": count, "graph": graph.to_dict()}
    (root / "graphs" / (path.stem + ".z")).write_bytes(
        zlib.compress(json.dumps(result, ensure_ascii=False).encode(), 1)
    )
    return count


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("action", choices=["fetch", "capture", "freeze"])
    p.add_argument("--jobs", type=int, default=2)
    args = p.parse_args()
    if args.action == "freeze":
        return freeze(args.root)
    manifest = rows(ROOT / "manifest.jsonl")
    if args.action == "fetch":
        (args.root / "files").mkdir(parents=True, exist_ok=True)
        for r in manifest:
            fetch(args.root, r)
    else:
        (args.root / "graphs").mkdir(parents=True, exist_ok=True)
        with ProcessPoolExecutor(args.jobs) as pool:
            print(sum(pool.map(capture, [(args.root, r) for r in manifest if r["split"] != "qa"])), "pages")


if __name__ == "__main__":
    main()
