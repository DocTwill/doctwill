"""One reader for the public benchmarks: a file per request, run with `python -I` in that reader's own environment.

  <env>/bin/python -I benchmarks/independent/public_worker.py ENGINE --form markdown|parsebench|office

Requests arrive on stdin as JSON lines, `{"path": ..., "save": ...}`. The worker makes one call to the reader, with the
settings of the timing run (benchmarks/speed/worker.py, whose code it uses), writes what the reader returned to `save`
as JSON and answers with one line: status, milliseconds, letters.

`markdown` saves the reader's Markdown (plain text for tika-text) and nothing else. `parsebench` saves, from one call as
well, what ParseBench 2 can score: the text, and the places on the page where the reader gives them:

  doctwill      `load(path)`: `content`, its `blocks` and `metadata["block_boxes"]`
  xberg         the same call with `result_format="element_based"`, which leaves `content` as it is and adds elements
  docling       the document object, which ParseBench's own code for Docling turns into text and boxes
  pymupdf4llm   `to_markdown(page_chunks=True, table_output="html")`, the call of ParseBench's own code, with OCR off
  tika, markitdown   the text only; they give no places

`office` is for Microsoft's Office Comprehension Benchmark (office_comprehension.py): the first million characters of the
text, its full length, and the facts about the file that the makers' program puts before Tika's text (title, author,
number of slides and so on), as far as the same call returns them. `doctwill-ingest` is `ingest()`: every passage in
order as `convert(path, to="chunks")` gives it, a line with its place in the file and then its text.

Docling runs on `--threads` threads (4, its own default), because several readers run side by side here.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
import re
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent


def timing_worker():
    spec = importlib.util.spec_from_file_location("speed_worker", HERE.parent / "speed/worker.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules["speed_worker"] = module
    spec.loader.exec_module(module)
    return module


def doctwill_blocks(content, blocks, boxes):
    """Each block of the text with its place. Offsets count UTF-8 bytes. The rows of one table are blocks of their own
    that all carry the box of the table; rows that follow each other without a blank line are one table again."""
    raw = content.encode()
    found = []
    for number, block in enumerate(blocks):
        table = block["kind"] in ("table", "table_header", "table_row")
        last = found[-1] if found else None
        if table and last and last["kind"] == "table" and raw[last["end"] : block["start"]] == b"\n":
            last["end"] = block["end"]
            last["boxes"].append(boxes.get(str(number)))
            continue
        found.append(
            {
                "kind": "table" if table else block["kind"],
                "start": block["start"],
                "end": block["end"],
                "page": (block.get("source") or {}).get("page", 1),
                "boxes": [boxes.get(str(number))],
            }
        )
    for item in found:
        item["text"] = raw[item.pop("start") : item.pop("end")].decode()
        places = [b for b in item.pop("boxes") if b]
        item["box"] = (
            [
                min(b[0] for b in places),
                min(b[1] for b in places),
                max(b[2] for b in places),
                max(b[3] for b in places),
            ]
            if places
            else None
        )
    return found


def places(engine, speed, device):
    """The reader's one call for ParseBench 2: a function from the path to what is saved."""
    if engine == "doctwill":
        from doctwill import Loader

        loader = Loader()

        def read(path):
            doc = loader.load(path)
            meta = doc.metadata
            return {
                "text": doc.content,
                "blocks": doctwill_blocks(doc.content, doc.blocks, meta.get("block_boxes", {})),
                "page_furniture": meta.get("page_furniture", []),
                "page_routes": meta.get("page_routes", []),
            }

        return read
    if engine == "docling":
        _, converter = speed.docling(device)

        def read(path):
            result = converter.convert(path, raises_on_error=False)
            if result.status.name not in ("SUCCESS", "PARTIAL_SUCCESS"):
                raise ValueError(f"Docling status {result.status}")
            return {
                "text": result.document.export_to_markdown(),
                "document": {"json_content": result.document.export_to_dict()},
            }

        return read
    if engine == "pymupdf4llm":
        import pymupdf
        import pymupdf4llm  # noqa: F401 - adds Document.to_markdown and turns on its layout model

        def read(path):
            document = pymupdf.open(str(path))
            sizes = [(float(page.rect.width), float(page.rect.height)) for page in document]
            chunks = document.to_markdown(
                page_chunks=True, show_progress=False, use_ocr=False, table_output="html"
            )
            if not document.is_closed:
                document.close()
            pages = [
                {
                    "page_index": i,
                    "page_number": i + 1,
                    "text": chunk.get("text", ""),
                    "width": sizes[i][0],
                    "height": sizes[i][1],
                    "page_boxes": [dict(box) for box in chunk.get("page_boxes") or []],
                }
                for i, chunk in enumerate(chunks)
            ]
            return {"text": "\n\n".join(p["text"] for p in pages), "pages": pages, "num_pages": len(pages)}

        return read
    if engine == "xberg":
        import asyncio

        import xberg

        loop = asyncio.new_event_loop()
        config = xberg.ExtractionConfig(
            output_format="markdown", disable_ocr=True, use_cache=False, result_format="element_based"
        )

        def corners(box):
            return None if box is None else [box.x0, box.y0, box.x1, box.y1]

        def read(path):
            result = loop.run_until_complete(xberg.extract({"kind": "uri", "uri": str(path)}, config=config))
            if result.errors or len(result.results) != 1:
                raise ValueError("Incomplete Xberg result")
            found = result.results[0]
            return {
                "text": found.content,
                "elements": [
                    {
                        "kind": str(e.element_type),
                        "text": e.text,
                        "page": e.metadata.page_number,
                        "box": corners(e.metadata.coordinates),
                    }
                    for e in found.elements or []
                ],
            }

        return read
    convert, _ = speed.converter(engine, device)
    return lambda path: {"text": plain(convert(path))}


