"""Run one reader against an immutable manifest. See README.md for installation and interpretation."""

from __future__ import annotations

import argparse
import json
import os
import re
import select
import subprocess
import sys
import tempfile
import time
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases, isolate, reader

VERSIONS = {
    "doctwill": None,
    "0.1.1": "0.1.1",
    "tika": "4.3.0",  # its default Markdown
    "tika-text": "4.3.0",
    "xberg": "1.5.5",
    "docling": "2.159.0",
    "markitdown": "0.1.10",
    "pymupdf4llm": "2.2",
}
FATAL = {"timeout", "memory", "crash", "panic"}
READ = {"ok", "partial"}
TEXT = {"txt", "md", "csv", "tsv", "json", "jsonl", "html", "xml", "xhtml", "dxf", "rtf", "eml"}
HAN = re.compile(r"([\u3400-\u9fff\U00020000-\U000323af])")


def tokens(text):
    return re.findall(r"\w+", HAN.sub(r" \1 ", text))


def origins(words, ordered, data, second=frozenset()):
    """Where the words come from that the intact reading does not have: {word: kind}.

    short: one or two characters are in nearly every text, so nothing is said about them.
    piece: its letters stand together in the intact reading. A word was cut in two, or two were joined.
    file:  a text file that has this word since the damage. The reader reads what is there.
    second: the word belongs to the other of two joined files.
    other: none of these. Only here can the reader have made something up, and each case wants a look:
           a label of the reader itself, a word of a changed byte, text that the intact reading left out.
    unchecked: too many new words in too large a text for this search.
    """
    letters = "".join(ordered)
    left = 4_000_000_000
    kinds = {}
    for word in sorted(words):
        left -= len(letters) + len(data)
        kinds[word] = (
            "short"
            if len(word) < 3
            else "unchecked"
            if left < 0
            else "piece"
            if word in letters
            else "file"
            if word.encode() in data
            else "second"
            if word in second
            else "other"
        )
    return kinds


def compare(row, text, base, survivor=None, data=b"", second=frozenset()):
    """Compare counts as well as vocabulary. Empty intact readings have no recall denominator.

    Without a reading of the intact file there is nothing to compare with. With one, the answer that a damaged
    copy is of an unsupported format is a refusal like any other error.
    """
    now = tokens(text)
    row["words"] = len(now)
    if base is None:
        return
    raw, ordered, known = base
    counts = Counter(now)
    new = Counter()
    kinds = origins([word for word in counts if word not in known], ordered, data, second)
    for word, kind in kinds.items():
        new[kind] += counts[word]
    row.update(
        expected=len(ordered),
        kept=(counts & known).total(),
        novel=new.total(),
        new_words=dict(new),
        other_words=sorted((w for w, k in kinds.items() if k == "other"), key=lambda w: -counts[w])[:20],
        same_text=row["status"] == "ok" and text == raw,
        same_words=row["status"] == "ok" and now == ordered,
    )
    if row["source"] == "wrap" or row.get("all_intact"):
        survivor = known
    if survivor is not None:
        intact = known & survivor
        row.update(intact=intact.total(), saved=(counts & intact).total())
    if row["kept"] < row["expected"]:
        row["loss"] = (
            ("told" if row.get("incomplete") else "silent") if row["status"] in READ else row["status"]
        )


