"""Evaluate the original PDF. JATS is visible only to the independent scorer."""

import argparse
import csv
import hashlib
import json
import re
import time
import unicodedata
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from lxml import etree

HERE = Path(__file__).resolve().parent
JOURNALS = {
    "Journal of Clinical Medicine",
    "International Journal of Molecular Sciences",
    "Nutrients",
    "Cancers",
    "Sensors",
    "Sensors (Basel, Switzerland)",
}
WORD = re.compile(r"[^\W_]+", re.UNICODE)
NUMBER = re.compile(r"(?<![\w.])[-+]?(?:\d+\.\d+|\d+)(?:[eE][+-]?\d+)?%?(?!\w)")


def clean(text):
    return re.sub(
        r"(?<=\d),(?=\d{3}\b)", "", unicodedata.normalize("NFKC", text).replace("−", "-").casefold()
    )


def words(text):
    return WORD.findall(clean(text))


def contents(node):
    return "".join(node.itertext())


def text_span(text):
    return " " + " ".join(words(text)) + " "


def measure(text, xml):
    root = etree.parse(str(xml), etree.XMLParser(resolve_entities=False, no_network=True))
    body = root.find("body")
    if body is None:
        raise ValueError("No body")
    plain = "\n".join(
        contents(p)
        for p in body.xpath(".//p[not(ancestor::table-wrap or ancestor::fig or ancestor::ref-list)]")
    )
    dest = text_span(text)
    score = {}
    for name, pattern, src, out in (("word", WORD, plain, text), ("numeric", NUMBER, plain, text)):
        expected = Counter(pattern.findall(clean(src)))
        found = Counter(pattern.findall(clean(out)))
        score[name + "_expected"] = expected.total()
        score[name + "_matched"] = (found & expected).total()
    title = root.find("./front/article-meta/title-group/article-title")
    # Some publishers place cited floats after the back matter, outside body.
    nodes = {
        "title": [title] if title is not None else [],
        "section": body.xpath(".//sec/title"),
        "figure": root.xpath("/article/body//fig/caption | /article/floats-group//fig/caption"),
        "table": root.xpath("/article/body//table-wrap/caption | /article/floats-group//table-wrap/caption"),
    }
    questions = []
    for kind, items in nodes.items():
        gold = [words(contents(node)) for node in items]
        gold = [s for s in gold if s]
        score[kind + "_expected"] = len(gold)
        score[kind + "_matched"] = sum(" " + " ".join(t[:12]) + " " in dest for t in gold)
        if kind in ("figure", "table"):
            for tokens in gold:
                if len(tokens) >= 12:
                    questions.append((" ".join(tokens[:6]), " ".join(tokens[:12]), kind))
    # Require every populated field in the source row in its authored order.
    rows = []
    for tr in root.xpath("/article/body//table-wrap//tr | /article/floats-group//table-wrap//tr"):
        vals = [words(contents(v)) for v in tr.xpath("./td") if contents(v).strip()]
        if len(vals) >= 3 and sum(map(len, vals)) >= 5 and any(any(w.isdigit() for w in v) for v in vals):
            rows.append(" " + " ".join(w for group in vals for w in group) + " ")
    score["row_expected"] = len(rows)
    score["row_matched"] = sum(row in dest for row in rows)
    # Visible mentions only. The all-words match is not credit for a graph link.
    mentions = [words(contents(n)) for n in body.xpath('.//p/xref[@ref-type="fig" or @ref-type="table"]')]
    mentions = [v for v in mentions if len(v) >= 2]
    score["mention_expected"] = len(mentions)
    score["mention_matched"] = sum(" " + " ".join(v) + " " in dest for v in mentions)
    return score, questions


def inputs(pdfs, jats):
    manifest = HERE.parents[1] / "complete/papers.jsonl"
    refs = list(map(json.loads, (HERE / "witnesses.jsonl").read_text().splitlines()))
    files = [r for r in map(json.loads, manifest.read_text().splitlines()) if r["status"] == "ready"]
    for f, w in zip(files, refs, strict=True):
        assert f["id"] == w["id"]
        yield f, w, pdfs / (f["id"] + ".pdf"), jats / (f["id"] + ".xml")


def run(job):
    import doctwill  # The scoring functions above also run in environments without a reader

    (f, w, pdf, xml), dense = job
    digest = f["sha256"]
    if hashlib.sha256(pdf.read_bytes()).hexdigest() != digest:
        raise ValueError(f["id"])
    scie = w.get("journal") in JOURNALS
    record = {
        "id": f["id"],
        "sha256": digest,
        "scie": int(scie),
        "read": "ok",
        "witness": w["status"],
        "version": doctwill.__version__,
    }
    start = time.perf_counter()
    try:
        native = doctwill.load(pdf)
        record["read"] = "ok" if native.content.strip() else "empty"
        text = native.content
    except Exception as e:  # noqa: BLE001 - keep failures
        record["read"] = type(e).__name__
        text = ""
    record["ms"] = round((time.perf_counter() - start) * 1000, 3)
    if w["status"] != "ok":
        return record
    if hashlib.sha256(xml.read_bytes()).hexdigest() != w["sha256"]:
        raise ValueError(f["id"])
    try:
        values, questions = measure(text, xml)
    except (ValueError, etree.XMLSyntaxError) as exc:
        record["witness"] = type(exc).__name__
        return record
    record.update(values)
    if scie and dense is not None:
        # No questions, witnesses or derived headings are passed to ingest.
        (doc,) = doctwill.ingest(pdf)
        chunks = [
            {
                "file": digest,
                "id": r["chunk_id"],
                "pages": [],
                "layers": [[v["kind"], v["text"]] for v in r["layers"]],
            }
            for r in doc.layered_records()
        ]
        texts = [text_span(p["text"]) for p in doc.chunks]
        tasks = [
            {"query": q, "kind": kind, "targets": [j for j, t in enumerate(texts) if " " + ans + " " in t]}
            for q, ans, kind in questions
        ]
        record["probes"] = len(tasks)
        record["reachable"] = sum(bool(t["targets"]) for t in tasks)
        if tasks:
            (dense / ("science_" + f["id"] + ".json")).write_text(
                json.dumps(
                    {"group": "science", "name": f["id"], "chunks": chunks, "questions": tasks},
                    ensure_ascii=False,
                )
            )
    return record


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("pdfs", type=Path)
    cli.add_argument("jats", type=Path)
    cli.add_argument("out", type=Path)
    cli.add_argument("--dense", type=Path)
    cli.add_argument("--jobs", type=int, default=3)
    a = cli.parse_args()
    if a.dense:
        a.dense.mkdir(exist_ok=True, parents=True)
    with ProcessPoolExecutor(a.jobs) as pool:
        rows = []
        for i, r in enumerate(pool.map(run, [(v, a.dense) for v in inputs(a.pdfs, a.jats)]), 1):
            rows.append(r)
            if i % 100 == 0:
                print(i, flush=True)
    with a.out.open("w") as f:
        w = csv.DictWriter(f, fieldnames=list(dict.fromkeys(k for r in rows for k in r)), lineterminator="\n")
        w.writeheader()
        w.writerows(rows)
    print(len(rows), Counter((r["read"], r["witness"]) for r in rows), sum(r["scie"] for r in rows))
