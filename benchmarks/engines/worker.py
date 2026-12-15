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


def converter(engine):
    if engine == "docling":
        from docling.datamodel.accelerator_options import AcceleratorDevice, AcceleratorOptions
        from docling.datamodel.base_models import ConversionStatus, InputFormat
        from docling.datamodel.pipeline_options import PdfPipelineOptions
        from docling.document_converter import DocumentConverter, PdfFormatOption

        options = PdfPipelineOptions(
            do_ocr=False,
            do_table_structure=True,
            accelerator_options=AcceleratorOptions(device=AcceleratorDevice.CPU, num_threads=4),
            artifacts_path=Path(os.environ["DOCLING_ARTIFACTS_PATH"]),
        )
        loader = DocumentConverter(
            format_options={InputFormat.PDF: PdfFormatOption(pipeline_options=options)}
        )

        def convert(path):
            doc = loader.convert(path)
            if doc.status != ConversionStatus.SUCCESS:
                raise ValueError(f"Docling status {doc.status}")
            return doc.document.export_to_markdown()

        return convert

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
        config = xberg.ExtractionConfig(output_format="markdown", disable_ocr=True, use_cache=False)

        def extract(path):
            result = loop.run_until_complete(xberg.extract({"kind": "uri", "uri": str(path)}, config=config))
            if result.errors or len(result.results) != 1:
                raise ValueError("Incomplete Xberg result")
            return result.results[0].content

        return extract

    if engine == "doc2mark":
        from doc2mark import UnifiedDocumentLoader

        loader = UnifiedDocumentLoader(ocr_provider=None, judge="none")
        return lambda path: loader.load(path).content
    if engine == "doctwill":
        from doctwill import Loader

        loader = Loader()
        return lambda path: loader.load(path).content
    raise ValueError(f"Unknown engine {engine}")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("engine")
    p.add_argument("dest", type=Path)
    args = p.parse_args()
    # Keep library stdout out of the machine-readable status channel.
    out = os.fdopen(os.dup(1), "w", buffering=1)
    os.dup2(2, 1)
    start = time.perf_counter_ns()
    fn = converter(args.engine)

    def send(**values):
        rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        values["peak_mib"] = round(rss / (1048576 if sys.platform == "darwin" else 1024), 2)
        print(json.dumps(values), file=out, flush=True)

    send(setup_ms=(time.perf_counter_ns() - start) / 1e6, version=importlib.metadata.version(args.engine))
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
