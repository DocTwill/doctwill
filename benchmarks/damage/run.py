"""Read good files and damaged copies through both Python APIs on Linux.

python -I benchmarks/damage/run.py FOLDER RUN.jsonl [--dev --per-format 20 --jobs 4]
"""

import argparse
import hashlib
import json
import math
import multiprocessing
import os
import re
import signal
import sys
import tempfile
import time
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from mutate import SEED, copies

MIB = 1 << 20
PANIC = re.compile(rb"panicked at|thread .* panicked|PanicException|fatal runtime error")
HAN = re.compile(r"([\u3400-\u9fff\U00020000-\U000323af])")


def read(path, api):
    import doctwill

    try:
        if api == "load":
            doc = doctwill.load(path)
            return {
                "status": "ok",
                "warnings": len(doc.warnings),
                "format": doc.metadata.get("format"),
            }, doc.content
        docs = list(doctwill.ingest(path))
        status = "no-result" if not docs else next((d.status for d in docs if d.status != "ok"), "ok")
        return {
            "status": status,
            "warnings": sum(len(d.warnings) for d in docs),
            "format": docs[0].format if docs else None,
            "outputs": len(docs),
        }, "\n".join(c["text"] for d in docs for c in d.chunks)
    except doctwill.DocumentError as exc:
        return {"status": "document-error", "error": type(exc).__name__}, ""
    except BaseException as exc:  # noqa: BLE001 - record every unexpected failure
        # PyO3's PanicException does not inherit from Exception.
        return {"status": "exception", "error": type(exc).__name__}, ""


def compare(result, text, good):
    # Count occurrences so losing repeated paragraphs is visible. Also
    # remember words absent altogether, separately from changed frequencies.
    words = Counter(re.findall(r"\w+", HAN.sub(r" \1 ", text)))
    result.update(
        words=words.total(), chars=len(text), nul=text.count("\x00"), replacements=text.count("\ufffd")
    )
    if good is None:
        result["reference"] = words
        return
    known = good.get("reference", {})
    if good["status"] not in ("ok", "partial", "empty", "needs_ocr"):
        return
    total = good["words"]
    kept = sum(min(count, known.get(word, 0)) for word, count in words.items())
    extra = sum(count for word, count in words.items() if word not in known)
    result.update(kept=kept, expected=total, extra=extra)


def isolated(path, api, good, memory_mib):
    """Fork only from a single-threaded supervisor. Keep even native stderr
    and partial results out of the batch's output. wait4 also sees aborts."""
    import resource

    cpu = max(11, math.ceil(10 * good["cpu"]) + 1) if good else 60
    with tempfile.TemporaryFile() as output, tempfile.TemporaryFile() as stderr:
        pid = os.fork()
        if pid == 0:
            try:
                os.dup2(stderr.fileno(), 2)
                os.dup2(stderr.fileno(), 1)
                resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
                resource.setrlimit(resource.RLIMIT_AS, (memory_mib * MIB,) * 2)
                resource.setrlimit(resource.RLIMIT_CPU, (cpu, cpu + 1))
                resource.setrlimit(resource.RLIMIT_FSIZE, (128 * MIB,) * 2)
                signal.signal(signal.SIGALRM, signal.SIG_DFL)
                signal.alarm(max(90, cpu * 5))
                start = time.process_time()
                result, text = read(path, api)
                result["cpu"] = round(time.process_time() - start, 6)
                result["rss"] = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss * 1024
                compare(result, text, good)
                output.write(json.dumps(result, ensure_ascii=False).encode())
                output.flush()
            except BaseException as exc:  # noqa: BLE001 - never return to the pool from the child
                os.write(2, type(exc).__name__.encode())
                os._exit(70)
            os._exit(0)
        _, status, usage = os.wait4(pid, 0)
        code = os.waitstatus_to_exitcode(status)
        stderr.seek(0)
        log = stderr.read(1 << 20)
        if code == 0:
            output.seek(0)
            result = json.load(output)
        else:
            reason = signal.Signals(-code).name if code < 0 else f"exit-{code}"
            result = {
                "status": "timeout" if reason in ("SIGALRM", "SIGXCPU") else "died",
                "error": reason,
                "cpu": round(usage.ru_utime + usage.ru_stime, 6),
                "rss": usage.ru_maxrss * 1024,
            }
        if PANIC.search(log):
            result["panic"] = True
        if b"memory allocation" in log or b"MemoryError" in log or result.get("error") == "MemoryError":
            result["oom"] = True
        return result


