"""Time every engine on every file of the corpus on one quiet machine. Stop with Ctrl-C and continue with the same command.

  python -I benchmarks/speed/run.py files OUT --corpus CORPUS --envs ENVS --home HOME [--split all] [--passes 3]
  python -I benchmarks/speed/run.py device OUT --corpus CORPUS --envs ENVS --home HOME [--count 50]
  python -I benchmarks/speed/run.py folder OUT --corpus CORPUS --envs ENVS --home HOME
  python -I benchmarks/speed/run.py text OUT --corpus FOLDER --envs ENVS --home HOME --docling-device cuda
  python -I benchmarks/speed/run.py quiet [--probe 15]
  python -I benchmarks/speed/run.py adopt OUT --from OLD --engines tika xberg --envs ENVS --home HOME

`files` runs one engine at a time, one file per call, in a warm process, with no network and OCR off. Each engine
gets a fresh process per pass, reads unscored warm-up files, then every file of the pass in a seeded order that is
the same for all engines of that pass. A call that takes longer than the deadline is stopped and counted as a
timeout; the process starts again for the next file. Engines whose first pass took less than an hour get three
passes, the others one. The engine order changes between passes.

The machine must be quiet. The run refuses to start while other processes use more than `--busy` cores, and pauses
before the next file while they do. A file timed while other processes were busy is timed again at the end of its
pass. The run records the load before and during each pass, once a second.

`device` compares Docling on the CPU and on the GPU over the same PDF files and records the faster device, which
`files` then uses. `folder` runs each engine's own interface for many files over the whole corpus folder; a reader
whose folder call ends with another exit code than 0, or answers for no file, fails the command once every reader has
had its call, and its failed result is kept aside and run again by the next call.

`adopt` starts a new timing folder with the finished passes and folder calls of named readers of an older one, when
only another reader has a new build (the final run of a new version times DocTwill again and keeps the other readers'
times): the machine, the corpus files, the seed, the deadline and the warm-up files are those of the older plan, and
each adopted reader's environment and build must be the same now. plan.json names the older run, its plan and the
readers taken from it; `files` and `folder` then add the other readers to that plan as usual.
"""

from __future__ import annotations

import argparse
import collections
import csv
import hashlib
import importlib.util
import json
import math
import os
import platform
import random
import select
import shutil
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent


def local(name):
    """A module of this benchmark loaded by its path, under the name `speed_<name>`: other folders of benchmarks/ have
    modules of the same plain name (report, run, worker), and one pytest process imports them all."""
    key = f"speed_{name}"
    if key not in sys.modules:
        spec = importlib.util.spec_from_file_location(key, HERE / f"{name}.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules[key] = module
        spec.loader.exec_module(module)
    return sys.modules[key]


has_text = local("worker").has_text

ENGINES = ("doctwill", "tika", "xberg", "markitdown", "pymupdf4llm", "docling")
EXTRA = ("doctwill-ingest", "tika-macros", "doctwill-before", "doctwill-ingest-before")
PDF_ONLY = {"pymupdf4llm"}
# doctwill-before is the DocTwill release before the one that is measured, from its published wheel, in an environment of
# its own (setup.sh): the changelog compares the two on the same machines and files.
ENV_OF = {"doctwill-ingest": "doctwill", "tika-macros": "tika", "doctwill-ingest-before": "doctwill-before"}
SEED = 20261216
DEV = frozenset("0123")
WARMUP_FORMATS = ("pdf", "docx", "xlsx", "pptx")


def no_network(command):
    """The command without any way to reach a network: sandbox-exec on macOS, a new network namespace made by
    bubblewrap on Linux (plain `unshare -n` needs privileges that Ubuntu withholds from users)."""
    if sys.platform == "darwin":
        return ["/usr/bin/sandbox-exec", "-p", "(version 1) (allow default) (deny network*)", *command]
    found = shutil.which("bwrap") or next(
        (str(p) for p in (Path("/usr/bin/bwrap"), Path.home() / ".local/bin/bwrap") if p.exists()), None
    )
    if found is None:
        raise SystemExit(
            "Cannot cut the network here: install bubblewrap, or run with --no-offline and say so"
        )
    return [found, "--dev-bind", "/", "/", "--unshare-net", "--die-with-parent", "--", *command]


HOUR = 3600
MEMORY_RULE = (  # in the plan of every run that counts it so (report.py voids the peaks of Linux runs without it)
    "peak_mib: the worker's own peak and the highest sum over the processes below the worker's own pid, sampled from "
    "outside: of a process that still runs the worker's own program (a fork) its private pages (Private_Clean and "
    "Private_Dirty of /proc/PID/smaps_rollup), of any other its resident size; a process whose /proc/PID/statm is that "
    "of the process that started it shares its map (vfork) and counts nothing (17 December 2026; "
    "before, on Linux, bubblewrap stood above the worker and the worker was counted again among the processes that its "
    "call starts, then a program that a call started counted every page that it still shared with the worker, and "
    "then a child started by vfork counted the worker's private pages until it ran its own program)"
)
MEMORY_VERSION = (  # 1: the children's resident size, which holds the pages that a new child shares with the worker;
    3  # 2: a child started by vfork, which shares the worker's map until its own program, counted the worker's pages
)
PROC = Path("/proc")  # where tree_mib reads the processes on Linux


def now():
    return time.strftime("%Y-%m-%dT%H:%M:%S%z")


def append(path, record):
    with open(path, "a") as fp:
        fp.write(json.dumps(record, ensure_ascii=False) + "\n")


def read_jsonl(path):
    if not path.exists():
        return []
    rows = []
    for line in path.read_text(encoding="utf-8").split("\n"):
        if line.strip():
            try:
                rows.append(json.loads(line))
            except json.JSONDecodeError:
                pass  # a line cut by a stop in the middle of a write
    return rows


# ---------------------------------------------------------------------------------------------------------------
# Load of the machine


def cpu_used(before, after):
    """CPU seconds spent between two readings of `Load._ours`. A process that ended takes nothing away (its last
    fraction of a second is lost), a new one counts from zero."""
    return sum(max(0.0, seconds - before.get(key, 0.0)) for key, seconds in after.items())


class Load:
    """Sample the CPU used by every process outside this run, once a second.

    Busy cores = (CPU time of the whole machine - CPU time of this controller and its worker) / wall time.
    """

    def __init__(self, interval=1.0):
        import psutil

        self.ps = psutil
        self.interval = interval
        self.samples = collections.deque(maxlen=7200)
        self.worker = None
        self.sink = None
        self.lock = threading.Lock()
        self.me = self.ps.Process()
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._loop, daemon=True)
        self._thread.start()

    def attach(self, pid, sink):
        with self.lock:
            self.worker = self.ps.Process(pid) if pid else None
            self.sink = sink

    def detach(self):
        with self.lock:
            self.worker, self.sink = None, None

    def _ours(self):
        """CPU seconds of this controller and every process below it, per process: (pid, start time) -> seconds."""
        found = {}
        try:
            procs = [self.me, *self.me.children(recursive=True)]
        except self.ps.Error:
            procs = [self.me]
        for p in procs:
            try:
                with p.oneshot():
                    found[p.pid, p.create_time()] = sum(p.cpu_times()[:2])
            except self.ps.Error:
                pass
        return found

    def _rss(self):
        worker = self.worker
        if worker is None:
            return None
        try:
            return round(
                sum(p.memory_info().rss for p in [worker, *worker.children(recursive=True)]) / 2**20, 1
            )
        except self.ps.Error:
            return None

    def _loop(self):
        def busy():
            # Everything but idle and waiting for disks; Linux counts guest time inside user time already.
            t = self.ps.cpu_times()
            spare = ("idle", "iowait", "guest", "guest_nice")
            return sum(t) - sum(getattr(t, name, 0.0) for name in spare)

        last_t, last_busy, last_ours = time.monotonic(), busy(), self._ours()
        while not self._stop.wait(self.interval):
            with self.lock:
                t, b, o = time.monotonic(), busy(), self._ours()
                dt = t - last_t
                if dt <= 0:
                    continue
                used = cpu_used(last_ours, o)
                foreign = max(0.0, (b - last_busy - used) / dt)
                ours = used / dt
                last_t, last_busy, last_ours = t, b, o
                sample = {
                    "t": round(t, 3),
                    "foreign": round(foreign, 2),
                    "ours": round(ours, 2),
                    "load1": round(os.getloadavg()[0], 2),
                    "available_gib": round(self.ps.virtual_memory().available / 2**30, 1),
                    "worker_rss_mib": self._rss(),
                }
                self.samples.append(sample)
                if self.sink is not None:
                    append(self.sink, {"time": now(), **sample})

    def stop(self):
        self._stop.set()

    def covering(self, t0, t1):
        """Busy cores of other processes during a call from t0 to t1: mean and max over the samples that cover it, from
        the first that ends after t0 to the first that ends at or after t1; None while that last one does not exist. A
        sample covers the second before it, so a burst that starts during a short call shows in the sample after it."""
        with self.lock:
            if not self.samples or self.samples[-1]["t"] < t1:
                return None
            after = []  # from the newest back to the first sample that ends after t0
            for s in reversed(self.samples):
                if s["t"] <= t0:
                    break
                after.append(s)
        inside = []
        for s in reversed(after):
            inside.append(s["foreign"])
            if s["t"] >= t1:
                break
        return round(sum(inside) / len(inside), 2), max(inside)

    def recent(self, seconds):
        cut = time.monotonic() - seconds
        with self.lock:
            inside = [s for s in self.samples if s["t"] >= cut]
        if not inside:
            return None
        return {
            "foreign": round(sum(s["foreign"] for s in inside) / len(inside), 2),
            "available_gib": min(s["available_gib"] for s in inside),
            "load1": inside[-1]["load1"],
            "seconds": len(inside) * self.interval,
        }


