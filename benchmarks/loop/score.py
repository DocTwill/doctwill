"""Compare a run of read.py with a baseline and with the recorded competitors on the same files.

  python -I benchmarks/loop/score.py RUN [--baseline RUN2] [--top 12] [--jobs 8]

The default baseline is the committed dev8 ledger, whose reader is the one released as 0.1.1. Pass an earlier scored
run to compare with that instead. RUN receives scores.jsonl with every file and regressions.csv with every loss. A run
over files that the ledger does not hold (the unseen set) has no baseline: it gets scores.jsonl alone.
Nothing here imports doctwill. Install chunking/rag/requirements.txt.
"""

import argparse
import csv
import gzip
import html
import json
import re
import sys
import zlib
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(BASE), *(str(BASE / p) for p in ("comparison", "chunking/rag/facets"))]


from local_data import root

READERS = ("tika", "xberg", "docling", "markitdown", "pymupdf4llm")
TEXT = ("recall", "precision", "f1", "order_recall", "number_matched")
JOURNAL = ("row", "word", "numeric", "title", "section", "figure", "table", "mention")
GRID = re.compile(r"</?(?:table|tbody|thead|tfoot|tr|td|th|br)\b[^>]*>", re.IGNORECASE)


def facets_evidence():
    """The fact matcher of chunking/rag/facets, by its package path: a bare `evidence` may be another module of that
    name (chunking/rag/cad/evidence.py) that a run or a test imported first."""
    import importlib

    return importlib.import_module("chunking.rag.facets.evidence")


def add_shown(bank, shown, run):
    """Every workbook file's table rows once more, each cell as shown or as stored (facet header_row_shown, from
    claims/shown.py's `shown` file), and RUN/shown.json naming the hash of that file, so that a page can check that
    DocTwill's facts and the other readers' came from the same forms."""
    import hashlib

    with_shown = facets_evidence().with_shown

    with gzip.open(shown, "rt", encoding="utf-8") as f:
        forms = {r["file"]: r["forms"] for r in map(json.loads, f) if r["file"] in bank}
    for n, r in bank.items():
        r["facets"] = with_shown(r.get("facets", {}), forms.get(n))
    digest = hashlib.sha256(Path(shown).read_bytes()).hexdigest()
    (run / "shown.json").write_text(json.dumps({"shown forms": digest}) + "\n")


def rows(path):
    with (gzip.open if path.suffix == ".gz" else open)(path, "rt", newline="") as f:
        return list(csv.DictReader(f))


def number(value):
    return None if value in ("", None) else float(value)


def measure_file(job):
    """Run the three published scorers on one output."""
    run, data, record, reference, facets, paper = job
    Match = facets_evidence().Match
    from full import one
    from papers import measure

    observed = {"text": {**record, "sha": record["output_sha256"]}}
    (text,), _ = one((record, reference, observed, run, data / "refs", None, None))
    result = {
        "file": record["file"],
        "format": record["format"],
        "status": record["status"],
        "sha256": record["output_sha256"],
        "text": {k: number(text[k]) for k in (*TEXT, "number_expected")},
        "facets": {k: 0 for k in facets},
        "journal": {},
    }
    body = ""
    if record["status"] == "ok" and (facets or paper):
        body = zlib.decompress((run / "text" / (record["file"] + ".z")).read_bytes()).decode()
    if body and facets:
        result["facets"] = {k: v or 0 for k, v in Match(facets).run(body, record["format"]).items()}
    if paper:
        # Table markup is not text a reader sees, so score what remains visible.
        values, _ = measure(html.unescape(GRID.sub(" ", body)), data / "jats" / (paper + ".xml"))
        result["journal"] = {k: values[k + "_matched"] for k in JOURNAL}
        result["journal_expected"] = {k: values[k + "_expected"] for k in JOURNAL}
    return result


def recorded(names):
    """The committed measurements of every reader, keyed by reader and file in the shape of measure_file."""
    out = defaultdict(lambda: defaultdict(lambda: {"text": {}, "facets": {}, "journal": {}}))
    ledgers = [BASE / "comparison/results/full-files.csv", BASE / "chunking/rag/results/candidate.csv"]
    for ledger, only in zip(ledgers, (READERS, None), strict=True):
        for r in rows(ledger):
            if r["file"] in names and (only is None or r["engine"] in only):
                entry = out[r["engine"] if only else "baseline"][r["file"]]
                entry.update(status=r["status"], sha256=r["output_sha256"], format=r["format"])
                entry["text"] = {k: number(r[k]) for k in TEXT}
    for r in rows(BASE / "chunking/rag/facets/results/candidate/files.csv.gz"):
        reader = "baseline" if r["engine"] == "doctwill8" else r["engine"]
        if r["file"] in names:
            out[reader][r["file"]]["facets"][r["facet"]] = int(r["matched"] or 0)
    for r in rows(BASE / "chunking/rag/results/papers.csv"):
        reader = "baseline" if r["engine"] == "doctwill8" else r["engine"]
        if r["file"] in names:
            out[reader][r["file"]]["journal"] = {k: int(r[f"visible_{k}_matched"]) for k in JOURNAL}
    return out


def losses(old, new):
    """Yield every dimension on which one file got worse."""
    if (old["status"] == "ok") > (new["status"] == "ok"):
        yield "status", 1, 0
    for part in ("text", "facets", "journal"):
        for k, before in old[part].items():
            after = new[part].get(k)
            if before is not None and (after if after is not None else 0) < before - 1e-9:
                yield f"{part}.{k}", before, after or 0


