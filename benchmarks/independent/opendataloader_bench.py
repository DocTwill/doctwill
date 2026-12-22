"""opendataloader-bench (Apache-2.0) on the six readers without OCR, scored by its own evaluator, unchanged.

  python -I benchmarks/independent/opendataloader_bench.py convert BENCH OUT --envs ENVS --home HOME [--engines ...]
  python -I benchmarks/independent/opendataloader_bench.py score BENCH OUT --scorer SCORER_PYTHON [--stored]

BENCH is the benchmark's repository at its fixed commit (setup_public.sh fetches it). `convert` reads its 200 PDFs with
each reader once and writes the reader's Markdown, unchanged, as `OUT/<reader>/markdown/<id>.md`, the layout that the
evaluator reads. A file that fails or passes the deadline gets an empty text, so it stays in the count. `score` runs
`src/evaluator.py --engine <reader> --prediction-root OUT` for each reader and collects the four means. With
`--stored` it instead scores the outputs that the makers keep in the repository, copied to OUT, and compares each mean
with the one that they publish.
"""

from __future__ import annotations

import argparse
import csv
import json
import shutil
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from public_readers import ENGINES, Readers  # noqa: E402

COMMIT = "7af1d8f4d0c09f51ea1a5c6ba5f66e993286d109"
MEANS = ("overall_mean", "nid_mean", "teds_mean", "mhs_mean")


def convert(a):
    pdfs = sorted((a.bench / "pdfs").glob("*.pdf"))
    if len(pdfs) != 200:
        raise SystemExit(f"{len(pdfs)} PDFs in {a.bench / 'pdfs'}, expected 200")
    a.out.mkdir(parents=True, exist_ok=True)
    for engine in a.engines:
        journal = a.out / f"{engine}.csv"
        if journal.exists():
            raise SystemExit(f"{journal} exists: every reader runs once")
        readers = Readers(engine, "markdown", a.envs, a.home, a.out / "logs", a.processes)
        (a.out / engine / "markdown").mkdir(parents=True)

        def one(pdf, readers=readers, engine=engine):
            save = a.out / "raw" / engine / f"{pdf.stem}.json"
            answer = readers.read(pdf, save)
            text = json.loads(save.read_text(encoding="utf-8"))["text"] if answer["status"] == "ok" else ""
            (a.out / engine / "markdown" / f"{pdf.stem}.md").write_text(text, encoding="utf-8", newline="")
            return {"file": pdf.name, "error": "", **answer}

        with ThreadPoolExecutor(a.processes) as pool:
            rows = list(pool.map(one, pdfs))
        readers.stop()
        with journal.open("w", newline="") as fp:
            writer = csv.DictWriter(fp, ["file", "status", "chars", "ms", "error"], lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
        print(engine, dict(Counter(r["status"] for r in rows)), flush=True)


def means(path):
    """The four means of an evaluation.json, wherever the evaluator nests them."""
    found = {}

    def walk(node):
        if isinstance(node, dict):
            for key, value in node.items():
                if key in MEANS and key not in found and isinstance(value, (int, float)):
                    found[key] = value
                walk(value)

    walk(json.loads(path.read_text(encoding="utf-8")))
    return found


def score(a):
    stored = a.bench / "prediction"
    engines = (
        sorted(p.name for p in stored.iterdir() if (p / "evaluation.json").exists())
        if a.stored
        else a.engines
    )
    if a.stored:
        for engine in engines:
            shutil.copytree(stored / engine / "markdown", a.out / engine / "markdown", dirs_exist_ok=True)
            if (stored / engine / "summary.json").exists():
                shutil.copy(stored / engine / "summary.json", a.out / engine / "summary.json")

    def one(engine):
        done = subprocess.run(
            [str(a.scorer), str(a.bench / "src/evaluator.py"), "--engine", engine, "--prediction-root", str(a.out),
             "--ground-truth-dir", str(a.bench / "ground-truth/markdown")],
            capture_output=True, text=True, check=False, cwd=a.bench,
        )  # fmt: skip
        (a.out / f"{engine}.score.txt").write_text(done.stdout + "\n--- stderr\n" + done.stderr)
        if done.returncode:
            raise SystemExit(f"The evaluator failed for {engine}: {done.stderr[-600:]}")
        return engine, means(a.out / engine / "evaluation.json")

    with ThreadPoolExecutor(len(engines)) as pool:
        rows = dict(pool.map(one, engines))
    print(
        "| reader | overall | reading order (NID) | tables (TEDS) | headings (MHS) |\n|---|---:|---:|---:|---:|"
    )
    for engine, row in sorted(rows.items(), key=lambda kv: -kv[1]["overall_mean"]):
        line = f"| {engine} | " + " | ".join(f"{row[m]:.4f}" for m in MEANS) + " |"
        if a.stored:
            theirs = means(stored / engine / "evaluation.json")
            line += " same" if all(abs(theirs[m] - row[m]) < 5e-9 for m in MEANS) else f" theirs: {theirs}"
        print(line)
    (a.out / ("scores-stored.json" if a.stored else "scores.json")).write_text(
        json.dumps(rows, indent=1) + "\n"
    )


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    for name in ("convert", "score"):
        q = sub.add_parser(name)
        q.add_argument("bench", type=lambda s: Path(s).resolve())
        q.add_argument("out", type=lambda s: Path(s).resolve())
        q.add_argument("--engines", nargs="+", choices=ENGINES, default=list(ENGINES))
        if name == "convert":
            q.add_argument("--envs", type=Path, required=True)
            q.add_argument("--home", type=Path, required=True)
            q.add_argument("--processes", type=int, default=8)
        else:
            q.add_argument("--scorer", type=lambda s: Path(s).absolute(), required=True)
            q.add_argument("--stored", action="store_true")
    a = p.parse_args()
    {"convert": convert, "score": score}[a.command](a)


if __name__ == "__main__":
    main()
