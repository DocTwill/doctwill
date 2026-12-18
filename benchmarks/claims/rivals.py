"""The other readers' texts of the timing run's set-up, as the source of every quality row (decided on 17 December
2026): every file read once with the pinned versions of the timing run, each reader with everything that its formats
need (`run.py text`). They replace the recorded outputs of benchmark-0.2.0.dev7, which stay where they are, named old.

  python -I rivals.py export OUT RUN [RUN ...]    the texts of run.py text runs in the layout of the recorded outputs
  python -I rivals.py data DATA --outputs OUT     a data folder for DOCTWILL_DATA: dist with these outputs
      [--corpus CORPUS --refs REFS]               ... over another set of files: its corpus and references
  python -I rivals.py corpus CORPUS --sources DIR a corpus folder (files/, manifest.jsonl) of a folder of other
                                                  files (DIR/files and DIR/sources.jsonl, such as the unseen set)
  python -I rivals.py variation OUT.json --first OUT1 --second OUT2 --first-scores CSV1 --second-scores CSV2
                                                  a reader's read-to-read variation on the files of OUT2 (export
                                                  folders; the scores are full.py's full-files.csv of each read)

export writes OUT/<engine>/worker-0.jsonl and <file>.z, as benchmark-0.2.0.dev7/output holds them, and OUT/export.json
with the runs, their plans and the counts by status. A file's answer comes from the last run that gives one, so a
second reading alone (run.py text --again) goes last. A kept text is ok or empty by the worker's one rule
(worker.has_text), whichever code wrote it; a failure keeps its status and no text. No time is kept: the times of a
text run are no measurement, and nothing of them may reach the page.

data makes DATA, which holds a link to every entry of the dist folder; its benchmark-0.2.0.dev7 holds a link to every
entry of the frozen benchmark but output, which links to OUT. Every scorer run with DOCTWILL_DATA=DATA reads the new
texts. Nothing in dist is copied or changed, and the study's recorded ledgers (comparison/results, chunking/rag/results)
stay as they are: the new ones go to folders of their own.

The unseen set (decided on 17 December 2026) is scored the same way, from a data folder of its own: corpus makes its
corpus folder, with a link to each file, checked against its SHA-256, and a manifest of the frozen corpus's form
(group: the source's own, else its maker); comparison/references.py, unchanged, makes its references
(final/references.sh); data --corpus --refs links them in the place of the frozen benchmark's, with no JATS. Every
other entry stays the frozen benchmark's: a scorer whose bank holds none of these files gives them no row.

The switch, once every text run is done (R=dist/runs/bench, D=$R/rivals/data/benchmark-0.2.0.dev7, N=$R/new; Docling's
shards first: the Office lanes (every format that it reads without a model) and the model lanes (PDF and the
pictures); their second readings alone last; RUN is the DocTwill run of the page, CAP its drawing capture). Each
scorer writes identity.json beside its rows (benchmarks/identity.py), and the page takes no folder without one, nor
one made from other texts, another build or another split:

  python -I benchmarks/claims/rivals.py export $R/rivals/outputs $R/rivals/{tika,xberg,markitdown,pymupdf4llm} \
      $R/rivals/docling-{1,2,3}-of-3 $R/rivals/docling-model-{1,2,3}-of-3 $R/rivals/docling-again \
      $R/rivals/docling-model-again
  python -I benchmarks/claims/rivals.py data $R/rivals/data --outputs $R/rivals/outputs
  python -I benchmarks/comparison/full.py $D/corpus $D/output $D/refs $D/jats $N/full --split dev \
      --engines docling markitdown tika xberg pymupdf4llm
  python -I benchmarks/claims/shown.py $N/shown    # every form of the workbooks' table-row cells
  python -I benchmarks/loop/score.py RUN --shown $N/shown/shown.jsonl.gz    # DocTwill's facts by the same forms
  export DOCTWILL_DATA=$R/rivals/data
  python -I benchmarks/chunking/rag/facets/run.py $D BANK --measurements $N/full/full-files.csv --out $N/facets \
      --split dev --shown $N/shown/shown.jsonl.gz
  python -I benchmarks/chunking/rag/journals.py $D $N/journals --ledger $N/full --split dev
  python -I benchmarks/chunking/rag/cad/rank.py $D CAP MODEL $N/cad-index --ledger $N/full --doctwill RUN --split dev
  python -I benchmarks/chunking/rag/cad/score.py $D $N/cad-index $N/cad
  python -I benchmarks/claims/rescore.py $N/rescore --doctwill RUN --ledger $N/full --split dev
  python -I benchmarks/claims/seen.py score $N/seen --refs ... --doctwill RUN    # and --first, seen_first's refs
  python -I benchmarks/claims/seen_bank.py $N/seen-bank --refs ... --panel QA --doctwill RUN --facets $N/facets
  python -I benchmarks/claims/build.py --ledger $N/full --facets $N/facets --journals $N/journals --drawings $N/cad ...

BANK is rag-0.2.0.dev8/facets-bank.jsonl.gz. --split dev keeps the held-out texts unopened until the final switch,
which runs the same commands with --split all.
"""

