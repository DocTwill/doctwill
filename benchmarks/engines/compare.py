"""Interleave repeat passes, each in a new pre-warmed process. Never time two processes together."""

import argparse
import hashlib
import json
import random
import select
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ENGINES = ("docling", "doctwill", "markitdown", "xberg", "doc2mark", "pymupdf4llm")


def load_inputs(root, manifest):
    items = []
    for row in map(json.loads, manifest.read_text().splitlines()):
        f = root / row["file"]
        if (
            f.name != row["sha256"] + "." + row["ext"]
            or f.parent != root
            or hashlib.sha256(f.read_bytes()).hexdigest() != row["sha256"]
        ):
            raise ValueError(f"Invalid file for {row['sha256']}")
        items.append(f.resolve())
    return items


def run_pass(args, engine, index, items, warmups):
    out = args.output / engine
    out.mkdir(exist_ok=True, parents=True)
    home = args.home.resolve()
    env = {
        "HOME": str(home),
        "PATH": "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin",
        "LANG": "en_US.UTF-8",
        "OMP_NUM_THREADS": "4",
        "OPENBLAS_NUM_THREADS": "4",
        "VECLIB_MAXIMUM_THREADS": "4",
        "MKL_NUM_THREADS": "4",
        "RAYON_NUM_THREADS": "4",
        "TOKENIZERS_PARALLELISM": "false",
        "HF_HOME": str(home / "hf"),
        "HF_HUB_OFFLINE": "1",
        "HF_HUB_DISABLE_TELEMETRY": "1",
        "DOCLING_ARTIFACTS_PATH": str(home / ".cache/docling/models"),
    }
    select_files = lambda paths: [p for p in paths if engine != "pymupdf4llm" or p.suffix == ".pdf"]
    command = [
        str(args.envs.absolute() / engine / "bin/python"),
        "-I",
        str(HERE / "worker.py"),
        engine,
        str(out.absolute()),
    ]
    if args.offline:
        command = ["/usr/bin/sandbox-exec", "-p", "(version 1) (allow default) (deny network*)", *command]
    if args.tables:
        command.append("--tables")
    log = out / f"round{index}.log"
    journal = out / f"round{index}.jsonl"
    with log.open("w") as err, journal.open("x") as fp:

        def collect(wait):
            if not select.select([proc.stdout], [], [], wait)[0]:
                raise TimeoutError(f"{engine} exceeded {wait} seconds. Inspect {log}")
            line = proc.stdout.readline()
            if not line:
                raise RuntimeError(f"{engine} worker stopped. Inspect {log}")
            return json.loads(line)

        def ask(path, save):
            proc.stdin.write(json.dumps({"path": str(path), "save": save}) + "\n")
            proc.stdin.flush()
            return collect(150)

        start = time.perf_counter()
        proc = subprocess.Popen(
            command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=err, text=True, cwd=home
        )
        try:
            info = collect(180)
            info["warmup"] = []
            for f in select_files(warmups):
                result = ask(f, False)
                if result["status"] != "ok":
                    raise ValueError(f"{engine} warmup {f.name}: {result['status']}")
                info["warmup"].append({"format": f.suffix, "ms": result["ms"]})
            info["ready_s"] = time.perf_counter() - start
            (out / f"init{index}.json").write_text(json.dumps(info))
            print(engine, info["version"], "round", index, "ready", round(info["ready_s"], 2), flush=True)
            elapsed = 0
            data = select_files(items)
            for i, f in enumerate(data, 1):
                print(f"BEGIN {f.name}", file=err, flush=True)
                result = ask(f, index == 1)
                print(
                    json.dumps({"file": f.name, "engine": engine, "round": index, **result}),
                    file=fp,
                    flush=True,
                )
                elapsed += result["ms"] / 1000
                if i % 20 == 0 or i == len(data):
                    print(engine, index, i, round(elapsed, 3), flush=True)
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("files", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--envs", type=Path, required=True)
    p.add_argument("--home", type=Path, required=True)
    p.add_argument("--offline", action="store_true", help="Use the macOS network-deny sandbox")
    p.add_argument("--engines", nargs="+", choices=(*ENGINES, "tika"), default=ENGINES)
    p.add_argument("--rounds", type=int, nargs="+", default=[1, 2, 3])
    mode = p.add_mutually_exclusive_group()
    mode.add_argument("--aligned", type=Path)
    mode.add_argument(
        "--suite", action="store_true", help="Read manifest.jsonl and warmup.jsonl next to files/"
    )
    p.add_argument("--tables", action="store_true", help="Measure native table exports in a separate run")
    args = p.parse_args()
    if args.tables and not set(args.engines) <= {"docling", "xberg", "doctwill"}:
        p.error("Native grid adapters are available for --engines docling xberg doctwill")
    suite = args.files.parent if args.suite else HERE
    warm = load_inputs(args.files, suite / "warmup.jsonl")
    items = load_inputs(args.files, suite / ("manifest.jsonl" if args.suite else "public.jsonl"))
    if len(items) != len(set(items)) or set(warm) & set(items):
        raise ValueError("Overlapping benchmark inputs")
    if args.aligned:
        items = load_inputs(args.aligned / "files", args.aligned / "manifest.jsonl")
    for r in args.rounds:
        order = list(args.engines)
        if r % 2 == 0:
            order.reverse()
        if r == 3:
            order = order[2:] + order[:2]
        paths = items.copy()
        random.Random(7150 + r).shuffle(paths)
        for engine in order:
            run_pass(args, engine, r, paths, warm)


if __name__ == "__main__":
    main()
