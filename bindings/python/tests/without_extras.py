"""Run by test_one_install in an isolated interpreter before any DocTwill imports."""

import inspect
import mimetypes
import struct
import sys
import tarfile
import warnings
import zipfile
from pathlib import Path
from unittest.mock import patch

attempts = []


class Block:
    def find_spec(self, fullname, path=None, target=None):
        if fullname.partition(".")[0] in {"openpyxl", "pptx", "chardet"}:
            attempts.append(fullname)
            raise ModuleNotFoundError(fullname)


sys.meta_path.insert(0, Block())

import doctwill as dt

warnings.filterwarnings("ignore", category=dt.DocumentWarning)
called = set()


def call(fn, *args, **kwargs):
    called.add(fn.__name__)
    return fn(*args, **kwargs)


def check(path):
    doc = call(dt.load, path)
    ext = path.suffix[1:]
    if ext == "pdf":
        assert call(dt.to_png, path)[0].startswith(b"\x89PNG\r\n\x1a\n")
    expected = {"dxfb": "dxf", "xhtml": "html"}.get(ext, ext)
    assert doc.metadata["format"] == expected, (path, doc.metadata["format"])
    other = call(dt.load_bytes, path.name, path.read_bytes())
    assert doc.content == other.content
    call(dt.check_mime_support, mimetypes.guess_type(str(path))[0] or "")
    call(dt.index_text, doc.content)
    text = call(dt.convert, path)
    call(dt.split_table_text, text, max_size=4096, measure=len, split_text=lambda s: [s])
    (converted,) = call(dt.convert_all, [path], workers=1)
    (item,) = call(dt.ingest, path, workers=1)
    for result in (converted, item):
        assert result.status in {"ok", "partial", "needs_ocr", "empty"}, (path, result.warnings)
        assert not any("Layout unavailable" in w for w in result.warnings)
    for packet in item.chunks:
        call(dt.embedding_layers, packet)
    graph = call(dt.read_layout, path)
    assert call(dt.read_agent, path).graph.digest == graph.digest
    records = list(call(dt.iter_contextual_records, graph))
    call(dt.build_context_requests, [r.chunk for r in records], window=1)
    list(call(dt.iter_native_sections, doc))
    if path.suffix in {".xls", ".xlsx", ".xlsm", ".csv", ".tsv"}:
        with call(dt.read_workbook, path, include_formulas=True, xls_engine="native") as book:
            assert call(dt.render_for_model, book)
            for sheet in book.sheets:
                for table in sheet.tables:
                    for row in table.iter_rows():
                        assert call(dt.render_fields, row.to_dict().items())
                        for col, value in zip(table.columns, row.values, strict=True):
                            call(dt.format_cell_value, value, col.number_format)
        assert list(call(dt.iter_spreadsheet_chunks, path))
        if path.suffix in {".xlsx", ".xlsm"}:
            assert any(b.attributes.get("references") == {"C2": ["B2"]} for b in graph.blocks)
    if path.suffix in {".doc", ".xls", ".ppt", ".pps", ".docx", ".pptx"}:
        # Explicit conversions need an external executable. Exercise its absence everywhere.
        with patch("doctwill.utils.libreoffice.find_libreoffice", return_value=None):
            try:
                call(dt.convert_office_to, path, "pdf", path.parent)
            except dt.ConversionError as exc:
                assert "LibreOffice" in str(exc)
            else:
                raise AssertionError("Converted without a converter")


root = Path(sys.argv[1])
for file in sorted(root.iterdir()):
    check(file)
for kind in ("zip", "tar", "tar.gz"):
    archive = root / f"sample.{kind}"
    if kind == "zip":
        with zipfile.ZipFile(archive, "w") as z:
            z.write(root / "ledger.xlsx", "ledger.xlsx")
    else:
        with tarfile.open(archive, "w:gz" if kind == "tar.gz" else "w") as t:
            t.add(root / "ledger.xlsx", "ledger.xlsx")
    for batch in (dt.convert_all, dt.ingest):
        (result,) = call(batch, archive, workers=1)
        assert result.status in {"ok", "partial"}, result.warnings
# A WMF with a header and an end record has no picture to transcribe.
metafile = root / "empty.wmf"
metafile.write_bytes(struct.pack("<HHHIHIHIH", 1, 9, 0x300, 12, 0, 3, 0, 3, 0))
check(metafile)
functions = {name for name in dt.__all__ if inspect.isroutine(getattr(dt, name))}
assert called == functions, called ^ functions
assert not attempts, attempts
