"""Compatibility views for applications migrating from the doc2mark loader.

ingest() makes these views too. What only the loader below needs, such as OCR, is imported where it is used."""

import json
import os
import re
from dataclasses import dataclass
from pathlib import Path

from ._native import Document, Loader
from .core.base import DocumentFormat, DocumentMetadata, OutputFormat
from .utils.output_paths import is_inside, plan_output_names


@dataclass
class ProcessedDocument:
    """Compatibility result with rendered content, metadata and the original native document."""

    content: str
    metadata: DocumentMetadata
    images: list | None = None
    tables: list | None = None
    sections: list | None = None
    json_content: list | None = None
    native: Document | None = None

    @property
    def markdown(self):
        """Return content in the requested output format."""
        return self.content

    @property
    def text(self):
        """Strip heading prefixes and bold markers from content. Other markup can remain."""
        return re.sub(r"(?m)^#{1,6}\s+", "", self.content).replace("**", "")

    def to_dict(self):
        """Export compatibility fields without the native document."""
        data = vars(self.metadata).copy()
        data["format"] = data["format"].value
        return {
            "content": self.content,
            "metadata": data,
            "json_content": self.json_content,
            "images": self.images,
            "tables": self.tables,
            "sections": self.sections,
        }


def as_document(doc, *, values=None, plain=False):
    """The compatibility view of a native document. With `plain`, its items hold text without the escapes of
    Markdown, as passages do, the number of their block, and that of their table in the source."""
    if values is None:
        values = doc.metadata
    values["format"] = DocumentFormat(values["format"])
    sheets = values.setdefault("sheet_names", None) or []
    values.setdefault("page_count", values.get("slide_count") or len(sheets) or None)
    extra = {
        k: values[k] for k in ("token_usage", "token_usage_cached", "incomplete", "cache_hit") if k in values
    }
    # A preflight counts full-page renders as well as distinct figures.
    if "ocr_candidates" in values:
        extra["image_count"] = values["ocr_candidates"]
    if "ocr" in values:
        stats = values["ocr"]
        extra["ocr_issues"] = {
            "failed": stats["failed"] + stats["empty"] + stats.get("cut", 0),
            "provider_refused": stats["refused"],
        }
        extra["ocr_images"] = {"failed": stats["failed"], "unread_pages": values.get("unread_pages", [])}
    extra["warnings"] = doc.warnings
    values["extra"] = extra
    content = doc.content
    items = items_of(doc, values, doc._table_layout() if plain else None)
    sections = [
        {"title": item["content"], "level": item["level"], "page": item["page"]}
        for item in items
        if item["type"] in ("text:title", "text:section")
    ]
    tables = [
        {
            "content": item["content"],
            "format": "html" if item["content"].startswith("<") else "markdown",
            "page": item["page"],
        }
        for item in items
        if item["type"] == "table"
    ]
    meta = DocumentMetadata(**{k: v for k, v in values.items() if k in DocumentMetadata.__dataclass_fields__})
    for key, value in values.items():
        if key not in DocumentMetadata.__dataclass_fields__:
            setattr(meta, key, value)
    pictures = [{**image, "type": "base64"} for image in doc.images]
    return ProcessedDocument(content, meta, pictures or None, tables, sections, items, doc)


_TYPES = {
    "image": "image",
    "ocr": "text:image_description",
    "caption": "text:caption",
    "table": "table",
}


