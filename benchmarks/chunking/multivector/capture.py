"""Build embeddings from source-only layer text. Keep labels and raw text in local scratch."""

import argparse
import hashlib
import json
import sys
from collections import defaultdict
from pathlib import Path

import doctwill

BASE = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(BASE / "cross_format"), str(BASE / "domain")]
from evaluate import hit
from fixtures import IMAGES, cases
from workbooks import probes


def read(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def capture(doc, data_only=False):
    chunks = []
    for record, (passage, _) in zip(doc.layered_records(), doc.records(), strict=True):
        p = record["packet"]
        if data_only and p["category"] != "data":
            continue
        ids = {v["id"] for k in ("evidence", "context_nodes") for v in p.get(k, ())}
        assert record["layers"][0]["text"] == passage
        assert all(v["source_ids"] and set(v["source_ids"]) <= ids for v in record["layers"])
        chunks.append(
            {
                "file": doc.sha256,
                "id": p["id"],
                "text": p["text"],
                "pages": sorted({v["page"] for v in p["evidence"] if "page" in v}),
                "headings": [
                    r["title"]
                    for r in p.get("context_nodes", [])
                    if r.get("kind") == "heading" and r.get("signal") != "source" and r.get("title")
                ],
                "layers": [(l["kind"], l["text"]) for l in record["layers"]],
            }
        )
    return chunks


def save(dest, group, name, chunks, questions):
    if not chunks or not questions:
        raise ValueError(name)
    print(group, name, len(chunks), sum(len(c["layers"]) for c in chunks), len(questions), flush=True)
    with (dest / (group + "_" + name + ".json")).open("w") as f:
        json.dump(
            {"group": group, "name": name, "chunks": chunks, "questions": questions}, f, ensure_ascii=False
        )


def targets(group, doc, chunks, q):
    return [
        i
        for i, c in enumerate(chunks)
        if hit({"sha": doc.sha256, "group": group}, q, (c["file"], c["text"], "", c["headings"], []), True)
    ]


def controlled(dest, images):
    groups = defaultdict(list)
    for doc in doctwill.ingest(BASE / "rules/matched.zip"):
        groups[Path(doc.path).suffix[1:]].append(doc)
    if images:
        for domain, _ in cases():
            for fmt in IMAGES:
                (doc,) = doctwill.ingest(images / (domain + "." + fmt), ocr="tesseract")
                groups[fmt].append(doc)
    for fmt, docs in groups.items():
        if len(docs) != 6:
            raise ValueError(fmt)
        chunks = [c for d in docs for c in capture(d)]
        questions = []
        for name, sets in cases():
            d = next(d for d in docs if Path(d.path).stem == name)
            for scope, labels in sets:
                for field, value in labels:
                    q = {"scope": scope, "field": field, "answer": value}
                    questions.append(
                        {
                            "query": f"What is the {field} value in {scope} {name}?",
                            "targets": targets("matched", d, chunks, q),
                        }
                    )
        save(dest, "ocr" if fmt in IMAGES else "matched", fmt, chunks, questions)


def books(dest, root):
    for r in read(BASE / "rules/public.jsonl"):
        p = root / r["file"]
        if hashlib.sha256(p.read_bytes()).hexdigest() != p.stem:
            raise ValueError(p.name)
        (doc,) = doctwill.ingest(p)
        chunks = capture(doc, data_only=True)
        questions = [
            {"query": q["query"], "targets": targets("workbooks", doc, chunks, q)} for q in probes(p)
        ]
        save(dest, "workbooks", p.name, chunks, questions)


def pdf(dest, root):
    import re

    manifest = read(BASE / "outline/manifest.jsonl")
    for item in manifest:
        if item["split"] == "qa":
            source = root / "files" / item["file"]
            if hashlib.sha256(source.read_bytes()).hexdigest() != item["sha256"]:
                raise ValueError(item)
            finance = read(source)
    for item in sorted(manifest, key=lambda v: v["split"] != "tw"):
        name = item["file"]
        tw = item["split"] == "tw"
        if not tw and not (item["split"] == "test" and name.endswith(("_10Q.pdf", "_EARNINGS.pdf"))):
            continue
        (d,) = doctwill.ingest(root / "files" / name)
        if d.sha256 != item["sha256"]:
            raise ValueError(name)
        chunks = capture(d)
        questions = []
        if tw:
            for q in read(BASE / "outline/taiwan.jsonl"):

                def match(term, text):
                    return re.search(
                        r"(?<![\da-zA-Z])" + re.escape(term) + r"(?![\da-zA-Z])", text, re.IGNORECASE
                    )

                accepted = [
                    i
                    for i, c in enumerate(chunks)
                    if q["page"] in c["pages"]
                    and match(q["field"], c["text"])
                    and match(q["code"], " ".join(c["headings"] + [c["text"]]))
                ]
                questions.append({"query": q["question"], "targets": accepted})
        else:
            for q in finance:
                if q["doc_name"] + ".pdf" != name:
                    continue
                pages = sorted({v["evidence_page_num"] + 1 for v in q["evidence"]})
                questions.append(
                    {
                        "query": q["question"],
                        "pages": pages,
                        "targets": [i for i, c in enumerate(chunks) if set(c["pages"]) & set(pages)],
                    }
                )
        save(dest, "tw" if tw else "finance", name, chunks, questions)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("dest", type=Path)
    cli.add_argument("--images", type=Path)
    cli.add_argument("--books", type=Path)
    cli.add_argument("--outline", type=Path)
    cli.add_argument("--controlled", action="store_true")
    a = cli.parse_args()
    a.dest.mkdir(exist_ok=True, parents=True)
    if a.outline:
        pdf(a.dest, a.outline)
    if a.books:
        books(a.dest, a.books)
    if a.controlled:
        controlled(a.dest, a.images)
