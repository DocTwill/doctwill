"""Bounded per-file sweep of a frozen manifest. Keep one receipt per input per engine.

The input files are already local. Run in an isolated network namespace. Host
capacity and the worker counts must be published with throughput measurements.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import queue
import selectors
import signal
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ENGINES = ("docling", "markitdown", "doctwill", "tika", "xberg", "pymupdf4llm")


def stop(proc):
    if proc is None:
        return
    if proc.poll() is None:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    proc.wait()


def receive(proc, limit, seconds):
    start = time.monotonic()
    with selectors.DefaultSelector() as selector:
        selector.register(proc.stdout, selectors.EVENT_READ)
        while time.monotonic() - start < seconds:
            if selector.select(1):
                line = proc.stdout.readline()
                if not line:
                    raise EOFError
                return json.loads(line)
            status = Path(f"/proc/{proc.pid}/status")
            if status.exists():
                for line in status.read_text().splitlines():
                    if line.startswith("VmRSS:") and int(line.split()[1]) > limit * 1024:
                        raise MemoryError
    raise TimeoutError


def worker(a, tasks, n):
    engine = a.engine
    proc = None
    folder = a.out / engine
    home = folder / f"home-{n}"
    home.mkdir(parents=True, exist_ok=True)
    env = {
        "PATH": "/usr/bin:/bin",
        "HOME": str(home.resolve()),
        "LANG": "C.UTF-8",
        "OMP_NUM_THREADS": str(a.threads),
        "DOCTWILL_BENCH_ORT_THREADS": str(a.threads),
        "OPENBLAS_NUM_THREADS": "1",
        "MKL_NUM_THREADS": str(a.threads),
        "RAYON_NUM_THREADS": str(a.threads),
        "HF_HUB_OFFLINE": "1",
        "HF_HUB_DISABLE_TELEMETRY": "1",
        "TOKENIZERS_PARALLELISM": "false",
        "DOCLING_ARTIFACTS_PATH": str(a.models.resolve()),
        "TMPDIR": str(home.resolve()),
    }
    cmd = [
        str((a.envs / engine / "bin/python").absolute()),
        "-I",
        str(a.worker.resolve()),
        engine,
        str(folder.resolve()),
    ]
    with (
        (folder / f"worker-{n}.log").open("a") as err,
        (folder / f"worker-{n}.jsonl").open("a", buffering=1) as log,
    ):
        try:
            while True:
                try:
                    row = tasks.get(timeout=2)
                except queue.Empty:
                    continue
                if row is None:
                    return
                if proc is None:
                    proc = subprocess.Popen(
                        cmd,
                        env=env,
                        cwd=home,
                        start_new_session=True,
                        text=True,
                        stdin=subprocess.PIPE,
                        stdout=subprocess.PIPE,
                        stderr=err,
                    )
                    info = receive(proc, a.memory, 240)
                    print(json.dumps(info), file=err, flush=True)
                start = time.perf_counter()
                try:
                    print(
                        json.dumps({"path": str((a.root / "files" / row["file"]).resolve()), "save": True}),
                        file=proc.stdin,
                        flush=True,
                    )
                    reply = receive(proc, a.memory, a.timeout)
                except (EOFError, OSError, ValueError, MemoryError, TimeoutError) as exc:
                    reply = {
                        "status": "timeout" if isinstance(exc, TimeoutError) else "worker_error",
                        "error": type(exc).__name__,
                        "ms": round((time.perf_counter() - start) * 1000, 4),
                    }
                    stop(proc)
                    proc = None
                print(
                    json.dumps(
                        {
                            "engine": engine,
                            "file": row["file"],
                            "worker": n,
                            "version": info["version"],
                            **reply,
                        }
                    ),
                    file=log,
                    flush=True,
                )
        finally:
            stop(proc)


def complete(root, row):
    path = root / "files" / row["file"]
    if path.name != row["sha256"] + "." + row["format"] or path.parent != root / "files":
        raise ValueError("Invalid manifest")
    if not path.exists() or path.stat().st_size != row["bytes"]:
        return False
    if hashlib.sha256(path.read_bytes()).hexdigest() != row["sha256"]:
        raise ValueError(path.name)
    return True


def main(a):
    now = time.monotonic()
    root = a.out / a.engine
    root.mkdir(exist_ok=True, parents=True)
    rows = [json.loads(s) for s in (a.root / "manifest.jsonl").read_text().splitlines()]
    prior = [json.loads(s)["file"] for f in root.glob("worker-*.jsonl") for s in f.read_text().splitlines()]
    if len(prior) != len(set(prior)):
        raise ValueError("Duplicate receipts")
    skip = set(prior)
    pending = [
        r for r in rows if r["file"] not in skip and (a.engine != "pymupdf4llm" or r["format"] == "pdf")
    ]
    pending.sort(key=lambda r: -r["bytes"])
    tasks = queue.Queue()
    with ThreadPoolExecutor(a.jobs) as pool:
        futures = [pool.submit(worker, a, tasks, n) for n in range(a.jobs)]
        try:
            while pending:
                for f in futures:
                    if f.done():
                        f.result()
                missing = []
                for r in pending:
                    if complete(a.root, r):
                        tasks.put(r)
                    else:
                        missing.append(r)
                if missing and (not a.wait or time.monotonic() - now > 2400):
                    raise ValueError(f"{len(missing)} missing sources")
                if len(pending) != len(missing):
                    print("waiting for", len(missing), "queued", tasks.qsize(), flush=True)
                pending = missing
                if pending:
                    time.sleep(8)
        finally:
            for _ in futures:
                tasks.put(None)
        for f in futures:
            f.result()
    print("finished", a.engine, time.monotonic() - now, flush=True)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("engine", choices=ENGINES)
    cli.add_argument("--root", default=Path("data"), type=Path)
    cli.add_argument("--out", default=Path("out"), type=Path)
    cli.add_argument("--envs", default=Path("env"), type=Path)
    cli.add_argument("--models", default=Path("models"), type=Path)
    cli.add_argument("--worker", default=Path("app/worker.py"), type=Path)
    cli.add_argument("--jobs", type=int, default=1)
    cli.add_argument("--threads", type=int, default=4)
    cli.add_argument("--memory", type=int, default=6400)
    cli.add_argument("--timeout", type=int, default=300)
    cli.add_argument("--wait", action="store_true", help="Accept late arrivals only after hash verification")
    main(cli.parse_args())