def findings(api, current, good):
    status = current["status"]
    if status == "died":
        yield "died"
    if status == "timeout" or good and current["cpu"] > max(10, 10 * good["cpu"]):
        yield "slow"
    if current.get("oom") or current["rss"] > 1_000_000_000 and (not good or good["rss"] <= 1_000_000_000):
        yield "memory"
    if status in ("exception", "no-result"):
        yield "exception"
    if current.get("panic"):
        yield "panic"
    if current.get("extra"):
        yield "new"
    silent = status == "ok" and (api == "ingest" or not current["warnings"])
    if silent and current.get("expected") and 2 * current["kept"] <= current["expected"]:
        yield "silent"


def measure(job):
    import doctwill

    path, args = job
    fmt = path.suffix.lower().lstrip(".")
    base = {"file": path.name, "format": fmt, "seed": args.seed, "version": doctwill.__version__}
    results = []
    good = {}
    with tempfile.TemporaryDirectory(dir=args.output.parent / "cache") as folder:
        try:
            for kind, suffix, raw in copies(path.read_bytes(), fmt, args.seed):
                sample = Path(folder) / ("sample." + suffix)
                sample.write_bytes(raw)
                row = dict(base, kind=kind, size=len(raw), sha256=hashlib.sha256(raw).hexdigest())
                for api in ("load", "ingest"):
                    current = isolated(sample, api, good.get(api), args.memory_mib)
                    current["flags"] = list(findings(api, current, good.get(api)))
                    if kind == "good":
                        good[api] = current.copy()
                        current.pop("reference", None)
                    row[api] = current
                results.append(row)
        except (zipfile.BadZipFile, ValueError, RuntimeError, OSError) as exc:
            results.append(dict(base, kind="generation-error", error=type(exc).__name__))
    return results


def select(args):
    files = defaultdict(list)
    for path in args.folder.iterdir():
        if args.dev and not re.fullmatch(r"[0-3][0-9a-f]{63}\.\w+", path.name):
            continue
        ext = path.suffix.lower().lstrip(".")
        if args.formats and ext not in args.formats.split(","):
            continue
        if ext and not path.is_symlink() and path.is_file():
            files[ext].append((path.stat().st_size, path))
    chosen = [item for group in files.values() for item in sorted(group)[: args.per_format]]
    return [path for size, path in sorted(chosen)]


def warm():
    # Tokenizer initialization is not work caused by a document. A fork
    # shares the read-only vocabulary but inherits no previous file.
    from doctwill import _native

    if hasattr(_native, "count_tokens"):
        _native.count_tokens("sample")


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    cli.add_argument("output", type=Path)
    cli.add_argument("--seed", type=int, default=SEED)
    cli.add_argument("--jobs", type=int, choices=range(1, 5), default=1)
    cli.add_argument("--memory-mib", type=int, default=1536)
    cli.add_argument("--dev", action="store_true", help="only SHA-256 names starting with 0–3")
    cli.add_argument("--per-format", type=int, help="smallest N of each extension")
    cli.add_argument("--formats", help="comma-separated extensions")
    args = cli.parse_args()
    if not sys.platform.startswith("linux") or not sys.flags.isolated:
        cli.error("use python -I on Linux")
    paths = select(args)
    if not paths:
        cli.error("no files matched")
    # An optional numerical library can reserve a stack for every host
    # CPU during import. That can exhaust RLIMIT_AS even on an empty sheet.
    for key in ("OPENBLAS_NUM_THREADS", "OMP_NUM_THREADS", "MKL_NUM_THREADS"):
        os.environ[key] = "1"
    (args.output.parent / "cache").mkdir(parents=True, exist_ok=True)
    with args.output.open("x") as out, multiprocessing.get_context("spawn").Pool(args.jobs, warm) as pool:
        count = errors = 0
        for rows in pool.imap(measure, [(p, args) for p in paths]):
            for row in rows:
                print(json.dumps(row, separators=(",", ":")), file=out)
                count += 1
                errors += row["kind"] == "generation-error"
            out.flush()
    print(f"{len(paths)} files, {count} rows, {errors} generation errors")


if __name__ == "__main__":
    main()
