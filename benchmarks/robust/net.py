"""net.py ENV DIR... : every input of the folders through every public entry point of the reader of ENV, to see whether
a fault inside the reader reaches the caller as a panic.

Each input runs in a child process of its own (120 s of processor time, 4 GiB of address space, no core file), which
calls in turn: load and load_bytes (module and Loader), Loader.batch and Loader.batch_files (1 and 4 workers), convert
to markdown, text, html, xml, json and chunks, convert_all (1 and 4 workers), Loader.rows and Loader.records, and,
last, for a PDF or a picture, to_png (module, with the path) and Loader.to_png (with the bytes), where the reader has
them. An input whose name says "+ocr" (as fuzzing names them) is read with a recognizer of the caller's own. Each call
gives ok, the type of an ordinary error, NOT PNG when to_png gives back anything but a list of PNG files, or PANIC
when an exception that is not an Exception (PanicException) reaches the caller; the child may also end by a signal or
run out of time. Prints one line for each input that panics, ends or gives no PNG, then the totals per entry point.
Holds no text of a document.
"""

import argparse
import json
import re
import resource
import subprocess
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

PICTURES = {
    "pdf",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "tif",
    "tiff",
    "bmp",
    "webp",
    "svg",
    "svgz",
    "emf",
    "emz",
    "wmf",
    "wmz",
}
CHILD = r"""
import json, os, sys, tempfile, time
import doctwill
path, ext, ocr = sys.argv[1], sys.argv[2], sys.argv[3] == "ocr"
PICTURES = {"pdf", "png", "jpg", "jpeg", "gif", "tif", "tiff", "bmp", "webp", "svg", "svgz", "emf", "emz", "wmf", "wmz"}


class Caller:
    def recognize(self, picture, pages):
        return "A picture of %d bytes." % len(picture)


options = {"ocr": Caller()} if ocr else {}
raw = open(path, "rb").read()
work = tempfile.TemporaryDirectory(prefix="net.")
name = "input." + ext
target = os.path.join(work.name, name)
with open(target, "wb") as f:
    f.write(raw)


def call(key, f):
    began = time.process_time()
    try:
        f()
        got = "ok"
    except TypeError as e:
        got = "NOT PNG" if str(e) == "NOT PNG" else type(e).__name__
    except Exception as e:
        got = type(e).__name__
    except BaseException as e:
        got = "PANIC " + type(e).__name__ + ": " + str(e).replace("\n", " ")[:100]
    print(json.dumps([key, got, round(time.process_time() - began, 1)]), flush=True)


def drain(items):
    try:
        for item in items:
            getattr(item, "error", None), getattr(item, "document", None)
    finally:
        getattr(items, "close", lambda: None)()


loader = doctwill.Loader(**options)
call("load", lambda: doctwill.load(target, **options))
call("load_bytes", lambda: doctwill.load_bytes(name, raw, **options))
call("Loader.load", lambda: loader.load(target))
call("Loader.load_bytes", lambda: loader.load_bytes(name, raw))
for w in (1, 4):
    call(f"batch/{w}", lambda w=w: drain(loader.batch(work.name, workers=w)))
    call(f"batch_files/{w}", lambda w=w: drain(loader.batch_files([target], workers=w)))
for to in ("markdown", "text", "html", "xml", "json", "chunks"):
    call(f"convert/{to}", lambda to=to: doctwill.convert(target, to=to, **options))
for w in (1, 4):
    call(f"convert_all/{w}", lambda w=w: drain(doctwill.convert_all([target], workers=w, **options)))
call("rows", lambda: list(loader.rows(target)))
call("records", lambda: list(loader.records(target)))


def pngs(got):
    if not isinstance(got, list) or not all(isinstance(p, bytes) and p[:8] == b"\x89PNG\r\n\x1a\n" for p in got):
        raise TypeError("NOT PNG")


if ext in PICTURES and hasattr(doctwill, "to_png"):
    call("to_png", lambda: pngs(doctwill.to_png(target)))
    call("Loader.to_png", lambda: pngs(loader.to_png(raw)))
work.cleanup()
"""

# A call over this many seconds of processor time is named.
SLOW = 10


