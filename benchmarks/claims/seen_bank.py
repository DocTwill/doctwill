"""Which questions have their answer only in text that nobody sees, by the reference of the text a person sees, and
what the table rows of the facet bank give without those whose answer stands only in a sheet's stored values.

  python -I benchmarks/claims/seen_bank.py OUT --refs REFS... --panel QA_DIR --doctwill RUN --facets FACETS

For every development file with a reference of the text a person sees (seen.py refs; of REFS, only the folders of the
development files: the final pages give the held-out files' too), each question of the answer panel (QA_DIR/{docs,office,sheets,xlsm}/dev.jsonl, answerable ones) and of the bank (bank/qa.sqlite; those that
retrieval uses are its literal probes) is put in one class by where its answer stands, all texts in the words of the
rescored rule: `shown` (in a main kind or a kind of its own), `on request` (only in a neutral kind), `nobody sees` (in
no kind, but in the file: the text of any of its parts, attributes of alt text included) or `not literal` (nowhere as
written, such as a count or a sum).

The table rows with their header of the facet bank (facet `header_row_value`) come from the bank's questions
`row_column` and `row_lookup` (facets/probes.py). The facts of such questions in the class `nobody sees`, whose answer
stands only in the values that the sheet stores, are taken out of the facet bank, and every reader's text of every
development file of XLSX and XLSM is matched by the bank's own matcher (facets/evidence.py), with them and without
them: both counts come from the same texts and the same match. The texts are those that the page scores: the
outputs of the data folder (DOCTWILL_DATA) and DocTwill's RUN/text. FACETS is facets/run.py's folder over the same
texts; each file whose count differs from its count there (RUN/scores.jsonl for DocTwill) is counted, and the page
takes no folder with such a file.

Writes OUT/bank.json: the counts by class, the kinds of the questions in `nobody sees`, their ids with the part of
the file where the answer stands, and the table rows with and without; and OUT/identity.json (benchmarks/identity.py).
Prints no question or answer.
"""

from __future__ import annotations

import argparse
import csv
import gzip
import importlib.util
import json
import sqlite3
import sys
import zipfile
import zlib
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
BENCH = HERE.parent
FACETS = BENCH / "chunking/rag/facets"
STORED = ("row_column", "row_lookup")  # the bank's kinds behind the table rows with their header
PURPOSE = (
    "formula",
    "cross_sheet_formula",
    "named_range",
    "vba_declaration",
    "chart_source",
)  # not on the sheet
TABLE_ROWS = "header_row_value"
SHEETS = ("xlsx", "xlsm")


def load(name, path):
    if name not in sys.modules:
        spec = importlib.util.spec_from_file_location(name, path)
        module = importlib.util.module_from_spec(spec)
        sys.modules[name] = module
        spec.loader.exec_module(module)
    return sys.modules[name]


def facets_evidence():
    """chunking/rag/facets/evidence.py, the fact matcher, as a module of its package: its `from .probes import norm`
    then takes the probes.py beside it. Loaded by its path it would take whatever module is named `probes` already,
    such as benchmarks/complete/probes.py, whose norm takes out every space, once a test of that folder ran first
    (chunking/rag/cad has an evidence.py too, so never by a bare name)."""
    if str(BENCH) not in sys.path:
        sys.path.insert(0, str(BENCH))
    return importlib.import_module("chunking.rag.facets.evidence")


