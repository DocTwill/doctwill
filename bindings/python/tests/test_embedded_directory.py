"""The directory inside a stored member cannot identify its outer package."""

import hashlib
import io
import zipfile

import doctwill
import pytest
from doctwill import _native
from test_office_text import deck, paragraph, shape, word
from test_package_xml import parts
from test_part_bounds import pack
from test_sheet_shapes import book


def workbook(label):
    rows = f'<row r="1"><c r="A1" t="inlineStr"><is><t>{label}</t></is></c></row>'
    return book(rows=rows)


def outer(fmt):
    if fmt == "pptx":
        return deck(shape("Outer"))
    if fmt == "docx":
        return word(paragraph("Outer"))
    return workbook("Outer")


@pytest.mark.parametrize("fmt", ["pptx", "docx", "xlsx"])
@pytest.mark.parametrize("trailer", [0, 75])
def test_stored_workbook_cannot_take_over_a_cut_package(tmp_path, fmt, trailer):
    files = parts(outer(fmt))
    folder = {"pptx": "ppt", "docx": "word", "xlsx": "xl"}[fmt]
    files[f"{folder}/embeddings/Chart.xlsx"] = workbook("Inner")
    raw = pack(files, zipfile.ZIP_STORED)
    with zipfile.ZipFile(io.BytesIO(raw)) as z:
        cut = raw[: z.start_dir + trailer]
    path = tmp_path / f"Report.{fmt}"
    path.write_bytes(cut)
    assert _native.route(path.name, cut) == (fmt, None)
    doc = doctwill.load(path)
    assert doc.metadata["sha256"] == hashlib.sha256(cut).hexdigest()
    assert doc.metadata["format"] == fmt and doc.metadata["incomplete"]
    assert "directory" in str(doc.warnings)
    assert "Outer" in doc.content and "Inner" not in doc.content
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and item.format == fmt and item.chunks
    assert "Outer" in str(item.chunks) and "Inner" not in str(item.chunks)
    with pytest.warns(doctwill.IncompleteWarning, match="directory"):
        text = doctwill.convert(path, to="text")
    assert "Outer" in text and "Inner" not in text
    if fmt == "xlsx":
        with doctwill.read_workbook(cut) as typed:
            assert typed.incomplete and typed.warnings
    else:
        with pytest.raises(doctwill.InvalidWorkbookError):
            doctwill.read_workbook(cut, filename="data.xlsx")
    with pytest.raises(doctwill.LimitError, match="max_entries"):
        doctwill.load(path, max_entries=1)


def test_concatenated_packages_and_a_prefix_preserve_the_last_workbook():
    last = workbook("Second")
    for prefix in (outer("docx"), b"ordinary prefix"):
        raw = prefix + last
        doc = doctwill.load_bytes("two.xlsx", raw)
        assert "Second" in doc.content and "Outer" not in doc.content
        assert not doc.metadata.get("package_recovered")
        if prefix.startswith(b"PK"):
            with doctwill.read_workbook(raw, filename="two.xlsx") as typed:
                assert not typed.incomplete and typed.sheets[0].name == "Plan"
        else:
            # The typed API has always required a workbook header at byte zero.
            with pytest.raises(doctwill.InvalidWorkbookError):
                doctwill.read_workbook(raw, filename="two.xlsx")


@pytest.mark.parametrize(
    ("fmt", "folder"), [("docx", "word"), ("pptx", "ppt"), ("xlsx", "xl"), ("xlsm", "xl")]
)
def test_omitted_packages_are_counted_without_exposing_their_contents(tmp_path, fmt, folder):
    files = parts(outer("xlsx" if fmt == "xlsm" else fmt))
    path = tmp_path / ("plan." + fmt)
    files[f"{folder}/embeddings/"] = b""
    files[f"{folder}/embeddings/_rels/book.xlsx.rels"] = b"<Relationships/>"
    path.write_bytes(pack(files))
    assert "embedded_package_count" not in doctwill.load(path).metadata
    files[f"{folder}/embeddings/Private.XLSX"] = workbook("Inner")
    files[f"{folder}/embeddings/Another.xlsx"] = workbook("Inner")
    files[f"{folder}/embeddings/oleObject1.bin"] = b"Inner"
    path.write_bytes(pack(files))
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    for result in (doc, item):
        assert result.metadata["embedded_packages_omitted"] is True
        assert result.metadata["embedded_package_count"] == 3
        assert result.metadata["embedded_package_types"] == {"xlsx": 2, "binary": 1}
        assert [w for w in result.warnings if w.startswith("Embedded files")] == [
            "Embedded files were not read separately (1 binary, 2 xlsx)."
        ]
        assert "Private" not in str(result.warnings)
    assert "Outer" in doc.content and "Inner" not in doc.content
    assert item.chunks and "Inner" not in str(item.chunks)
    assert item.status == "ok"