class Judged:
    """The records of a pass, each written to its journal once the meter has the sample that covers the end of its
    call, with the busy cores of other processes during the call. Judged at once, a short call took the sample before
    it, and a burst that started during the call went unseen (review, 17 December 2026). The retries read the journal
    only after write(wait=...)."""

    def __init__(self, load, journal, busy):
        self.load, self.journal, self.busy = load, journal, busy
        self.waiting = []

    def add(self, record, t0, t1):
        self.waiting.append((record, t0, t1))
        self.write()

    def write(self, wait=0.0):
        """Write, in order, every record whose covering sample exists. With wait, wait up to that many seconds for
        the others; one whose sample has not come by then is written without a judgement."""
        deadline = time.monotonic() + wait
        while self.waiting:
            record, t0, t1 = self.waiting[0]
            found = self.load.covering(t0, t1)
            if found is None:
                if not wait:
                    return
                if time.monotonic() < deadline:
                    time.sleep(0.05)
                    continue
            mean, peak = found or (None, None)
            record.update(
                foreign_mean=mean, foreign_max=peak, disturbed=mean is not None and mean > self.busy
            )
            append(self.journal, record)
            self.waiting.pop(0)


def top_processes(count=8, seconds=2.0):
    import psutil

    procs = []
    for p in psutil.process_iter(["pid", "name"]):
        try:
            p.cpu_percent(None)
            procs.append(p)
        except psutil.Error:
            pass
    time.sleep(seconds)
    usage = []
    for p in procs:
        try:
            usage.append((p.cpu_percent(None), p.info["pid"], p.info["name"]))
        except psutil.Error:
            pass
    usage.sort(reverse=True)
    return [{"cpu_percent": round(c, 1), "pid": pid, "name": name} for c, pid, name in usage[:count]]


def is_busy(state, args):
    return state is not None and (state["foreign"] > args.busy or state["available_gib"] < args.min_free_gib)


def wait_quiet(load, args, events, why):
    """Wait until other processes have been quiet for --settle seconds. Return the seconds waited."""
    began = time.monotonic()
    append(
        events, {"time": now(), "event": "pause", "why": why, "load": load.recent(10), "top": top_processes()}
    )
    print(f"paused: {why}", flush=True)
    quiet_since = None
    while True:
        time.sleep(5)
        state = load.recent(10)
        if is_busy(state, args):
            quiet_since = None
            continue
        quiet_since = quiet_since or time.monotonic()
        if time.monotonic() - quiet_since >= args.settle:
            waited = round(time.monotonic() - began, 1)
            append(events, {"time": now(), "event": "resume", "waited_s": waited, "load": state})
            print(f"resumed after {waited} s", flush=True)
            return waited


def check_start(load, args, events):
    """Refuse to start on a busy machine, unless asked to wait for quiet."""
    time.sleep(args.probe)
    state = load.recent(args.probe)
    append(events, {"time": now(), "event": "probe", "load": state})
    if not is_busy(state, args):
        return state
    if not args.wait_quiet:
        top = top_processes()
        append(events, {"time": now(), "event": "refused", "load": state, "top": top})
        print(
            f"Refusing to start: other processes use {state['foreign']} cores (limit {args.busy}), "
            f"{state['available_gib']} GiB free (need {args.min_free_gib}).",
            file=sys.stderr,
        )
        for row in top:
            print(f"  {row['cpu_percent']:6.1f}%  {row['pid']:>7}  {row['name']}", file=sys.stderr)
        sys.exit(3)
    wait_quiet(load, args, events, "busy at start")
    return load.recent(args.probe)


# ---------------------------------------------------------------------------------------------------------------
# Corpus and plan


def source_rows(folder):
    """The files of a source folder, which keeps them in folder/files: the frozen corpus lists them in
    manifest.jsonl, a folder of other files (such as dist/fresh) in sources.jsonl, one JSON line per file with at least
    `file`. A missing `format` comes from the name, a missing `sha256` and `bytes` from the file."""
    path = folder / "manifest.jsonl"
    if not path.exists():
        path = folder / "sources.jsonl"
    rows = []
    for line in path.read_text(encoding="utf-8").split("\n"):
        if not line.strip():
            continue
        r = json.loads(line)
        f = folder / "files" / r["file"]
        if "sha256" not in r:
            with f.open("rb") as stream:
                r["sha256"] = hashlib.file_digest(stream, "sha256").hexdigest()
        r.setdefault("format", r["file"].rsplit(".", 1)[-1].lower())
        if "bytes" not in r:  # not setdefault: a complete row (the frozen manifest) never touches its file
            r["bytes"] = f.stat().st_size
        rows.append(r)
    return rows


def corpus_rows(args):
    rows = source_rows(args.corpus)
    if args.split != "all":
        rows = [r for r in rows if (r["sha256"][0] in DEV) == (args.split == "dev")]
    if args.formats:
        rows = [r for r in rows if r["format"] in args.formats]
    share = getattr(args, "share", 0)
    if args.sample or share:
        # A few files of every format, or a share of them (at least one), the same ones on every run: the smallest
        # names after a salted hash.
        by = collections.defaultdict(list)
        for r in rows:
            by[r["format"]].append(r)
        rows = []
        for fmt in sorted(by):
            key = lambda r: hashlib.sha256(f"{SEED}:{r['sha256']}".encode()).hexdigest()
            rows += sorted(by[fmt], key=key)[: args.sample or max(1, math.ceil(share * len(by[fmt])))]
    return sorted(rows, key=lambda r: r["file"])


# The warm-up files: flat ODF documents written here, which LibreOffice turns into PDF, DOCX, XLSX and PPTX. They are
# no corpus file, so no file is read before it is timed, and every reader warms up on the same four.
ODF = (
    'xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
    'xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" '
    'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" '
    'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" '
    'xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" '
    'xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" '
    'xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" '
    'xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0" '
    'xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.3"'
)
MONTHS = ("January", "February", "March", "April", "May", "June", "July", "August", "September", "October")


def warmup_sources():
    """{name: flat ODF text}: five pages of text with headings, a table and a list; a sheet of numbers with
    formulas; three slides."""

    def cell(value):
        if isinstance(value, str):
            return f'<table:table-cell office:value-type="string"><text:p>{value}</text:p></table:table-cell>'
        return (
            f'<table:table-cell office:value-type="float" office:value="{value}"><text:p>{value}</text:p>'
            "</table:table-cell>"
        )

    def row(*values):
        return "<table:table-row>" + "".join(map(cell, values)) + "</table:table-row>"

    rows = [(m, 100 + 7 * i, round(2.5 + 0.25 * i, 2)) for i, m in enumerate(MONTHS)]
    pages = []
    for n in range(1, 6):
        body = [
            f'<text:h text:style-name="Heading_20_1" text:outline-level="1">Section {n}</text:h>',
            (
                f"<text:p>This page warms a reader up before it is timed. Section {n} holds plain sentences, "
                f"numbers such as {n * 1250:,} units at {n + 0.4:.2f} per unit, and dates such as {n} March 2025."
                "</text:p>"
            ),
            "<text:p>The timing run writes this document itself, so it is not part of the corpus.</text:p>",
        ]
        if n == 2:
            body.append(
                '<table:table table:name="Units"><table:table-column table:number-columns-repeated="3"/>'
                + row("Month", "Units", "Price")
                + "".join(row(*r) for r in rows)
                + "</table:table>"
            )
        if n == 4:
            items = "".join(
                f"<text:list-item><text:p>Step {k} of the list</text:p></text:list-item>" for k in range(1, 6)
            )
            body.append(f"<text:list>{items}</text:list>")
        pages.append(("" if n == 1 else '<text:p text:style-name="Break"/>') + "".join(body))
    text = (
        f'<?xml version="1.0" encoding="UTF-8"?><office:document {ODF} '
        'office:mimetype="application/vnd.oasis.opendocument.text"><office:automatic-styles>'
        '<style:style style:name="Break" style:family="paragraph"><style:paragraph-properties fo:break-before="page"/>'
        "</style:style></office:automatic-styles><office:body><office:text>"
        + "".join(pages)
        + "</office:text></office:body></office:document>"
    )

    def total(i, r):
        return (
            f'<table:table-cell table:formula="of:=[.B{i}]*[.C{i}]" office:value-type="float" '
            f'office:value="{r[1] * r[2]:.2f}"><text:p>{r[1] * r[2]:.2f}</text:p></table:table-cell>'
        )

    data = "".join(
        "<table:table-row>" + "".join(map(cell, r)) + total(i, r) + "</table:table-row>"
        for i, r in enumerate(rows, start=2)
    )
    sheet = (
        f'<?xml version="1.0" encoding="UTF-8"?><office:document {ODF} '
        'office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:body><office:spreadsheet>'
        '<table:table table:name="Data">'
        + row("Month", "Units", "Price", "Total")
        + data
        + '</table:table><table:table table:name="Notes">'
        + row("The timing run writes this workbook itself.")
        + "</table:table></office:spreadsheet></office:body></office:document>"
    )

    def slide(n):
        items = "".join(
            f"<text:list-item><text:p>Point {k} of slide {n}: {n * k * 15} units</text:p></text:list-item>"
            for k in range(1, 4)
        )
        return (
            f'<draw:page draw:name="page{n}" draw:master-page-name="Default">'
            '<draw:frame presentation:class="title" svg:x="1.5cm" svg:y="1cm" svg:width="25cm" svg:height="2.5cm">'
            f"<draw:text-box><text:p>Warm-up slide {n}</text:p></draw:text-box></draw:frame>"
            '<draw:frame presentation:class="outline" svg:x="1.5cm" svg:y="4cm" svg:width="25cm" svg:height="10cm">'
            f"<draw:text-box><text:list>{items}</text:list></draw:text-box></draw:frame></draw:page>"
        )

    slides = (
        f'<?xml version="1.0" encoding="UTF-8"?><office:document {ODF} '
        'office:mimetype="application/vnd.oasis.opendocument.presentation"><office:automatic-styles>'
        '<style:page-layout style:name="PM1"><style:page-layout-properties fo:page-width="28cm" '
        'fo:page-height="15.75cm" style:print-orientation="landscape"/></style:page-layout></office:automatic-styles>'
        '<office:master-styles><style:master-page style:name="Default" style:page-layout-name="PM1"/>'
        "</office:master-styles><office:body><office:presentation>"
        + "".join(slide(n) for n in range(1, 4))
        + "</office:presentation></office:body></office:document>"
    )
    return {"warmup-text.fodt": text, "warmup-sheet.fods": sheet, "warmup-slides.fodp": slides}