def raw_parts(path, fmt):
    """{part: text} of everything a file holds as text: every XML part's text and its alt text attributes."""
    from lxml import etree, html

    if fmt == "html":
        dom = html.fromstring(path.read_bytes(), parser=html.HTMLParser(encoding="utf-8", no_network=True))
        for node in dom.xpath("//style|//script"):
            node.drop_tree()
        extra = [
            v
            for el in dom.iter()
            if isinstance(el.tag, str)
            for k, v in el.attrib.items()
            if k in ("alt", "title")
        ]
        return {"page": dom.text_content() + "\n" + "\n".join(extra)}
    out = {}
    if not zipfile.is_zipfile(
        path
    ):  # an office name on another kind of file, which LibreOffice still reads: no part
        return out
    with zipfile.ZipFile(path) as z:
        for name in z.namelist():
            if not name.endswith((".xml", ".vml")):
                continue
            try:
                tree = etree.fromstring(
                    z.read(name),
                    parser=etree.XMLParser(
                        resolve_entities=False, no_network=True, huge_tree=True, recover=True
                    ),
                )
            except etree.XMLSyntaxError:
                continue
            if tree is None:
                continue
            texts = [t for t in tree.itertext()]
            texts += [
                v
                for el in tree.iter()
                if isinstance(el.tag, str)
                for k, v in el.attrib.items()
                if k.rsplit("}", 1)[-1] in ("descr", "title", "alt")
            ]
            out[name] = "\n".join(texts)
    return out


def table_row_keys(questions):
    """The keys of the table rows with their header that the bank's questions [(kind, question, answer, locator)] of
    one file give, as facets/probes.py makes them."""
    probes = load("facets_probes", FACETS / "probes.py")
    bank = probes.Bank()
    for kind, question, answer, locator in questions:
        if kind in STORED:
            probes.sheet_qa(bank, kind, question, answer or "", locator or "")
    return set(bank.groups.get(TABLE_ROWS, {}))


def without(facets, keys):
    """A file's facets less the table rows with their header whose key is in `keys`, in every window."""
    return {
        k: [item for item in items if not (k.startswith("header_row") and tuple(item[0]) in keys)]
        for k, items in facets.items()
    }


def classify(a, seen, data, files):
    """{(source, format): Counter(class)} and the questions in `nobody sees`, with their kind."""

    def joined(text):
        return " " + " ".join(seen.words(text)) + " "

    questions = []
    for lane in ("docs", "office", "sheets", "xlsm"):
        path = a.panel / lane / "dev.jsonl"
        for line in path.read_text(encoding="utf-8").splitlines():
            q = json.loads(line)
            if q.get("answerable", True) and q["file"] in files:
                questions.append(("panel", q["id"], q["file"], [q["answer"], *q.get("accept", [])], "panel"))
    with open(data / "bank/literal-probes.csv", newline="", encoding="utf-8") as f:
        probes = {r["question_id"] for r in csv.DictReader(f) if r["engine"] == "doctwill"}
    with sqlite3.connect((data / "bank/qa.sqlite").resolve().as_uri() + "?mode=ro", uri=True) as db:
        for qid, name, answer, kind in db.execute("SELECT id, file, answer, kind FROM qa ORDER BY file, id"):
            if name in files:
                questions.append(("retrieval" if qid in probes else "bank", qid, name, [answer or ""], kind))
    by_file = defaultdict(list)
    for q in questions:
        by_file[q[2]].append(q)
    counts = defaultdict(Counter)
    unseen = []
    for name, qs in sorted(by_file.items()):
        fmt, ref_path = files[name]
        record = json.loads(zlib.decompress(ref_path.read_bytes()))
        roles = seen.KINDS[fmt]
        shown = joined(
            "\n".join(t for k, t in record["kinds"].items() if roles.get(k) in (seen.MAIN, seen.OWN))
        )
        request = joined("\n".join(t for k, t in record["kinds"].items() if roles.get(k) == seen.NEUTRAL))
        raw = None
        for source, qid, _, forms, kind in qs:
            keys = [joined(f) for f in forms if seen.words(f)]
            if not keys:
                where = "not literal"
            elif any(k in shown for k in keys):
                where = "shown"
            elif any(k in request for k in keys):
                where = "on request"
            else:
                if raw is None:
                    raw = {
                        part: joined(text)
                        for part, text in raw_parts(data / "corpus/files" / name, fmt).items()
                    }
                part = next((part for part, text in raw.items() if any(k in text for k in keys)), None)
                where = "nobody sees" if part else "not literal"
                if part:
                    unseen.append(
                        {"source": source, "id": qid, "file": name, "format": fmt, "kind": kind, "part": part}
                    )
            counts[source, fmt][where] += 1
    return counts, unseen


