"""Read files again for rule 15 of CONDITIONS-032.md, in the forms that the stored texts do not hold.

    READER_ENV/bin/python -I -B benchmarks/claims/merged_read.py ENGINE FORM LIST OUT [--shard 0/8] [--threads 1]

LIST: `sha256 TAB format TAB path` a line. OUT.jsonl.0-8 gets one row a file (sha256, format, status, text_sha, seconds),
OUT.texts/XX/TEXT_SHA.gz the output. The settings of every reader are those of benchmarks/engines/worker.py. FORM:

    markdown    what the reader hands to a language model
    structured  its tables as data (worker.py --tables): DocTwill, Docling, Xberg
    xhtml       Tika with the handler that writes XHTML in place of plain text; nothing else differs
    html        PyMuPDF4LLM with its option table_output="html": tables with spans in place of pipe tables
    both        Docling only: its Markdown (text_sha) and its tables as data (tables_sha) from one conversion
    passages    doctwill.ingest(): [[kind, text], ...], one for each passage of Document.records()

Each file is read under the name input.FORMAT by a process that lives on for the next one. One that takes more than
--seconds of processor time, 900 seconds in all or 8 GiB of memory is stopped, and the next file gets a new one. A second
run skips the files that have a row.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import os
import select
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
WALL, MEMORY = 900, 8 << 30
TICK, PAGE = os.sysconf("SC_CLK_TCK"), os.sysconf("SC_PAGE_SIZE")
THREADS = (
    "RAYON_NUM_THREADS",
    "OMP_NUM_THREADS",
    "OPENBLAS_NUM_THREADS",
    "MKL_NUM_THREADS",
    "NUMEXPR_NUM_THREADS",
    "TOKIO_WORKER_THREADS",
    "DOCTWILL_BENCH_ORT_THREADS",
)


# ------------------------------------------------------------------------------------------------- the reader's process


def passages():
    import doctwill

    def convert(path):
        docs = list(doctwill.ingest(str(path)))
        if docs and all(d.status in ("failed", "limit", "unsupported") for d in docs):
            raise ValueError(f"ingest(): {docs[0].status}")
        parts = [[p.get("kind"), p["text"]] for d in docs for _, p in d.records()]
        return json.dumps(parts, ensure_ascii=False)

    return convert


def xhtml(threads):
    """worker.py's Tika, with ToXMLContentHandler as its handler. What it wrote before an exception is kept."""
    import jdk4py
    import jpype

    jar = Path(sys.prefix) / "tika-app-3.3.1.jar"
    digest = hashlib.sha256(jar.read_bytes()).hexdigest()
    if digest != "0e8ee9795ac4244feab466f4a5a9c3b94675af392848243842cb6e1e69d27103":
        raise ValueError("Unexpected Tika JAR")
    lib = next(jdk4py.JAVA_HOME.rglob("libjvm.so"))
    heap = "-Xmx" + os.environ.get("TIKA_HEAP", "4g")
    jpype.startJVM(str(lib), heap, f"-XX:ActiveProcessorCount={threads}", classpath=[str(jar)])
    cls = jpype.JClass
    reader = cls("org.apache.tika.parser.AutoDetectParser")()
    pdf = cls("org.apache.tika.parser.pdf.PDFParserConfig")
    ocr = cls("org.apache.tika.parser.ocr.TesseractOCRConfig")

    def convert(path):
        options = cls("org.apache.tika.parser.ParseContext")()
        settings = pdf()
        settings.setOcrStrategy(pdf.OCR_STRATEGY.NO_OCR)
        options.set(pdf.class_, settings)
        images = ocr()
        images.setSkipOcr(True)
        options.set(ocr.class_, images)
        options.set(cls("org.apache.tika.parser.Parser").class_, reader)
        output = cls("org.apache.tika.sax.ToXMLContentHandler")()
        data = cls("java.io.FileInputStream")(str(path))
        try:
            reader.parse(data, output, cls("org.apache.tika.metadata.Metadata")(), options)
        except jpype.JException as exc:
            text = str(output.toString())
            if "<body" not in text:
                raise
            return text, f"{type(exc).__name__}: {exc}"[:200]
        finally:
            data.close()
        return str(output.toString())

    return convert


def html():
    """worker.py's PyMuPDF4LLM, with the option that writes tables as HTML."""
    import worker

    worker.converter("pymupdf4llm", False)  # for its limit of threads
    import pymupdf4llm

    return lambda path: pymupdf4llm.to_markdown(
        str(path), use_ocr=False, show_progress=False, table_output="html"
    )


def threads_of_docling(threads):
    """worker.py asks for four threads. Here every process gets the number it was started with, as in the stored run."""
    from docling.datamodel import accelerator_options as place
    from docling.datamodel import pipeline_options  # noqa: F401 - it needs the class itself for its fields

    options = place.AcceleratorOptions
    place.AcceleratorOptions = lambda **given: options(**given | {"num_threads": threads})


def both():
    """The two adapters of worker.py for Docling, which share the conversion of a file."""
    import worker
    from docling.document_converter import DocumentConverter

    convert, made = DocumentConverter.convert, []

    def once(self, path):
        if not made:
            made.append(convert(self, path))
        return made[0]

    DocumentConverter.convert = once
    text, tables = (worker.converter("docling", data) for data in (False, True))

    def read(path):
        made.clear()
        return text(path), None, tables(path)

    return read


def keep(folder, text):
    """Write a text under its hash; the hash."""
    raw = text.encode("utf-8", "replace")
    name = hashlib.sha256(raw).hexdigest()
    target = Path(folder) / name[:2] / f"{name}.gz"
    if not target.exists():
        target.parent.mkdir(parents=True, exist_ok=True)
        part = target.with_suffix(f".{os.getpid()}")
        part.write_bytes(gzip.compress(raw, 5))
        part.replace(target)
    return name


