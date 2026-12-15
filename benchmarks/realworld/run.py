"""Bounded offline process harness. One engine per worker, one result per input, no retries within a run."""

import argparse
import concurrent.futures as cf
import contextlib
import hashlib
import json
import os
import random
import select
import signal
import subprocess
import sys
import time
import traceback
import zlib
from pathlib import Path

ROOT = Path(os.environ["CORPUS"])
SCRIPTS = Path(__file__).resolve().parent
CAP = 32 << 20


def files(split):
    data = [json.loads(s) for s in (ROOT / "manifest.jsonl").read_text().splitlines()]
    expected = int(os.environ.get("DOCTWILL_BENCH_FILE_COUNT", "1000"))
    if not data or len({r["sha256"] for r in data}) != len(data) or len(data) != expected:
        raise ValueError(f"Expected {expected} distinct documents in {ROOT / 'manifest.jsonl'}")
    return [r for r in data if split == "all" or r["split"] == split]


def read_output(run, name):
    return zlib.decompress((ROOT / "evidence" / run / (name + ".z")).read_bytes()).decode("utf8")


def worker(engine, run, xls_engine="auto"):
    from sources import layout, reference, workbook

    with contextlib.redirect_stdout(sys.stderr):
        if engine in ("base", "typed-base", "layout-base"):
            import doc2mark as package

            loader = package.UnifiedDocumentLoader(ocr_provider=None, judge="none")
        elif engine in ("native", "typed-native", "compat", "layout-native"):
            import doctwill as package

            loader = (
                package.Loader()
                if engine == "native"
                else package.UnifiedDocumentLoader(ocr_provider=None, judge="none")
            )
    if engine.startswith("layout-"):
        import tiktoken

        encoder = tiktoken.encoding_for_model("gpt-4o")
    dst = ROOT / "evidence" / run
    for line in sys.stdin:
        name = line.strip()
        path = ROOT / "files" / name
        attrs = {}
        start = time.perf_counter()
        try:
            with contextlib.redirect_stdout(sys.stderr):
                if engine == "reference":
                    text, attrs = reference(path)
                elif engine.startswith("layout-"):
                    text, attrs = layout(package, path, encoder)
                elif engine.startswith("typed-"):
                    kwargs = {}
                    if engine == "typed-native" and path.suffix == ".xls" and xls_engine != "auto":
                        kwargs["xls_engine"] = xls_engine
                    text, attrs = workbook(package, path, **kwargs)
                    if path.suffix == ".xls":
                        attrs["xls_engine"] = xls_engine if engine == "typed-native" else "libreoffice"
                else:
                    doc = loader.load(path)
                    text = doc.content
                    ms = (time.perf_counter() - start) * 1000
                    if engine == "native":
                        meta = doc.metadata
                        attrs = {
                            "pages": meta.get("page_count") or meta.get("slide_count"),
                            "warnings": len(doc.warnings),
                            "tables": len(doc.tables),
                            "merges": sum(len(t["merges"]) for t in doc.tables),
                        }
                    else:
                        attrs = {
                            "pages": doc.metadata.page_count or doc.metadata.slide_count,
                            "tables": len(doc.tables or []),
                        }
                    attrs["ms"] = round(ms, 3)
                    del doc
                attrs.setdefault("ms", round(1000 * (time.perf_counter() - start), 3))
                data = text.encode()
                if len(data) > CAP:
                    raise ValueError("Output exceeds 32 MiB benchmark cap")
                tmp = dst / (name + ".part")
                tmp.write_bytes(zlib.compress(data, 1))
                tmp.replace(dst / (name + ".z"))
                attrs.update(
                    status="ok" if text.strip() else "empty",
                    chars=len(text),
                    digest=hashlib.sha256(data).hexdigest(),
                )
                del data, text
        except BaseException as exc:  # noqa: BLE001 - isolate parser failures, including PyO3 panics
            attrs.update(
                status="error",
                error=type(exc).__name__ + ": " + str(exc)[:350],
                ms=round(1000 * (time.perf_counter() - start), 3),
            )
            traceback.print_exc(limit=3, file=sys.stderr)
        print("DOCTWILL-RESULT " + json.dumps(attrs), flush=True)


def terminate(proc):
    if proc is None:
        return
    if proc.poll() is None:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    proc.wait()