def best(get, other, default=0):
    return max(((get(other[r]), r) for r in READERS), default=(default, "-"))


def show(label, before, after, total, rival, spec):
    mark = "" if abs(after - before) < 1e-9 else ("  better" if after > before else "  WORSE")
    total = "" if total is None else f" / {total:{spec}}"
    print(f"  {label:34} {before:{spec}} -> {after:{spec}}{total}   best {rival[0]:{spec}} {rival[1]}{mark}")


def report(new, old, other, cohorts):
    groups = defaultdict(list)
    for name, r in new.items():
        if r["text"]["recall"] is not None and old[name]["text"].get("recall") is not None:
            groups[r["format"]].append(name)
    for fmt, files in sorted(groups.items()):
        print(f"\n{fmt}, {len(files)} files with an independent reference")
        for k in TEXT:
            whole = k == "number_matched"

            def average(source, k=k, whole=whole, files=files):
                values = [source[n]["text"].get(k) if n in source else None for n in files]
                kept = [v or 0 for n, v in zip(files, values, strict=True) if new[n]["text"][k] is not None]
                return int(sum(kept)) if whole else sum(kept) / max(1, len(kept))

            total = int(sum(new[n]["text"]["number_expected"] for n in files)) if whole else None
            show(k, average(old), average(new), total, best(average, other), "," if whole else ".4f")
    facets = defaultdict(list)
    for name, r in new.items():
        for k in r["facets"]:
            facets[(*cohorts[name][:2], k)].append(name)
    if facets:
        print("\nOffice relationships")
    for key, files in sorted(facets.items()):

        def found(source, k=key[2], files=files):
            return sum(source[n]["facets"].get(k, 0) for n in files if n in source)

        total = sum(cohorts[n][2][key[2]] for n in files)
        show(" ".join(key), found(old), found(new), total, best(found, other), ",")
    papers = [n for n, r in new.items() if r["journal"]]
    if papers:
        print(f"\nJournals, {len(papers)} papers, visible text")
    for k in JOURNAL if papers else ():

        def matched(source, k=k):
            return sum(source[n]["journal"].get(k, 0) for n in papers if n in source)

        total = sum(new[n]["journal_expected"][k] for n in papers)
        show(k, matched(old), matched(new), total, best(matched, other), ",")


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("run", type=Path)
    cli.add_argument("--baseline", type=Path, help="An earlier scored run")
    cli.add_argument("--top", type=int, default=12, help="Worst files to print")
    cli.add_argument("--jobs", type=int, default=8)
    cli.add_argument(
        "--shown",
        type=Path,
        help="claims/shown.py's shown.jsonl.gz: workbook table rows matched once more, each cell as shown or stored",
    )
    a = cli.parse_args()
    data = root() / "benchmark-0.2.0.dev7"
    records = rows(a.run / "documents.csv")
    names = {r["file"] for r in records}
    references = {r["file"]: r for r in rows(data / "refs/references.csv")}
    with gzip.open(root() / "rag-0.2.0.dev8/facets-bank.jsonl.gz", "rt") as f:
        bank = {r["file"]: r for r in map(json.loads, f) if r["file"] in names}
    if a.shown:
        add_shown(bank, a.shown, a.run)
    papers = {
        r["sha256"] + ".pdf": r["id"]
        for r in map(json.loads, (BASE / "complete/papers.jsonl").read_text().splitlines())
        if r["status"] == "ready"
    }
    jobs = [
        (
            a.run,
            data,
            r,
            references[r["file"]],
            bank.get(r["file"], {}).get("facets", {}),
            papers.get(r["file"]),
        )
        for r in records
    ]
    with ProcessPoolExecutor(a.jobs) as pool:
        new = {r["file"]: r for r in pool.map(measure_file, jobs, chunksize=4)}
    (a.run / "scores.jsonl").write_text("".join(json.dumps(r) + "\n" for r in new.values()))
    other = recorded(names)
    old = other.pop("baseline", None)
    if a.baseline:
        old = {r["file"]: r for r in map(json.loads, (a.baseline / "scores.jsonl").read_text().splitlines())}
        if missing := names - old.keys():
            raise SystemExit(f"The baseline lacks {len(missing)} files")
    if old is None:
        print(f"{len(new)} files scored, none of them in the committed ledger: no baseline to compare with")
        return
    print(f"{len(new)} files, {sum(new[n]['sha256'] != old[n]['sha256'] for n in new)} with different text")
    for n, r in new.items():
        if r["status"] != old[n]["status"]:
            print(" ", n[:16], r["format"], old[n]["status"], "->", r["status"])
    with_plain = facets_evidence().with_plain  # field_binding_plain counts the same facts as field_binding

    cohorts = {
        n: (r["cohort"], r["format"], {k: len(v) for k, v in with_plain(r["facets"]).items()})
        for n, r in bank.items()
    }
    report(new, old, other, cohorts)
    worse = [(n, r["format"], *loss) for n, r in sorted(new.items()) for loss in losses(old[n], r)]
    with (a.run / "regressions.csv").open("w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(["file", "format", "dimension", "baseline", "candidate"])
        writer.writerows(worse)
    by_kind = Counter(w[2] for w in worse)
    print(f"\n{len({w[0] for w in worse})} files lost something.", dict(by_kind) or "")
    for kind in by_kind:
        top = sorted((w for w in worse if w[2] == kind), key=lambda w: w[4] - w[3])[: a.top]
        print(f"  {kind}:", ", ".join(f"{w[0][:10]} {w[4] - w[3]:+.4g}" for w in top))


if __name__ == "__main__":
    main()
