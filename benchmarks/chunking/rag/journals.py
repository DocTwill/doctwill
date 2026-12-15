"""Separate the raw serialization score from visible text order. JATS is used only here."""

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
    cli = argparse.ArgumentParser(description=__doc__)
    for k in ("root", "overlay", "dest"):
        cli.add_argument(k, type=Path)
    cli.add_argument("--jobs", type=int, default=5)
    a = cli.parse_args()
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
    for item in rows(BASE / "comparison/results/full-files.csv") + rows(a.overlay / "documents.csv"):
        if pid := source.get(item["file"]):
            jobs.append((a.root, item, pid, linked[pid], scie[pid], a.overlay))
    if len(jobs) != 849 * (len(READERS) + 1):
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
                    "parse_ms": round(sum(float(r["parse_ms"]) for r in chosen), 4),
                }
            )
    save(a.dest / "journals.csv", out)
