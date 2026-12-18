"""ends.py ENV DIR... : how each input ends when the reader of ENV loads it, for one small table.

The inputs and their formats are those of net.py: every file of the folders but the notes kept beside an input, named
input.FORMAT in a folder of its own, with the format that the name of a kept input gives ("pdf-slow-unit-...", "end72-
xlsx-...") or its extension. Each runs in a child process of its own with --limit seconds of processor time and --gib
GiB of address space, no core file and no network, and calls doctwill.load once (with a recognizer of the caller's own
when the name says "+ocr", as net.py does). The input ends in one of:
- read: load gave a document;
- refused, with a message: load raised an ordinary error whose text is not empty;
- refused, without a message: the same with an empty text;
- out of time: the child ran out of processor time (SIGXCPU) or of twice that in wall time;
- out of memory: MemoryError, or the child was killed by the kernel while at the limit;
- ended by a signal: any other end of the process; a panic that reaches the caller counts here too.
Prints the counts and the error types, and writes one line per input to --out (name, end, type, seconds). Holds no
text of a document.
"""

import argparse
import json
import resource
import signal
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import net

CHILD = r"""
import json, os, sys, tempfile, time
import doctwill
path, fmt, ocr = sys.argv[1], sys.argv[2], sys.argv[3] == "ocr"
work = tempfile.TemporaryDirectory(prefix="ends.")
target = os.path.join(work.name, "input." + fmt)
with open(target, "wb") as f:
    f.write(open(path, "rb").read())
class Caller:
    def recognize(self, picture, pages):
        return "A picture of %d bytes." % len(picture)
out = {}
try:
    (doctwill.Loader(ocr=Caller()) if ocr else doctwill.Loader()).load(target)
    out["end"] = "read"
except MemoryError:
    out["end"] = "out of memory"
except Exception as e:
    out.update(end="refused, with a message" if str(e).strip() else "refused, without a message", type=type(e).__name__)
except BaseException as e:
    out.update(end="ended by a signal", type=type(e).__name__)
out["seconds"] = round(time.process_time(), 1)
print(json.dumps(out), flush=True)
"""


def one(python, path, limit, gib):
    def limits():
        resource.setrlimit(resource.RLIMIT_CPU, (limit, limit + 5))
        resource.setrlimit(resource.RLIMIT_AS, (gib << 30, gib << 30))
        resource.setrlimit(resource.RLIMIT_CORE, (0, 0))

    fmt, ocr = net.kind(path.name)
    try:
        p = subprocess.run(
            [python, "-I", "-c", CHILD, str(path), fmt, "ocr" if ocr else "-"],
            capture_output=True,
            text=True,
            timeout=2 * limit,
            preexec_fn=limits,
            check=False,
        )
    except subprocess.TimeoutExpired:
        return {"end": "out of time", "seconds": 2 * limit}
    lines = [x for x in p.stdout.splitlines() if x.startswith("{")]
    if lines:
        return json.loads(lines[-1])
    if p.returncode == -signal.SIGXCPU:
        return {"end": "out of time", "seconds": limit}
    if p.returncode == -signal.SIGKILL or "memory allocation" in p.stderr or "MemoryError" in p.stderr:
        return {"end": "out of memory"}
    return {"end": "ended by a signal", "type": f"exit {p.returncode}"}


def main():
    a = argparse.ArgumentParser()
    a.add_argument("env")
    a.add_argument("dirs", nargs="+")
    a.add_argument("--jobs", type=int, default=32)
    a.add_argument("--limit", type=int, default=120)
    a.add_argument("--gib", type=int, default=8)
    a.add_argument("--out", default="ends.jsonl")
    o = a.parse_args()
    python = str(Path(o.env) / "bin" / "python")
    files = net.inputs(o.dirs)
    with ThreadPoolExecutor(o.jobs) as pool:
        got = list(pool.map(lambda p: one(python, p, o.limit, o.gib), files))
    with open(o.out, "w") as f:
        f.writelines(json.dumps({"name": p.name, **g}) + "\n" for p, g in zip(files, got))
    ends, types = Counter(g["end"] for g in got), Counter(g.get("type") for g in got if g.get("type"))
    print(f"{len(files)} inputs, {o.limit} s of processor time and {o.gib} GiB each, one call of load")
    for end in (
        "read",
        "refused, with a message",
        "refused, without a message",
        "out of time",
        "out of memory",
        "ended by a signal",
    ):
        print(f"  {end:28} {ends[end]:6}  {100 * ends[end] / max(1, len(files)):6.2f} %")
    print("  error types:", ", ".join(f"{t} {n}" for t, n in types.most_common()))


if __name__ == "__main__":
    sys.exit(main())
