"""Separate the raw serialization score from visible text order. JATS is used only here.

  python -I journals.py ROOT OVERLAY DEST                    the frozen study (comparison/results/full-files.csv)
  python -I journals.py ROOT DEST --ledger FULL [--split dev] the readers of comparison/full.py's folder FULL

With --ledger the readers are those of FULL, every paper of the split has a row of each, and DEST gets identity.json
beside papers.csv (benchmarks/identity.py): the texts, the split, the papers and the ledger that they were made from.
DocTwill's own tables come from its run (loop/score.py), not from here.
"""

import argparse
import collections
import html
import json
import re
import sys
import zlib
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from prepare import READERS, digest, rows, save

BASE = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(BASE / "domains/scientific"))
from papers import measure

TAGS = re.compile(r"</?(?:table|tbody|thead|tfoot|tr|td|th|br)\b[^>]*>", re.IGNORECASE)
DEV = frozenset("0123")  # the development files, by the first hex character of the SHA-256


def one(job):
    root, rec, pid, expected, scie, overlay = job
    engine = rec["engine"]
    body = ""
    if rec["status"] == "ok":
        folder = overlay if engine == "doctwill8" else root / "output"
        data = zlib.decompress((folder / engine / (rec["file"] + ".z")).read_bytes())
        if digest(data) != rec["output_sha256"]:
            raise ValueError("Changed output")
        body = data.decode()
    xml = root / "jats" / (pid + ".xml")
    if digest(xml.read_bytes()) != expected:
        raise ValueError("Changed JATS")
    raw, _ = measure(body, xml)
    visible = html.unescape(TAGS.sub(" ", body))
    cleaned = raw if visible == body else measure(visible, xml)[0]
    return {
        "engine": engine,
        "file": rec["file"],
        "id": pid,
        "scie": scie,
        "status": rec["status"],
        "parse_ms": rec["ms"],
        **raw,
        **{"visible_" + k: v for k, v in cleaned.items() if k.endswith("_matched")},
    }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("paths", type=Path, nargs="+", help="ROOT OVERLAY DEST, or ROOT DEST with --ledger")
    cli.add_argument("--ledger", type=Path, help="comparison/full.py's folder: its readers' texts")
    cli.add_argument("--split", choices=("dev", "all"), default="all")
    cli.add_argument("--jobs", type=int, default=5)
    a = cli.parse_args()
    if a.ledger:
        if len(a.paths) != 2:
            cli.error("with --ledger: ROOT DEST")
        a.root, a.dest = a.paths
        a.overlay = None
    elif len(a.paths) != 3 or a.split != "all":
        cli.error("without --ledger: ROOT OVERLAY DEST over all files")
    else:
        a.root, a.overlay, a.dest = a.paths
    source = {
        r["sha256"] + ".pdf": r["id"]
        for r in map(json.loads, (BASE / "complete/papers.jsonl").read_text().splitlines())
        if r["status"] == "ready"
    }
    linked = {
        r["id"]: r["sha256"]
        for r in map(json.loads, (BASE / "domains/scientific/witnesses.jsonl").read_text().splitlines())
    }
    scie = {r["id"]: r["scie"] for r in rows(BASE / "domains/scientific/results.csv")}
    jobs = []
    if a.ledger:
        sys.path.insert(0, str(BASE))
        import identity

        texts = identity.texts(a.root / "output")
        if identity.read(a.ledger, "full.py").get("texts") != texts:
            raise SystemExit(f"{a.ledger} was not made from the texts of {a.root / 'output'}")
        found = rows(a.ledger / "full-files.csv")
        readers = {r["engine"] for r in found}
    else:
        found = rows(BASE / "comparison/results/full-files.csv") + rows(a.overlay / "documents.csv")
        readers = {*READERS, "doctwill8"}
    papers = {f for f in source if a.split == "all" or f[0] in DEV}
    for item in found:
        if item["file"] in papers:
            pid = source[item["file"]]
            jobs.append((a.root, item, pid, linked[pid], scie[pid], a.overlay))
    if len(jobs) != len(papers) * len(readers) or len(source) != 849:
        raise ValueError("Article cohort mismatch")
    with ProcessPoolExecutor(a.jobs) as pool:
        data = list(pool.map(one, jobs))
    a.dest.mkdir(parents=True, exist_ok=True)
    save(a.dest / "papers.csv", data)
    groups = collections.defaultdict(list)
    for r in data:
        groups[r["engine"], "all"].append(r)
        if r["scie"] == "1":
            groups[r["engine"], "scie"].append(r)
        if r["file"][0] not in "0123":
            groups[r["engine"], "reserved"].append(r)
    out = []
    for (engine, group), items in sorted(groups.items()):
        for key in ("word", "numeric", "section", "title", "figure", "table", "row", "mention"):
            chosen = [r for r in items if r[key + "_expected"]]
            out.append(
                {
                    "engine": engine,
                    "cohort": group,
                    "dimension": key,
                    "files": len(items),
                    "eligible": len(chosen),
                    "expected": sum(r[key + "_expected"] for r in chosen),
                    "raw": sum(r[key + "_matched"] for r in chosen),
                    "visible": sum(r["visible_" + key + "_matched"] for r in chosen),
                    "parse_ms": round(sum(float(r["parse_ms"] or 0) for r in chosen), 4),
                }
            )
    save(a.dest / "journals.csv", out)
    if a.ledger:
        identity.write(
            a.dest,
            "journals.py",
            a.split,
            papers,
            corpus=identity.sha256(a.root / "corpus/manifest.jsonl"),
            texts=texts,
            references={"jats": a.root / "jats", "papers": BASE / "complete/papers.jsonl"},
            rows="papers.csv",
        )