def table_rows(a, seen, data, unseen):
    """The table rows with their header of XLSX and XLSM, per reader, as the page counts them and without the facts
    of the bank's questions `row_column` and `row_lookup` in `nobody sees`."""
    Match = facets_evidence().Match

    chosen = defaultdict(list)
    ids = [u["id"] for u in unseen if u["source"] == "bank" and u["format"] in SHEETS and u["kind"] in STORED]
    with sqlite3.connect((data / "bank/qa.sqlite").resolve().as_uri() + "?mode=ro", uri=True) as db:
        for i in range(0, len(ids), 500):
            part = ids[i : i + 500]
            query = f"SELECT file, kind, question, answer, locator FROM qa WHERE id IN ({','.join('?' * len(part))})"
            for name, *question in db.execute(query, part):
                chosen[name].append(tuple(question))
    from local_data import root

    dev = {
        r["file"]: r["format"]
        for r in map(json.loads, (data / "corpus/manifest.jsonl").read_text().splitlines())
        if r["file"][0] in "0123" and r["format"] in SHEETS
    }
    expected, matched = Counter(), defaultdict(Counter)
    page = defaultdict(dict)  # reader -> file -> matched, as the facts ledger counts it
    with gzip.open(a.facets / "files.csv.gz", "rt", newline="", encoding="utf-8") as f:
        for r in csv.DictReader(f):
            if r["file"] in dev and r["facet"] == TABLE_ROWS and r["engine"] in seen.READERS:
                page[r["engine"]][r["file"]] = int(r["matched"] or 0)
    for line in (a.doctwill / "scores.jsonl").read_text().splitlines():
        s = json.loads(line)
        if s["file"] in dev:
            page["doctwill"][s["file"]] = int((s.get("facets") or {}).get(TABLE_ROWS) or 0)
    with (a.doctwill / "documents.csv").open(newline="", encoding="utf-8") as f:
        ours = {r["file"]: r for r in csv.DictReader(f)}
    recorded = {e: seen.records(data / "output" / e) for e in seen.READERS}
    removed, files_hit, lost, differ = Counter(), Counter(), defaultdict(Counter), Counter()
    bank = root() / "rag-0.2.0.dev8/facets-bank.jsonl.gz"
    import identity

    if identity.read(a.facets, "facets/run.py")["references"].get("bank") != identity.sha256(bank):
        raise SystemExit(f"{a.facets} scored another bank of facts than {bank}")
    with gzip.open(bank, "rt", encoding="utf-8") as f:
        for line in f:
            record = json.loads(line)
            name = record["file"]
            if name not in dev:
                continue
            fmt = dev[name]
            facets = record["facets"]
            expected[fmt] += len(facets.get(TABLE_ROWS, []))
            keys = table_row_keys(chosen.get(name, []))
            gone = sum(tuple(item[0]) in keys for item in facets.get(TABLE_ROWS, []))
            if gone:
                removed[fmt] += gone
                files_hit[fmt] += 1
            rest = without(facets, keys)
            texts = {}
            if ours.get(name, {}).get("status") == "ok":
                texts["doctwill"] = seen.blob(a.doctwill / "text", name, ours[name]["output_sha256"])
            for e in seen.READERS:
                r = recorded[e].get(name)
                if r and r.get("status") == "ok":
                    texts[e] = seen.blob(data / "output" / e, name, r["sha"])
            for e in ("doctwill", *seen.READERS):
                if (
                    e != "doctwill"
                    and recorded[e].get(name, {}).get("status", "not_applicable") == "not_applicable"
                ):
                    continue  # not given the file
                text = texts.get(e)
                every = (Match(facets).run(text, fmt).get(TABLE_ROWS) or 0) if text is not None else 0
                less = (
                    (Match(rest).run(text, fmt).get(TABLE_ROWS) or 0) if gone and text is not None else every
                )
                matched[e][fmt] += every
                lost[e][fmt] += every - less
                differ[e] += every != page.get(e, {}).get(name, 0)
    out = {}
    for fmt in SHEETS:
        out[fmt] = {
            "questions": sum(len(q) for n, q in chosen.items() if dev.get(n) == fmt),
            "facts_removed": removed[fmt],
            "files": files_hit[fmt],
            "readers": {
                e: {
                    "expected": expected[fmt],
                    "matched": matched[e][fmt],
                    "expected_without": expected[fmt] - removed[fmt],
                    "matched_without": matched[e][fmt] - lost[e][fmt],
                }
                for e in ("doctwill", *seen.READERS)
                if e in matched
            },
        }
    out["files_whose_count_differs"] = dict(differ)
    return out


