"""Offline, deterministic release checks. No credentials, inference, OCR or downloads."""

import argparse
import csv
import hashlib
import io
import json
import platform
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path
from statistics import median
from zipfile import ZipFile

import doctwill

BASE = Path(__file__).resolve().parent
ROOT = BASE / "rules"
sys.path.extend(str(BASE / k) for k in ("rules", "cross_format", "accuracy", "domain"))
from evaluate import hit
from fixtures import cases
from lexical import rank
from public import sources
from relations import measure, public_links
from workbooks import probes

DIGEST = "26fd1e8bc36ee55200e5a1dc18e4afc3e7566e5daaa65ee1e1cdc0d2d25b5fe7"
# The frozen matched.zip fixture includes binary DXF as a separate encoding.
FIXTURE_EXTENSIONS = (
    "csv",
    "doc",
    "docx",
    "dwg",
    "dxf",
    "dxfb",
    "eml",
    "html",
    "json",
    "jsonl",
    "md",
    "odp",
    "ods",
    "odt",
    "pdf",
    "pps",
    "ppt",
    "pptx",
    "rtf",
    "tsv",
    "txt",
    "xls",
    "xlsm",
    "xlsx",
    "xml",
)
BUDGETS = (192, 384, 768)


def render(fields, rows):
    stream = io.StringIO()
    writer = csv.writer(stream, lineterminator="\n")
    writer.writerow(fields.split())
    writer.writerows(rows)
    return stream.getvalue().encode()


def inputs():
    archive = ROOT / "matched.zip"
    if hashlib.sha256(archive.read_bytes()).hexdigest() != DIGEST:
        raise ValueError("Fixture archive changed")
    expected = {f"{name}.{ext}" for name, _ in cases() for ext in FIXTURE_EXTENSIONS}
    with ZipFile(archive) as z:
        if set(z.namelist()) != expected or len(z.namelist()) != len(expected):
            raise ValueError("The archive does not match the frozen fixture list")
        for n, groups in cases():
            labels = [
                {
                    "q": f"What is the {field} value in {scope} {n}?",
                    "scope": scope,
                    "field": field,
                    "answer": value,
                }
                for scope, pairs in groups
                for field, value in pairs
            ]
            for name in sorted(f for f in expected if f.startswith(n + ".")):
                yield name, z.read(name), labels


def matrix(root):
    groups = defaultdict(list)
    for name, data, labels in inputs():
        path = root / name
        path.write_bytes(data)
        fmt = path.suffix[1:]
        doc = doctwill.load(path)
        if not doc.content.strip() or doc.metadata["format"] != ("dxf" if fmt == "dxfb" else fmt):
            raise ValueError(f"Invalid native output for {name}")
        graph = doctwill.read_layout(path, include_workflows=fmt == "xlsm")
        if graph.digest != hashlib.sha256(data).hexdigest():
            raise ValueError("Wrong source")
        ids = {b.id for b in graph.blocks}
        for size in BUDGETS:
            before = graph.chunks(size, pack_rows=False)
            aided = graph.chunks(size, pack_rows=False, graph_aided=True)
            prefixed = graph.chunks(size, pack_rows=False, index_titles=True)
            if not before:
                raise ValueError(f"No chunks for {name}")
            chunks = []
            for old, c, p in zip(before, aided, prefixed, strict=True):
                if not (
                    old.text == c.text == p.text
                    and old.block_ids == c.block_ids == p.block_ids
                    and old.sources == c.sources == p.sources
                    and c.sources
                    and set(c.block_ids) <= ids
                    and c.context_nodes == p.context_nodes
                    and c.context_nodes
                    and all(r["id"] in ids for r in c.context_nodes)
                ):
                    raise ValueError(f"Changed primary citation in {name}")
                for view in (c.index_text, p.index_text):
                    if not view or len(view) > size:
                        raise ValueError(f"Index text outside its character limit in {name}")
                context = [
                    r["title"]
                    for r in c.context_nodes
                    if r["signal"] != "source" and r["kind"] in ("heading", "sheet", "grid")
                ]
                chunks.append((graph.digest, c.text, p.index_text, context, []))
            groups[fmt, size].append(({"sha": graph.digest, "group": "matched"}, labels, chunks))
    for (fmt, size), bucket in sorted(groups.items()):
        chunks = [c for _, _, items in bucket for c in items]
        queries = [(doc, q) for doc, labels, _ in bucket for q in labels]
        for mode, col in (("plain", 1), ("graph", 1), ("index_titles", 2)):
            results = rank([c[col] for c in chunks], [q["q"] for _, q in queries])
            n1 = n5 = nc = 0
            for (doc, q), indices in zip(queries, results, strict=True):
                length = 0
                for pos, i in enumerate(indices, 1):
                    c = chunks[i]
                    length += len("\n".join([*c[3], c[1]]) if mode != "plain" else c[1])
                    if pos > 5 and length > 2048:
                        break
                    if hit(doc, q, c, mode != "plain"):
                        n1 += pos == 1
                        n5 += pos <= 5
                        nc += length <= 2048
                        break
            yield (fmt, size, mode, len(bucket), len(chunks), len(queries), n1, n5, nc)