def make_warmups(folder):
    """Write the warm-up files into folder/files with LibreOffice, and folder/sources.jsonl; the flat ODF documents
    that they are made from stay in folder/source."""
    import tempfile

    office = shutil.which("soffice") or next((str(p) for p in OFFICE if p.exists()), None)
    if not office:
        raise SystemExit("The warm-up files are made with LibreOffice: put soffice on the PATH")
    source, files = folder / "source", folder / "files"
    source.mkdir(parents=True, exist_ok=True)
    files.mkdir(parents=True, exist_ok=True)
    for name, body in warmup_sources().items():
        (source / name).write_text(body, encoding="utf-8")
    made = []
    with tempfile.TemporaryDirectory() as tmp:
        for name, fmt in (
            ("warmup-text.fodt", "pdf"),
            ("warmup-text.fodt", "docx"),
            ("warmup-sheet.fods", "xlsx"),
            ("warmup-slides.fodp", "pptx"),
        ):
            done = subprocess.run(
                [
                    office,
                    f"-env:UserInstallation=file://{tmp}/profile",
                    "--headless",
                    "--norestore",
                    "--convert-to",
                    fmt,
                    "--outdir",
                    tmp,
                    str(source / name),
                ],
                capture_output=True,
                text=True,
                timeout=300,
                check=False,
            )
            out = Path(tmp) / (Path(name).stem + "." + fmt)
            if not out.exists():
                raise SystemExit(
                    f"LibreOffice made no {fmt} of {name}: {(done.stderr or done.stdout)[-400:]}"
                )
            shutil.move(str(out), files / f"warmup.{fmt}")
            made.append({"file": f"warmup.{fmt}", "format": fmt})
    (folder / "sources.jsonl").write_text("".join(json.dumps(r) + "\n" for r in made))
    return folder


def warmups(args, rows):
    """One warm-up file per common format, from a folder outside the corpus: by default the files that make_warmups
    writes into OUT/warmup. A warm-up file that is a corpus file, or a timed one, is refused."""
    if args.warmup_corpus.resolve() == args.corpus.resolve():
        raise SystemExit(
            "The warm-up files must come from outside the corpus: give --warmup-corpus another folder"
        )
    inside = {r["sha256"] for r in source_rows(args.corpus)} | {r["sha256"] for r in rows}
    every = source_rows(args.warmup_corpus)
    if args.warm_seconds:
        return [r for r in every if r["sha256"] not in inside]
    chosen = []
    for fmt in WARMUP_FORMATS:
        pool = [r for r in every if r["format"] == fmt]
        if pool:
            chosen.append(min(pool, key=lambda r: hashlib.sha256(f"warm:{r['sha256']}".encode()).hexdigest()))
    shared = [r["file"] for r in chosen if r["sha256"] in inside]
    if shared:
        raise SystemExit(f"The warm-up files must come from outside the corpus: {', '.join(shared)} is in it")
    return chosen


def freeze(env):
    done = subprocess.run(
        ["uv", "pip", "freeze", "-q", "--python", str(env / "bin/python")],
        capture_output=True,
        text=True,
        check=False,
    )
    return done.stdout.splitlines() if done.returncode == 0 else []


def machine():
    import psutil

    def run(*cmd):
        try:
            return subprocess.run(cmd, capture_output=True, text=True, timeout=30, check=False).stdout.strip()
        except (OSError, subprocess.TimeoutExpired):
            return ""

    info = {
        "cores": psutil.cpu_count(logical=False),
        "logical_cores": psutil.cpu_count(),
        "memory_gib": round(psutil.virtual_memory().total / 2**30),
        "python": platform.python_version(),
    }
    if sys.platform == "darwin":

        def sysctl(name):
            return run("sysctl", "-n", name)

        info.update(
            model=sysctl("hw.model"),
            cpu=sysctl("machdep.cpu.brand_string"),
            performance_cores=sysctl("hw.perflevel0.physicalcpu"),
            efficiency_cores=sysctl("hw.perflevel1.physicalcpu"),
            os=f"macOS {platform.mac_ver()[0]}",
            power=run("pmset", "-g", "batt").splitlines()[0:1],
            low_power_mode=[s.strip() for s in run("pmset", "-g").splitlines() if "lowpowermode" in s],
        )
    else:
        names = collections.Counter(
            line.split(":", 1)[1].strip()
            for line in run("lscpu").splitlines()
            if line.startswith("Model name:")
        )
        model = Path("/sys/firmware/devicetree/base/model")
        info.update(
            model=model.read_text().strip("\0\n")
            if model.exists()
            else run("cat", "/sys/class/dmi/id/product_name"),
            cpu=", ".join(names),
            core_kinds={name: n for name, n in names.items()},
            os=platform.platform(),
            gpu=run("nvidia-smi", "--query-gpu=name,driver_version", "--format=csv,noheader"),
            governor=sorted(
                {
                    p.read_text().strip()
                    for p in Path("/sys/devices/system/cpu").glob("cpu*/cpufreq/scaling_governor")
                }
            ),
        )
    return info


def builds(args, engines):
    """What each engine runs that a package list does not pin: the SHA-256 of every wheel that its environment
    installed from a file, the SHA-256 of DocTwill's native module as installed (what a page's run names, read.py),
    and the commit that setup.sh records beside DocTwill's wheel. A wheel built again under the same name has another
    hash."""
    import urllib.parse

    found = {}
    for e in engines:
        about = {}
        for line in freeze(args.envs / ENV_OF.get(e, e)):
            if " @ file://" in line:
                path = Path(urllib.parse.unquote(line.split(" @ file://", 1)[1]))
                wheel = hashlib.sha256(path.read_bytes()).hexdigest() if path.exists() else None
                about.setdefault("wheels", {})[path.name] = wheel
        native = sorted((args.envs / ENV_OF.get(e, e)).glob("lib/python*/site-packages/doctwill/_native*"))
        if native:
            about["native_sha256"] = hashlib.sha256(native[0].read_bytes()).hexdigest()
        record = args.envs.parent / "wheels" / f"{ENV_OF.get(e, e)}.json"
        if record.exists():
            made = json.loads(record.read_text())
            about["commit"] = made.get("commit", "")
            about["modified"] = made.get("modified")  # None: unknown
        if about:
            found[e] = about
    return found


MACHINE_KEYS = (
    "model",
    "cpu",
    "cores",
    "logical_cores",
    "memory_gib",
    "os",
)  # one machine; its power state may vary


def same_machine(old, new, path):
    """Refuse to go on with a timing plan on another machine than the one it began on: the times of two machines do
    not mix under one plan."""
    changed = [k for k in MACHINE_KEYS if (old or {}).get(k) != new.get(k)]
    if changed:
        raise SystemExit(f"{path} was begun on another machine ({', '.join(changed)}). Use a new folder.")


def same_builds(old, new, path):
    """Refuse to go on where an engine's build differs from the one that the run began with."""
    changed = [e for e, v in new.items() if old.get(e, v) != v]
    if changed:
        raise SystemExit(
            f"The build of {', '.join(changed)} changed since {path} was written. Use a new folder."
        )


def make_plan(args, rows, engines):
    if (
        args.warmup_corpus == (args.out / "warmup").resolve()
        and not (args.warmup_corpus / "sources.jsonl").exists()
    ):
        make_warmups(args.warmup_corpus)
    warm = warmups(args, rows)
    plan = {
        "created": now(),
        "corpus": str(args.corpus),
        "split": args.split,
        "formats": args.formats,
        "sample": args.sample,
        "share": getattr(args, "share", 0),
        "files": len(rows),
        "files_sha256": hashlib.sha256("\n".join(r["file"] for r in rows).encode()).hexdigest(),
        "seed": SEED,
        "engines": list(engines),
        "passes": getattr(args, "passes", 1),
        "timeout_s": args.timeout,
        "busy_cores": args.busy,
        "machine": machine(),
        "memory": MEMORY_RULE,
        "memory_version": MEMORY_VERSION,
        "warmup": [r["file"] for r in warm],
        "warmup_sha256": {r["file"]: r["sha256"] for r in warm},
        "warmup_corpus": str(args.warmup_corpus),
        "environments": {e: freeze(args.envs / ENV_OF.get(e, e)) for e in engines},
        "builds": builds(args, engines),
    }
    path = args.out / "plan.json"
    if path.exists():
        old = json.loads(path.read_text())
        same_builds(old.get("builds", {}), plan["builds"], path)
        same_machine(old.get("machine"), plan["machine"], path)
        for key in ("files_sha256", "seed", "timeout_s", "warmup_sha256"):
            if old.get(key) != plan[key]:
                raise SystemExit(f"{path} has another {key}. Use a new folder for another plan.")
        changed = [e for e, v in plan["environments"].items() if old["environments"].get(e, v) != v]
        if changed:
            raise SystemExit(
                f"The environment of {', '.join(changed)} changed since {path} was written. Use a new folder."
            )
        # Engines may be added to a plan later; the files and settings may not change.
        old["engines"] = sorted(set(old["engines"]) | set(engines), key=list(ENGINES + EXTRA).index)
        old["passes"] = max(old.get("passes", 0), plan["passes"])
        old["environments"].update(plan["environments"])
        old.setdefault("builds", {}).update(plan["builds"])
        path.write_text(json.dumps(old, indent=1))
        return old
    path.write_text(json.dumps(plan, indent=1))
    return plan