def kind(name):
    """The format of an input and whether it goes to a recognizer: "pdf-crash-...", "end77-png+ocr-....png",
    "_home_..._rs_773_71.pdf"; "~fuzz3" at the end names the fuzzing round."""
    base = name.split("~")[0]
    m = re.match(r"end\d+-([a-z]+)(\+ocr)?-[0-9a-f]{12}\.", base) or re.match(
        r"([a-z]+)(\+ocr)?-(?:crash|leak|timeout|oom|slow-unit)-[0-9a-f]+$", base
    )
    if m:
        return m.group(1), bool(m.group(2))
    return base.rsplit(".", 1)[-1], False


def inputs(folders):
    """All files but the notes kept beside an input ("..._rs_773_71.pdf.txt")."""
    return sorted(
        p
        for d in folders
        for p in Path(d).iterdir()
        if p.is_file() and not re.search(r"\.[a-z]+\.txt$", p.name.split("~")[0])
    )


def limits():
    resource.setrlimit(resource.RLIMIT_AS, (4 << 30, 4 << 30))
    resource.setrlimit(resource.RLIMIT_CPU, (120, 125))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def one(python, path):
    fmt, ocr = kind(path.name)
    try:
        r = subprocess.run(
            [python, "-I", "-c", CHILD, str(path), fmt, "ocr" if ocr else "-"],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=400,
            preexec_fn=limits,
            check=False,
        )
        out, end = (
            r.stdout,
            (
                f"signal {-r.returncode}"
                if r.returncode < 0
                else f"exit {r.returncode}"
                if r.returncode
                else ""
            ),
        )
        said = next((line for line in r.stderr.splitlines() if line.strip() and not line.startswith(" ")), "")
    except subprocess.TimeoutExpired as e:
        out, end, said = (e.stdout or b"").decode("utf-8", "replace"), "over 400 s", ""
    rows = [json.loads(line) for line in out.splitlines() if line.startswith("[")]
    calls = {row[0]: row[1] for row in rows}
    slow = {row[0]: row[2] for row in rows if len(row) > 2 and row[2] > SLOW}
    return path.name, calls, end, said, slow


def main():
    p = argparse.ArgumentParser()
    p.add_argument("env", type=Path)
    p.add_argument("folders", nargs="+", type=Path)
    p.add_argument("--jobs", type=int, default=24)
    args = p.parse_args()
    python = str(args.env / "bin/python")
    files = inputs(args.folders)
    with ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(lambda f: one(python, f), files))
    totals = defaultdict(Counter)
    panicked = ended = 0
    slowed = 0
    for name, calls, end, said, slow in results:
        for key, got in calls.items():
            totals[key][
                "PANIC" if got.startswith("PANIC") else got if got in ("ok", "NOT PNG") else "error"
            ] += 1
        panics = {k: v for k, v in calls.items() if v.startswith("PANIC")}
        bad = [k for k, v in calls.items() if v == "NOT PNG"]
        panicked += bool(panics)
        ended += bool(end)
        slowed += bool(slow)
        if panics or end or bad or slow:
            first = next(iter(panics.items()), None)
            where = f"{len(panics)} calls panic, first {first[0]}: {first[1]}" if first else ""
            stop = f"ends ({end}) after {len(calls)} calls: {said[:100]}" if end else ""
            late = f"over {SLOW} s: " + ", ".join(f"{k} {v} s" for k, v in slow.items()) if slow else ""
            print(
                f"{name:60} {'; '.join(x for x in (where, stop, ' '.join(bad) + ' not PNG' if bad else '', late) if x)}"
            )
    print(
        f"\n{len(files)} inputs, {panicked} with a panic that reaches the caller, {ended} that end the process,"
        f" {slowed} with a call over {SLOW} s of processor time"
    )
    for key, got in totals.items():
        reached = (
            len(files) if not key.endswith("to_png") else sum(kind(f.name)[0] in PICTURES for f in files)
        )
        print(
            f"  {key:18} ok {got['ok']:5}  error {got['error']:5}  PANIC {got['PANIC']:3}  not reached {reached - got.total()}"
            + (f"  NOT PNG {got['NOT PNG']}" if got["NOT PNG"] else "")
        )


if __name__ == "__main__":
    main()
