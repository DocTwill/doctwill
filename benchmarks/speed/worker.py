"""Convert files with one installed engine, one request at a time. Run with `python -I` in that engine's environment.

Requests arrive on stdin as JSON lines, `{"path": ...}`. Each answer is one JSON line on the original stdout. The engine's
own prints go to stderr. The timer covers the call from the path to the finished Markdown (or text, for Tika) and
nothing else: hashing and the answer come after it.

Memory: each answer carries the peak of this process during that call (`own_peak_mib`), from a counter that the
kernel keeps and that is reset before each call, so that nothing samples inside the timed call: on macOS the physical
footprint (what Activity Monitor shows, with the Java heap of Tika, which runs inside this process, and Metal buffers),
reset through `proc_rlimit_control`; on Linux the resident set's high-water mark. The memory of the processes that a
call starts (Docling starts LibreOffice) is sampled from outside, by run.py, which starts the workers.
"""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import importlib.metadata
import json
import os
import re
import resource
import sys
import time
from pathlib import Path

TIKA_VERSION = "3.3.1"
TIKA_JAR_SHA256 = "0e8ee9795ac4244feab466f4a5a9c3b94675af392848243842cb6e1e69d27103"

# The settings each engine runs with. They are recorded in every run, and README.md gives the reason for each.
SETTINGS = {
    "doctwill": {
        "call": "doctwill.Loader().load(path).content",
        "threads": "PDFs of 2 or more pages and larger Office files on up to 4 threads, the caller's among them and never more than the cores (crates/parsers/src/pdf_ahead.rs, threads.rs, digest.rs); every other file on one thread",
    },
    "doctwill-ingest": {
        "call": "doctwill.ingest(path), every passage",
        "threads": "PDFs of 2 or more pages and larger Office files on up to 4 threads, the caller's among them and never more than the cores (crates/parsers/src/pdf_ahead.rs, threads.rs, digest.rs); every other file on one thread",
    },
    # The release before, for the changelog: the same calls, in an environment of its own that holds its published wheel.
    "doctwill-before": {
        "call": "doctwill.Loader().load(path).content",
        "threads": "as that release sets them (0.3.2: PDFs of 4 or more pages on up to 4 threads, every other file on one)",
    },
    "doctwill-ingest-before": {
        "call": "doctwill.ingest(path), every passage",
        "threads": "as that release sets them (0.3.2: PDFs of 4 or more pages on up to 4 threads, every other file on one)",
    },
    "tika": {
        "call": "AutoDetectParser.parse, BodyContentHandler(-1)",
        "ocr": "PDFParserConfig NO_OCR, TesseractOCRConfig skipOcr",
        "jvm": "defaults (no -Xmx, no processor cap)",
        "threads": "parses on the calling thread; the JVM adds its own (garbage collector, compiler), as by default",
    },
    "tika-macros": {
        "call": "AutoDetectParser.parse, BodyContentHandler(-1)",
        "ocr": "PDFParserConfig NO_OCR, TesseractOCRConfig skipOcr",
        "macros": "OfficeParserConfig.setExtractMacros(true), off by default since Tika 1.15",
        "jvm": "defaults (no -Xmx, no processor cap)",
        "threads": "parses on the calling thread; the JVM adds its own (garbage collector, compiler), as by default",
    },
    "xberg": {
        "call": "xberg.extract(uri), output_format=markdown",
        "ocr": "disable_ocr=True",
        "cache": "use_cache=False",
        "threads": "library default, min(cores, 8)",
    },
    "docling": {
        "call": "DocumentConverter.convert(path).document.export_to_markdown()",
        "ocr": "do_ocr=False",
        "tables": "do_table_structure=True, default TableFormer mode",
        # Docling's AcceleratorOptions default to 4 threads and recommend the number of physical cores; the Macs and
        # the Grace machine used here have no simultaneous multithreading, so that is os.cpu_count() there. A machine
        # with two hardware threads per core (an AWS m7i.2xlarge: 8 vCPU on 4 cores) gets its cores.
        "threads": None,  # physical_cores(), set below
    },
    "markitdown": {
        "call": "MarkItDown(enable_plugins=False).convert_local(path).markdown",
        # MarkItDown starts a pool of threads that sets its own affinity to all cores: its threads and processor time
        # are as installed, like its wall time.
        "threads": "as installed: its own pool of threads sets its affinity to all cores, and its processor time is "
        "as installed too",
    },
    "pymupdf4llm": {
        "call": "pymupdf4llm.to_markdown(path, use_ocr=False, show_progress=False)",
        "threads": "library default, no setting",
    },
}
PDF_ONLY = {"pymupdf4llm"}
# Output counts as text when a letter or digit is left once every reader's placeholders for a picture are removed:
# comments (Docling's `<!-- image -->`, PyMuPDF4LLM's `<!-- Start of picture text -->`), image links and DocTwill's
# `[Image W × H]`. A text that is only a picture's metadata, the fields that MarkItDown writes with exiftool, is no
# text either. The page of claims counts the files that give text with this same function.
PLACEHOLDER = re.compile(r"<!--.*?-->|!\[[^\]]*\]\([^)]*\)|\[Image \d+ × \d+\]", re.DOTALL)
PICTURE_METADATA = re.compile(
    r"^(?:ImageSize|Title|Caption|Description|Keywords|Artist|Author|DateTimeOriginal|CreateDate|GPSPosition): .*$",
    re.MULTILINE,
)


