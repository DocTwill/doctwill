"""The only process to import a reader. One engine per sandbox, no file paths from the document.

Each engine gives its text and the notices that its API returns with the text: what a caller can act on.
What an engine only writes to its log is not a notice here, for no engine. The runner counts it apart.
A result that counts what it left out on purpose, such as hidden rows, gives these counts as "left_out".
"""

import hashlib
import importlib.metadata
import json
import os
import re
import sys
import warnings
from pathlib import Path


class Partial(Exception):
    """The reader raised after it had given text to its caller, who then has both."""

    def __init__(self, cause, text):
        super().__init__(str(cause))
        self.reason, self.text = type(cause).__name__, text


def configure(engine):
    """One function per engine: path -> (text, notices of the API[, counts of what was left out on purpose])."""
    if engine in ("doctwill", "0.1.1"):
        import doctwill

        loader = doctwill.Loader()

        def extract(path):
            doc = loader.load_bytes(path.name, path.read_bytes())
            return doc.content, doc.warnings, doc.metadata.get("hidden_content")

        return extract
    if engine == "markitdown":
        from markitdown import MarkItDown

        # The result has a title and the text. There is no field for what was left out.
        reader = MarkItDown(enable_plugins=False)
        return lambda path: (reader.convert_local(str(path)).markdown, [])
    if engine == "pymupdf4llm":
        import pymupdf4llm

        # The result is the text alone. Messages of the library go to its log.
        return lambda path: (pymupdf4llm.to_markdown(str(path), use_ocr=False, show_progress=False), [])
    if engine == "xberg":
        import asyncio

        import xberg

        loop = asyncio.new_event_loop()
        options = xberg.ExtractionConfig(output_format="markdown", disable_ocr=True, use_cache=False)

        def extract(path):
            result = loop.run_until_complete(xberg.extract({"kind": "uri", "uri": str(path)}, config=options))
            if not result.results:
                raise ValueError(" ".join(str(e.message) for e in result.errors))
            if len(result.results) != 1:
                raise ValueError("Unexpected number of outputs")
            doc = result.results[0]
            # These two fields must exist: a wrong name would hide every warning of this reader.
            notices = [f"{w.source}: {w.message}" for w in doc.processing_warnings]
            return doc.content, notices + [f"{e.error_type}: {e.message}" for e in result.errors]

        return extract
    if engine == "docling":
        from docling.datamodel.accelerator_options import AcceleratorOptions
        from docling.datamodel.base_models import ConversionStatus, InputFormat
        from docling.datamodel.pipeline_options import PdfPipelineOptions
        from docling.document_converter import DocumentConverter, ImageFormatOption, PdfFormatOption

        options = PdfPipelineOptions(
            do_ocr=False,
            do_table_structure=True,
            artifacts_path=Path(os.environ["DOCLING_ARTIFACTS_PATH"]),
            accelerator_options=AcceleratorOptions(device="cpu", num_threads=len(os.sched_getaffinity(0))),
        )
        reader = DocumentConverter(
            format_options={
                InputFormat.PDF: PdfFormatOption(pipeline_options=options),
                InputFormat.IMAGE: ImageFormatOption(pipeline_options=options),
            }
        )

        def extract(path):
            result = reader.convert(path, raises_on_error=False)
            if result.status not in (ConversionStatus.SUCCESS, ConversionStatus.PARTIAL_SUCCESS):
                raise ValueError(f"{result.status} {result.errors}")
            flags = ["partial success"] if result.status == ConversionStatus.PARTIAL_SUCCESS else []
            errors = [f"{e.module_name}: {e.error_message}" for e in result.errors]
            return result.document.export_to_markdown(), flags + errors

        return extract
    if engine == "tika":
        import jpype

        jar = Path("/venv/tika-app-3.3.1.jar")
        if (
            hashlib.sha256(jar.read_bytes()).hexdigest()
            != "0e8ee9795ac4244feab466f4a5a9c3b94675af392848243842cb6e1e69d27103"
        ):
            raise ValueError("unexpected Tika JAR")
        lib = next(Path("/venv").rglob("server/libjvm.so"))
        jpype.startJVM(
            str(lib),
            "-Xmx1280m",
            "-XX:ActiveProcessorCount=" + str(len(os.sched_getaffinity(0))),
            "-Djava.awt.headless=true",
            classpath=[str(jar)],
        )
        cls = jpype.JClass
        reader = cls("org.apache.tika.parser.AutoDetectParser")()
        pdf = cls("org.apache.tika.parser.pdf.PDFParserConfig")
        ocr = cls("org.apache.tika.parser.ocr.TesseractOCRConfig")

        def context():
            # One for each file: Tika keeps a record in it, and would report the failures of earlier files again.
            made = cls("org.apache.tika.parser.ParseContext")()
            settings = pdf()
            settings.setOcrStrategy(pdf.OCR_STRATEGY.NO_OCR)
            made.set(pdf.class_, settings)
            images = ocr()
            images.setSkipOcr(True)
            made.set(ocr.class_, images)
            made.set(cls("org.apache.tika.parser.Parser").class_, reader)
            return made

        def extract(path):
            meta = cls("org.apache.tika.metadata.Metadata")()
            meta.set("resourceName", str(path.name))
            body = cls("org.apache.tika.sax.BodyContentHandler")(-1)
            stream = cls("java.io.FileInputStream")(str(path))
            try:
                reader.parse(stream, body, meta, context())
            except jpype.JException as exc:
                # The handler belongs to the caller and keeps what came before the exception.
                text = str(body.toString())
                if not text.strip():
                    raise
                raise Partial(exc, text) from exc
            finally:
                stream.close()
            # TikaCoreProperties.TIKA_META_EXCEPTION_PREFIX: failures that did not stop the parser.
            return str(body.toString()), [
                f"{k}: {str(v).splitlines()[0][:160] if str(v) else ''}"
                for k in map(str, meta.names())
                if k.startswith("X-TIKA:EXCEPTION:")
                for v in meta.getValues(k)
            ]

        return extract
    raise ValueError(engine)