FACTS = (  # the fields that the makers' program prints, by its own names (`_METADATA_KEYS_OF_INTEREST`)
    "dc:title",
    "dc:creator",
    "Content-Type",
    "csv:delimiter",
    "xmpTPg:NPages",
    "meta:page-count",
    "meta:slide-count",
    "meta:word-count",
    "Application-Name",
)
CHARACTERS = 1_000_000  # more than any text keeps after the cut at the same number of tokens


def named(**facts):
    """The facts that a reader gave, under the makers' names and in their order."""
    found = {key: facts.get(re.sub(r"\W", "_", key).lower()) for key in FACTS}
    return {
        k: ", ".join(map(str, v)) if isinstance(v, (list, tuple)) else str(v) for k, v in found.items() if v
    }


# What the makers' tika_parser.py (_METADATA_KEYS_OF_INTEREST) prints of Tika's metadata before a text.
MAKERS_FACTS = (
    "dc:title",
    "meta:author",
    "dc:creator",
    "Content-Type",
    "csv:delimiter",
    "xmpTPg:NPages",
    "meta:page-count",
    "meta:slide-count",
    "meta:word-count",
    "Application-Name",
)


def office(engine, speed, device):
    """The reader's one call for an Office file: a function from the path to its text and the facts beside it."""
    if engine == "doctwill":
        from doctwill import Loader

        loader = Loader()

        def read(path):
            doc = loader.load(path)
            meta, own = doc.metadata, doc.metadata.get("properties") or {}
            return doc.content, named(
                dc_title=own.get("title"),
                dc_creator=own.get("author"),
                content_type=meta.get("format"),
                csv_delimiter=meta.get("delimiter"),
                meta_slide_count=meta.get("slide_count"),
            )

        return read
    if engine == "doctwill-ingest":
        import doctwill

        def read(path):
            chunks = doctwill.convert(path, to="chunks")
            about = chunks[0]["packet"].get("document") or {} if chunks else {}
            return "\n\n".join(f"[{c['cite']}]\n{c['text']}" for c in chunks), named(
                dc_title=about.get("title")
            )

        return read
    if engine == "xberg":
        import asyncio

        import xberg

        loop = asyncio.new_event_loop()
        config = xberg.ExtractionConfig(output_format="markdown", disable_ocr=True, use_cache=False)

        def read(path):
            result = loop.run_until_complete(xberg.extract({"kind": "uri", "uri": str(path)}, config=config))
            if result.errors or len(result.results) != 1:
                raise ValueError("Incomplete Xberg result")
            found = result.results[0]
            meta = found.metadata
            kind = meta.format if isinstance(meta.format, dict) else {}
            more = meta.additional or {}
            return found.content, named(
                dc_title=meta.title,
                dc_creator=meta.authors or meta.created_by,
                content_type=getattr(found, "mime_type", None),
                csv_delimiter=kind.get("delimiter"),
                meta_page_count=more.get("page_count"),
                meta_slide_count=kind.get("slide_count") or more.get("slide_count"),
                meta_word_count=more.get("word_count"),
                application_name=more.get("application"),
            )

        return read
    if engine in ("tika", "tika-text"):
        spec = importlib.util.spec_from_file_location("tika4", HERE.parent / "engines/tika4.py")
        tika4 = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(tika4)
        tika, form = tika4.Tika(), "text" if engine == "tika-text" else "markdown"

        def read(path):
            text, meta, failure = tika.parse(path, form)
            if failure is not None:
                raise failure
            return text(), {key: str(meta.get(key)) for key in MAKERS_FACTS if meta.get(key) is not None}

        return read
    if engine == "markitdown":
        from markitdown import MarkItDown

        md = MarkItDown(enable_plugins=False)

        def read(path):
            found = md.convert_local(str(path))
            return found.markdown, named(dc_title=found.title)

        return read
    convert, _ = speed.converter(engine, device)
    return lambda path: (plain(convert(path)), {})