def takes_an_hour(info):
    """Whether an engine's first pass took an hour or more, so that it gets one pass only: by the longer of its wall
    time without pauses and the time in calls that its journal holds, which a stop and a continuation do not shorten.
    With nothing known, it does."""
    if not info:
        return True
    wall = info.get("wall_s", HOUR) - info.get("pauses_s", 0)
    return max(wall, (info.get("sum_ms") or 0) / 1000) >= HOUR


def pass_order(engines, k):
    order = list(engines)
    if k % 2 == 0:
        order.reverse()
    if k == 3:
        order = order[2:] + order[:2]
    return order


def file_order(rows, k):
    order = list(rows)
    random.Random(SEED + k).shuffle(order)
    return order


# ---------------------------------------------------------------------------------------------------------------
# Workers


# LibreOffice where the PATH of a worker would not find it: the macOS application.
OFFICE = (Path("/Applications/LibreOffice.app/Contents/MacOS/soffice"),)


def worker_env(args, engine):
    """The environment of a worker: no settings of the user, no telemetry, and the programs that its formats need.
    Every worker has LibreOffice on its PATH (Docling converts DOC, PPT, PPS, XLS and RTF with it), and MarkItDown
    gets the exiftool that setup.sh puts beside it (it writes a picture's metadata with it)."""
    home = args.home.resolve()
    (home / "tmp").mkdir(parents=True, exist_ok=True)
    path = ["/usr/bin", "/bin"]
    office = shutil.which("soffice") or next((str(p) for p in OFFICE if p.exists()), None)
    if office and str(Path(office).parent) not in path:
        path.insert(0, str(Path(office).parent))
    env = {
        "HOME": str(home),
        "PATH": ":".join(path),
        "LANG": "en_US.UTF-8",
        "TMPDIR": str(home / "tmp"),
        "HF_HUB_OFFLINE": "1",
        "HF_HUB_DISABLE_TELEMETRY": "1",
        "DO_NOT_TRACK": "1",
        "DOCLING_ARTIFACTS_PATH": str(home / ".cache/docling/models"),
    }
    exiftool = args.envs / ENV_OF.get(engine, engine) / "exiftool" / "exiftool"
    if engine == "markitdown" and exiftool.exists():
        env["EXIFTOOL_PATH"] = str(exiftool.absolute())
    return env