def development_files(seen, refs):
    """{file: (format, its reference)} of the development files with a reference: the folders of `refs` that seen.py
    made over the development files. The final pages give the held-out files' references beside them (SEEN_REFS),
    which this study of the development files leaves out."""
    files = {}
    for folder in refs:
        split = seen.made_by(folder)["split"]
        if split != "dev":
            print(f"{folder}: the references of the {split} files, which this study leaves out")
            continue
        with open(folder / "references.csv", encoding="utf-8") as f:
            for r in csv.DictReader(f):
                if r["status"] == "ok":
                    files[r["file"]] = (r["format"], folder / "refs" / (r["file"] + ".json.z"))
    if not files:
        raise SystemExit("seen_bank.py: no references of the development files among --refs")
    return files


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--refs", type=Path, nargs="+", required=True)
    p.add_argument("--panel", type=Path, required=True)
    p.add_argument(
        "--doctwill", type=Path, required=True, help="read.py run that the page scores, with scores.jsonl"
    )
    p.add_argument("--facets", type=Path, required=True, help="facets/run.py's folder over the same texts")
    a = p.parse_args()
    seen = load("claims_seen", HERE / "seen.py")
    sys.path.insert(0, str(BENCH))
    import identity
    from local_data import root

    data = root() / "benchmark-0.2.0.dev7"
    texts = identity.texts(data / "output")
    if identity.read(a.facets, "facets/run.py").get("texts") != texts:
        raise SystemExit(f"{a.facets} was not made from the texts of {data / 'output'}")
    files = development_files(seen, a.refs)
    counts, unseen = classify(a, seen, data, files)
    kinds = Counter((u["source"], u["format"], u["kind"]) for u in unseen)
    result = {
        "counts": {f"{s} {f}": dict(c) for (s, f), c in sorted(counts.items())},
        "kinds": {f"{s} {f} {k}": n for (s, f, k), n in sorted(kinds.items())},
        "table_rows": table_rows(a, seen, data, unseen),
        "nobody_sees": unseen,
    }
    a.out.mkdir(parents=True, exist_ok=True)
    (a.out / "bank.json").write_text(json.dumps(result, indent=1) + "\n")
    identity.write(
        a.out,
        "seen_bank.py",
        "dev",
        files,
        corpus=identity.sha256(data / "corpus/manifest.jsonl"),
        texts=texts,
        doctwill=identity.build(a.doctwill),
        references={"question bank": data / "bank/qa.sqlite", "panel": a.panel},  # "bank": facets/run.py's
        rows="bank.json",
        checks={"files_whose_count_differs": sum(result["table_rows"]["files_whose_count_differs"].values())},
    )
    for key, c in result["counts"].items():
        print(key, c)
    for key, n in result["kinds"].items():
        print(key, n)
    print(json.dumps(result["table_rows"], indent=1))


if __name__ == "__main__":
    main()
