"""ParseBench 2 (LlamaIndex, Apache-2.0) on the six readers without OCR, run and scored by its own package, unchanged.

  export PUBLIC_ENVS=... PUBLIC_HOME=... PUBLIC_LOGS=... PUBLIC_PROCESSES=8      only for reading
  python benchmarks/independent/parsebench2.py inference run doctwill_0_4_0 --input_dir DATA/text \
      --output_dir OUT/parsebench-2/text --max_concurrent 8                         one subset
  python benchmarks/independent/parsebench2.py run doctwill_0_4_0 --dataset parsebench-2 --input_dir DATA \
      --output_dir OUT --skip_inference --open_report False                          the score of all subsets

This file adds seven pipelines to ParseBench through `parse_bench.extensions`, the way that its makers describe in
docs/extending.md, and then calls its command line; every command and option is ParseBench's. Scoring runs in the
environment of ParseBench's lock file. Reading runs in a second one that differs by docling-core 2.110.0, which Docling
2.159.0 writes its documents with (setup_public.sh); each reader runs in processes of its own (public_readers.py).

What the adapter does with a reader's answer, and nothing more:

  text     The reader's text as it is. ParseBench finds a table only as an HTML `<table>`, so a Markdown table becomes
           one with the function that ParseBench has for MarkItDown, the same for every reader that writes Markdown
           tables. Docling's and PyMuPDF4LLM's answers go through ParseBench's own code for them.
  places   A box becomes a fraction of the page as a viewer shows it: cut to the visible part, turned as the page is.
           A piece of text for which the reader gives no box has no place. Tika and MarkItDown give none at all, so
           ParseBench counts their layout as 0.
  failure  A file that raises an error, ends the process or takes longer than 300 seconds has no result, which
           ParseBench scores as an empty page.
"""

from __future__ import annotations

import atexit
import json
import os
import re
import sys
import tempfile
import threading
from datetime import datetime
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

PIPELINES = {  # ParseBench's name for each reader -> the reader's environment
    "doctwill_0_4_0": "doctwill",
    "tika_4_3_0": "tika",
    "tika_text_4_3_0": "tika-text",
    "xberg_1_5_5": "xberg",
    "markitdown_0_1_10": "markitdown",
    "pymupdf4llm_2_2": "pymupdf4llm",
    "docling_2_159_0": "docling",
}
PDFIUM = (
    threading.Lock()
)  # PDFium must not be called from two threads at once, and ParseBench reads in threads
LIST_ITEM = re.compile(r"\s*(?:[-*+]|\d+[.)])\s")
DOCTWILL_LABELS = {  # DocTwill's kinds of blocks -> ParseBench's names
    "heading": "Section-header",
    "table": "Table",
    "code": "Code",
    "caption": "Caption",
    "image": "Picture",
    "ocr": "Picture",
}
XBERG_LABELS = {  # Xberg's kinds of elements -> ParseBench's names; a page break is no element of the page
    "title": "Title",
    "heading": "Section-header",
    "list_item": "List-item",
    "table": "Table",
    "code_block": "Code",
    "image": "Picture",
    "header": "Page-header",
    "footer": "Page-footer",
    "page_break": None,
}


def turned(box, width, height, rotation):
    """A box from the top left of the unturned visible page (`width` by `height`) as (x, y, w, h) in fractions of the
    page as shown, which is turned clockwise by `rotation` degrees."""
    x1, y1, x2, y2 = box
    if rotation == 90:
        x1, y1, x2, y2, width, height = height - y2, x1, height - y1, x2, height, width
    elif rotation == 180:
        x1, y1, x2, y2 = width - x2, height - y2, width - x1, height - y1
    elif rotation == 270:
        x1, y1, x2, y2, width, height = y1, width - x2, y2, width - x1, height, width
    return x1 / width, y1 / height, (x2 - x1) / width, (y2 - y1) / height


