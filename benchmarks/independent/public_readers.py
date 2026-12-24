"""A set of equal processes of one reader (public_worker.py) for the public benchmarks.

Every process reads one file at a time in the reader's own environment, with the environment variables of the timing run
(benchmarks/speed/run.py: no settings of the user, model downloads off). A file that takes longer than the deadline, or
more memory than the limit, or that ends the process, counts as failed, and a new process goes on with the next file.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import queue
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ENGINES = ("doctwill", "tika", "tika-text", "xberg", "markitdown", "pymupdf4llm", "docling")
DEADLINE = 300  # seconds for one file, as in the timing run
STARTUP = 600
MEMORY_GIB = 32


def timing_run():
    """benchmarks/speed/run.py, under the name that its own tests use: other folders of benchmarks/ have a run.py too."""
    if "speed_run" not in sys.modules:
        spec = importlib.util.spec_from_file_location("speed_run", HERE.parent / "speed/run.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules["speed_run"] = module
        spec.loader.exec_module(module)
    return sys.modules["speed_run"]


class Process(timing_run().Worker):
    """The timing run's guarded process around this benchmark's worker."""

    def __init__(self, engine, form, envs, home, log):
        home = Path(home).resolve()
        self.started = time.monotonic()
        self.memory_mib = MEMORY_GIB * 1024
        self.log = open(log, "a")  # noqa: SIM115 - kept open as long as the process lives
        self.proc = subprocess.Popen(
            [
                str(Path(envs).absolute() / engine.split("-")[0] / "bin/python"),
                "-I",
                str(HERE / "public_worker.py"),
                engine,
                "--form",
                form,
            ],
            env=timing_run().worker_env(argparse.Namespace(envs=Path(envs), home=home), engine),
            cwd=home,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self.log,
            text=True,
            start_new_session=True,
        )
        self.ready = self.receive(STARTUP)

    def read(self, path, save):
        self.proc.stdin.write(json.dumps({"path": str(path), "save": str(save)}) + "\n")
        self.proc.stdin.flush()
        return self.receive(DEADLINE)


class Readers:
    """`count` processes of one reader; `read` may be called from as many threads."""

    def __init__(self, engine, form, envs, home, logs, count):
        self.make = lambda n: Process(engine, form, envs, home, Path(logs) / f"{engine}-{form}-{n}.log")
        Path(logs).mkdir(parents=True, exist_ok=True)
        self.free = queue.Queue()
        for n in range(count):
            self.free.put((n, None))  # a process starts with its first file

    def read(self, path, save):
        """The worker's answer: status `ok`, `empty` (no letter or digit), `error`, `timeout`, `memory` or `crash`."""
        n, process = self.free.get()
        began = time.monotonic()
        try:
            process = process or self.make(n)
            return process.read(path, save)
        except (TimeoutError, MemoryError, EOFError, BrokenPipeError) as exc:
            kind = {"TimeoutError": "timeout", "MemoryError": "memory"}.get(type(exc).__name__, "crash")
            if process is not None:
                process.stop()
                process = None
            return {"status": kind, "chars": 0, "ms": round((time.monotonic() - began) * 1000, 1)}
        finally:
            self.free.put((n, process))

    def stop(self):
        while not self.free.empty():
            _, process = self.free.get()
            if process is not None:
                process.stop()
