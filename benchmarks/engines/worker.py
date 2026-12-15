"""Run exactly one installed engine. Results and diagnostics use different streams."""

import argparse
import asyncio
import hashlib
import importlib.metadata
import json
import os
import resource
import sys
import time
import zlib
from pathlib import Path


def grids(tables):
    # Preserve all tables, even when the source has a single grid. Never choose a best match.
    return json.dumps(list(tables), separators=(",", ":"), ensure_ascii=False)


def xberg_grids(nodes):
    for node in nodes:
        content = json.loads(str(node.content))
        if content["node_type"] == "table":
            grid = content["grid"]
            yield (
                grid["rows"],
                grid["cols"],
                [(c["row"], c["col"], c["row_span"], c["col_span"], c["content"]) for c in grid["cells"]],
            )


TIKA_VERSION = "3.3.1"


def tika_plain_text():
    """One persistent JVM per pass. Only local text, no rendered-page or embedded OCR."""
    import jdk4py
    import jpype

    jar = Path(sys.prefix) / f"tika-app-{TIKA_VERSION}.jar"
    if (
        hashlib.sha256(jar.read_bytes()).hexdigest()
        != "0e8ee9795ac4244feab466f4a5a9c3b94675af392848243842cb6e1e69d27103"
    ):
        raise ValueError("Unexpected Tika JAR")
    lib = next(p for p in jdk4py.JAVA_HOME.rglob("libjvm.*") if p.name in {"libjvm.dylib", "libjvm.so"})
    jpype.startJVM(str(lib), "-Xmx4g", "-XX:ActiveProcessorCount=4", classpath=[str(jar)])
    cls = jpype.JClass
    reader = cls("org.apache.tika.parser.AutoDetectParser")()
    pdf = cls("org.apache.tika.parser.pdf.PDFParserConfig")
    ocr = cls("org.apache.tika.parser.ocr.TesseractOCRConfig")
    ctx = cls("org.apache.tika.parser.ParseContext")
    handler = cls("org.apache.tika.sax.BodyContentHandler")
    metadata = cls("org.apache.tika.metadata.Metadata")
    stream = cls("java.io.FileInputStream")

    def convert(path):
        options = ctx()
        settings = pdf()
        settings.setOcrStrategy(pdf.OCR_STRATEGY.NO_OCR)
        options.set(pdf.class_, settings)
        images = ocr()
        images.setSkipOcr(True)
        options.set(ocr.class_, images)
        options.set(cls("org.apache.tika.parser.Parser").class_, reader)
        output = handler(32 << 20)
        data = stream(str(path))
        try:
            reader.parse(data, output, metadata(), options)
            return str(output.toString())
        finally:
            data.close()

    return convert