def items_of(doc, values, layout=None):
    """The items of a native document in the compatibility view, from its metadata. With `layout`, that of its
    tables, they hold text without the escapes of Markdown, as passages do, the number of their block, and that of
    their table in the source."""
    plain = layout is not None
    items = []
    boxes = values.get("block_boxes")
    sheet_index = {name: n for n, name in enumerate(values.get("sheet_names") or (), 1)}
    # Prose read from a picture keeps its earlier type here.
    read = {n for n, b in enumerate(doc.blocks) if b.get("reading") is not None} if "ocr" in values else ()
    grids = {t["start_block"]: n for n, t in enumerate(layout) if t["rows"]} if plain else {}
    for i, kind, level, loc, text in doc._compat_blocks(plain=plain):
        if kind == "table" and i in grids:
            loc["table_index"] = grids[i]
        if kind == "text" and i in read:
            kind = "ocr"
        page = loc.get("page") or loc.get("slide") or sheet_index.get(loc.get("sheet"), 1)
        if "element" in loc:
            loc["body_block"] = loc["element"]
        ty = _TYPES.get(kind, "text:normal")
        if kind == "heading":
            text = text.lstrip("#").strip()
            ty = "text:title" if level == 1 else "text:section"
        item = {
            "content": text,
            "type": ty,
            "source": loc,
            "page": page,
            "level": level,
            "bbox": boxes.get(str(i)) if boxes else None,
        }
        if plain:
            item["block"] = i
        # The header or footer of a Word document: never a heading, never in a heading path.
        if loc.get("type") in ("header", "footer"):
            item["region"] = loc["type"]
        items.append(item)
    return items