def has_text(text):
    return any(ch.isalnum() for ch in PICTURE_METADATA.sub("", PLACEHOLDER.sub("", text)))


def physical_cores():
    """Cores, each counted once however many hardware threads it runs (SMT): on Linux the distinct sets of
    /sys/devices/system/cpu/cpu*/topology/core_cpus_list, on macOS hw.physicalcpu, else os.cpu_count()."""
    found = set()
    for name in ("core_cpus_list", "thread_siblings_list"):
        found = {p.read_text().strip() for p in Path("/sys/devices/system/cpu").glob(f"cpu[0-9]*/topology/{name}")}
        if found:
            return len(found)
    if sys.platform == "darwin":
        import subprocess

        done = subprocess.run(["/usr/sbin/sysctl", "-n", "hw.physicalcpu"], capture_output=True, text=True, check=False)
        if done.stdout.strip().isdigit():
            return int(done.stdout.strip())
    return os.cpu_count()


SETTINGS["docling"]["threads"] = physical_cores()


class _Usage(ctypes.Structure):
    """struct rusage_info_v4 from <sys/resource.h>."""

    _fields_ = [("uuid", ctypes.c_uint8 * 16)] + [
        (name, ctypes.c_uint64)
        for name in [
            "user_time",
            "system_time",
            "pkg_idle_wkups",
            "interrupt_wkups",
            "pageins",
            "wired_size",
            "resident_size",
            "phys_footprint",
            "proc_start_abstime",
            "proc_exit_abstime",
            "child_user_time",
            "child_system_time",
            "child_pkg_idle_wkups",
            "child_interrupt_wkups",
            "child_pageins",
            "child_elapsed_abstime",
            "diskio_bytesread",
            "diskio_byteswritten",
            "qos_default",
            "qos_maintenance",
            "qos_background",
            "qos_utility",
            "qos_legacy",
            "qos_user_initiated",
            "qos_user_interactive",
            "billed_system_time",
            "serviced_system_time",
            "logical_writes",
            "lifetime_max_phys_footprint",
            "instructions",
            "cycles",
            "billed_energy",
            "serviced_energy",
            "interval_max_phys_footprint",
            "runnable_time",
        ]
    ]


