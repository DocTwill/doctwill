"""Score saved exports for the merged-table suite, including all errors and empty outputs."""

import argparse
import csv
import hashlib
import json
import re
import sys
import zlib
from collections import Counter
from pathlib import Path
from statistics import median
from zipfile import ZipFile

from compare import ENGINES, HERE, load_inputs
from merged_inputs import ALL, validate
from merged_score import score

sys.path.insert(0, str(HERE.parent / "realworld"))
from merges import CHECKS, audit

NATIVE = ("docling", "doctwill", "xberg")


def save(path, rows):
    with path.open("w", encoding="utf-8", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=rows[0].keys(), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def checked_inputs(root):
    files = root / "files"
    paths = load_inputs(files, root / "manifest.jsonl")
    warmups = load_inputs(files, root / "warmup.jsonl")
    if len(set(paths + warmups)) != len(paths + warmups):
        raise ValueError("Duplicate or overlapping inputs")
    truth = json.loads((root / "truth.json").read_text())
    cases = list(map(json.loads, (root / "manifest.jsonl").read_text().splitlines()))
    expected = {
        (name, ext)
        for name in truth
        if not name.startswith("warmup")
        for ext in (CHECKS if name.startswith("covered") else ALL)
    }
    if {(c["case"], c["ext"]) for c in cases} != expected or len(expected) != len(cases):
        raise ValueError("Missing or duplicated case")
    for case, path in zip(cases, paths, strict=True):
        data = truth[case["case"]]
        validate(data)
        if case["ext"] in CHECKS:
            wanted = Counter((r + 1, c + 1, h, w) for r, c, h, w, _ in data[2] if h * w > 1)
            with ZipFile(path) as z:
                got = Counter(entry[1:] for entry in CHECKS[case["ext"]](z))
            if got != wanted:
                raise ValueError(f"Office XML differs from generator for {case}")
    return cases, truth


def measure(folder, cases, truth, mode, engine):
    passes = 3 if mode == "md" else 1
    inputs = [r for r in cases if engine != "pymupdf4llm" or r["ext"] == "pdf"]
    runs = []
    versions = set()
    for i in range(1, passes + 1):
        versions.add(json.loads((folder / f"init{i}.json").read_text())["version"])
        entries = list(map(json.loads, (folder / f"round{i}.jsonl").read_text().splitlines()))
        if Counter(r["file"] for r in entries) != Counter(r["file"] for r in inputs):
            raise ValueError(f"Incomplete or duplicate measurements for {engine} round {i}")
        if any(r["engine"] != engine or r["round"] != i for r in entries):
            raise ValueError("Wrong engine or round")
        runs.append({r["file"]: r for r in entries})
    if len(versions) != 1:
        raise ValueError(f"{engine} version changed between rounds")
    for item in inputs:
        name = item["file"]
        rows = [r[name] for r in runs]
        row = rows[0]
        body = ""
        if row["status"] == "ok":
            raw = zlib.decompress((folder / (name + ".z")).read_bytes())
            if hashlib.sha256(raw).hexdigest() != row["sha"]:
                raise ValueError(f"Corrupt export {engine} {name}")
            body = raw.decode()
        result = score(truth[item["case"]], body, mode)
        stable = len({(r["status"], r.get("sha")) for r in rows}) == 1
        yield dict(
            mode=mode,
            engine=engine,
            version=next(iter(versions)),
            case=item["case"],
            ext=item["ext"],
            sha256=item["sha256"],
            status=row["status"],
            error=row.get("error", ""),
            **result,
            output_sha256=row.get("sha", ""),
            stable=int(stable) if passes > 1 else "",
            **{f"ms{i + 1}": rows[i]["ms"] if i < passes else "" for i in range(3)},
        )


def summary(records):
    for mode, engine in sorted({(r["mode"], r["engine"]) for r in records}):
        subset = [r for r in records if r["mode"] == mode and r["engine"] == engine]
        for group in ["merged", *ALL, "plain"]:
            selected = [
                r
                for r in subset
                if (r["expected"] == 0) == (group == "plain")
                and (group in ("merged", "plain") or r["ext"] == group)
            ]
            if not selected:
                continue
            counts = Counter()
            for r in selected:
                counts.update({k: v for k, v in r.items() if isinstance(v, int) and k != "stable"})
            timing = ""
            if mode == "md":
                timing = round(median(sum(r[key] for r in selected) for key in ("ms1", "ms2", "ms3")), 3)
            yield dict(
                mode=mode,
                engine=engine,
                group=group,
                files=len(selected),
                ok=sum(r["status"] == "ok" for r in selected),
                **counts,
                median_total_ms=timing,
            )


def chunk_audit(files, cases, truth):
    """A range is useful only when it survives splitting with the right value exactly once."""
    import doctwill

    for case in cases:
        _, _, cells = truth[case["case"]]
        if not any(h * w > 1 for r, c, h, w, text in cells):
            continue
        expected = Counter()
        for r, c, h, w, text in cells:
            if text:
                endpoint = f":R{r + h}C{c + w}" if h * w > 1 else ""
                expected[f"R{r + 1}C{c + 1}{endpoint}={text}"] += 1
        path = files / case["file"]
        try:
            chunks = doctwill.read_layout(path).chunks(256, measure=len)
            layout_status = "ok"
        except doctwill.UnsupportedFormatError:
            chunks = []
            layout_status = "unsupported"
        saved = doctwill.split_table_text(
            doctwill.load(path).content,
            max_size=256,
            measure=len,
            split_text=lambda s: [s[i : i + 256] for i in range(0, len(s), 256)],
        )
        for mode, parts in [("layout", [c.text for c in chunks]), ("markdown", saved)]:
            observed = Counter(
                ref for s in parts for ref in re.findall(r"R[0-9]+C[0-9]+(?::R[0-9]+C[0-9]+)?=[^|\s]+", s)
            )
            over = sum(len(s) > 256 for s in parts)
            yield {
                "version": doctwill.__version__,
                "case": case["case"],
                "ext": case["ext"],
                "mode": mode,
                "status": layout_status if mode == "layout" else "ok",
                "chunks": len(parts),
                "expected": expected.total(),
                "matched": (expected & observed).total(),
                "extras": (observed - expected).total(),
                "over_budget": over,
                "exact": int(expected == observed and not over),
            }


def public_audit(files):
    import doctwill

    manifest = HERE / "merged/public.jsonl"
    records = list(map(json.loads, manifest.read_text().splitlines()))
    paths = load_inputs(files, manifest)
    if len(set(paths)) != len(paths):
        raise ValueError("Repeated public input")
    for path, source in zip(paths, records, strict=True):
        r = audit(path)
        if r["expected"] != source["expected"]:
            raise ValueError(f"Unexpected XML declaration count in {path.name}")
        yield dict(
            version=doctwill.__version__,
            file=path.name,
            ext=source["ext"],
            **{k: r[k] for k in ("expected", "matched", "extracted", "rendered", "rendered_matches")},
            **{k: len(r[k]) for k in ("missing", "extra", "metadata_only", "unexpected_rendered")},
        )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("inputs", type=Path)
    p.add_argument("runs", type=Path)
    p.add_argument("dest", type=Path)
    p.add_argument("--public-files", type=Path)
    p.add_argument("--check-chunks", action="store_true")
    args = p.parse_args()
    cases, truth = checked_inputs(args.inputs)
    results = []
    for mode, engines in [("md", ENGINES), ("native", NATIVE)]:
        for engine in engines:
            results.extend(measure(args.runs / mode / engine, cases, truth, mode, engine))
    args.dest.mkdir(exist_ok=True, parents=True)
    save(args.dest / "details.csv", results)
    save(args.dest / "summary.csv", list(summary(results)))
    print(len(results), "exports,", sum(r["stable"] == 0 for r in results), "changed between passes")
    if args.check_chunks:
        chunks = list(chunk_audit(args.inputs / "files", cases, truth))
        save(args.dest / "chunks.csv", chunks)
    if args.public_files:
        public = list(public_audit(args.public_files))
        save(args.dest / "office.csv", public)
        print("Public spans", sum(r["matched"] for r in public), "of", sum(r["expected"] for r in public))


if __name__ == "__main__":
    main()