def converter(engine, tables=False):
    if engine == "tika":
        return tika_plain_text()
    if engine == "docling":
        from docling.datamodel.accelerator_options import AcceleratorDevice, AcceleratorOptions
        from docling.datamodel.base_models import ConversionStatus, InputFormat
        from docling.datamodel.pipeline_options import PdfPipelineOptions
        from docling.document_converter import DocumentConverter, ImageFormatOption, PdfFormatOption

        options = PdfPipelineOptions(
            do_ocr=False,
            do_table_structure=True,
            accelerator_options=AcceleratorOptions(device=AcceleratorDevice.CPU, num_threads=4),
            artifacts_path=Path(os.environ["DOCLING_ARTIFACTS_PATH"]),
        )
        loader = DocumentConverter(
            format_options={
                InputFormat.PDF: PdfFormatOption(pipeline_options=options),
                InputFormat.IMAGE: ImageFormatOption(pipeline_options=options),
            }
        )

        def convert(path):
            doc = loader.convert(path)
            if doc.status != ConversionStatus.SUCCESS:
                raise ValueError(f"Docling status {doc.status}")
            if tables:
                return grids(
                    (
                        t.data.num_rows,
                        t.data.num_cols,
                        [
                            (c.start_row_offset_idx, c.start_col_offset_idx, c.row_span, c.col_span, c.text)
                            for c in t.data.table_cells
                        ],
                    )
                    for t in doc.document.tables
                )
            return doc.document.export_to_markdown()

        return convert

    if engine in {"markitdown", "pymupdf4llm"} and (n := os.getenv("DOCTWILL_BENCH_ORT_THREADS")):
        # ONNX defaults to an entire host per session, even with OMP_NUM_THREADS set.
        # Only constrain the thread pool in multi-process sweeps.
        import onnxruntime as ort

        original = ort.InferenceSession.__init__

        def bounded(self, path_or_bytes, sess_options=None, *args, **kwargs):
            options = sess_options if sess_options is not None else ort.SessionOptions()
            options.intra_op_num_threads = int(n)
            options.inter_op_num_threads = 1
            return original(self, path_or_bytes, options, *args, **kwargs)

        ort.InferenceSession.__init__ = bounded

    if engine == "markitdown":
        from markitdown import MarkItDown

        loader = MarkItDown(enable_plugins=False)
        return lambda path: loader.convert_local(str(path)).markdown

    if engine == "pymupdf4llm":
        import pymupdf4llm

        return lambda path: pymupdf4llm.to_markdown(str(path), use_ocr=False, show_progress=False)

    if engine == "xberg":
        import xberg

        loop = asyncio.new_event_loop()
        config = xberg.ExtractionConfig(
            output_format="markdown",
            disable_ocr=True,
            use_cache=False,
            **({"include_document_structure": True} if tables else {}),
        )

        def extract(path):
            result = loop.run_until_complete(xberg.extract({"kind": "uri", "uri": str(path)}, config=config))
            if result.errors or len(result.results) != 1:
                raise ValueError("Incomplete Xberg result")
            if tables:
                doc = result.results[0].document
                return grids(xberg_grids(doc.nodes) if doc else [])
            return result.results[0].content

        return extract

    if engine == "doc2mark":
        from doc2mark import UnifiedDocumentLoader

        loader = UnifiedDocumentLoader(ocr_provider=None)
        return lambda path: loader.load(path).content
    if engine == "doctwill":
        from doctwill import Loader

        if tables:
            loader = Loader(include_table_cells=True)
            return lambda path: grids(
                (
                    t["rows"],
                    t["columns"],
                    [
                        (c["row"] - 1, c["column"] - 1, c["rowspan"], c["colspan"], c["text"])
                        for c in t["cells"]
                    ],
                )
                for t in loader.load(path).tables
            )
        loader = Loader()
        return lambda path: loader.load(path).content
    raise ValueError(f"Unknown engine {engine}")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("engine")
    p.add_argument("dest", type=Path)
    p.add_argument("--tables", action="store_true")
    args = p.parse_args()
    # Keep library stdout out of the machine-readable status channel.
    out = os.fdopen(os.dup(1), "w", buffering=1)
    os.dup2(2, 1)
    start = time.perf_counter_ns()
    fn = converter(args.engine, args.tables)

    def send(**values):
        rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        values["peak_mib"] = round(rss / (1048576 if sys.platform == "darwin" else 1024), 2)
        print(json.dumps(values), file=out, flush=True)

    send(
        setup_ms=(time.perf_counter_ns() - start) / 1e6,
        version=TIKA_VERSION if args.engine == "tika" else importlib.metadata.version(args.engine),
    )
    for line in sys.stdin:
        req = json.loads(line)
        path = Path(req["path"])
        before = time.perf_counter_ns()
        try:
            text = fn(path)
            elapsed = (time.perf_counter_ns() - before) / 1e6
            raw = text.encode()
            if len(raw) > 32 << 20:
                raise ValueError("Output exceeds 32 MiB")
            digest = hashlib.sha256(raw).hexdigest()
            if req["save"]:
                (args.dest / (path.name + ".z")).write_bytes(zlib.compress(raw, 1))
            send(ms=elapsed, sha=digest, chars=len(text), status="ok" if text.strip() else "empty")
            del raw, text
        except Exception as exc:  # noqa: BLE001 - failed conversions have to remain in the denominator
            send(ms=(time.perf_counter_ns() - before) / 1e6, status="error", error=type(exc).__name__)
            print(path.name, type(exc).__name__, str(exc)[:250], file=sys.stderr)


if __name__ == "__main__":
    main()