class Footprint:
    """Peak memory of each call, and the counters that hardly change with the machine's load.

    macOS: the physical footprint (what Activity Monitor shows), with a peak that the kernel resets on request, and the
    retired instructions and cycles of every thread. Linux: the resident set, whose high-water mark `VmHWM` is reset by
    writing 5 to /proc/self/clear_refs; instructions only when perf events are open to users, which they are not on
    most machines, so None.
    """

    def __init__(self):
        self.lib = None
        self.linux = sys.platform.startswith("linux") and Path("/proc/self/clear_refs").exists()
        self.metric = "phys_footprint" if sys.platform == "darwin" else "rss" if self.linux else "maxrss"
        self.peak_seen = 0.0  # Linux: the largest high-water mark before any reset
        if sys.platform == "darwin":
            try:
                self.lib = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)
            except OSError:
                self.lib = None
                self.metric = "maxrss"

    def _read(self):
        usage = _Usage()
        if self.lib is None or self.lib.proc_pid_rusage(os.getpid(), 4, ctypes.byref(usage)) != 0:
            return None
        return usage

    @staticmethod
    def _status(field):
        for line in Path("/proc/self/status").read_text().splitlines():
            if line.startswith(field + ":"):
                return round(int(line.split()[1]) / 1024, 1)
        return None

    def reset(self):
        if self.lib is not None:
            # RLIMIT_FOOTPRINT_INTERVAL = 4, FOOTPRINT_INTERVAL_RESET = 1
            self.lib.proc_rlimit_control(os.getpid(), 4, ctypes.c_void_p(1))
        elif self.linux:
            self.peak_seen = max(self.peak_seen, self._status("VmHWM") or 0.0)
            Path("/proc/self/clear_refs").write_text("5")

    def now(self):
        if self.linux:
            return self._status("VmRSS")
        usage = self._read()
        return None if usage is None else round(usage.phys_footprint / 1048576, 1)

    def interval_peak(self):
        if self.linux:
            return self._status("VmHWM")
        usage = self._read()
        return None if usage is None else round(usage.interval_max_phys_footprint / 1048576, 1)

    def counters(self):
        """CPU seconds of every thread and of every child process that has ended (Docling's LibreOffice), and retired
        instructions and cycles of this process where the system gives them."""
        own = resource.getrusage(resource.RUSAGE_SELF)
        kids = resource.getrusage(resource.RUSAGE_CHILDREN)
        usage = self._read()
        return (
            own.ru_utime + own.ru_stime + kids.ru_utime + kids.ru_stime,
            None if usage is None else usage.instructions,
            None if usage is None else usage.cycles,
        )

    def lifetime_peak(self):
        usage = self._read()
        if usage is not None:
            return round(usage.lifetime_max_phys_footprint / 1048576, 1)
        if self.linux:
            return round(max(self.peak_seen, self._status("VmHWM") or 0.0), 1)
        return round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024, 1)


def gpu_meter(engine):
    """Docling's memory on the graphics card, which the resident size does not hold: (reset, peak in MiB) once CUDA
    is in use, else None; it never starts CUDA by itself."""
    if engine != "docling" or "torch" not in sys.modules:
        return None
    import torch

    if not torch.cuda.is_available() or not torch.cuda.is_initialized():
        return None
    return torch.cuda.reset_peak_memory_stats, lambda: round(torch.cuda.max_memory_allocated() / 1048576, 1)


def java_runtime():
    """A complete Java runtime in `<env>/jre`, else jdk4py's.

    jdk4py's runtime has no `jdk.charsets` module, so POI cannot open Word files that use Big5 or other extended
    character sets. Tika's users run it on a complete JDK or JRE.
    """
    for lib in sorted((Path(sys.prefix) / "jre").rglob("libjvm.*")):
        if lib.name in {"libjvm.dylib", "libjvm.so"} and lib.parent.name == "server":
            return lib
    import jdk4py

    return next(p for p in jdk4py.JAVA_HOME.rglob("libjvm.*") if p.name in {"libjvm.dylib", "libjvm.so"})