def score_ocr():
    """Offline scorecard from prior OCR receipts. Does not invoke a provider."""
    scores = defaultdict(list)
    with (BASE / "realworld/receipts/ocr.csv").open() as f:
        for r in csv.DictReader(f):
            scores[r["provider"], r["model"]].append(r)
    for key, rs in sorted(scores.items()):
        if {r["case"] for r in rs} != {"ledger", "traditional"} or len(rs) != 2:
            raise ValueError("Missing or duplicate paired OCR receipt")
        yield (
            *key,
            len(rs),
            *(
                sum(int(r[k]) for r in rs)
                for k in (
                    "expected",
                    "literal",
                    "contiguous_nfkc",
                    "normalized",
                    "label_value_rows",
                    "input_tokens",
                    "output_tokens",
                )
            ),
        )


def workbook_ranks(path):
    """Use the same questions, term scorer and file boundary across views."""
    questions = list(probes(path))
    if not questions:
        return
    doc = doctwill.read_agent(path, sheet_mode="physical", include_workflows=True)
    graph = doc.graph
    docref = {"sha": graph.digest, "group": "workbooks"}
    chunks = graph.chunks(256, pack_rows=False)
    kinds = {b.id: b.kind for b in graph.blocks}
    rows = [c.text for c in chunks if kinds[c.block_ids[0]] == "row"]
    packets = list(doc.chunks(category="data", graph_aided=True, max_text_size=256, max_size=4096))
    views = [p["text"] for p in packets]
    passages = [p.get("index_text", p["text"]) for p in packets]
    for mode, body in [
        ("all", [c.text for c in chunks]),
        ("rows", rows),
        ("packet_text", views),
        ("packets", views),
    ]:
        ranked = rank(passages if mode == "packets" else body, [q["query"] for q in questions])
        first = five = reachable = 0
        for q, order in zip(questions, ranked, strict=True):
            pos = next(
                (
                    i
                    for i, j in enumerate(order, 1)
                    if hit(docref, q, (graph.digest, body[j], None, [], []), False)
                ),
                None,
            )
            if pos:
                first += pos == 1
                five += pos <= 5
                reachable += 1
        yield path.name, mode, len(questions), first, five, reachable


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=BASE.parent / "target/benchmarks/rules")
    parser.add_argument("--public", type=Path, help="Optional previously downloaded workbook directory")
    parser.add_argument(
        "--ocr-report", action="store_true", help="Tabulate only the separate archived OCR receipts"
    )
    parser.add_argument(
        "--complete",
        action="store_true",
        help="Also run complex table, document, layout and scale challenges",
    )
    parser.add_argument("--field-data", type=Path, help="Include the frozen public expansion in --complete")
    parser.add_argument("--record", action="store_true", help="Update tracked deterministic reference CSVs")
    a = parser.parse_args()
    if a.ocr_report and (a.complete or a.field_data or a.public):
        parser.error("Run --ocr-report separately from the rule benchmark")
    if a.field_data and not a.complete:
        parser.error("--field-data requires --complete")
    reference = ROOT / "results"
    if a.out.resolve() == reference.resolve():
        raise ValueError("Use --record to change references")
    a.out.mkdir(exist_ok=True, parents=True)
    if a.record:
        reference.mkdir(exist_ok=True)
    failures = []

    def emit(name, header, rows):
        rows = list(rows)
        if not rows:
            raise ValueError("Empty benchmark " + name)
        payload = render(header, rows)
        (a.out / name).write_bytes(payload)
        if a.record:
            (reference / name).write_bytes(payload)
        if not (reference / name).is_file() or payload != (reference / name).read_bytes():
            failures.append(name)
        print(name, len(rows), "rows", hashlib.sha256(payload).hexdigest()[:12])

    if a.ocr_report:
        emit(
            "ocr.csv",
            "provider model pages expected literal nfkc normalized paired input_tokens output_tokens",
            score_ocr(),
        )
    else:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            emit(
                "formats.csv", "format characters mode files chunks questions top1 top5 cap2048", matrix(root)
            )
            results = []
            times = []
            for seed in range(1, 13):
                row, timing = measure(root / f"orders-{seed}.xlsx", seed)
                results.append(row)
                times.append(timing)
            emit(
                "links.csv",
                "seed expected matched wrong missing orders joined bound wrong_value cached rejected_duplicate plain_top5 graph_top5",
                results,
            )
            timings = {
                k: round(median(v), 4)
                for k, v in zip(
                    ("load_layout_ms", "join_ms", "plain_ms", "graph_ms"),
                    zip(*times, strict=True),
                    strict=True,
                )
            }
            (a.out / "timing.json").write_text(
                json.dumps(
                    {
                        "python": platform.python_version(),
                        "platform": f"{sys.platform}-{platform.machine()}",
                        "version": doctwill.__version__,
                        "n": len(times),
                        "median": timings,
                    },
                    indent=2,
                )
                + "\n"
            )
            print("Median milliseconds", timings)
            if a.public:
                emit(
                    "lookups.csv",
                    "file view questions top1 top5 available",
                    (r for path in sources(a.public) for r in workbook_ranks(path)),
                )
                emit(
                    "public.csv",
                    "file scope references linked with_value wrong missing",
                    (r for path in sources(a.public) for r in public_links(path)),
                )
    if a.complete:
        cmd = [sys.executable, "-I", str(BASE / "complete/suite.py"), str(a.out.resolve() / "complete")]
        if a.field_data:
            cmd.extend(["--field-data", str(a.field_data.resolve())])
        if a.record:
            cmd.append("--record")
        subprocess.run(cmd, check=True)
    if failures:
        raise SystemExit("Results differ from the committed reference in " + ", ".join(failures))


if __name__ == "__main__":
    main()