def child(engine, form, threads):
    out = os.fdopen(os.dup(1), "w", buffering=1)
    os.dup2(2, 1)  # what the libraries print goes to the log
    sys.path.insert(0, str(HERE.parent / "engines"))
    if engine == "docling":
        threads_of_docling(threads)
    if form == "passages":
        convert = passages()
    elif form == "both":
        convert = both()
    elif form == "xhtml":
        convert = xhtml(threads)
    elif form == "html":
        convert = html()
    else:
        import worker

        convert = worker.converter(engine, form == "structured")
    print(json.dumps({"ready": True}), file=out)
    for line in sys.stdin:
        job = json.loads(line)
        try:
            made = convert(Path(job["path"]))
            text, cut, data = (*made, None)[:3] if isinstance(made, tuple) else (made, None, None)
            row = {
                "status": "partial" if cut else "ok",
                "text_sha": keep(job["texts"], text),
                "chars": len(text),
            }
            row |= {"reason": cut} if cut else {}
            row |= {"tables_sha": keep(job["texts"], data)} if data is not None else {}
        except Exception as exc:  # noqa: BLE001 - a file that a reader does not read is a result
            row = {"status": "error", "reason": f"{type(exc).__name__}: {exc}"[:300]}
        print(json.dumps(row), file=out)


# ------------------------------------------------------------------------------------------------------------ the pool


class Reader:
    def __init__(self, options, folder, log):
        self.options, self.folder, self.log, self.proc = options, folder, log, None

    def start(self):
        o = self.options
        env = dict(os.environ) | {k: str(o.threads) for k in THREADS} | {"PYTHONDONTWRITEBYTECODE": "1"}
        env |= {"HF_HUB_OFFLINE": "1", "TRANSFORMERS_OFFLINE": "1", "CUDA_VISIBLE_DEVICES": ""}
        env |= {"OMP_WAIT_POLICY": "PASSIVE"}  # a thread that waits leaves its core to others
        command = [sys.executable, "-I", "-B", __file__, "--child", o.engine, o.form, str(o.threads)]
        pipe = subprocess.PIPE
        self.proc = subprocess.Popen(
            command, env=env, stdin=pipe, stdout=pipe, stderr=self.log, start_new_session=True
        )
        if self.reply(WALL) != {"ready": True}:
            raise RuntimeError(f"{o.engine} does not start")

    def spent(self):
        """(seconds of processor time, bytes of memory) of the process; zeros when it is gone."""
        try:
            fields = Path(f"/proc/{self.proc.pid}/stat").read_bytes().rsplit(b") ", 1)[1].split()
        except (OSError, IndexError):
            return 0.0, 0
        return (int(fields[11]) + int(fields[12])) / TICK, int(fields[21]) * PAGE

    def reply(self, budget):
        until = time.monotonic() + WALL
        while not select.select([self.proc.stdout], [], [], 0.1)[0]:
            cpu, memory = self.spent()
            if cpu > budget or time.monotonic() > until:
                return self.stop("timeout")
            if memory > MEMORY:
                return self.stop("memory")
        line = self.proc.stdout.readline()
        return json.loads(line) if line else self.stop("crash")

    def stop(self, status):
        if self.proc is not None:
            try:
                os.killpg(self.proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            self.proc.wait()
            self.proc = None
        return {"status": status}

    def read(self, path, fmt):
        if self.proc is None:
            self.start()
        link = self.folder / f"input.{fmt}"
        link.unlink(missing_ok=True)
        link.symlink_to(Path(path).resolve())
        job = {"path": str(link), "texts": str(Path(f"{self.options.out}.texts").resolve())}
        budget = self.spent()[0] + self.options.seconds
        try:
            self.proc.stdin.write(json.dumps(job).encode() + b"\n")
            self.proc.stdin.flush()
        except OSError:
            return self.stop("crash")
        return self.reply(budget)


def main():
    if sys.argv[1] == "--child":
        child(sys.argv[2], sys.argv[3], int(sys.argv[4]))
        return
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("engine")
    parser.add_argument("form", choices=("markdown", "structured", "both", "xhtml", "html", "passages"))
    parser.add_argument("list", type=Path)
    parser.add_argument("out")
    parser.add_argument("--shard", default="0/1")
    parser.add_argument("--threads", type=int, default=1)
    parser.add_argument("--seconds", type=int, default=300, help="processor time for one file")
    options = parser.parse_args()
    i, n = map(int, options.shard.split("/"))
    out = Path(f"{options.out}.jsonl.{i}-{n}")
    known = {json.loads(x)["sha256"] for x in out.read_text().splitlines()} if out.exists() else set()
    rows = [line.split("\t") for line in options.list.read_text(encoding="utf-8").splitlines()]
    with (
        tempfile.TemporaryDirectory(prefix="merged-read-") as folder,
        Path(f"{options.out}.log.{i}-{n}").open("ab") as log,
        out.open("a", encoding="utf-8") as f,
    ):
        reader = Reader(options, Path(folder), log)
        try:
            for sha, fmt, path in rows:
                if sha in known or int(sha[:8], 16) % n != i:
                    continue
                start = time.monotonic()
                row = {"sha256": sha, "format": fmt} | reader.read(path, fmt)
                row["seconds"] = round(time.monotonic() - start, 3)
                f.write(json.dumps(row) + "\n")
                f.flush()
        finally:
            reader.stop("end")


if __name__ == "__main__":
    main()