def plain(answer):
    return answer[0] if isinstance(answer, tuple) else answer  # Docling's converter also says what it lost


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument(
        "engine",
        choices=(
            "doctwill",
            "doctwill-ingest",
            "tika",
            "tika-text",
            "xberg",
            "markitdown",
            "pymupdf4llm",
            "docling",
        ),
    )
    p.add_argument("--form", choices=("markdown", "parsebench", "office"), required=True)
    p.add_argument("--device", default="cpu")
    p.add_argument("--threads", type=int, default=4)
    a = p.parse_args()
    out = os.fdopen(os.dup(1), "w", buffering=1)
    os.dup2(2, 1)  # library prints must not reach the answer channel
    speed = timing_worker()
    speed.SETTINGS["docling"]["threads"] = a.threads
    if a.form == "parsebench":
        read = places(a.engine, speed, a.device)
    elif a.form == "office":
        answer_of = office(a.engine, speed, a.device)

        def read(path):
            text, facts = answer_of(path)
            return {"text": text[:CHARACTERS], "facts": facts, "chars": len(text)}
    else:
        convert, _ = speed.converter(a.engine, a.device)

        def read(path):
            return {"text": plain(convert(path))}

    print(
        json.dumps({"event": "ready", "version": speed.version(a.engine), "pid": os.getpid()}),
        file=out,
        flush=True,
    )
    for line in sys.stdin:
        request = json.loads(line)
        began = time.perf_counter()
        try:
            found = read(Path(request["path"]))
            answer = {
                "status": "ok" if speed.has_text(found["text"]) else "empty",
                "chars": found.get("chars", len(found["text"])),
            }
            target = Path(request["save"])
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(json.dumps(found, ensure_ascii=False, default=str), encoding="utf-8")
        except (KeyboardInterrupt, SystemExit):
            raise
        except BaseException as exc:  # noqa: BLE001 - a Rust panic is a BaseException; every failure is counted
            answer = {"status": "error", "error": f"{type(exc).__name__}: {exc}"[:240], "chars": 0}
        answer["ms"] = round((time.perf_counter() - began) * 1000, 1)
        print(json.dumps(answer), file=out, flush=True)


if __name__ == "__main__":
    main()