def tika(macros=False):
    """Tika's AutoDetectParser as tika-app runs it. With `macros`, Office macros are extracted too, an option that
    Tika has turned off by default since 1.15; the macro text is never run."""
    import jpype

    jar = Path(sys.prefix) / f"tika-app-{TIKA_VERSION}.jar"
    if hashlib.sha256(jar.read_bytes()).hexdigest() != TIKA_JAR_SHA256:
        raise ValueError("Unexpected Tika JAR")
    lib = java_runtime()
    jpype.startJVM(str(lib), classpath=[str(jar)])
    runtime = jpype.JClass("java.lang.System")
    SETTINGS["tika-macros" if macros else "tika"]["java"] = (
        f"{runtime.getProperty('java.vendor')} {runtime.getProperty('java.runtime.version')}"
    )
    cls = jpype.JClass
    parser = cls("org.apache.tika.parser.AutoDetectParser")()
    pdf = cls("org.apache.tika.parser.pdf.PDFParserConfig")
    ocr = cls("org.apache.tika.parser.ocr.TesseractOCRConfig")
    context = cls("org.apache.tika.parser.ParseContext")
    handler = cls("org.apache.tika.sax.BodyContentHandler")
    metadata = cls("org.apache.tika.metadata.Metadata")
    stream = cls("java.io.FileInputStream")
    parser_class = cls("org.apache.tika.parser.Parser").class_
    office = cls("org.apache.tika.parser.microsoft.OfficeParserConfig")

    def convert(path):
        options = context()
        pdf_settings = pdf()
        pdf_settings.setOcrStrategy(pdf.OCR_STRATEGY.NO_OCR)
        options.set(pdf.class_, pdf_settings)
        images = ocr()
        images.setSkipOcr(True)
        options.set(ocr.class_, images)
        options.set(parser_class, parser)  # read embedded files as tika-app does
        if macros:
            office_settings = office()
            office_settings.setExtractMacros(True)
            options.set(office.class_, office_settings)
        out = handler(-1)
        data = stream(str(path))
        try:
            parser.parse(data, out, metadata(), options)
            return str(out.toString())
        finally:
            data.close()

    return convert


def docling_lost(result):
    """What Docling lost of a file that it calls a partial success: that status and the pages that failed or stayed
    incomplete, each error naming its page (a stage that ran out of memory on a shared card, for example). {} for a
    whole conversion. The text that it returns is kept, and a text run reads such a file again alone (run.py
    --again)."""
    if getattr(result.status, "name", str(result.status)) != "PARTIAL_SUCCESS":
        return {}
    pages = {e.page_no for e in result.errors if getattr(e, "page_no", None)}
    return {"engine_status": "partial_success", "lost_pages": len(pages)}


def docling(device):
    from docling.datamodel.accelerator_options import AcceleratorOptions
    from docling.datamodel.base_models import ConversionStatus, InputFormat
    from docling.datamodel.pipeline_options import PdfPipelineOptions
    from docling.document_converter import DocumentConverter, ImageFormatOption, PdfFormatOption

    options = PdfPipelineOptions(
        do_ocr=False,
        do_table_structure=True,
        accelerator_options=AcceleratorOptions(device=device, num_threads=SETTINGS["docling"]["threads"]),
        artifacts_path=Path(os.environ["DOCLING_ARTIFACTS_PATH"]),
    )
    converter = DocumentConverter(
        format_options={
            InputFormat.PDF: PdfFormatOption(pipeline_options=options),
            InputFormat.IMAGE: ImageFormatOption(pipeline_options=options),
        }
    )

    def convert(path):
        result = converter.convert(path, raises_on_error=False)
        if result.status not in (ConversionStatus.SUCCESS, ConversionStatus.PARTIAL_SUCCESS):
            raise ValueError(f"Docling status {result.status}")
        return result.document.export_to_markdown(), docling_lost(result)

    return convert, converter


def doctwill_ingest():
    import doctwill
    from doctwill._index import passage

    def convert(path):
        found = list(doctwill.ingest(path))
        if len(found) != 1:
            raise ValueError(f"{len(found)} outcomes for one file")
        item = found[0]
        if item.status in ("unsupported", "failed", "limit"):
            raise ValueError(f"ingest {item.status}")
        # The index passage and its evidence packet, as a retriever stores them.
        return "\n\n".join(passage(p) + "\n" + p["text"] for p in item.chunks)

    return convert