def run_partition(args, items, n):
    import psutil

    dest = ROOT / "evidence" / args.run
    proc = None
    with (
        (dest / f"log-{n}.txt").open("a") as log,
        (dest / f"results-{n}.jsonl").open("a", buffering=1) as journal,
    ):
        try:
            for step, row in enumerate(items):
                if not proc or proc.poll() is not None or step % 60 == 0:
                    terminate(proc)
                    home = dest / "homes" / str(n)
                    home.mkdir(parents=True, exist_ok=True)
                    env = {
                        "HOME": str(home),
                        "PATH": "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin",
                        "LANG": "en_US.UTF-8",
                        "CORPUS": str(ROOT),
                        "TMPDIR": str(home),
                        "TIKTOKEN_CACHE_DIR": "/tmp/data-gym-cache",
                        "OMP_NUM_THREADS": "1",
                        "OPENBLAS_NUM_THREADS": "1",
                        "RAYON_NUM_THREADS": "1",
                        "PYTHONNOUSERSITE": "1",
                        "PYTHONDONTWRITEBYTECODE": "1",
                    }
                    if args.local and args.engine in ("native", "typed-native", "compat", "layout-native"):
                        env["PYTHONPATH"] = str(SCRIPTS.parents[1] / "bindings/python/python")
                    proc = subprocess.Popen(
                        [
                            sys.executable,
                            "-u",
                            __file__,
                            args.engine,
                            args.run,
                            "--worker",
                            "--xls-engine",
                            args.xls_engine,
                        ],
                        cwd=home,
                        env=env,
                        start_new_session=True,
                        stdin=subprocess.PIPE,
                        stdout=subprocess.PIPE,
                        stderr=log,
                    )
                    monitor = psutil.Process(proc.pid)
                name = row["file"]
                log.write(f"\nBEGIN {name}\n")
                log.flush()
                start = time.monotonic()
                response = {}
                rss = 0
                try:
                    proc.stdin.write((name + "\n").encode())
                    proc.stdin.flush()
                    while True:
                        elapsed = time.monotonic() - start
                        if select.select([proc.stdout], [], [], 0.10)[0]:
                            raw = proc.stdout.readline()
                            if not raw:
                                raise OSError(f"exit={proc.poll()}")
                            if raw.startswith(b"DOCTWILL-RESULT "):
                                response = json.loads(raw[16:])
                                break
                        if elapsed > args.timeout:
                            response = {"status": "timeout", "error": f"{args.timeout}s limit"}
                            terminate(proc)
                            break
                        rss = max(rss, monitor.memory_info().rss)
                        if rss > (2100 << 20):
                            response = {"status": "memory_limit", "error": "2.1 GiB per-worker limit"}
                            terminate(proc)
                            break
                except (OSError, ValueError, psutil.Error) as exc:
                    response = {"status": "crash", "error": str(exc)[:180]}
                    terminate(proc)
                response.update(file=name, ext=row["ext"], split=row["split"])
                response.setdefault("ms", round((time.monotonic() - start) * 1000, 2))
                print(json.dumps(response), file=journal)
                if step == 0 and response.get("status") == "crash":
                    raise RuntimeError(f"check {log.name}")
        finally:
            terminate(proc)


def main():
    p = argparse.ArgumentParser()
    p.add_argument(
        "engine",
        choices=(
            "base",
            "native",
            "compat",
            "reference",
            "typed-base",
            "typed-native",
            "layout-base",
            "layout-native",
        ),
    )
    p.add_argument("run")
    p.add_argument("--split", choices=("development", "holdout", "all"), default="development")
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--worker", action="store_true")
    p.add_argument("--local", action="store_true")
    p.add_argument("--xls-engine", choices=("auto", "native", "libreoffice"), default="auto")
    p.add_argument("--timeout", type=int, default=45)
    p.add_argument("--ext", nargs="+")
    p.add_argument("--limit", type=int)
    args = p.parse_args()
    if args.worker:
        worker(args.engine, args.run, args.xls_engine)
        return
    dest = ROOT / "evidence" / args.run
    dest.mkdir(parents=True, exist_ok=True)
    done = {
        json.loads(line)["file"] for f in dest.glob("results-*.jsonl") for line in f.read_text().splitlines()
    }
    items = [r for r in files(args.split) if r["file"] not in done and (not args.ext or r["ext"] in args.ext)]
    random.Random(948).shuffle(items)
    if args.limit:
        items = items[: args.limit]
    for r in items:
        assert hashlib.sha256((ROOT / "files" / r["file"]).read_bytes()).hexdigest() == r["sha256"]
    with cf.ThreadPoolExecutor(args.jobs) as pool:
        futures = [pool.submit(run_partition, args, items[i :: args.jobs], i) for i in range(args.jobs)]
        for future in cf.as_completed(futures):
            future.result()
    print(args.run, len(items), flush=True)


if __name__ == "__main__":
    main()