UNSUPPORTED = re.compile(
    r"unsupported(format|file|document)|unsupported (file |document |input )?(type|format)"
    r"|(?:format|file type|mime type)[^.]{0,80}not supported|no (?:available )?(?:converter|extractor)"
    r"|not a supported|format not allowed|not an allowed format|UnsupportedMimeType",
    re.IGNORECASE,
)
# One rule for every engine. A notice tells of a loss when it says that content of the file was, or may be, left out,
# cut or misread. Notices about other things do not: a check that could not judge, page offsets, table structure found
# in text that is there, pictures, styles, settings that will change, and the encoding guessed for a whole text.
LOSS = re.compile(
    r"incomplet|partial|truncat|corrupt|damag|malform|unreadable|skipp|omit|left out|missing|\blost\b|dropped"
    r"|failed|could not|cannot|not (be )?(read|extract|process|resolv)|exception|invalid|exceed|limit"
    r"|cut short|ends (early|inside)|shorter than|may be|check page|unresolved|replacement character"
    r"|did not|was not|were not|ocr may be required",
    re.IGNORECASE,
)
OTHER = re.compile(
    r"language check|page byte ranges|table extraction failed|image reference|image data|picture shape"
    r"|deprecat|bbox coordinate|clamping|default style|stylesheet|extension is not supported"
    r"|inferred text encoding|without markdown inference|no saved result|unclosed file|divide by zero"
    r"|will be removed in a future",
    re.IGNORECASE,
)


def told(notice):
    """Whether this notice tells the caller that the text may lack or misstate content of the file."""
    return bool(LOSS.search(notice)) and not OTHER.search(notice)


def text_reply(status, text, notices, **fields):
    raw = text.encode("utf-8", errors="replace")
    Path("result.txt").write_bytes(raw)
    return dict(
        status=status,
        text_sha=hashlib.sha256(raw).hexdigest(),
        chars=len(text),
        warnings=len(notices),
        incomplete=status == "partial" or any(told(w) for w in notices),
        notices=[w[:300] for w in dict.fromkeys(notices)][:12],
        **fields,
    )


def read(extract, path):
    """What the caller of the reader gets: ok, partial (an exception and text), unsupported, error or memory."""
    with warnings.catch_warnings(record=True) as logs:
        warnings.simplefilter("always")
        try:
            text, notices, *left_out = extract(path)
        except Partial as exc:
            return text_reply("partial", exc.text, [str(exc)], reason=exc.reason)
        except Exception as exc:  # noqa: BLE001
            # Whatever the reader under test raises is its answer, which is classified here.
            reason = type(exc).__name__
            message = f"{reason} {exc}"
            status = "unsupported" if UNSUPPORTED.search(message) else "error"
            if isinstance(exc, MemoryError) or "OutOfMemoryError" in message:
                status = "memory"
            return {"status": status, "reason": reason, "message": str(exc)[:300]}
        notices = [str(w) for w in notices] + [str(w.message) for w in logs]
        return text_reply("ok", text, notices, left_out=left_out[0] if left_out else None)


def main():
    channel = os.fdopen(os.dup(1), "w", buffering=1)
    os.dup2(2, 1)
    engine = sys.argv[1]
    version = (
        "3.3.1"
        if engine == "tika"
        else importlib.metadata.version("doctwill" if engine == "0.1.1" else engine)
    )
    extract = configure(engine)
    print(json.dumps({"ready": version}), file=channel)
    for name in sys.stdin:
        reply = read(extract, Path.cwd() / name.strip())
        print(json.dumps(reply), file=channel)


if __name__ == "__main__":
    main()
