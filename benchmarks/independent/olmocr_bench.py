"""olmOCR-bench (Ai2, data ODC-BY, scorer Apache-2.0) on the six readers without OCR, scored by its own scorer.

  python -I benchmarks/independent/olmocr_bench.py prepare DATA OUT --split dev
  python -I benchmarks/independent/olmocr_bench.py convert OUT --envs ENVS --home HOME [--engines ...]
  python -I benchmarks/independent/olmocr_bench.py score OUT --scorer SCORER_PYTHON

DATA is the benchmark's `bench_data` folder at a fixed revision (benchmarks/independent/setup.sh fetches it). `prepare`
builds a scoring folder OUT in the layout the scorer reads: `pdfs/` (links to the pages), the test files limited to the
split's pages, and one folder per reader. The split follows the SHA-256 of each page file: `dev` takes the pages whose
hash starts with 0-3, `held` the others, `all` every page; before the final run only `dev` may be looked at.

`convert` runs each reader through benchmarks/speed/worker.py, with the settings of the timing run and no network, and
writes its text as `<reader>/<category>/<page>_pg1_repeat1.md`. A page that fails, gives no text or passes the deadline
gets an empty file, so it stays in the denominator. Per-page status and the workers' logs go to `OUT-logs/` beside
OUT, since the scorer takes every folder in OUT but `pdfs/` for a reader. `score` runs `python -m olmocr.bench.benchmark --dir OUT` of the
pinned scorer unchanged and keeps its whole output, then writes the per-category table to `scores.csv` and `scores.md`.
The scorer's output stream escapes what it cannot print (PYTHONIOENCODING=utf-8:backslashreplace): when KaTeX cannot
parse an equation, the scorer prints KaTeX's message, which quotes the equation cut by UTF-16 units and can hold half of
a letter outside the Basic Multilingual Plane; printed strictly, that raised an error in the final run of eb55c9d0 on
four tests of Xberg's page arxiv_math/2503.08240_pg9, and the scorer gave Xberg no score. With the escape the scorer
goes on by its own error path (the equation does not render, the test fails as written). A reader for which a test
still raises an error gets no score from the scorer (FAILED (errors)): its cells stay empty and its `status` says not
measured, with the number of those tests; it is never shown as 0.
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import importlib.util
import json
import os
import re
import subprocess
import sys
import time
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent


def timing_run():
    """benchmarks/speed/run.py, loaded by its path under the name that its own tests use: other folders of benchmarks/
    have a run.py too."""
    if "speed_run" not in sys.modules:
        spec = importlib.util.spec_from_file_location("speed_run", HERE.parent / "speed/run.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules["speed_run"] = module
        spec.loader.exec_module(module)
    return sys.modules["speed_run"]


speed = timing_run()

ENGINES = ("doctwill", "tika", "tika-text", "xberg", "markitdown", "pymupdf4llm", "docling")
DEV = frozenset("0123")
DATA_REVISION = "54a96a6fb6a2bd3b297e59869491db4d3625b711"  # huggingface.co/datasets/allenai/olmOCR-bench
SCORER_COMMIT = "f7cfe4c22098b154c76b6ec950d1c0a464eecf8d"  # github.com/allenai/olmocr
CATEGORIES = {  # test file -> the column name of the published table
    "arxiv_math.jsonl": "ArXiv",
    "old_scans_math.jsonl": "Old scans math",
    "table_tests.jsonl": "Tables",
    "old_scans.jsonl": "Old scans",
    "headers_footers.jsonl": "Headers & footers",
    "multi_column.jsonl": "Multi column",
    "long_tiny_text.jsonl": "Long tiny text",
    "baseline": "Base",
}


def log_folder(out):
    """Beside the scoring folder, not in it: the scorer takes every folder in it but pdfs/ for a reader."""
    return out.parent / f"{out.name}-logs"


def sha256(path):
    with open(path, "rb") as fp:
        return hashlib.file_digest(fp, "sha256").hexdigest()


def in_split(digest, split):
    return split == "all" or (digest[0] in DEV) == (split == "dev")


def prepare(a):
    data, out = a.data.resolve(), a.out
    pages = sorted(p.relative_to(data / "pdfs").as_posix() for p in (data / "pdfs").rglob("*.pdf"))
    if not pages:
        raise SystemExit(f"No pages under {data / 'pdfs'}")
    digests = {p: sha256(data / "pdfs" / p) for p in pages}
    chosen = {p for p in pages if in_split(digests[p], a.split)}
    (out / "pdfs").mkdir(parents=True, exist_ok=True)
    for p in sorted(chosen):
        link = out / "pdfs" / p
        link.parent.mkdir(parents=True, exist_ok=True)
        if not link.is_symlink():
            link.symlink_to(data / "pdfs" / p)
    tests = Counter()
    for source in sorted(data.glob("*.jsonl")):
        kept = [
            s
            for s in source.read_text(encoding="utf-8").split("\n")
            if s.strip() and json.loads(s)["pdf"] in chosen
        ]
        if kept:
            (out / source.name).write_text("\n".join(kept) + "\n")
            tests[source.name] = len(kept)
    about = {
        "data": str(data),
        "data_revision": DATA_REVISION,
        "split": a.split,
        "rule": "SHA-256 of the page file; dev = first hex digit 0-3",
        "pages": len(chosen),
        "pages_all": len(pages),
        "pages_sha256": hashlib.sha256("\n".join(sorted(chosen)).encode()).hexdigest(),
        "per_category": dict(Counter(p.split("/")[0] for p in chosen)),
        "tests": dict(tests),
    }
    (out / "split.json").write_text(json.dumps(about, indent=1) + "\n")
    print(json.dumps(about, indent=1))


def convert(a):
    out = a.out
    pages = sorted(p.relative_to(out / "pdfs").as_posix() for p in (out / "pdfs").rglob("*.pdf"))
    if not pages:
        raise SystemExit("Run prepare first")
    worker_args = argparse.Namespace(
        envs=a.envs,
        home=a.home,
        docling_device=a.docling_device,
        offline=not a.no_offline,
        memory_gib=a.memory_gib,
        startup_timeout=a.startup_timeout,
    )
    log_folder(out).mkdir(exist_ok=True)
    builds = log_folder(out) / "builds.json"  # the readers' builds, for identity.json
    known = json.loads(builds.read_text()) if builds.exists() else {}
    known.update(speed.builds(worker_args, a.engines))
    builds.write_text(json.dumps(known, indent=1) + "\n")
    for engine in a.engines:
        target = out / engine
        status_path = log_folder(out) / f"{engine}.csv"
        done = {}
        if status_path.exists():
            done = {r["page"]: r for r in csv.DictReader(status_path.open())}
        todo = [p for p in pages if p not in done]
        print(f"{engine}: {len(todo)} of {len(pages)} pages to read", flush=True)
        if not todo:
            continue
        log = log_folder(out) / f"{engine}.log"
        worker = speed.Worker(worker_args, engine, log)
        began = time.monotonic()
        fresh = not status_path.exists()
        with status_path.open("a", newline="") as fp:
            writer = csv.DictWriter(fp, ["page", "status", "ms", "chars", "error"], lineterminator="\n")
            if fresh:
                writer.writeheader()
            for page in todo:
                save = target / (page[: -len(".pdf")] + "_pg1_repeat1.md")
                try:
                    reply = worker.ask_saving(out / "pdfs" / page, a.timeout, save)
                except (TimeoutError, EOFError, MemoryError) as exc:
                    reply = {
                        "status": {"TimeoutError": "timeout", "MemoryError": "memory"}.get(
                            type(exc).__name__, "crash"
                        )
                    }
                    worker.stop()
                    worker = speed.Worker(worker_args, engine, log)
                if reply.get("status") != "ok":
                    save.parent.mkdir(parents=True, exist_ok=True)
                    save.write_text("")  # a failure stays in the denominator as an empty page
                writer.writerow(
                    {
                        "page": page,
                        "status": reply.get("status"),
                        "ms": round(reply.get("ms") or 0, 1),
                        "chars": reply.get("chars") or 0,
                        "error": (reply.get("error") or "")[:200],
                    }
                )
                fp.flush()
        worker.stop()
        counts = Counter(r["status"] for r in csv.DictReader(status_path.open()))
        print(f"{engine}: {dict(counts)} in {time.monotonic() - began:.0f} s", flush=True)


_NAME = re.compile(r"^(\S+)\s*: Average Score: ")
_TOTAL = re.compile(r"^(\S+)\s*: Average Score: ([\d.]+)% ± ([\d.]+)%")
_FILE = re.compile(r"^\s+(\S+)\s*: ([\d.]+)% \((\d+)/(\d+) tests\)")
_TYPE = re.compile(r"^\s+(\w+)\s*: ([\d.]+)% average pass rate over (\d+) tests")


def parse(text):
    """The final summary of the scorer: overall score with its interval, pass rate per test file and per type, and the
    number of tests that raised an error for each reader (the `[ERROR]` lines under its `Candidate:` line)."""
    found, current = {}, None
    at = text.find("Final Summary")
    errors, reader = Counter(), None
    for line in text[: max(at, 0)].splitlines():
        if line.startswith("Candidate: "):
            reader = line[len("Candidate: ") :].strip()
        elif reader and line.strip().startswith("[ERROR]"):
            errors[reader] += 1
    summary = text[at:]
    for line in summary.splitlines():
        if m := _NAME.match(line):
            # A reader with a missing or unreadable page prints "FAILED (errors)": it keeps its lines, and no score.
            total = _TOTAL.match(line)
            current = found.setdefault(
                m[1],
                {
                    "overall": float(total[2]) if total else None,
                    "half_width": float(total[3]) if total else None,
                    "files": {},
                    "types": {},
                    "errors": errors[m[1]],
                },
            )
        elif current is not None and (m := _FILE.match(line)):
            current["files"][m[1]] = {"score": float(m[2]), "passed": int(m[3]), "tests": int(m[4])}
        elif current is not None and (m := _TYPE.match(line)):
            current["types"][m[1]] = {"score": float(m[2]), "tests": int(m[3])}
    return found


def not_measured(errors):
    """Why a reader has no score: the scorer gives none to a reader for which any test raised an error."""
    return (
        f"not measured: the pinned scorer raised an error on {errors} of its tests for this reader and then gives it "
        "no score (FAILED (errors)), its per-file lines print 0 of every file"
    )


def score(a):
    out = a.out
    command = [
        str(a.scorer),
        "-m",
        "olmocr.bench.benchmark",
        "--dir",
        str(out),
        "--bootstrap_samples",
        "1000",
    ]
    began = time.monotonic()
    printable = {**os.environ, "PYTHONIOENCODING": "utf-8:backslashreplace"}  # see the docstring
    done = subprocess.run(command, capture_output=True, text=True, check=False, env=printable)
    (out / "score.txt").write_text(done.stdout + "\n--- stderr\n" + done.stderr[-20000:])
    if done.returncode != 0:
        raise SystemExit(f"The scorer failed with {done.returncode}; see {out / 'score.txt'}")
    results = parse(done.stdout)
    rows = []
    for engine, r in sorted(
        results.items(), key=lambda kv: -(kv[1]["overall"] if kv[1]["overall"] is not None else -1)
    ):
        row = {"reader": engine, "overall": r["overall"], "half_width": r["half_width"]}
        for name, column in CATEGORIES.items():
            # A reader that the scorer failed (FAILED (errors)) has no score of any file: the scorer prints 0/N for
            # each of them, which is no measurement. Its cells stay empty: not measured, never 0.
            entry = r["files"].get(name) if r["overall"] is not None else None
            row[column] = entry["score"] if entry else ""
            row[column + " tests"] = entry["tests"] if entry else ""
        row["status"] = "measured" if r["overall"] is not None else not_measured(r.get("errors", 0))
        rows.append(row)
    with (out / "scores.csv").open("w", newline="") as fp:
        writer = csv.DictWriter(fp, list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    statuses = defaultdict(Counter)
    for path in log_folder(out).glob("*.csv"):
        for r in csv.DictReader(path.open()):
            statuses[path.stem][r["status"]] += 1
    split = json.loads((out / "split.json").read_text())
    columns = list(CATEGORIES.values())
    lines = [
        f"# olmOCR-bench, {split['split']} pages ({split['pages']} of {split['pages_all']})",
        "",
        f"Data revision {DATA_REVISION}, scorer commit {SCORER_COMMIT}, unchanged; {time.monotonic() - began:.0f} s.",
        "No reader uses OCR, so scanned pages and formulas drawn as pictures cannot be read by any of them.",
        "",
        "| reader | " + " | ".join(columns) + " | overall |",
        "|---|" + "---:|" * (len(columns) + 1),
    ]
    for row in rows:
        cells = [f"{row[c]:.1f}" if row[c] != "" else "" for c in columns]
        overall = (
            "not measured" if row["overall"] is None else f"{row['overall']:.1f} ± {row['half_width']:.1f}"
        )
        lines.append(f"| {row['reader']} | " + " | ".join(cells) + f" | {overall} |")
    failed = [f"{row['reader']}: {row['status']}." for row in rows if row["overall"] is None]
    lines += ["", *failed] if failed else []
    lines += ["", "Pages per reader: " + "; ".join(f"{e} {dict(c)}" for e, c in sorted(statuses.items()))]
    (out / "scores.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))
    sys.path.insert(0, str(HERE.parent))
    import identity

    builds = log_folder(out) / "builds.json"
    built = (json.loads(builds.read_text()) if builds.exists() else {}).get("doctwill")
    identity.write(
        out,
        "olmocr_bench.py",
        split["split"],
        [p.relative_to(out / "pdfs").as_posix() for p in (out / "pdfs").rglob("*.pdf")],
        corpus=f"olmOCR-bench {DATA_REVISION}",
        doctwill=None
        if built is None
        else {
            "commit": built.get("commit") or "",
            "native": built.get("native_sha256") or "",
            "modified": built.get("modified"),
        },
        references={"scorer": f"olmOCR-bench scorer {SCORER_COMMIT}"},
        rows="scores.csv",
    )


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    first = sub.add_parser("prepare")
    first.add_argument("data", type=Path)
    first.add_argument("out", type=Path)
    first.add_argument("--split", choices=("dev", "held", "all"), default="dev")
    second = sub.add_parser("convert")
    second.add_argument("out", type=Path)
    second.add_argument("--envs", type=Path, required=True)
    second.add_argument("--home", type=Path, required=True)
    second.add_argument("--engines", nargs="+", choices=ENGINES, default=list(ENGINES))
    second.add_argument("--docling-device", default="cpu")
    second.add_argument("--timeout", type=float, default=300)
    second.add_argument("--startup-timeout", type=float, default=600)
    second.add_argument("--memory-gib", type=float, default=32)
    second.add_argument("--no-offline", action="store_true")
    third = sub.add_parser("score")
    third.add_argument("out", type=Path)
    third.add_argument(
        "--scorer", type=Path, required=True, help="python of the environment with olmocr[bench]"
    )
    a = p.parse_args()
    {"prepare": prepare, "convert": convert, "score": score}[a.command](a)


if __name__ == "__main__":
    main()
