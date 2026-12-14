"""Compare warm Python load-to-Markdown calls in separate processes. No models or network."""

import argparse
import gc
import hashlib
import json
import platform
import resource
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def measure(engine, path, repeats):
    if engine == "doctwill":
        from doctwill import Loader

        loader = Loader()
    else:
        from doc2mark import UnifiedDocumentLoader

        loader = UnifiedDocumentLoader(ocr_provider=None, judge="none")
    times = []
    for iteration in range(1 + repeats):
        gc.collect()
        start = time.perf_counter_ns()
        result = loader.load(path)
        markdown = result.content
        elapsed = time.perf_counter_ns() - start
        if not markdown.strip():
            raise ValueError(f"No content for {path.name}")
        if iteration:
            times.append(elapsed / 1e6)
        digest = hashlib.sha256(markdown.encode()).hexdigest()
        length = len(markdown)
        if path.name.startswith("rows."):
            for marker in ("ID000000", "München", "台北", "last-row"):
                if marker not in markdown:
                    raise ValueError(f"{path.name} lost {marker!r}")
        del result, markdown
    rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / (1048576 if sys.platform == "darwin" else 1024)
    return {
        "ms": round(statistics.median(times), 3),
        "rss_mib": round(rss, 1),
        "chars": length,
        "sha256": digest,
    }


def generate(root, count):
    paths = [root / ("rows." + ext) for ext in ("csv", "jsonl", "txt")]
    with (
        paths[0].open("w", encoding="utf-8") as csv,
        paths[1].open("w", encoding="utf-8") as js,
        paths[2].open("w", encoding="utf-8") as text,
    ):
        csv.write("id,site,quantity,note\n")
        for i in range(count):
            row = {
                "id": f"ID{i:06}",
                "site": "台北" if i % 2 else "München",
                "quantity": i,
                "note": "last-row" if i == count - 1 else "stock",
            }
            line = ",".join(map(str, row.values()))
            csv.write(line + "\n")
            js.write(json.dumps(row, ensure_ascii=False) + "\n")
            text.write(line.replace(",", " ") + "\n")
    return paths


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", nargs="*", type=Path)
    parser.add_argument("--rows", type=int, default=50000)
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--engine", choices=("doc2mark", "doctwill"), help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.engine:
        print(json.dumps(measure(args.engine, args.inputs[0], args.repeats)))
        return
    print(
        f"Python {platform.python_version()} on {platform.system()} {platform.machine()}, "
        f"median of {args.repeats} runs after warmup. RSS includes imports."
    )
    print("| File | doc2mark ms | DocTwill ms | Speedup | doc2mark MiB | DocTwill MiB | Same Markdown |")
    print("|---|---:|---:|---:|---:|---:|---|")
    with tempfile.TemporaryDirectory() as temp:
        inputs = generate(Path(temp), args.rows) if args.rows else []
        for path in inputs + args.inputs:
            stats = []
            for engine in ("doc2mark", "doctwill"):
                command = [
                    sys.executable,
                    __file__,
                    "--engine",
                    engine,
                    "--repeats",
                    str(args.repeats),
                    str(path),
                ]
                output = subprocess.check_output(command, text=True)
                stats.append(json.loads(output.strip().splitlines()[-1]))
            old, new = stats
            print(
                f"| {path.name} | {old['ms']} | {new['ms']} | {old['ms'] / new['ms']:.2f}x | "
                f"{old['rss_mib']} | {new['rss_mib']} | {'yes' if old['sha256'] == new['sha256'] else 'no'} |",
                flush=True,
            )


if __name__ == "__main__":
    main()