def converter(engine, device):
    """Return (convert, batch) for one engine. batch is the engine's own interface for a folder, or None."""
    if engine in ("doctwill", "doctwill-before"):
        from doctwill import Loader

        loader = Loader()
        return (lambda path: loader.load(path).content), "doctwill"
    if engine in ("doctwill-ingest", "doctwill-ingest-before"):
        return doctwill_ingest(), None
    if engine == "tika":
        return tika(), None
    if engine == "tika-macros":
        return tika(macros=True), None
    if engine == "docling":
        convert, _ = docling(device)
        return convert, "docling"
    if engine == "markitdown":
        from markitdown import MarkItDown

        md = MarkItDown(enable_plugins=False)
        return (lambda path: md.convert_local(str(path)).markdown), None
    if engine == "pymupdf4llm":
        import pymupdf4llm

        return (lambda path: pymupdf4llm.to_markdown(str(path), use_ocr=False, show_progress=False)), None
    if engine == "xberg":
        import asyncio

        import xberg

        loop = asyncio.new_event_loop()
        config = xberg.ExtractionConfig(output_format="markdown", disable_ocr=True, use_cache=False)

        def extract(path):
            result = loop.run_until_complete(xberg.extract({"kind": "uri", "uri": str(path)}, config=config))
            if result.errors or len(result.results) != 1:
                raise ValueError("Incomplete Xberg result")
            return result.results[0].content

        return extract, "xberg"
    raise ValueError(f"Unknown engine {engine}")


def version(engine):
    if engine in ("tika", "tika-macros"):
        return TIKA_VERSION
    return importlib.metadata.version(engine.split("-")[0])