def page_frames(path):
    """For each page of a PDF its visible part in the file's own coordinates (left, bottom, right, top) and its turn."""
    import pypdfium2

    frames = []
    with PDFIUM:
        pdf = pypdfium2.PdfDocument(path)
        try:
            for number in range(len(pdf)):
                page = pdf[number]
                media, crop = page.get_mediabox(), page.get_cropbox()
                frames.append(
                    (
                        max(media[0], crop[0]),
                        max(media[1], crop[1]),
                        min(media[2], crop[2]),
                        min(media[3], crop[3]),
                        page.get_rotation(),
                    )
                )
                page.close()
        finally:
            pdf.close()
    return frames


def pieces(engine, answer, frames):
    """(page number, label, text, (x, y, w, h)) of every piece of text for which DocTwill or Xberg gives a box."""
    found = []
    for item in answer["blocks" if engine == "doctwill" else "elements"]:
        page = item.get("page") or 1
        if not item["box"] or page > len(frames):
            continue
        left, bottom, right, top, rotation = frames[page - 1]
        if engine == "doctwill":
            box = item["box"]  # from the top left of the visible page
            label = DOCTWILL_LABELS.get(
                item["kind"], "List-item" if LIST_ITEM.match(item["text"]) else "Text"
            )
        else:
            x0, y0, x1, y1 = item["box"]  # in the file's own coordinates, from its bottom left
            box = [x0 - left, top - y1, x1 - left, top - y0]
            label = XBERG_LABELS.get(item["kind"], "Text")
        if label is None:
            continue
        place = turned(box, right - left, top - bottom, rotation)
        if place[2] > 0 and place[3] > 0:
            found.append((page, label, item["text"], place))
    return found


def register(reading):
    """Add the seven pipelines, and for reading also the readers behind them. ParseBench is imported here, so that the
    functions above can be tested without it."""
    from parse_bench.evaluation.layout_adapters.adapters import (
        DoclingParseLayoutAdapter,
        LiteParseLayoutAdapter,
        PyMuPDF4LLMLayoutAdapter,
    )
    from parse_bench.evaluation.layout_label_mappers.mappers import (
        DoclingParseLabelMapper,
        LiteParseLabelMapper,
        PyMuPDF4LLMLabelMapper,
    )
    from parse_bench.extensions import (
        register_layout_adapter,
        register_layout_label_mapper,
        register_pipeline,
    )
    from parse_bench.schemas.pipeline import PipelineSpec

    for name, engine in PIPELINES.items():
        register_pipeline(PipelineSpec(pipeline_name=name, provider_name=name, product_type="parse"))
        adapter, mapper = {
            "doctwill": (LiteParseLayoutAdapter, LiteParseLabelMapper),
            "xberg": (LiteParseLayoutAdapter, LiteParseLabelMapper),
            "pymupdf4llm": (PyMuPDF4LLMLayoutAdapter, PyMuPDF4LLMLabelMapper),
            "docling": (DoclingParseLayoutAdapter, DoclingParseLabelMapper),
        }.get(engine, (None, None))
        if adapter:
            register_layout_adapter(name)(type(f"Adapter_{name}", (adapter,), {}))
            register_layout_label_mapper(name)(type(f"Mapper_{name}", (mapper,), {}))
    if reading:
        register_readers()


