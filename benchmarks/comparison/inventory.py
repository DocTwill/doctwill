"""Union of accessioned sources and generated control suites. No user files, scores or XML witnesses."""

import argparse
import collections
import csv
import hashlib
import json
import sys
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parent
sys.path.insert(0, str(BASE / "extraction"))
from defaults import entries, sources


def items(a):
    for cohort, fmt, path, sha in sources(a.field, a.history / "additional"):
        yield cohort, path, sha
    for group, folder in [
        ("original", a.history / "gov"),
        ("fresh", a.history / "gov/dev8-vs-doc2mark/fresh"),
        ("blind", a.history / "gov/dev8-vs-doc2mark/blind"),
        ("validation", a.history / "gov/dev9-vs-doc2mark/validation"),
    ]:
        for r in entries(folder / "manifest.jsonl"):
            yield group, folder / "files" / r["file"], r["sha256"]
    for r in entries(BASE / "domain/sources.jsonl"):
        yield "domain", a.history / "domain" / r["set"] / r["file"], Path(r["file"]).stem
    for r in entries(BASE / "accuracy/cad-inputs.jsonl"):
        yield "drawings", a.history / "cad" / r["group"] / r["file"], r["sha256"]
    for group, folder, src in [
        ("workbooks", "books", "rules/public.jsonl"),
        ("holdout", "cad/holdout", "accuracy/lookup-inputs.jsonl"),
    ]:
        for r in entries(BASE / src):
            yield group, a.history / folder / r["file"], Path(r["file"]).stem
    for r in entries(BASE / "outline/manifest.jsonl"):
        if r["split"] != "qa":
            yield "outline", a.history / "pdf" / r["file"], r["sha256"]
    for group, source in [("merged", a.merged), ("aligned", a.aligned)]:
        for r in entries(source / "manifest.jsonl"):
            yield group, source / "files" / r["file"], r["sha256"]
    for row in csv.DictReader((BASE / "accuracy/results/fields.csv").open()):
        yield "field-controls", a.history / "cad/formats" / (row["domain"] + "." + row["format"]), None
    for p in sorted((a.history / "cad/scenes").iterdir()):
        if p.suffix in (".dxf", ".dwg"):
            yield "assembly", p, None
    for p in sorted(a.original.iterdir()):
        if p.suffix in (".docx", ".pptx", ".xlsx", ".pdf"):
            yield "earlier-grids", p, None
    for p in sorted((a.history / "additional/matched").glob("*.*")):
        if p.is_file():
            yield "matched", p, None
    with zipfile.ZipFile(BASE / "rules/matched.zip") as z:
        for n in z.namelist():
            if Path(n).name != n:
                raise ValueError(n)
            p = a.dest / "controls" / n
            p.parent.mkdir(exist_ok=True)
            p.write_bytes(z.read(n))
            yield "offline", p, None


def freeze(args):
    (args.dest / "files").mkdir(parents=True, exist_ok=True)
    entries = []
    unique = {}
    for cohort, path, expected in items(args):
        raw = path.read_bytes()
        digest = hashlib.sha256(raw).hexdigest()
        if expected and expected != digest:
            raise ValueError(path)
        fmt = path.suffix[1:].lower()
        name = digest + "." + fmt
        row = {"group": cohort, "sha256": digest, "format": fmt, "bytes": len(raw), "file": name}
        entries.append(row)
        if name in unique:
            continue
        unique[name] = row
        dest = args.dest / "files" / name
        if not dest.exists():
            dest.write_bytes(raw)
        elif hashlib.sha256(dest.read_bytes()).hexdigest() != digest:
            raise ValueError(dest)
    with (args.dest / "manifest.jsonl").open("w") as f:
        for r in sorted(unique.values(), key=lambda x: x["file"]):
            print(json.dumps(r, sort_keys=True), file=f)
    with (args.dest / "provenance.csv").open("w") as f:
        w = csv.DictWriter(f, fieldnames=list(entries[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(entries)
    print(
        len(entries),
        len(unique),
        len({r["sha256"] for r in entries}),
        sum(r["bytes"] for r in unique.values()),
    )
    print(collections.Counter(v["format"] for v in unique.values()))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for item in ("field", "history", "merged", "aligned", "original", "dest"):
        cli.add_argument(item, type=Path)
    freeze(cli.parse_args())
