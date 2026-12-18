"""DocTwill's PDF text measures both ways (decided on 18 December 2026): its text alone, the number that is compared
with the other readers, and its text followed by the running heads, running feet and page numbers that it moves out of
the text into `metadata["page_furniture"]` (read.py keeps them under RUN/furniture/). The independent reference of a
PDF is Poppler's pdftotext, which prints those lines, so the text alone counts them as missing words.

  python -I benchmarks/final/furniture.py OUT --doctwill RUN [--split all] [--jobs 6]

Every PDF of the split with an independent reference is scored as claims/rescore.py scores it, by the recorded rule
and by the rule `every`: once with RUN/text and once with RUN/text and its furniture lines, one per line, at the end.
They stand at the end, so the order measure of the second way is no reading order. A file without text counts as 0, as
on the page. Writes OUT/files.csv (one row per file, rule and way) and OUT/summary.json (the means over the files and
the counts). DOCTWILL_DATA names the data folder whose references are taken, as for rescore.py.
"""

from __future__ import annotations

import argparse
import csv
import importlib
import json
import sys
import zlib
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "claims"))
rescore = importlib.import_module("rescore")  # puts comparison/ and engines/ on the path, as it runs

RULES = ("recorded", "every")
WAYS = ("text", "text_and_lines")
SHARES = ("recall", "precision", "order_recall")


def lines_of(run, name):
    """The furniture lines that read.py kept for one file, in their order, or []."""
    path = run / "furniture" / (name + ".json.z")
    if not path.exists():
        return []
    return [str(f.get("text", "")) for f in json.loads(zlib.decompress(path.read_bytes())) if f.get("text")]


def score_file(job):
    from full import blob

    name, ref, refs, run, sha = job
    reference = blob(Path(refs), name, ref["hash"])
    text = blob(run / "text", name, sha) if sha else ""
    lines = lines_of(run, name)
    ways = {"text": text, "text_and_lines": "\n".join([text, *lines]) if lines else text}
    out = []
    for rule in RULES:
        source = rescore.words(reference, True, None, "pdf", rule)
        if not source:
            continue
        for way, body in ways.items():
            row = rescore.measures(source, rescore.words(body, False, "doctwill", "pdf", rule))
            out.append({"file": name, "rule": rule, "way": way, "lines": len(lines), **row})
    return out


def summary(rows):
    """Per rule and way: the mean of each share over the files (a file without one, as a failed file, counts 0), and
    the numbers matched of the numbers expected."""
    found = {}
    for rule in RULES:
        found[rule] = {}
        for way in WAYS:
            part = [r for r in rows if r["rule"] == rule and r["way"] == way]
            if not part:
                continue
            means = {k: round(sum(float(r[k] or 0) for r in part) / len(part), 6) for k in SHARES}
            means["numbers"] = [
                sum(r["number_matched"] for r in part),
                sum(r["number_expected"] for r in part),
            ]
            means["files"] = len(part)
            found[rule][way] = means
    return found


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--doctwill", type=Path, required=True, help="read.py run")
    p.add_argument("--split", choices=("dev", "all"), default="dev")
    p.add_argument("--jobs", type=int, default=6)
    a = p.parse_args()
    from local_data import root

    data = root() / "benchmark-0.2.0.dev7"
    manifest = [json.loads(s) for s in (data / "corpus/manifest.jsonl").read_text().split("\n") if s.strip()]
    pdfs = {
        c["file"]
        for c in manifest
        if c["format"] == "pdf" and (a.split == "all" or c["file"][0] in rescore.DEV)
    }
    references = {r["file"]: r for r in rescore.load_csv(data / "refs/references.csv")}
    ours = {r["file"]: r for r in rescore.load_csv(a.doctwill / "documents.csv") if r["file"] in pdfs}
    if ours.keys() != pdfs:
        raise SystemExit(f"{a.doctwill} read {len(ours)} of the {len(pdfs)} PDF files of the split")
    run = a.doctwill.resolve()
    jobs = [
        (name, references[name], str(data / "refs"), run, r["output_sha256"] if r["status"] == "ok" else "")
        for name, r in sorted(ours.items())
        if references.get(name, {}).get("reference") == "ok"
    ]
    with ProcessPoolExecutor(a.jobs) as pool:
        rows = [row for part in pool.map(score_file, jobs, chunksize=8) for row in part]
    a.out.mkdir(parents=True, exist_ok=True)
    with (a.out / "files.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, ["file", "rule", "way", "lines", *rescore.MEASURES], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    having = {r["file"]: r["lines"] for r in rows if r["rule"] == "recorded" and r["way"] == "text"}
    result = {
        "run": str(a.doctwill),
        "split": a.split,
        "pdfs": len(pdfs),
        "with_reference": len(jobs),
        "with_lines": sum(1 for n in having.values() if n),
        "lines": sum(having.values()),
        "means": summary(rows),
        "why": "DocTwill keeps running heads, running feet and page numbers out of a PDF's text and lists them in "
        'metadata["page_furniture"]; the pdftotext reference prints them, so the text alone counts them as missing. '
        "The text alone is the number compared with the other readers.",
    }
    (a.out / "summary.json").write_text(json.dumps(result, indent=1) + "\n")
    print(json.dumps({k: v for k, v in result.items() if k != "why"}, indent=1))


if __name__ == "__main__":
    main()
