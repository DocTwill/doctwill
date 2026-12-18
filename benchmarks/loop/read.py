"""Read part of the frozen corpus with the installed doctwill build.

  python -I benchmarks/loop/read.py RUN [--formats pdf,xlsx] [--files 0a1b,0c2d] [--split dev|held|all] [--jobs 8]

RUN receives documents.csv, one zlib-compressed text per file under text/ and run.json. A file whose metadata lists
the running heads, running feet and page numbers that left its text (`page_furniture`, PDF) gets them under
furniture/, as zlib-compressed JSON. Keep runs outside the frozen sets, for example under dist/runs. The dev split is
every file whose SHA-256 name starts with 0 to 3. Design rules on it, freeze them, and only then read the held-out
files.
"""

import argparse
import csv
import hashlib
import json
import os
import platform
import subprocess
import sys
import time
import zlib
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from local_data import root

DEV = frozenset("0123")


def load(job):
    import doctwill

    folder, out, case = job
    record = {
        "file": case["file"],
        "format": case["format"],
        "group": case["group"],
        "version": doctwill.__version__,
        "status": "ok",
        "error": "",
        "ms": 0,
        "output_sha256": "",
    }
    text, document = "", None
    start = time.perf_counter()
    try:
        document = doctwill.load(folder / case["file"])
        text = document.content
        if not text.strip():
            record["status"] = "empty"
    except KeyboardInterrupt:
        raise
    except BaseException as e:  # noqa: BLE001 - a Rust panic is not an Exception, and every attempt is recorded
        record.update(status="error", error=f"{type(e).__name__}: {e}"[:200])
    record["ms"] = round((time.perf_counter() - start) * 1000, 4)
    if record["status"] == "ok":
        raw = text.encode()
        record["output_sha256"] = hashlib.sha256(raw).hexdigest()
        (out / "text" / (case["file"] + ".z")).write_bytes(zlib.compress(raw, 1))
    try:
        furniture = (document.metadata or {}).get("page_furniture") if document is not None else None
    except Exception:  # noqa: BLE001 - a build without metadata: no furniture, the text stands
        furniture = None
    if furniture:
        (out / "furniture").mkdir(exist_ok=True)
        (out / "furniture" / (case["file"] + ".json.z")).write_bytes(
            zlib.compress(json.dumps(furniture).encode(), 1)
        )
    return record


def select(cases, formats=(), files=(), split="dev"):
    """Choose by format and by name prefix. A named file is read whatever split it belongs to."""
    if formats:
        cases = [c for c in cases if c["format"] in formats]
    if files:
        return [c for c in cases if c["file"].startswith(tuple(files))]
    if split != "all":
        cases = [c for c in cases if (c["file"][0] in DEV) == (split == "dev")]
    return cases


def revision(here=None):
    """The commit of this worktree and whether it is changed. A copy without .git (made by rsync) records the commit
    that the caller gives in DOCTWILL_COMMIT, and "modified" as the caller states it in DOCTWILL_MODIFIED (true or
    false, as for a copy made with git archive), else as unknown, which the page refuses."""
    here = str(here or Path(__file__).resolve().parent)

    def git(*args):
        done = subprocess.run(["git", "-C", here, *args], capture_output=True, text=True, check=False)
        return done.stdout.strip() if done.returncode == 0 else ""

    commit = git("rev-parse", "HEAD")
    if commit:
        return {"commit": commit, "modified": bool(git("status", "--porcelain", "-uno"))}
    stated = {"true": True, "false": False}.get(os.environ.get("DOCTWILL_MODIFIED", ""))
    return {"commit": os.environ.get("DOCTWILL_COMMIT", ""), "modified": stated}


def native_build():
    """The SHA-256 of the native module that this run loads: which build was read."""
    import doctwill._native as native

    path = Path(native.__file__)
    return {"native": path.name, "native_sha256": hashlib.sha256(path.read_bytes()).hexdigest()}


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("run", type=Path)
    cli.add_argument("--formats", default="")
    cli.add_argument("--files", default="", help="Comma-separated name prefixes")
    cli.add_argument("--split", choices=("dev", "held", "all"), default="dev")
    cli.add_argument("--jobs", type=int, default=8)
    a = cli.parse_args()
    corpus = root() / "benchmark-0.2.0.dev7/corpus"
    cases = [json.loads(line) for line in (corpus / "manifest.jsonl").read_text().splitlines()]
    cases = select(
        cases, set(filter(None, a.formats.split(","))), set(filter(None, a.files.split(","))), a.split
    )
    if not cases:
        cli.error("No file matches")
    (a.run / "text").mkdir(parents=True, exist_ok=True)
    start = time.perf_counter()
    with ProcessPoolExecutor(a.jobs) as pool:  # largest first, so one slow file does not finish alone
        order = sorted(cases, key=lambda c: -c["bytes"])
        records = sorted(
            pool.map(load, [(corpus / "files", a.run, c) for c in order]), key=lambda r: r["file"]
        )
    with (a.run / "documents.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, list(records[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(records)
    about = {
        **revision(),
        **native_build(),
        "version": records[0]["version"],
        "split": a.split,
        "formats": a.formats,
        "files": len(records),
        "python": platform.python_version(),
        "machine": platform.machine(),
        "jobs": a.jobs,
        "seconds": round(time.perf_counter() - start, 1),
    }
    (a.run / "run.json").write_text(json.dumps(about, indent=2) + "\n")
    failed = [r for r in records if r["status"] != "ok"]
    print(f"{len(records)} files, {len(failed)} without text, {about['seconds']} s")
    for r in failed:
        print(" ", r["status"], r["file"][:16], r["format"], r["error"])


if __name__ == "__main__":
    main()