class Session:
    """Reuse the reader within one pass. Each repeat always starts a separate OS process."""

    def __init__(self, engine, env, threads, artifacts, workdir):
        self.engine = engine
        self.proc = None
        self.workdir = workdir
        self.texts = workdir / "texts"
        self.env, self.threads, self.artifacts = env, threads, artifacts

    def close(self):
        if self.proc is None:
            return
        proc = self.proc
        self.proc = None
        try:
            proc.stdin.close()
            proc.wait(timeout=3)
        except (subprocess.TimeoutExpired, BrokenPipeError):
            isolate.stop(self.unit, proc)
        finally:
            proc.stdout.close()
            self.stderr.close()
            self.temp.cleanup()

    def spent(self):
        """Processor seconds of everything that the scope has started."""
        return int(re.search(r"usage_usec (\d+)", (self.group / "cpu.stat").read_text())[1]) / 1e6

    def reply(self, budget=None):
        """One line of the worker. The budget is processor time, which a busy machine does not shorten."""
        wall = time.monotonic() + isolate.WALL
        while not select.select([self.proc.stdout], [], [], 0.5)[0]:
            try:
                over = time.monotonic() > wall or (budget and self.spent() > budget)
            except OSError:
                continue  # The scope has just ended. Its closed pipe is next.
            if over:
                isolate.stop(self.unit, self.proc)
                return {"status": "timeout"}
        line = self.proc.stdout.readline(1 << 20)
        if not line:
            return {"status": "crash"}
        return json.loads(line)

    def start(self):
        self.temp = tempfile.TemporaryDirectory(dir=self.workdir)
        self.folder = Path(self.temp.name)
        # The file lives as long as the engine process: another method closes it.
        self.stderr = tempfile.TemporaryFile(dir=self.workdir)  # noqa: SIM115
        self.unit, cmd = isolate.scope(self.env, self.folder, self.threads, artifacts=self.artifacts)
        self.proc = subprocess.Popen(
            [*cmd, self.engine],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            start_new_session=True,
            stderr=self.stderr,
        )
        info = self.reply()
        if not info.get("ready"):
            raise RuntimeError(
                f"{self.engine} initialization failed: {info}, {os.pread(self.stderr.fileno(), 4096, 0)!r}"
            )
        self.version = info["ready"]
        if VERSIONS[self.engine] not in (None, self.version):
            raise RuntimeError(f"{self.engine}: unexpected version {self.version}")
        relative = Path(
            "user.slice", f"user-{os.getuid()}.slice", f"user@{os.getuid()}.service", "app.slice", self.unit
        )
        self.group = Path("/sys/fs/cgroup") / relative
        if int((self.group / "memory.max").read_text()) != isolate.LIMIT:
            raise RuntimeError("memory limit not applied")

    def extract(self, ext, data):
        if not re.fullmatch("[a-z0-9]{1,12}", ext):
            raise ValueError("invalid extension")
        if self.proc is None:
            self.start()
        path = self.folder / f"input.{ext}"
        result = self.folder / "result.txt"
        with path.open("xb") as stream:
            stream.write(data)
        start = os.fstat(self.stderr.fileno()).st_size
        before = self.spent()
        # Open descriptors can still tell of a memory stop while the scope is being removed. A write to
        # memory.peak starts a new peak for this descriptor alone (Linux 6.12).
        events = os.open(self.group / "memory.events", os.O_RDONLY)
        peak = os.open(self.group / "memory.peak", os.O_RDWR)
        try:
            os.write(peak, b"reset\n")
            try:
                self.proc.stdin.write(path.name.encode() + b"\n")
                self.proc.stdin.flush()
                row = self.reply(before + isolate.SECONDS * self.threads)
            except BrokenPipeError:
                row = {"status": "crash"}
            try:
                if re.search(rb"oom_kill [1-9]", os.pread(events, 4096, 0)):
                    row["status"] = "memory"
                row["peak"] = int(os.pread(peak, 64, 0))
                row["cpu"] = round(self.spent() - before, 3)
            except OSError:
                pass  # The scope is gone, and its counters with it.
        finally:
            os.close(events)
            os.close(peak)
        path.unlink(missing_ok=True)
        log = os.pread(self.stderr.fileno(), 1 << 20, start)
        if b"panicked at" in log or b"PanicException" in log:
            row["status"] = "panic"
        elif b"OutOfMemoryError" in log or b"memory allocation of " in log:
            row["status"] = "memory"
        if log:
            # Said to the log only. A caller does not get it with the text. Counted apart for every engine.
            row["log"] = log.decode(errors="replace")[-400:]
            row["log_notice"] = reader.told(log.decode(errors="replace"))
        text = ""
        if row["status"] in READ:
            if result.is_symlink() or not result.is_file():
                raise RuntimeError("missing or unsafe response")
            raw = result.read_bytes()
            if cases.sha(raw) != row["text_sha"]:
                raise RuntimeError("text digest mismatch")
            text = raw.decode("utf-8")
            cases.store(self.texts, raw)
        result.unlink(missing_ok=True)
        if row["status"] in FATAL:
            self.close()
        return row, text