def register_readers():
    from parse_bench.extensions import register_provider
    from parse_bench.inference.providers.base import Provider, ProviderPermanentError
    from parse_bench.inference.providers.parse.docling_serve import DoclingServeProvider
    from parse_bench.inference.providers.parse.markitdown import MarkItDownProvider
    from parse_bench.inference.providers.parse.pymupdf4llm import PyMuPDF4LLMProvider
    from parse_bench.schemas.parse_output import (
        LayoutItemIR,
        LayoutSegmentIR,
        PageIR,
        ParseLayoutPageIR,
        ParseOutput,
    )
    from parse_bench.schemas.pipeline_io import InferenceResult, RawInferenceResult
    from public_readers import Readers

    html_tables = MarkItDownProvider._convert_md_tables_to_html
    pools = {}

    class Reader(Provider):
        engine = ""

        def __init__(self, provider_name, base_config=None):
            super().__init__(provider_name, base_config)

        def run_inference(self, pipeline, request):
            if self.engine not in pools:
                pools[self.engine] = Readers(
                    self.engine, "parsebench", os.environ["PUBLIC_ENVS"], os.environ["PUBLIC_HOME"],
                    os.environ["PUBLIC_LOGS"], int(os.environ.get("PUBLIC_PROCESSES", "8")),
                )  # fmt: skip
                atexit.register(pools[self.engine].stop)
            started = datetime.now()
            with tempfile.TemporaryDirectory(dir=os.environ["PUBLIC_LOGS"]) as folder:
                save = Path(folder) / "answer.json"
                answer = pools[self.engine].read(Path(request.source_file_path).resolve(), save)
                if answer["status"] not in ("ok", "empty"):
                    raise ProviderPermanentError(f"{answer['status']}: {answer.get('error', '')}")
                raw = json.loads(save.read_text(encoding="utf-8"))
            return RawInferenceResult(
                request=request,
                pipeline=pipeline,
                pipeline_name=pipeline.pipeline_name,
                product_type=request.product_type,
                raw_output=raw,
                started_at=started,
                completed_at=datetime.now(),
                latency_in_ms=int(answer["ms"]),
            )

        def normalize(self, raw_result):
            raw = raw_result.raw_output
            text = html_tables(raw["text"])
            output = ParseOutput(
                example_id=raw_result.request.example_id,
                pipeline_name=raw_result.pipeline_name,
                pages=[PageIR(page_index=0, markdown=text)],
                layout_pages=self.layout_pages(raw, raw_result.request.source_file_path),
                markdown=text,
            )
            fields = (
                "request",
                "pipeline_name",
                "product_type",
                "raw_output",
                "started_at",
                "completed_at",
                "latency_in_ms",
            )
            return InferenceResult(output=output, **{f: getattr(raw_result, f) for f in fields})

        def layout_pages(self, raw, path):
            if self.engine not in ("doctwill", "xberg") or not str(path).lower().endswith(".pdf"):
                return []
            try:
                frames = page_frames(path)
            except Exception:  # noqa: BLE001 - PDFium cannot open the file: no page to place anything on
                return []
            pages = {}
            for number, label, text, (x, y, w, h) in pieces(self.engine, raw, frames):
                place = LayoutSegmentIR(x=x, y=y, w=w, h=h, confidence=1.0, label=label)
                html = html_tables(text) if label == "Table" else ""
                pages.setdefault(number, []).append(
                    LayoutItemIR(
                        type=label, value=text, md=text, html=html, bbox=place, layout_segments=[place]
                    )
                )
            found = []
            for number, items in sorted(pages.items()):
                left, bottom, right, top, rotation = frames[number - 1]
                width, height = right - left, top - bottom
                if rotation in (90, 270):
                    width, height = height, width
                found.append(ParseLayoutPageIR(page_number=number, width=width, height=height, items=items))
            return found

    class ReaderPyMuPDF4LLM(Reader):
        def normalize(self, raw_result):
            return PyMuPDF4LLMProvider.normalize(PyMuPDF4LLMProvider(self.provider_name), raw_result)

    class ReaderDocling(Reader):
        def normalize(self, raw_result):
            return DoclingServeProvider.normalize(self, raw_result)

    for name, engine in PIPELINES.items():
        provider = {"pymupdf4llm": ReaderPyMuPDF4LLM, "docling": ReaderDocling}.get(engine, Reader)
        register_provider(name)(type(f"Provider_{name}", (provider,), {"engine": engine}))


def main():
    # The scorer's own environment lacks what the readers' classes import, so a command that only scores loads none of them.
    register(reading="PUBLIC_ENVS" in os.environ and "--skip_inference" not in sys.argv)
    from parse_bench.cli import main as parse_bench_main

    return parse_bench_main()


if __name__ == "__main__":
    sys.exit(main())