class UnifiedDocumentLoader:
    """Load files as ProcessedDocument objects with location markers.

    The default OCR provider is OpenAI. Only ocr_images=True requests recognition.
    Use ocr_provider=None to disable provider setup and PDF OCR preflight.
    """

    def __init__(
        self,
        ocr_provider="openai",
        *,
        ocr_config=None,
        cache_dir=None,
        table_style="minimal_html",
        model=None,
        api_key=None,
        temperature=None,
        max_tokens=None,
        timeout=30,
        max_retries=3,
        base_url=None,
        project=None,
        location=None,
        **settings,
    ):
        from .ocr import OCRAgent, OCRConfig

        self.cache_dir = cache_dir
        self.table_style = getattr(table_style, "value", table_style) or "minimal_html"
        self.ocr_config = ocr_config or getattr(ocr_provider, "config", None) or OCRConfig()
        self.ocr = ocr_provider
        if isinstance(ocr_provider, str):
            name = ocr_provider.lower().replace("-", "_")
            if name in ("none", "disabled", "off"):
                self.ocr = None
            elif name != "tesseract":
                options = dict(
                    api_key=api_key,
                    temperature=temperature,
                    max_tokens=max_tokens,
                    timeout=timeout,
                    max_retries=max_retries,
                    base_url=base_url,
                    project=project,
                    location=location,
                    **settings,
                )
                if name in ("vertex_ai", "vertex_gemini") and not model and not self.ocr_config.model:
                    model = "gemini-2.5-flash"
                if name in ("openai", "openai_official") and not model and not self.ocr_config.model:
                    model = "gpt-5.4-mini"
                from .ocr.openai import OpenAIOCR
                from .ocr.vertex_ai import VertexAIOCR

                create = {"openai": OpenAIOCR, "vertex_ai": VertexAIOCR}.get(name)
                options = {k: v for k, v in options.items() if v is not None}
                if create:
                    self.ocr = create(model=model or self.ocr_config.model, config=self.ocr_config, **options)
                else:
                    self.ocr = OCRAgent.from_provider(
                        name, model or self.ocr_config.model, config=self.ocr_config, **options
                    )

    def _detect_format(self, file_path, use_mime=False):
        import mimetypes

        if use_mime:
            from .core.mime_mapper import check_mime_support

            supported, fmt = check_mime_support(mimetypes.guess_type(str(file_path))[0] or "")
            if supported:
                return fmt
        ext = file_path.suffix.lower()[1:]
        return DocumentFormat(
            {
                "dxfb": "dxf",
                "htm": "html",
                "xhtml": "html",
                "markdown": "md",
                "text": "txt",
                "log": "txt",
            }.get(ext, ext)
        )

    def _engine(self, extract_images, ocr_images, delimiter, encoding):
        handler = self.ocr if ocr_images else None
        return Loader(
            ocr=handler,
            cache_dir=self.cache_dir,
            table_style=self.table_style,
            delimiter=delimiter,
            encoding=encoding,
            extract_images=extract_images,
            location_markers=True,
            estimate_ocr=self.ocr is not None and not ocr_images and not extract_images,
            context_pages=self.ocr_config.context_pages if handler else 0,
        )

    @property
    def supported_formats(self):
        return [fmt.value for fmt in DocumentFormat]

    def validate_ocr(self):
        """Check local provider or executable settings without sending a request."""
        if self.ocr == "tesseract":
            import shutil

            return shutil.which("tesseract") is not None
        return self.ocr is not None and getattr(self.ocr, "validate_api_key", lambda: True)()

    def get_ocr_configuration(self):
        """Return the configured provider, model and enabled flag."""
        return {
            "enabled": self.ocr is not None,
            "model": getattr(self.ocr, "model", None),
            "provider": getattr(self.ocr, "provider", self.ocr if isinstance(self.ocr, str) else None),
        }

    def load(
        self,
        file_path,
        output_format=OutputFormat.MARKDOWN,
        extract_images=False,
        ocr_images=False,
        show_progress=False,
        encoding="utf-8",
        delimiter=None,
    ):
        """Read one file with the selected compatibility output. Text encoding defaults to UTF-8."""
        fmt = OutputFormat(output_format.lower()) if isinstance(output_format, str) else output_format
        doc = self._engine(extract_images, ocr_images, delimiter, encoding).load(file_path)
        return self._convert(doc, fmt)

    def _convert(self, doc, fmt):
        values = doc.metadata
        result = as_document(doc, values=values)
        if fmt == OutputFormat.JSON:
            result.content = json.dumps(result.to_dict(), ensure_ascii=False, indent=2)
        elif fmt == OutputFormat.TEXT:
            result.content = result.text
        return result

    def load_directory(
        self,
        directory,
        pattern="*",
        recursive=True,
        output_format=OutputFormat.MARKDOWN,
        *,
        extract_images=False,
        ocr_images=False,
        show_progress=False,
        encoding="utf-8",
        delimiter=None,
        max_workers=None,
        max_batch_bytes=None,
    ):
        """Read a directory in deterministic order and log failed members.

        The native batch iterator handles discovery for recursive wildcard
        reads. Explicit glob patterns retain pathlib's matching semantics.
        """
        import logging

        root = Path(directory)
        if not root.is_dir():
            raise ValueError(f"Not a directory: {root}")
        fmt = OutputFormat(output_format.lower()) if isinstance(output_format, str) else output_format
        workers = max(1, max_workers or 1)
        engine = self._engine(extract_images, ocr_images, delimiter, encoding)
        if recursive and pattern == "*":
            batch = engine.batch(root, workers=workers, max_batch_bytes=max_batch_bytes)
        else:
            candidates = root.rglob(pattern) if recursive else root.glob(pattern)
            allowed = set(self.supported_formats)
            paths = [
                p
                for p in sorted(candidates)
                if not p.is_symlink()
                and p.is_file()
                and p.suffix.lower()[1:] in allowed
                and not (self.cache_dir and is_inside(p, Path(self.cache_dir)))
            ]
            batch = engine.batch_files(paths, workers=workers, max_batch_bytes=max_batch_bytes)
        results = []
        try:
            for item in batch:
                if item.error:
                    logging.getLogger(__name__).warning("Skipping %s: %s", item.path, item.error)
                    continue
                results.append(self._convert(item.document, fmt))
        finally:
            batch.close()
        return results

    @staticmethod
    def _save_result(result, output_path, output_format, source=None):
        import base64
        from tempfile import NamedTemporaryFile

        outputs = []

        def write(path, data):
            if source is not None and path.exists() and path.samefile(source):
                return
            path.parent.mkdir(parents=True, exist_ok=True)
            temp = None
            try:
                # Windows needs the handle closed before either replace or unlink.
                with NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
                    temp = Path(tmp.name)
                    tmp.write(data)
                os.replace(temp, path)
            finally:
                if temp is not None:
                    temp.unlink(missing_ok=True)
            outputs.append(str(path))

        if output_format != OutputFormat.TEXT:
            suffix = ".json" if output_format == OutputFormat.JSON else ".md"
            write(Path(str(output_path) + suffix), result.content.encode())
            for i, image in enumerate(result.images or [], 1):
                data = image.get("data", image.get("content")) if isinstance(image, dict) else image
                if data is None:
                    continue
                if isinstance(data, str):
                    data = base64.b64decode(data)
                write(Path(str(output_path) + "_images") / f"image_{i}.png", data)
        return outputs

    def batch_process_files(
        self,
        file_paths,
        output_dir=None,
        output_format=OutputFormat.MARKDOWN,
        extract_images=False,
        ocr_images=False,
        save_files=True,
        show_progress=False,
        encoding="utf-8",
        delimiter=None,
        max_workers=None,
        progress_callback=None,
        *,
        max_batch_bytes=None,
        _root=None,
    ):
        """Return outcomes keyed by path. Save Markdown or JSON when output_dir and save_files are set."""
        files = [Path(p) for p in file_paths]
        fmt = OutputFormat(output_format.lower()) if isinstance(output_format, str) else output_format
        engine = self._engine(extract_images, ocr_images, delimiter, encoding)
        names = {}
        if output_dir and save_files and fmt != OutputFormat.TEXT:
            dest = Path(output_dir)
            names = plan_output_names(
                files,
                {p: p.relative_to(_root) if _root else Path(p.name) for p in files},
                dest,
                (".json" if fmt == OutputFormat.JSON else ".md",),
            )
        results = {}
        batch = engine.batch_files(files, workers=max(1, max_workers or 1), max_batch_bytes=max_batch_bytes)
        for i, item in enumerate(batch, 1):
            path = Path(item.path)
            try:
                if item.error:
                    raise ValueError(item.error)
                result = self._convert(item.document, fmt)
                outputs = self._save_result(result, dest / names[path], fmt, path) if names else []
                counts = {
                    "tables_found": len(result.tables or []),
                    "images_extracted": len(result.images or []),
                }
                if _root:
                    counts["pages"] = result.metadata.page_count or 1
                results[item.path] = {
                    "status": "success",
                    "format": result.metadata.format.value,
                    "content_length": len(result.content),
                    "duration": item.duration,
                    "metadata": counts,
                    "output_files": outputs,
                }
                if item.document._is_picture() and result.metadata.extra["warnings"]:
                    results[item.path]["warnings"] = result.metadata.extra["warnings"]
            except (OSError, ValueError) as error:
                results[item.path] = {"status": "failed", "format": path.suffix.lower(), "error": str(error)}
            if progress_callback:
                progress_callback(i, len(files), item.path)
        return results

    def batch_process(
        self, input_dir, output_dir=None, output_format=OutputFormat.MARKDOWN, recursive=True, **options
    ):
        """Process files under input_dir. Output defaults to the input directory."""
        root = Path(input_dir)
        if not root.is_dir():
            raise FileNotFoundError(f"Directory not found: {root}")
        dest = Path(output_dir) if output_dir else root
        nested = options.get("save_files", True) and is_inside(dest, root) and not is_inside(root, dest)
        paths = root.rglob("*") if recursive else root.glob("*")
        allowed = set(self.supported_formats)
        files = [
            p
            for p in sorted(paths)
            if p.is_file()
            and p.suffix.lower()[1:] in allowed
            and not (nested and is_inside(p, dest))
            and not (self.cache_dir and is_inside(p, Path(self.cache_dir)))
        ]
        return self.batch_process_files(files, dest, output_format, _root=root, **options)