def wanted(args, item):
    """The part of the manifest that this process reads. A document and its copies stay together."""
    if args.engine == "pymupdf4llm" and item["format"] != "pdf":
        return False
    if args.formats and item["format"] not in args.formats.split(","):
        return False
    if args.sample and not item.get("sample"):
        return False
    part, parts = args.shard
    return int(item["doc"][8:16], 16) % parts == part


def trial(args, stream, threads, repeat):
    engine = args.engine
    env = args.env or (Path(sys.prefix) if engine == "doctwill" else args.envs / engine)
    session = Session(engine, env, threads, args.artifacts, args.root / "cache")
    current = base = None
    joined = {}
    try:
        for item in cases.load(args.root / "cases.jsonl"):
            if not wanted(args, item):
                continue
            if item["kind"] == "good":
                current, base = item["doc"], None
                if current != item["sha"]:
                    raise ValueError("bad original digest")
            if current != item["doc"]:
                raise ValueError("original must come before all of its copies")
            data = cases.fetch(args.root, item["sha"])
            reply, text = session.extract(item["ext"], data)
            row = dict(
                **item,
                engine=engine,
                version=session.version,
                revision=args.revision,
                threads=threads,
                repeat=repeat,
                **reply,
            )
            survivor = None
            if "witness" in item:
                survivor = Counter(tokens(cases.fetch(args.root, item["witness"]).decode()))
            second = item.get("second_doc")
            if second and second not in joined:
                joined[second] = set(tokens(session.extract(item["ext"], cases.fetch(args.root, second))[1]))
            compare(
                row,
                text,
                base,
                survivor,
                data if item["ext"] in TEXT else b"",
                joined.get(second, frozenset()),
            )
            if item["kind"] == "good" and row["status"] in READ:
                words = tokens(text)
                base = text, words, Counter(words)
            print(json.dumps(row, sort_keys=True), file=stream, flush=True)
    finally:
        session.close()


def main():
    cases.require_isolated()
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("engine", choices=VERSIONS)
    p.add_argument("output", type=Path)
    p.add_argument("--envs", type=Path, default=Path("target/robust"))
    p.add_argument("--env", type=Path, help="The reader's environment. A copy that no later build changes")
    p.add_argument("--artifacts", type=Path)
    p.add_argument("--revision", help="Git commit of the build under test")
    p.add_argument("--formats")
    p.add_argument("--sample", action="store_true", help="only the documents marked as the sample")
    p.add_argument(
        "--shard",
        type=lambda v: tuple(map(int, v.split("/"))),
        default=(0, 1),
        metavar="I/N",
        help="part I of N, counted from 0, so that several processes can share a manifest",
    )
    p.add_argument("--once", action="store_true", help="Single screening pass, no stability claim")
    args = p.parse_args()
    if args.engine == "doctwill" and not args.revision:
        p.error("--revision required for the local reader")
    if args.engine == "docling" and not args.artifacts:
        p.error("--artifacts required for offline Docling")
    with args.output.open("x") as stream:
        for threads in [1] if args.once else [1, 2]:
            for repeat in range(1 if args.once else 3):
                trial(args, stream, threads, repeat)


if __name__ == "__main__":
    main()