class Worker:
    def __init__(self, args, engine, log):
        env_dir = args.envs / ENV_OF.get(engine, engine)
        home = args.home.resolve()
        env = worker_env(args, engine)
        command = [str(env_dir.absolute() / "bin/python"), "-I", str(HERE / "worker.py"), engine]
        if engine == "docling":
            command += ["--device", args.docling_device]
        if args.offline:
            command = no_network(command)
        self.started = time.monotonic()
        self.memory_mib = args.memory_gib * 1024
        self.log = open(log, "a")  # noqa: SIM115 - kept open as long as the worker lives
        print(f"--- {now()} start {engine}", file=self.log, flush=True)
        self.proc = subprocess.Popen(
            command,
            env=env,
            cwd=home,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self.log,
            text=True,
            start_new_session=True,
        )
        self.ready = self.receive(args.startup_timeout)
        self.ready["wall_ms"] = round((time.monotonic() - self.started) * 1000, 1)
        self.keep_pids()

    def keep_pids(self):
        """The two processes, by names that say which is which: `worker_pid`, the worker's own, as its ready line says
        it (bubblewrap makes no pid namespace, so the pid is the same outside), and `started_pid`, the process that
        run.py started, which is bubblewrap above the worker under --offline on Linux and the worker itself elsewhere.
        The processes that a call starts are those below the worker."""
        self.worker_pid = self.ready.pop("pid", None) or self.proc.pid
        self.ready["worker_pid"] = self.worker_pid
        self.ready["started_pid"] = self.proc.pid

    def receive(self, seconds):
        deadline = time.monotonic() + seconds
        while True:
            left = deadline - time.monotonic()
            if left <= 0:
                raise TimeoutError
            if select.select([self.proc.stdout], [], [], min(left, 1.0))[0]:
                line = self.proc.stdout.readline()
                if not line:
                    raise EOFError
                return json.loads(line)
            if self.proc.poll() is not None:
                raise EOFError
            if self.rss_mib() > self.memory_mib:
                raise MemoryError

    def tree_mib(self, root=True, pid=None, private=False):
        """The resident memory of a process (`root`) and of every process below it, all together: by default the
        process that run.py started, with all below it (bubblewrap, the worker, Docling's LibreOffice), as the limit
        counts it. With `private`, a process below that still runs the program of `pid` (a fork, before its own
        program or without one) counts only the pages that it shares with no other process (Private_Clean and
        Private_Dirty of smaps_rollup): it shares every page of the worker, which the worker's own peak counts. Any
        other counts its resident size: a program of its own shares only libraries with the worker, and smaps_rollup
        costs a walk over every page (on an NVIDIA DGX Spark, 3 ms at 0.2 GiB, 38 ms at 1 GiB, 155 ms at 4 GiB). A process started
        by vfork shares the map of the process that started it until it runs its own program (its smaps_rollup is that
        one's): where its statm is that one's it counts nothing, in the peak and in the limit alike. On Linux from
        /proc, elsewhere with psutil (resident size)."""
        pid = self.proc.pid if pid is None else pid
        if sys.platform.startswith("linux"):

            def own(pid):
                try:
                    rollup = (PROC / str(pid) / "smaps_rollup").read_text()
                except OSError:
                    return 0.0
                private_kib = (
                    x.split()[1]
                    for x in rollup.splitlines()
                    if x.startswith(("Private_Clean:", "Private_Dirty:"))
                )
                return sum(int(x) for x in private_kib) / 1024

            def program(pid):
                try:
                    return os.readlink(PROC / str(pid) / "exe")
                except OSError:
                    return None

            forked = program(pid) if private else None  # the program of the process whose children these are

            def size(kid):
                return own(kid) if forked is not None and program(kid) == forked else rss(kid)

            def rss(pid):
                try:
                    status = (PROC / str(pid) / "status").read_text()
                except OSError:
                    return 0.0
                return (
                    int(next((x.split()[1] for x in status.splitlines() if x.startswith("VmRSS:")), "0"))
                    / 1024
                )

            def statm(pid):
                try:
                    return (PROC / str(pid) / "statm").read_text()
                except OSError:
                    return None

            def shares_map(kid, parent, theirs):
                """Whether `kid` still shares the map of `parent` (vfork): the same statm, against the parent's read
                before and after the kid's, as a thread of the parent may change the map between the two reads."""
                mine = statm(kid)
                return mine is not None and mine in (theirs, statm(parent))

            total, queue = rss(pid) if root else 0.0, [pid]
            while queue:
                pid = queue.pop()
                try:
                    tasks = list((PROC / str(pid) / "task").iterdir())
                except OSError:
                    continue
                theirs = statm(pid)
                for task in tasks:
                    try:
                        kids = [int(x) for x in (task / "children").read_text().split()]
                    except OSError:
                        continue
                    queue += kids
                    total += sum(0.0 if shares_map(kid, pid, theirs) else size(kid) for kid in kids)
            return total
        import psutil

        try:
            top = psutil.Process(pid)
            found = [top, *top.children(recursive=True)] if root else top.children(recursive=True)
            return sum(p.memory_info().rss for p in found) / 2**20
        except psutil.Error:
            return 0.0

    def rss_mib(self):
        return self.tree_mib()

    def children_mib(self):
        """The processes that the worker started, below its own pid: never the worker itself, which bubblewrap has
        below it on Linux."""
        return self.tree_mib(root=False, pid=getattr(self, "worker_pid", self.proc.pid), private=True)

    def call(self, request, seconds):
        """One request and its answer. While the worker reads, this process samples the memory of the processes that
        the worker started, every 10 ms, the same for every reader: nothing samples inside the worker, whose call is
        timed. The answer's `peak_mib` is the worker's own peak plus that peak: two peaks that need not fall at the
        same moment, so an upper limit."""
        self.proc.stdin.write(json.dumps(request) + "\n")
        self.proc.stdin.flush()
        peak, done = [0.0], threading.Event()

        def sample():
            while not done.wait(0.01):
                peak[0] = max(peak[0], self.children_mib())

        sampler = threading.Thread(target=sample, daemon=True)
        sampler.start()
        try:
            answer = self.receive(seconds)
        finally:
            done.set()
            sampler.join()
        if "own_peak_mib" in answer:
            own = answer.pop("own_peak_mib")
            answer["children_peak_mib"] = round(peak[0], 1)
            answer["peak_mib"] = None if own is None else round(own + peak[0], 1)
        return answer

    def ask(self, path, seconds):
        return self.call({"path": str(path)}, seconds)

    def ask_saving(self, path, seconds, save):
        """Like ask, and the worker writes the text to `save` after the timed part."""
        return self.call({"path": str(path), "save": str(save)}, seconds)

    def stop(self):
        if self.proc.poll() is None:
            try:
                self.proc.stdin.close()
                self.proc.wait(timeout=10)
            except (OSError, subprocess.TimeoutExpired):
                pass
        if self.proc.poll() is None:
            try:
                os.killpg(self.proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            self.proc.wait()
        self.log.close()


def prewarm_cache(paths):
    """Read every input once so that each engine finds the same warm file cache."""
    began = time.monotonic()
    total = 0
    for p in paths:
        with open(p, "rb") as fp:
            while chunk := fp.read(1 << 22):
                total += len(chunk)
    return round(time.monotonic() - began, 2), total


def run_pass(args, plan, engine, k, rows, load):
    folder = args.out / "files" / engine
    folder.mkdir(parents=True, exist_ok=True)
    journal = folder / f"pass{k}.jsonl"
    judged = Judged(load, journal, args.busy)
    summary_path = folder / f"pass{k}.json"
    events = args.out / "events.jsonl"
    files = [
        r
        for r in file_order(rows, k)
        if (engine not in PDF_ONLY or r["format"] == "pdf") and engine not in r.get("skip", ())
    ]
    done = read_jsonl(journal)
    measured = {d["file"] for d in done if d["attempt"] == 1}
    todo = [r for r in files if r["file"] not in measured]
    retime = []
    if not todo:
        retime = disturbed(done, args)
        if not retime and summary_path.exists():
            summary = json.loads(summary_path.read_text())
            if not summary.get("complete"):  # stopped after its last file, before its end was written
                final = latest(done)
                summary["complete"] = len(final) == len(files)
                summary["sum_ms"] = round(sum(r.get("ms") or 0 for r in final.values()), 1)
                summary_path.write_text(json.dumps(summary, indent=1))
            return summary
    paths = {r["file"]: (args.corpus / "files" / r["file"]).resolve() for r in files}
    for r in files:
        if not paths[r["file"]].is_file():
            raise SystemExit(f"Missing input {r['file']}")
    cache_s, cache_bytes = prewarm_cache([paths[r["file"]] for r in files])
    loads = folder / f"pass{k}.load.jsonl"
    state = check_start(load, args, events)
    summary = (
        json.loads(summary_path.read_text())
        if summary_path.exists()
        else {
            "engine": engine,
            "pass": k,
            "files": len(files),
            "starts": [],
            "load_before": [],
            "pauses_s": 0.0,
        }
    )
    summary["load_before"].append({"time": now(), **(state or {})})
    summary["cache"] = {"seconds": cache_s, "bytes": cache_bytes}
    append(events, {"time": now(), "event": "pass", "engine": engine, "pass": k, "todo": len(todo)})
    print(f"{engine} pass {k}: {len(todo)} of {len(files)} files to time", flush=True)
    worker = None
    warm = [Path(plan.get("warmup_corpus", args.corpus)) / "files" / f for f in plan["warmup"]]
    warm = [p for p in warm if engine not in PDF_ONLY or p.suffix == ".pdf"]

    def start():
        nonlocal worker
        w = Worker(args, engine, folder / f"pass{k}.log")
        load.attach(w.proc.pid, loads)
        warm_ms = []
        warm_from = time.monotonic()
        for p in list(warm):
            if args.warm_seconds and warm_ms and time.monotonic() - warm_from >= args.warm_seconds:
                break
            try:
                answer = w.ask(p, args.timeout)
            except (TimeoutError, EOFError, MemoryError) as exc:
                w.stop()
                load.detach()
                if args.warm_seconds and len(summary.setdefault("warm_dropped", [])) < 5:
                    # this reader stopped on it here: a new process, without that file
                    summary["warm_dropped"].append({"at": len(warm_ms), "why": type(exc).__name__})
                    warm.remove(p)
                    return start()
                raise RuntimeError(f"{engine} failed on warm-up file {p.name}: {type(exc).__name__}") from exc
            warm_ms.append({"file": p.name, "ms": answer.get("ms"), "status": answer.get("status")})
            if len(warm_ms) == 1:  # from the start of the process to the end of its first document, a warm-up file
                first_doc_ms = round((time.monotonic() - w.started) * 1000, 1)
        record = {
            "time": now(),
            "setup_ms": w.ready.get("setup_ms"),
            "ready_wall_ms": w.ready["wall_ms"],
            "first_doc_wall_ms": first_doc_ms if warm_ms else None,
            "first_doc": warm_ms[0]["file"] if warm_ms else None,
            "warmup": [x["ms"] for x in warm_ms] if args.warm_seconds else warm_ms,
            "warmup_not_ok": sum(x["status"] != "ok" for x in warm_ms),
            "warm_wall_ms": round((time.monotonic() - w.started) * 1000, 1),
            "version": w.ready.get("version"),
            "settings": w.ready.get("settings"),
            "footprint_mib": w.ready.get("footprint_mib"),
        }
        summary["starts"].append(record)
        summary["version"], summary["settings"] = record["version"], record["settings"]
        worker = w

    def measure(row, attempt):
        nonlocal worker
        state = load.recent(10)
        if is_busy(state, args):
            summary["pauses_s"] += wait_quiet(load, args, events, f"{engine} pass {k}")
        if worker is None:
            start()
        t0 = time.monotonic()
        try:
            answer = worker.ask(paths[row["file"]], args.timeout + 5)
            status = answer["status"]
        except (TimeoutError, EOFError, MemoryError, json.JSONDecodeError, BrokenPipeError) as exc:
            status = {TimeoutError: "timeout", MemoryError: "memory"}.get(type(exc), "crash")
            answer = {"status": status, "ms": round((time.monotonic() - t0) * 1000, 1)}
            worker.stop()
            load.detach()
            worker = None
        t1 = time.monotonic()
        if answer.get("ms", 0) > args.timeout * 1000 and status in ("ok", "empty", "error"):
            answer["status"] = "timeout"  # finished, but past the deadline
        record = {
            "file": row["file"],
            "format": row["format"],
            "bytes": row["bytes"],
            "attempt": attempt,
            "engine": engine,
            "pass": k,
            **answer,
            "wall_ms": round((t1 - t0) * 1000, 2),
            "time": now(),
        }
        judged.add(record, t0, t1)
        return record

    try:
        began = time.monotonic()
        sum_ms = 0.0
        for i, row in enumerate(todo, 1):
            rec = measure(row, 1)
            sum_ms += rec.get("ms") or 0
            if i % 200 == 0 or i == len(todo):
                print(
                    f"  {engine} pass {k}: {i}/{len(todo)} files, {sum_ms / 1000:.1f} s in calls", flush=True
                )
        # Time again what was timed beside other work. Keep every attempt; the report takes the last quiet one.
        for _ in range(args.retries):
            judged.write(wait=3 * load.interval)
            retime = disturbed(read_jsonl(journal), args)
            if not retime:
                break
            print(f"  {engine} pass {k}: timing {len(retime)} disturbed files again", flush=True)
            for file, attempt in retime:
                row = next(r for r in files if r["file"] == file)
                measure(row, attempt + 1)
    finally:
        judged.write(wait=3 * load.interval)
        # also the time before a stop: a pass that goes on later keeps it
        summary["wall_s"] = round(summary.get("wall_s", 0) + time.monotonic() - began, 1)
        if worker is not None:
            worker.stop()
        load.detach()
        summary["peak_footprint_mib"] = max([0, *(r.get("peak_mib") or 0 for r in read_jsonl(journal))])
        summary["load_during"] = describe_load(read_jsonl(loads))
        summary["records"] = len(read_jsonl(journal))
        summary_path.write_text(json.dumps(summary, indent=1))
    final = latest(read_jsonl(journal))
    summary["complete"] = len(final) == len(files)
    summary["sum_ms"] = round(sum(r.get("ms") or 0 for r in final.values()), 1)
    summary_path.write_text(json.dumps(summary, indent=1))
    return summary


def latest(records):
    """The attempt that counts for each file: the last one not timed beside other work, else the last one."""
    best = {}
    for r in records:
        old = best.get(r["file"])
        if old is None or (not r.get("disturbed") or old.get("disturbed")) and r["attempt"] >= old["attempt"]:
            best[r["file"]] = r
    return best


def disturbed(records, args):
    final = latest(records)
    attempts = collections.Counter(r["file"] for r in records)
    return [
        (f, attempts[f])
        for f, r in sorted(final.items())
        if r.get("disturbed") and attempts[f] <= args.retries
    ]


def describe_load(samples):
    if not samples:
        return {}
    foreign = sorted(s["foreign"] for s in samples)
    return {
        "samples": len(samples),
        "foreign_mean": round(sum(foreign) / len(foreign), 2),
        "foreign_p95": foreign[int(0.95 * (len(foreign) - 1))],
        "foreign_max": foreign[-1],
        "ours_mean": round(sum(s["ours"] for s in samples) / len(samples), 2),
        "load1_mean": round(sum(s["load1"] for s in samples) / len(samples), 2),
        "min_available_gib": min(s["available_gib"] for s in samples),
        "worker_rss_max_mib": max((s.get("worker_rss_mib") or 0) for s in samples),
    }


# ---------------------------------------------------------------------------------------------------------------
# Commands


def cmd_files(args, load):
    engines = args.engines
    rows = corpus_rows(args)
    plan = make_plan(args, rows, engines)
    device = args.out / "device.json"
    if "docling" in engines and args.docling_device == "measured":
        if not device.exists():
            raise SystemExit("Run the device comparison first: run.py device OUT ...")
        args.docling_device = json.loads(device.read_text())["faster"]
    print(f"{len(rows)} files, engines {', '.join(engines)}", flush=True)
    for k in range(1, args.passes + 1):
        for engine in pass_order(engines, k):
            if k > 1:
                first = args.out / "files" / engine / "pass1.json"
                info = json.loads(first.read_text()) if first.exists() else {}
                if takes_an_hour(info):
                    continue  # one pass for engines that need an hour or more
            summary = run_pass(args, plan, engine, k, rows, load)
            print(
                f"{engine} pass {k} done: {summary.get('sum_ms', 0) / 1000:.1f} s in calls, "
                f"{summary.get('wall_s', 0):.0f} s wall",
                flush=True,
            )


def gpu_device():
    """Docling's name of this machine's GPU: Metal on macOS, CUDA elsewhere."""
    return "mps" if sys.platform == "darwin" else "cuda"


def cmd_device(args, load):
    """Docling on the CPU and on the GPU over the same PDF files, one pass each. A timeout counts as the deadline."""
    args.formats = ["pdf"]
    args.sample = args.share = 0
    rows = [r for r in corpus_rows(args) if r["sha256"][0] in DEV]
    rows = sorted(rows, key=lambda r: hashlib.sha256(f"device:{r['sha256']}".encode()).hexdigest())[
        : args.count
    ]
    devices = ("cpu", gpu_device())
    totals = {}
    for device in devices:
        engine_out = args.out / "device" / device
        engine_out.mkdir(parents=True, exist_ok=True)
        sub = argparse.Namespace(**{**vars(args), "out": engine_out, "docling_device": device})
        plan = make_plan(sub, rows, ["docling"])
        summary = run_pass(sub, plan, "docling", 1, rows, load)
        final = latest(read_jsonl(engine_out / "files/docling/pass1.jsonl"))
        spent = [
            args.timeout if r["status"] in ("timeout", "memory") else (r.get("ms") or 0) / 1000
            for r in final.values()
        ]
        totals[device] = {
            "files": len(final),
            "ok": sum(r["status"] == "ok" for r in final.values()),
            "sum_s": round(sum(spent), 2),
            "startup_ms": summary["starts"][0]["warm_wall_ms"] if summary["starts"] else None,
            "sha": {f: r.get("sha") for f, r in final.items()},
        }
    cpu, gpu = devices
    same = sum(totals[cpu]["sha"][f] == totals[gpu]["sha"].get(f) for f in totals[cpu]["sha"])
    result = {
        "files": len(rows),
        "devices": list(devices),
        **{f"{d}_s": totals[d]["sum_s"] for d in devices},
        **{f"{d}_ok": totals[d]["ok"] for d in devices},
        **{f"{d}_startup_ms": totals[d]["startup_ms"] for d in devices},
        "same_output": same,
        "faster": cpu if totals[cpu]["sum_s"] <= totals[gpu]["sum_s"] else gpu,
        "time": now(),
    }
    (args.out / "device.json").write_text(json.dumps(result, indent=1))
    print(json.dumps(result), flush=True)


FOLDER_ENGINES = ("doctwill", "xberg", "docling", "tika")  # MarkItDown and PyMuPDF4LLM read one file per call


def folder_input(args, rows):
    """The whole corpus folder, or a folder with copies of exactly the chosen files (the corpus itself is never
    touched): one folder for each choice, named by it, so that a folder call never meets the files of another
    call's choice."""
    if args.split == "all" and not args.formats and not args.sample and not getattr(args, "share", 0):
        return args.corpus / "files"
    names = sorted(r["file"] for r in rows)
    target = args.out / f"folder-input-{hashlib.sha256(chr(10).join(names).encode()).hexdigest()[:16]}"
    target.mkdir(parents=True, exist_ok=True)
    for name in names:
        dest = target / name
        if not dest.exists():
            shutil.copyfile(args.corpus / "files" / name, dest)
    if sorted(p.name for p in target.iterdir()) != names:
        raise SystemExit(f"{target} holds other files than the ones chosen")
    return target


def tika_folder(args, source, out_dir, log, loads, load):
    """tika-app's batch mode: text of every file, with the defaults of the command line."""
    env_dir = (args.envs / "tika").absolute()
    java_home = next((p.parent.parent for p in (env_dir / "jre").rglob("bin/java")), None)
    if java_home is None:
        raise SystemExit("Install a Java runtime in <envs>/tika/jre for the folder run")
    home = args.home.resolve()
    env = {
        "HOME": str(home),
        "PATH": f"{java_home / 'bin'}:/usr/bin:/bin",  # the batch parent starts child JVMs from PATH
        "JAVA_HOME": str(java_home),
        "LANG": "en_US.UTF-8",
        "TMPDIR": str(home / "tmp"),
    }
    command = [
        str(java_home / "bin/java"),
        "-jar",
        str(env_dir / "tika-app-3.3.1.jar"),
        "-t",
        "-i",
        str(source),
        "-o",
        str(out_dir),
    ]
    if args.offline:
        command = no_network(command)
    began = time.monotonic()
    with open(log, "a") as err:
        proc = subprocess.Popen(command, env=env, cwd=home, stdout=err, stderr=err, start_new_session=True)
        load.attach(proc.pid, loads)
        code = proc.wait()
    wall = time.monotonic() - began
    load.detach()
    outputs = {}
    for p in out_dir.rglob("*.txt"):
        text = p.read_text(errors="replace")
        outputs[p.name[: -len(".txt")]] = text
    return wall, code, outputs


def cmd_folder(args, load):
    rows = corpus_rows(args)
    source = folder_input(args, rows)
    base = args.out / "folder"
    base.mkdir(parents=True, exist_ok=True)
    events = args.out / "events.jsonl"
    device = args.out / "device.json"
    if args.docling_device == "measured":
        args.docling_device = json.loads(device.read_text())["faster"] if device.exists() else "auto"
    called = [e for e in args.engines if e in FOLDER_ENGINES]
    for engine in called:
        result_path = base / f"{engine}.json"
        if result_path.exists():
            if not folder_failure(json.loads(result_path.read_text())):
                continue  # a folder run cannot be continued halfway; delete its files to run it again
            keep_aside(base, engine)  # a failed call is kept as it was, and run again
        state = check_start(load, args, events)
        prewarm_cache(sorted(source.iterdir()))
        log, loads, docs = base / f"{engine}.log", base / f"{engine}.load.jsonl", base / f"{engine}.jsonl"
        for f in (log, loads, docs):
            f.unlink(missing_ok=True)
        print(f"{engine}: own folder interface over {len(rows)} files", flush=True)
        if engine == "tika":
            out_dir = base / "tika-output"
            wall, code, outputs = tika_folder(args, source, out_dir, log, loads, load)
            for r in rows:
                text = outputs.get(r["file"])
                status = "missing" if text is None else ("ok" if has_text(text) else "empty")
                record = {"file": r["file"], "status": status}
                if text is not None:
                    record["sha"] = hashlib.sha256(text.encode()).hexdigest()
                append(docs, record)
            info = {"exit_code": code, "settings": "java -jar tika-app-3.3.1.jar -t -i IN -o OUT (defaults)"}
        else:
            env_dir = args.envs / ENV_OF.get(engine, engine)
            command = [
                str(env_dir.absolute() / "bin/python"),
                "-I",
                str(HERE / "worker.py"),
                engine,
                "--folder",
                str(source),
                "--workers",
                str(args.workers),
                "--device",
                args.docling_device if engine == "docling" else "auto",
            ]
            home = args.home.resolve()
            env = worker_env(args, engine)
            if args.offline:
                command = no_network(command)
            began = time.monotonic()
            info = {}
            with open(log, "a") as err:
                proc = subprocess.Popen(
                    command,
                    env=env,
                    cwd=home,
                    stdout=subprocess.PIPE,
                    stderr=err,
                    text=True,
                    start_new_session=True,
                )
                load.attach(proc.pid, loads)
                for line in proc.stdout:
                    answer = json.loads(line)
                    if answer.get("event") in ("ready", "done"):
                        info[answer["event"]] = answer
                    else:
                        append(docs, answer)
                code = proc.wait()
            wall = time.monotonic() - began
            load.detach()
            info["exit_code"] = code
            info["settings"] = {
                "doctwill": f"Loader().batch(folder, workers={args.workers}), as in the README",
                "xberg": "extract_batch(all files), default concurrency",
                "docling": f"DocumentConverter.convert_all once per file type, one converter, device {args.docling_device}",
            }[engine]
        found = read_jsonl(docs)
        counts = collections.Counter(d["status"] for d in found)
        result = {
            "engine": engine,
            "files": len(rows),
            "share": getattr(args, "share", 0) or None,
            "files_by_format": dict(sorted(collections.Counter(r["format"] for r in rows).items())),
            "wall_s": round(wall, 1),
            "statuses": dict(counts),
            "load_before": state,
            "load_during": describe_load(read_jsonl(loads)),
            **info,
            "time": now(),
        }
        result_path.write_text(json.dumps(result, indent=1))
        print(f"{engine}: {wall:.1f} s wall, {dict(counts)}", flush=True)
    failed = {
        e: why
        for e in called
        if (base / f"{e}.json").exists()
        and (why := folder_failure(json.loads((base / f"{e}.json").read_text())))
    }
    if failed:
        for e, why in failed.items():
            print(f"{e}: the folder call failed: {why}", file=sys.stderr, flush=True)
        sys.exit(4)


def folder_failure(result):
    """Why a folder call failed, or "": another exit code than 0, or no answer for any file."""
    if result.get("exit_code") not in (0, None):
        return f"exit code {result['exit_code']}"
    if not result.get("statuses"):
        return "no answer for any file"
    return ""


def keep_aside(base, engine):
    """The files of a failed folder call, renamed with .failed-N, so that report.py takes only the call made again."""
    k = 1 + sum(1 for _ in base.glob(f"{engine}.json.failed-*"))
    for path in [base / f"{engine}{end}" for end in (".json", ".jsonl", ".load.jsonl", ".log")] + [
        base / f"{engine}-output"
    ]:
        if path.exists():
            path.rename(path.with_name(f"{path.name}.failed-{k}"))


def complete_passes(folder, plan):
    """Whether a reader's folder of passes holds every pass of the plan, each complete: one pass for a reader whose
    first pass took an hour, as `files` decides (report.py's incomplete)."""
    first = folder / "pass1.json"
    info = json.loads(first.read_text()) if first.exists() else None
    want = 1 if info and plan.get("passes", 1) > 1 and takes_an_hour(info) else plan.get("passes", 1)
    return all(
        (folder / f"pass{k}.json").exists()
        and json.loads((folder / f"pass{k}.json").read_text()).get("complete")
        for k in range(1, want + 1)
    )


def cmd_adopt(args):
    old, new = args.source.resolve(), args.out.resolve()
    if not (old / "plan.json").exists():
        raise SystemExit(f"{old} holds no plan.json")
    if (new / "plan.json").exists() or (new / "files").exists():
        raise SystemExit(f"{new} holds a timing run already: adopt into a new folder")
    plan = json.loads((old / "plan.json").read_text())
    engines = sorted(set(args.engines), key=list(ENGINES + EXTRA).index)
    missing = [e for e in engines if e not in plan["engines"] or not (old / "files" / e).is_dir()]
    if missing:
        raise SystemExit(f"{old} has no timing of {', '.join(missing)}")
    same_machine(plan.get("machine"), machine(), old / "plan.json")
    environments = {e: freeze(args.envs / ENV_OF.get(e, e)) for e in engines}
    changed = [e for e in engines if plan["environments"].get(e) != environments[e]]
    if changed:
        raise SystemExit(f"The environment of {', '.join(changed)} is not the one that {old} timed")
    same_builds({e: v for e, v in plan.get("builds", {}).items() if e in engines}, builds(args, engines), old)
    unfinished = [e for e in engines if not complete_passes(old / "files" / e, plan)]
    if unfinished:
        raise SystemExit(f"The passes of {', '.join(unfinished)} in {old} are not complete")
    warm = Path(plan.get("warmup_corpus", ""))
    new.mkdir(parents=True, exist_ok=True)
    if (
        warm.resolve() == (old / "warmup").resolve()
    ):  # the warm-up files that the older run made: the same bytes
        shutil.copytree(old / "warmup", new / "warmup", symlinks=True)
        warm = new / "warmup"
    for e in engines:
        shutil.copytree(old / "files" / e, new / "files" / e, symlinks=True)
    folders = []
    for e in engines:
        result = old / "folder" / f"{e}.json"
        if e in FOLDER_ENGINES and result.exists() and not folder_failure(json.loads(result.read_text())):
            (new / "folder").mkdir(parents=True, exist_ok=True)
            for path in [old / "folder" / f"{e}{end}" for end in (".json", ".jsonl", ".load.jsonl", ".log")]:
                if path.exists():
                    shutil.copy2(path, new / "folder" / path.name)
            if (old / "folder" / f"{e}-output").is_dir():
                shutil.copytree(old / "folder" / f"{e}-output", new / "folder" / f"{e}-output", symlinks=True)
            folders.append(e)
    (new / "adopted").mkdir(exist_ok=True)
    shutil.copy2(old / "plan.json", new / "adopted/plan.json")
    if (old / "events.jsonl").exists():
        shutil.copy2(old / "events.jsonl", new / "adopted/events.jsonl")
    adopted = {
        "from": str(old),
        "plan_created": plan.get("created"),
        "engines": engines,
        "folder_calls": folders,
        "adopted": now(),
        "rule": "same machine, corpus files, seed, deadline and warm-up files; each adopted reader's environment and "
        "build unchanged; its passes complete",
    }
    plan.update(
        created=now(),
        engines=engines,
        environments=environments,
        builds={e: v for e, v in plan.get("builds", {}).items() if e in engines},
        warmup_corpus=str(warm),
        adopted=adopted,
    )
    (new / "plan.json").write_text(json.dumps(plan, indent=1))
    print(f"{new}: adopted {', '.join(engines)} (folder calls: {', '.join(folders) or 'none'}) from {old}")


TEXT_FIELDS = ("file", "format", "status", "ms", "chars", "sha256", "error", "engine_status", "lost_pages")


AGAIN = ("timeout", "memory", "crash")  # answers of a shared machine that a text run reads again alone


def shard(value):
    """I/N, 1 <= I <= N: a text run reads every N-th file of its order, from the I-th."""
    try:
        i, n = (int(x) for x in value.split("/"))
    except ValueError:
        raise argparse.ArgumentTypeError(f"{value} is no I/N") from None
    if not 1 <= i <= n:
        raise argparse.ArgumentTypeError(f"{value}: I must lie between 1 and N")
    return i, n


def text_rows(args, rows):
    """The files of a text run in the order that it reads them: with --again, only those whose answer in the given
    runs was a time-out, a lack of memory (also on the graphics card), a crash or a reading in part (Docling's partial
    success: pages lost); the formats of --first first, in
    their order, then the rest, each by name, never by split; with --shard I/N, every N-th of them from the I-th."""
    if getattr(args, "again", None):
        again = set()
        for folder in args.again:
            for engine in args.engines:
                path = folder / "text" / f"{engine}.csv"
                if path.exists():
                    for r in csv.DictReader(path.open()):
                        lost = r.get("engine_status") == "partial_success"
                        if r["status"] in AGAIN or lost or "out of memory" in (r.get("error") or "").lower():
                            again.add(r["file"])
        rows = [r for r in rows if r["file"] in again]
    first = list(getattr(args, "first", None) or [])
    rows = sorted(
        rows, key=lambda r: (first.index(r["format"]) if r["format"] in first else len(first), r["file"])
    )
    if getattr(args, "shard", None):
        i, n = args.shard
        rows = rows[i - 1 :: n]
    return rows


def text_plan(args, rows):
    """The files, settings and environments of a text run, kept in text/plan.json. A run that goes on must have the
    same ones, so that texts of two set-ups are never mixed; engines may be added."""
    plan = {
        "created": now(),
        "corpus": str(args.corpus),
        "split": args.split,
        "files": len(rows),
        "files_sha256": hashlib.sha256("\n".join(r["file"] for r in rows).encode()).hexdigest(),
        "timeout_s": args.timeout,
        "docling_device": args.docling_device,
        "first": list(getattr(args, "first", None) or []),
        "shard": "/".join(map(str, args.shard)) if getattr(args, "shard", None) else None,
        "again": [str(f) for f in getattr(args, "again", None) or []],
        "engines": list(args.engines),
        "environments": {e: freeze(args.envs / ENV_OF.get(e, e)) for e in args.engines},
        "builds": builds(args, args.engines),
    }
    path = args.out / "text" / "plan.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        old = json.loads(path.read_text())
        same_builds(old.get("builds", {}), plan["builds"], path)
        for key in ("files_sha256", "timeout_s", "docling_device"):
            if old[key] != plan[key]:
                raise SystemExit(f"{path} has another {key}. Use a new folder for another set-up.")
        changed = [e for e, v in plan["environments"].items() if old["environments"].get(e, v) != v]
        if changed:
            raise SystemExit(
                f"The environment of {', '.join(changed)} changed since {path} was written. Use a new folder."
            )
        old["engines"] = sorted(set(old["engines"]) | set(args.engines), key=list(ENGINES + EXTRA).index)
        old["environments"].update(plan["environments"])
        old.setdefault("builds", {}).update(plan["builds"])
        plan = old
    path.write_text(json.dumps(plan, indent=1))
    return plan


def cmd_text(args, load):
    """Every engine reads every file once, one file per call, with the settings of the timing run, and keeps the
    text: the source of every quality row of the other readers, and of files that have no recorded output, such as
    dist/fresh. These times are no measurement. Every text that a reader returned is kept, also one that the worker
    calls empty, so that the page judges every reader's text by one rule; a failed file keeps none and stays in the
    CSV."""
    rows = text_rows(args, corpus_rows(args))
    if "docling" in args.engines and args.docling_device == "measured":
        raise SystemExit("Give --docling-device: the device that run.py device found faster on the corpus")
    text_plan(args, rows)
    if (
        args.warmup_corpus == (args.out / "warmup").resolve()
        and not (args.warmup_corpus / "sources.jsonl").exists()
    ):
        make_warmups(args.warmup_corpus)
    warm = [args.warmup_corpus / "files" / r["file"] for r in warmups(args, rows)]

    def start(engine, log):
        """A worker that has read the warm-up files, so that no file's limit holds the loading of models."""
        worker = Worker(args, engine, log)
        for path in warm:
            if engine not in PDF_ONLY or path.suffix == ".pdf":
                try:
                    worker.ask(path, args.startup_timeout)
                except (TimeoutError, EOFError, MemoryError):
                    worker.stop()
                    worker = Worker(args, engine, log)
        return worker

    for engine in args.engines:
        target = args.out / "text" / engine
        target.mkdir(parents=True, exist_ok=True)
        status_path = args.out / "text" / f"{engine}.csv"
        done = {r["file"] for r in csv.DictReader(status_path.open())} if status_path.exists() else set()
        if done and next(csv.reader(status_path.open())) != list(TEXT_FIELDS):
            raise SystemExit(f"{status_path} has other columns (an older run.py): use a new folder")
        todo = [r for r in rows if r["file"] not in done and (engine not in PDF_ONLY or r["format"] == "pdf")]
        print(f"{engine}: {len(todo)} of {len(rows)} files to read", flush=True)
        if not todo:
            continue
        log = args.out / "text" / f"{engine}.log"
        worker = start(engine, log)
        with status_path.open("a", newline="") as fp:
            writer = csv.DictWriter(fp, TEXT_FIELDS, lineterminator="\n")
            if not done:
                writer.writeheader()
            for r in todo:
                save = target / (r["file"] + ".txt")
                try:
                    reply = worker.ask_saving(args.corpus / "files" / r["file"], args.timeout, save)
                except (TimeoutError, EOFError, MemoryError) as exc:
                    reply = {
                        "status": {"TimeoutError": "timeout", "MemoryError": "memory"}.get(
                            type(exc).__name__, "crash"
                        )
                    }
                    worker.stop()
                    worker = start(engine, log)
                if reply.get("status") not in ("ok", "empty") and save.exists():
                    save.unlink()
                writer.writerow(
                    {
                        "file": r["file"],
                        "format": r["format"],
                        "status": reply.get("status"),
                        "ms": reply.get("ms", ""),
                        "chars": reply.get("chars", ""),
                        "sha256": reply.get("sha", ""),
                        "error": reply.get("error", ""),
                        "engine_status": reply.get("engine_status", ""),
                        "lost_pages": reply.get("lost_pages", ""),
                    }
                )
                fp.flush()
        worker.stop()
        counts = collections.Counter(r["status"] for r in csv.DictReader(status_path.open()))
        print(f"{engine}: {dict(counts)}", flush=True)
    about = {
        "created": now(),
        "corpus": str(args.corpus),
        "split": args.split,
        "files": len(rows),
        "files_sha256": hashlib.sha256("\n".join(r["file"] for r in rows).encode()).hexdigest(),
        "engines": list(args.engines),
        "docling_device": args.docling_device,
        "timeout_s": args.timeout,
        "environments": {e: freeze(args.envs / ENV_OF.get(e, e)) for e in args.engines},
    }
    (args.out / "text" / "run.json").write_text(json.dumps(about, indent=1))
    text_record(args, rows)


def text_record(args, rows):
    """text/files.csv, one row per reader and file with its answer, and text/identity.json beside it: the files that
    the run was given, the manifest they come from and DocTwill's build, so that a page takes its rows only with what
    they were made from. Written only when every reader has answered every file it can take."""
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    import identity

    found = []
    for engine in args.engines:
        path = args.out / "text" / f"{engine}.csv"
        answered = {r["file"]: r for r in csv.DictReader(path.open())} if path.exists() else {}
        wanted = [r for r in rows if engine not in PDF_ONLY or r["format"] == "pdf"]
        if any(r["file"] not in answered for r in wanted):
            print(f"{engine}: not every file answered, no record written", flush=True)
            return None
        found += [
            {
                "engine": engine,
                "file": r["file"],
                "format": r["format"],
                "status": answered[r["file"]]["status"],
            }
            for r in wanted
        ]
    with (args.out / "text" / "files.csv").open("w", newline="") as fp:
        writer = csv.DictWriter(fp, ("engine", "file", "format", "status"), lineterminator="\n")
        writer.writeheader()
        writer.writerows(found)
    manifest = next(
        (args.corpus / n for n in ("manifest.jsonl", "sources.jsonl") if (args.corpus / n).exists()), None
    )
    built = builds(args, args.engines).get("doctwill")
    return identity.write(
        args.out / "text",
        "speed/run.py text",
        args.split,
        [r["file"] for r in rows],
        corpus=identity.sha256(manifest) if manifest else None,
        doctwill=None
        if built is None
        else {
            "commit": built.get("commit") or "",
            "native": built.get("native_sha256") or "",
            "modified": built.get("modified"),
        },
        rows="files.csv",
    )


def cmd_quiet(args, load):
    time.sleep(args.probe)
    state = load.recent(args.probe)
    print(json.dumps({"busy": is_busy(state, args), **(state or {})}))
    if is_busy(state, args):
        for row in top_processes():
            print(f"  {row['cpu_percent']:6.1f}%  {row['pid']:>7}  {row['name']}")
    sys.exit(3 if is_busy(state, args) else 0)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("command", choices=("files", "device", "folder", "quiet", "text", "adopt"))
    p.add_argument("out", type=Path, nargs="?")
    p.add_argument("--from", dest="source", type=Path, help="adopt: the older timing folder")
    p.add_argument("--corpus", type=Path, help="Folder with files/ and manifest.jsonl or sources.jsonl")
    p.add_argument(
        "--warmup-corpus",
        type=Path,
        help="Folder of the warm-up files, never the corpus: by default OUT/warmup, which the run makes with "
        "LibreOffice (" + ", ".join(WARMUP_FORMATS) + ")",
    )
    p.add_argument("--envs", type=Path, help="One environment per engine, <envs>/<engine>/bin/python")
    p.add_argument("--home", type=Path, help="HOME of the workers; Docling's models are in its .cache")
    p.add_argument("--engines", nargs="+", choices=ENGINES + EXTRA, default=list(ENGINES))
    p.add_argument("--split", choices=("all", "dev", "held"), default="all")
    p.add_argument("--formats", nargs="*", default=[])
    p.add_argument(
        "--first", nargs="+", metavar="FORMAT", help="text: read these formats first, in this order"
    )
    p.add_argument(
        "--shard", type=shard, metavar="I/N", help="text: read every N-th file of the order, from the I-th"
    )
    p.add_argument(
        "--again",
        nargs="+",
        type=Path,
        metavar="RUN",
        help="text: read again, alone, the files whose answer in these runs was a time-out, a lack of memory or a crash",
    )
    p.add_argument("--sample", type=int, default=0, help="Time only this many files of each format")
    p.add_argument(
        "--share",
        type=float,
        default=0,
        help="Time only this share of each format's files, at least one, the same ones on every run (a reader's "
        "folder call when every file would take too long); not with --sample",
    )
    p.add_argument("--passes", type=int, default=3)
    p.add_argument("--timeout", type=int, default=300, help="Seconds per file")
    p.add_argument("--startup-timeout", type=int, default=600)
    p.add_argument(
        "--docling-device", default="measured", help="cpu, mps, cuda, auto, or measured: from device.json"
    )
    p.add_argument("--count", type=int, default=50, help="PDF files for the device comparison")
    p.add_argument("--busy", type=float, default=1.0, help="Cores other processes may use")
    p.add_argument("--min-free-gib", type=float, default=8.0)
    p.add_argument("--probe", type=float, default=15.0, help="Seconds of load measured before a pass")
    p.add_argument(
        "--warm-seconds",
        type=float,
        default=0,
        help="Warm up on every file of --warmup-corpus, in its order, until this many seconds have passed; files that "
        "are in the corpus are left out (default: one file of each common format)",
    )
    p.add_argument("--settle", type=float, default=30.0, help="Seconds of quiet before a paused run goes on")
    p.add_argument("--wait-quiet", action="store_true", help="Wait for quiet instead of refusing to start")
    p.add_argument("--retries", type=int, default=2, help="New attempts for a file timed beside other work")
    p.add_argument("--no-offline", dest="offline", action="store_false", help="Do not deny the network")
    p.add_argument("--workers", type=int, default=4, help="Workers for DocTwill's folder interface")
    p.add_argument("--memory-gib", type=float, default=32.0, help="Stop a worker that holds more memory")
    args = p.parse_args()
    if getattr(args, "share", 0) and args.sample:
        p.error("--share and --sample do not go together")
    if not 0 <= getattr(args, "share", 0) <= 1:
        p.error("--share is a share of each format's files, from 0 to 1")

    def interrupt(signum, frame):
        raise KeyboardInterrupt

    # A background job may inherit an ignored SIGINT. Stop cleanly on SIGINT and SIGTERM alike.
    signal.signal(signal.SIGINT, interrupt)
    signal.signal(signal.SIGTERM, interrupt)
    load = Load()
    if args.command == "quiet":
        return cmd_quiet(args, load)
    if args.command == "adopt":
        if args.out is None or args.source is None or args.envs is None or args.home is None:
            p.error("adopt needs OUT, --from, --envs and --home")
        if args.engines == list(ENGINES):
            p.error("adopt needs the readers to take: --engines")
        load.stop()
        return cmd_adopt(args)
    if args.out is None or args.corpus is None or args.envs is None or args.home is None:
        p.error("OUT, --corpus, --envs and --home are required")
    args.out.mkdir(parents=True, exist_ok=True)
    args.corpus = args.corpus.resolve()
    args.warmup_corpus = (args.warmup_corpus or args.out / "warmup").resolve()
    import fcntl

    lock = open(args.out / ".lock", "w")  # noqa: SIM115 - held until the process ends
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        raise SystemExit(f"Another run is using {args.out}") from None
    try:
        if args.command == "files":
            cmd_files(args, load)
        elif args.command == "device":
            cmd_device(args, load)
        elif args.command == "text":
            cmd_text(args, load)
        else:
            cmd_folder(args, load)
    except KeyboardInterrupt:
        print("Stopped. Run the same command to continue.", file=sys.stderr)
        sys.exit(130)
    finally:
        load.stop()


if __name__ == "__main__":
    main()