from __future__ import annotations

import argparse
import collections
import csv
import difflib
import hashlib
import importlib.util
import json
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
BENCHMARK = "benchmark-0.2.0.dev7"
PACKAGE = {"docling": "docling", "markitdown": "markitdown", "pymupdf4llm": "pymupdf4llm", "xberg": "xberg"}
KEPT = ("ok", "empty")  # the statuses of a text run that keep a text
AGAIN = (
    "timeout",
    "memory",
    "crash",
)  # as speed/run.py: answers of a shared machine that a text run reads again alone


def has_text():
    """The one rule for text of the timing worker, loaded by its path."""
    if "speed_worker" not in sys.modules:
        spec = importlib.util.spec_from_file_location("speed_worker", HERE.parent / "speed/worker.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules["speed_worker"] = module
        spec.loader.exec_module(module)
    return sys.modules["speed_worker"].has_text


def speed_run():
    """speed/run.py, loaded by its path: its rule for the files of a split, and its readers of PDF only."""
    if "speed_run" not in sys.modules:
        spec = importlib.util.spec_from_file_location("speed_run", HERE.parent / "speed/run.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules["speed_run"] = module
        spec.loader.exec_module(module)
    return sys.modules["speed_run"]


def split_files(corpus, split, engine):
    """The files of a split that a reader reads, by speed/run.py's own rules: corpus_rows() over the corpus folder of
    the runs (its manifest.jsonl, or the sources.jsonl of a source folder), with every format, and only the PDFs for a
    reader of PDF only."""
    import types

    run = speed_run()
    rows = run.corpus_rows(types.SimpleNamespace(corpus=Path(corpus), split=split, formats=None, sample=None))
    return {r["file"] for r in rows if engine not in run.PDF_ONLY or r["format"] == "pdf"}


def version(plan, engine):
    """The engine's version: Tika's from the timing worker, which runs its pinned jar; another reader's from the frozen
    environment in a text run's plan; None when neither names it."""
    if engine == "tika":
        has_text()  # loads the worker
        return sys.modules["speed_worker"].TIKA_VERSION
    package = PACKAGE.get(engine)
    for line in plan.get("environments", {}).get(engine, []):
        if package and line.lower().startswith(package + "=="):
            return line.split("==", 1)[1]
    return None


def ended(row):
    """A text run's answer as one word: its status, or "partial" where Docling kept a text with pages lost."""
    return "partial" if row.get("engine_status") == "partial_success" else row["status"]


def export(out, runs):
    """Write the answers of the text runs `runs`, in their order, as recorded outputs in `out`. Stops on a run that did
    not end (no text/run.json), on a text that a run calls kept and lost, and on a kept text whose hash is not the one
    in its CSV: none of them may pass as a reader's failure or as its text. Stops too when the runs read other corpora
    or splits, and, by files, when the first readings (not --again) of a reader do not read each file of the split
    (split_files()) exactly once: a lane or shard left out, or given twice, would change a reader's denominator."""
    rule = has_text()
    answers = collections.defaultdict(dict)  # engine -> file -> (run, row, plan)
    first = collections.defaultdict(dict)  # engine -> file -> the answer of the first run that answered it
    given, corpora = (
        collections.defaultdict(collections.Counter),
        set(),
    )  # engine -> file -> its first readings
    for run in runs:
        if not (run / "text/run.json").exists():
            raise SystemExit(f"{run} did not end (no text/run.json): let it end, or leave it out")
        plan = json.loads((run / "text/plan.json").read_text())
        corpora.add((str(plan.get("corpus")), str(plan.get("split"))))
        for engine in [] if plan.get("again") else plan.get("engines") or []:
            given[engine].update(())  # a reader that its first reading names, though it answered nothing
        for status_path in sorted(
            p for p in (run / "text").glob("*.csv") if p.name != "files.csv"
        ):  # files.csv:
            # run.py's record of every reader's answers together (text_identity()), not a reader
            engine = status_path.stem
            with status_path.open(newline="", encoding="utf-8") as f:
                for row in csv.DictReader(f):
                    first[engine].setdefault(row["file"], ended(row))
                    answers[engine][row["file"]] = (run, row, plan)
                    if not plan.get("again"):
                        given[engine][row["file"]] += 1
    if len(corpora) > 1:
        raise SystemExit(f"The runs read {len(corpora)} corpora or splits: export the texts of one at a time")
    for engine in sorted(set(given) | set(answers)):
        (corpus, split), read = next(iter(corpora)), given[engine]
        wanted = split_files(corpus, split, engine)
        twice = sum(n > 1 for n in read.values())
        missing, outside = len(wanted - read.keys()), len(read.keys() - wanted)
        if twice or missing or outside:
            raise SystemExit(
                f"The first readings of {engine} read {twice:,} files twice, leave out {missing:,} files of the "
                f"split and read {outside:,} outside it: a lane or shard is left out or given twice"
            )
    counts, read_again = {}, {}
    for engine, files in sorted(answers.items()):
        folder = out / engine
        folder.mkdir(parents=True, exist_ok=True)
        records = []
        for name, (run, row, plan) in sorted(files.items()):
            status, sha, chars = row["status"], "", 0
            kept = run / "text" / engine / (name + ".txt")
            if status in KEPT and not kept.exists():
                raise SystemExit(f"{run} lost the text of {name} ({engine}), which its CSV calls {status}")
            if status in KEPT:
                raw = kept.read_bytes()
                if hashlib.sha256(raw).hexdigest() != row["sha256"]:
                    raise SystemExit(
                        f"The kept text of {name} ({engine}) in {run} has not the hash of its CSV"
                    )
                text = raw.decode()
                status = "ok" if rule(text) else "empty"
                sha, chars = hashlib.sha256(raw).hexdigest(), len(text)
                (folder / (name + ".z")).write_bytes(zlib.compress(raw, 9))
            lost = (
                {"engine_status": row["engine_status"], "lost_pages": int(row.get("lost_pages") or 0)}
                if row.get("engine_status")
                else {}
            )
            records.append(
                {
                    **lost,
                    "file": name,
                    "engine": engine,
                    "status": status,
                    "sha": sha,
                    "chars": chars,
                    "ms": None,  # a text run's times are no measurement (part of the card was shared): none reach a ledger
                    "version": version(plan, engine),
                    "worker": 0,
                    "peak_mib": None,
                    "run": str(run),
                }
            )
        (folder / "worker-0.jsonl").write_text("".join(json.dumps(r) + "\n" for r in records))
        counts[engine] = dict(collections.Counter(r["status"] for r in records))
        # every file that ended at a limit somewhere: its first answer, and the one that counts
        read_again[engine] = {
            r["file"]: {"first": first[engine][r["file"]], "final": ended(r)}
            for r in records
            if first[engine][r["file"]] in (*AGAIN, "partial") or ended(r) in (*AGAIN, "partial")
        }
    (out / "export.json").write_text(
        json.dumps(
            {
                "runs": [str(r) for r in runs],
                "counts": counts,
                "read_again": read_again,
                "rule": "speed/worker.py has_text",
            },
            indent=1,
        )
        + "\n"
    )
    return counts


def variation(first, second, first_scores, second_scores, engine="docling"):
    """A reader's read-to-read variation (decided on 17 December 2026): the files of the second read (`second`, an
    export folder) against the same files of the first (`first`), by text, by line (lines of either text outside their
    common part) and by the scores of comparison/full.py (each read's full-files.csv), in points."""

    def texts(folder):
        found = {}
        for path in sorted((folder / engine).glob("worker-*.jsonl")):
            for r in map(json.loads, path.read_text().splitlines()):
                stored = folder / engine / (r["file"] + ".z")
                ok = r["status"] in KEPT and stored.exists()
                found[r["file"]] = zlib.decompress(stored.read_bytes()).decode() if ok else ""
        return found

    def scores(path):
        with path.open(newline="", encoding="utf-8") as f:
            return {r["file"]: r for r in csv.DictReader(f) if r["engine"] == engine}

    one, two = texts(first), texts(second)
    names = sorted(two)
    if missing := [n for n in names if n not in one]:
        raise SystemExit(f"{len(missing)} files of the second read have no first read")
    differ = [n for n in names if one[n] != two[n]]
    lines = 0
    for n in differ:
        a, b = one[n].splitlines(), two[n].splitlines()
        ops = difflib.SequenceMatcher(None, a, b, autojunk=False).get_opcodes()
        lines += sum((i2 - i1) + (j2 - j1) for tag, i1, i2, j1, j2 in ops if tag != "equal")
    before, after = scores(first_scores), scores(second_scores)
    moved = {}
    for key in ("recall", "precision", "order_recall"):
        steps = [
            abs(float(after[n][key] or 0) - float(before[n][key] or 0)) * 100
            for n in names
            if n in before and n in after
        ]
        moved[key] = {"mean": sum(steps) / len(steps), "max": max(steps)} if steps else None
    return {"engine": engine, "files": len(names), "differ": len(differ), "lines": lines, "scores": moved}


def data_folder(data, outputs, dist, corpus=None, refs=None):
    """DATA: a link to every entry of `dist`, and in it a benchmark folder whose output links to `outputs`. With
    `corpus` and `refs` (another set of files: corpus_folder() and references.py over it), its corpus and refs link to
    them, and its jats is an empty folder of its own: no JATS is known for such files."""
    if (corpus is None) != (refs is None):
        raise SystemExit("Give another set of files with both its corpus and its references")
    own = {"output": outputs, **({"corpus": corpus, "refs": refs} if corpus is not None else {})}
    data.mkdir(parents=True, exist_ok=True)
    for entry in sorted(dist.iterdir()):
        if entry.name != BENCHMARK and not (data / entry.name).exists():
            (data / entry.name).symlink_to(entry.resolve())
    bench = data / BENCHMARK
    bench.mkdir(exist_ok=True)
    mine = {"jats"} if corpus is not None else set()
    for entry in sorted((dist / BENCHMARK).iterdir()):
        if entry.name not in own and entry.name not in mine and not (bench / entry.name).exists():
            (bench / entry.name).symlink_to(entry.resolve())
    for name, target in own.items():
        link = bench / name
        if (link.exists() or link.is_symlink()) and link.resolve() != target.resolve():
            raise SystemExit(f"{link} links to {link.resolve()}: use a new folder for other texts or files")
        if not link.exists():
            link.symlink_to(target.resolve())
    for name in mine:
        if (bench / name).is_symlink():
            raise SystemExit(f"{bench / name} links to {(bench / name).resolve()}: use a new folder")
        (bench / name).mkdir(exist_ok=True)
    return data


def corpus_folder(dest, sources):
    """A corpus folder of a folder of other files (`sources`/files and sources.jsonl, such as the unseen set): a link to
    each file, after its SHA-256 is checked against its name in sources.jsonl, and manifest.jsonl in the frozen
    corpus's form (bytes, file, format, group, sha256), sorted by file. The group is the source's own, else its maker;
    a source with neither stops the folder. Returns the counts by format."""
    rows = [
        json.loads(s)
        for s in (sources / "sources.jsonl").read_text(encoding="utf-8").split("\n")
        if s.strip()
    ]
    files = dest / "files"
    files.mkdir(parents=True, exist_ok=True)
    manifest = []
    for r in sorted(rows, key=lambda r: r["file"]):
        path = sources / "files" / r["file"]
        with path.open("rb") as stream:
            sha = hashlib.file_digest(stream, "sha256").hexdigest()
        if sha != r.get("sha256", sha) or not r["file"].startswith(sha):
            raise SystemExit(f"{path} has not the SHA-256 of its name and its row in sources.jsonl")
        group = r.get("group") or r.get("maker")
        if not group:
            raise SystemExit(f"{r['file']} names neither its group nor its maker in sources.jsonl")
        link = files / r["file"]
        if link.is_symlink() and link.resolve() != path.resolve():
            raise SystemExit(f"{link} links to another file: use a new folder")
        if not link.exists():
            link.symlink_to(path.resolve())
        manifest.append(
            {
                "bytes": path.stat().st_size,
                "file": r["file"],
                "format": r.get("format") or r["file"].rsplit(".", 1)[-1].lower(),
                "group": group,
                "sha256": sha,
            }
        )
    (dest / "manifest.jsonl").write_text("".join(json.dumps(r) + "\n" for r in manifest))
    return dict(sorted(collections.Counter(r["format"] for r in manifest).items()))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    e = sub.add_parser("export")
    e.add_argument("out", type=Path)
    e.add_argument("runs", type=Path, nargs="+")
    d = sub.add_parser("data")
    d.add_argument("data", type=Path)
    d.add_argument("--outputs", type=Path, required=True)
    d.add_argument("--corpus", type=Path, help="corpus folder of another set of files (rivals.py corpus)")
    d.add_argument("--refs", type=Path, help="references.py's folder over that corpus")
    c = sub.add_parser("corpus")
    c.add_argument("corpus", type=Path)
    c.add_argument("--sources", type=Path, required=True, help="a folder with files/ and sources.jsonl")
    v = sub.add_parser("variation")
    v.add_argument("out", type=Path)
    for name in ("--first", "--second", "--first-scores", "--second-scores"):
        v.add_argument(name, type=Path, required=True)
    v.add_argument("--engine", default="docling")
    a = p.parse_args()
    if a.command == "variation":
        found = variation(a.first, a.second, a.first_scores, a.second_scores, a.engine)
        a.out.write_text(json.dumps(found, indent=1) + "\n")
        print(json.dumps(found))
    elif a.command == "export":
        for engine, count in export(a.out, a.runs).items():
            print(f"{engine}: {count}")
    elif a.command == "corpus":
        print(json.dumps(corpus_folder(a.corpus, a.sources)))
    else:
        sys.path[:0] = [str(HERE.parent)]
        from local_data import root

        data_folder(a.data, a.outputs, root(), a.corpus, a.refs)
        print(f"DOCTWILL_DATA={a.data}")


if __name__ == "__main__":
    main()