def batch(engine, device, folder, workers, answer, concurrency=None):
    """Run the engine's own interface for many files over a folder and report each document as it finishes.
    `workers` is DocTwill's; `concurrency`, when given, is Xberg's documents at once (max_concurrent_extractions),
    else its default."""
    paths = sorted(p for p in Path(folder).iterdir() if p.is_file() and not p.name.startswith("."))
    if engine in PDF_ONLY:
        paths = [p for p in paths if p.suffix.lower() == ".pdf"]

    def report(name, text=None, error=None, lost=None):
        if error is not None:
            answer(file=name, status="error", error=str(error)[:200])
        else:
            raw = text.encode()
            answer(
                file=name,
                status="ok" if has_text(text) else "empty",
                sha=hashlib.sha256(raw).hexdigest(),
                chars=len(text),
                **(lost or {}),
            )

    if engine == "doctwill":
        from doctwill import Loader

        for item in Loader().batch(folder, workers=workers):
            name = Path(item.path).name
            report(name, None if item.error else item.document.content, item.error)
    elif engine == "docling":
        from docling.datamodel.base_models import ConversionStatus

        _, converter_ = docling(device)
        # convert_all stops the whole folder at the first file whose optional backend is missing (OpenDocument needs
        # odfdo, which the pinned set does not install). One converter is called once per file type, so a missing
        # backend fails only the files of its own type, as it does when files are read one by one.
        kinds = {}
        for path in paths:
            kinds.setdefault(path.suffix.lower(), []).append(path)
        for group in kinds.values():
            done = set()
            try:
                for result in converter_.convert_all(group, raises_on_error=False):
                    name = Path(result.input.file).name
                    done.add(name)
                    if result.status in (ConversionStatus.SUCCESS, ConversionStatus.PARTIAL_SUCCESS):
                        report(name, result.document.export_to_markdown(), lost=docling_lost(result))
                    else:
                        report(name, error=f"Docling status {result.status}")
            except Exception as exc:  # noqa: BLE001  the engine's own failure, recorded per file
                for path in group:
                    if path.name not in done:
                        report(path.name, error=f"{type(exc).__name__}: {exc}")
    elif engine == "xberg":
        import asyncio

        import xberg

        config = xberg.ExtractionConfig(
            output_format="markdown",
            disable_ocr=True,
            use_cache=False,
            **({} if concurrency is None else {"max_concurrent_extractions": concurrency}),
        )
        inputs = [{"kind": "uri", "uri": str(p)} for p in paths]
        result = asyncio.new_event_loop().run_until_complete(xberg.extract_batch(inputs, config=config))
        failed = {e.index: e for e in result.errors}
        if len(result.results) + len(failed) != len(paths):
            raise ValueError(
                f"{len(result.results)} results and {len(failed)} errors for {len(paths)} inputs"
            )
        # An error names the index of its input. The results keep the order of the other inputs.
        results = iter(result.results)
        for i, p in enumerate(paths):
            if i in failed:
                report(p.name, error=f"{failed[i].error_type}: {failed[i].message}")
            else:
                report(p.name, next(results).content)
    else:
        raise ValueError(f"{engine} has no interface for a folder")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("engine", choices=sorted(SETTINGS))
    p.add_argument("--device", default="auto", help="Docling accelerator: auto, cpu or mps")
    p.add_argument("--folder", help="Run the engine's own batch interface over this folder")
    p.add_argument("--workers", type=int, default=4, help="Workers for DocTwill's batch interface")
    p.add_argument(
        "--concurrency", type=int, help="Documents at once for Xberg's batch interface (default: Xberg's own)"
    )
    args = p.parse_args()
    out = os.fdopen(os.dup(1), "w", buffering=1)
    os.dup2(2, 1)  # library prints must not reach the answer channel
    meter = Footprint()

    def answer(**values):
        print(json.dumps(values), file=out, flush=True)

    start = time.perf_counter_ns()
    if args.folder:
        answer(event="ready", version=version(args.engine), pid=os.getpid())
        began = time.perf_counter_ns()
        batch(args.engine, args.device, args.folder, args.workers, answer, args.concurrency)
        answer(
            event="done",
            ms=(time.perf_counter_ns() - began) / 1e6,
            setup_ms=(began - start) / 1e6,
            lifetime_peak_mib=meter.lifetime_peak(),
        )
        return
    convert, _ = converter(args.engine, args.device)
    settings = dict(SETTINGS[args.engine])
    if args.engine == "docling":
        settings["device"] = args.device
    answer(
        event="ready",
        setup_ms=(time.perf_counter_ns() - start) / 1e6,
        version=version(args.engine),
        settings=settings,
        pid=os.getpid(),
        footprint_mib=meter.now(),
        memory_metric=meter.metric,
    )
    for line in sys.stdin:
        request = json.loads(line)
        path = Path(request["path"])
        before_mib = meter.now()
        meter.reset()
        gpu = gpu_meter(args.engine)
        if gpu:
            gpu[0]()
        cpu0, ins0, cyc0 = meter.counters()
        began = time.perf_counter_ns()

        def memory(gpu=gpu):
            """The peak of this process during the call, and the card's peak."""
            found = {"own_peak_mib": meter.interval_peak()}
            if gpu:
                found["gpu_peak_mib"] = gpu[1]()
            return found

        def spent(cpu0=cpu0, ins0=ins0, cyc0=cyc0):
            cpu1, ins1, cyc1 = meter.counters()
            return {
                "cpu_ms": round((cpu1 - cpu0) * 1000, 3),
                "instructions": None if ins0 is None else ins1 - ins0,
                "cycles": None if cyc0 is None else cyc1 - cyc0,
            }

        try:
            text = convert(path)
            ms = (time.perf_counter_ns() - began) / 1e6
            text, lost = text if isinstance(text, tuple) else (text, {})  # Docling: what it lost of the file
            cost = spent()
            peak = memory()
            raw = text.encode()
            if request.get("save"):  # outside the timed part: the independent benchmark keeps the text
                Path(request["save"]).parent.mkdir(parents=True, exist_ok=True)
                Path(request["save"]).write_bytes(raw)
            answer(
                ms=ms,
                status="ok" if has_text(text) else "empty",
                sha=hashlib.sha256(raw).hexdigest(),
                chars=len(text),
                **lost,
                **peak,
                before_mib=before_mib,
                **cost,
            )
            del raw, text
        except (KeyboardInterrupt, SystemExit):
            raise
        except BaseException as exc:  # noqa: BLE001 - a Rust panic is a BaseException; every failure is counted
            ms = (time.perf_counter_ns() - began) / 1e6
            answer(
                ms=ms,
                status="error",
                error=f"{type(exc).__name__}: {exc}"[:240],
                **memory(),
                before_mib=before_mib,
                **spent(),
            )
            print(path.name, type(exc).__name__, str(exc)[:240], file=sys.stderr, flush=True)


if __name__ == "__main__":
    main()
