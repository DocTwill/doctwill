"""Recover only package records whose boundaries can be proved from this file."""

import hashlib
import io
import struct
import zipfile

import doctwill
import pytest
from doctwill import _native
from test_ocr_objects import opendocument
from test_office_text import deck, paragraph, run, shape, word
from test_opendocument import p, row, table
from test_package_xml import MAIN, SHEET, parts
from test_part_bounds import pack
from test_sheet_shapes import book

FORMATS = ("ods", "odt", "odp", "docx", "pptx", "xlsx", "xlsm")


def document(fmt):
    if fmt == "docx":
        return word(paragraph(run("Visible") + run("Secret", "<w:vanish/>"))), "word/document.xml"
    if fmt == "pptx":
        return deck(shape("Visible") + shape("Secret", hidden=True)), "ppt/slides/slide1.xml"
    if fmt in ("xlsx", "xlsm"):
        rows = (
            '<row r="1"><c r="A1" t="inlineStr"><is><t>Visible</t></is></c>'
            '<c r="B1" t="inlineStr"><is><t>Secret column</t></is></c></row>'
            '<row r="2" hidden="1"><c r="A2" t="inlineStr"><is><t>Secret row</t></is></c></row>'
            '<row r="3"><c r="A3" t="inlineStr"><is><t>Étage</t></is></c></row>'
        )
        cols = '<cols><col min="2" max="2" hidden="1"/></cols>'
        return book(fmt=fmt, rows=rows, cols=cols, more=[("Secret sheet", "veryHidden")]), SHEET
    if fmt == "ods":
        body = table(row("Visible"), row("Secret", visibility="collapse"))
    elif fmt == "odt":
        body = p("Visible") + '<text:section text:display="none">' + p("Secret") + "</text:section>"
    else:
        body = (
            '<draw:page draw:name="Map"><draw:frame><draw:text-box><text:p>Visible</text:p>'
            '</draw:text-box></draw:frame><draw:frame draw:display="none"><draw:text-box>'
            "<text:p>Secret</text:p></draw:text-box></draw:frame></draw:page>"
        )
    return opendocument(fmt, body), "content.xml"


def damaged(raw, kind, part):
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        if kind == "directory":
            return raw[: archive.start_dir]
        at = archive.start_dir
        for info in archive.infolist():
            if info.filename == part:
                result = bytearray(raw)
                struct.pack_into("<II", result, at + 20, info.compress_size // 2, info.file_size + 1)
                return bytes(result)
            at += 46 + sum(struct.unpack_from("<HHH", raw, at + 28))
    raise AssertionError(part)


@pytest.mark.parametrize("fmt", FORMATS)
@pytest.mark.parametrize("kind", ["directory", "sizes"])
def test_local_headers_recover_visible_parts(tmp_path, fmt, kind):
    source, part = document(fmt)
    original = pack(parts(source))
    path = tmp_path / f"éclair.{fmt}"
    binary = damaged(original, kind, part)
    path.write_bytes(binary)
    normal = doctwill.load_bytes(path.name, original)
    assert not normal.metadata.get("package_recovered")
    doc = doctwill.load(path)
    assert doc.metadata["incomplete"] and doc.metadata["package_recovered"]
    assert "Visible" in doc.content and "Secret" not in doc.content
    assert doc.content == normal.content
    assert doc.metadata["sha256"] == hashlib.sha256(binary).hexdigest()
    assert doc.metadata["filename"] == path.name
    assert any((part if kind == "sizes" else "directory") in w for w in doc.warnings)
    copy, _ = _native._recover_package(binary, path.name, 1 << 22)
    assert parts(copy) == parts(original)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and item.chunks and item.sha256 == doc.metadata["sha256"]
    assert "Visible" in str(item.chunks) and "Secret" not in str(item.chunks)
    assert all("partial document" in chunk["limitations"] for chunk in item.chunks)
    if fmt in ("xlsx", "xlsm", "pptx", "docx"):
        graph = doctwill.read_layout(path)
        assert graph.warnings and "Visible" in str(graph.blocks) and "Secret" not in str(graph.blocks)
    if fmt in ("xlsx", "xlsm"):
        with doctwill.read_workbook(path) as typed:
            assert typed.incomplete and typed.warnings
            assert typed.sheets[1].state == "veryHidden"
            assert typed.sheets[0].hidden_rows == (2,)
    assert path.read_bytes() == binary and list(tmp_path.iterdir()) == [path]


class Forward(io.BytesIO):
    def seek(self, *args):
        raise io.UnsupportedOperation


def test_local_deflate_descriptors_and_limits():
    source, part = document("docx")
    stream = Forward()
    with zipfile.ZipFile(stream, "w", zipfile.ZIP_DEFLATED) as archive:
        for member, data in parts(source).items():
            archive.writestr(member, data)
    binary = damaged(stream.getvalue(), "directory", part)
    assert b"PK\x07\x08" in binary
    assert "Visible" in doctwill.load_bytes("stream.docx", binary).content
    for option in ("max_entries", "max_archive_bytes", "max_output_bytes", "max_input_bytes"):
        with pytest.raises(doctwill.LimitError, match=option):
            doctwill.load_bytes("stream.docx", binary, **{option: 1})
    encrypted = bytearray(binary)
    encrypted[6] |= 1
    with pytest.raises(doctwill.DocumentError, match="password"):
        doctwill.load_bytes("stream.docx", bytes(encrypted))


def test_a_lost_directory_does_not_reset_the_inflation_limit():
    raw, part = document("docx")
    files = parts(raw)
    files["word/styles.xml"] = b" " * (5 << 20)
    with pytest.raises(doctwill.LimitError, match="xml_part_bytes"):
        doctwill.load_bytes("large.docx", damaged(pack(files), "directory", part))


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
@pytest.mark.parametrize("damage", ["stored", "cut part", "deflate"])
@pytest.mark.parametrize("mark", [b"", b"\xef\xbb\xbf"])
def test_cut_inside_a_cell_preserves_complete_cells_of_the_same_row(tmp_path, fmt, damage, mark):
    rows = (
        '<row r="1"><c r="A1" t="inlineStr"><is><t>Value</t></is></c></row>'
        '<row r="2" hidden="1"><c r="A2"><v>888</v></c></row>'
        '<row r="3"><c r="A3"><v>412</v></c><c r="B3"><v>65129</v></c></row>'
    )
    files = parts(book(rows=rows, fmt=fmt))
    tail = mark + files.pop(SHEET)
    raw = pack({**files, SHEET: tail}, zipfile.ZIP_STORED)
    cut = raw[: raw.index(b"65129") + 3]
    if damage == "cut part":
        cut = pack({**files, SHEET: tail[: tail.index(b"65129") + 3]})
    if damage == "deflate":
        # Long enough to have complete cells before the DEFLATE stream stops.
        more = b"".join(
            f'<row r="{i}"><c r="A{i}"><v>{i * 101}</v></c></row>'.encode() for i in range(4, 101)
        )
        long = tail.replace(b"65129", b"27").replace(b"</sheetData>", more + b"</sheetData>")
        raw = pack({**files, SHEET: long})
        with zipfile.ZipFile(io.BytesIO(raw)) as archive:
            cut = raw[: archive.start_dir - archive.getinfo(SHEET).compress_size // 4]
    path = tmp_path / f"chart.{fmt}"
    path.write_bytes(cut)
    doc = doctwill.load(path)
    assert "412" in doc.content and "888" not in doc.content and "651" not in doc.content
    assert doc.metadata["incomplete"] and any("Plan" in w and SHEET in w for w in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and "412" in str(item.chunks)
    assert all("partial document" in chunk["limitations"] for chunk in item.chunks)
    with doctwill.read_workbook(path) as typed:
        assert typed.incomplete and typed.sheets[0].hidden_rows == (2,)
    short = doctwill.load_bytes(path.name, cut, max_cells=1)
    assert any("Left out" in warning and "max_cells (1) is reached" in warning for warning in short.warnings)


def test_sheet_visibility_is_never_reconstructed_from_filenames():
    files = parts(book(hide="hidden", more=[("Plan B", "")]))
    main = files.pop(MAIN)
    raw = pack({**files, MAIN: main}, zipfile.ZIP_STORED)
    cut = raw[: raw.index(b'state="hidden"') + 7]
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("data.xlsx", cut)
    with pytest.raises(doctwill.InvalidWorkbookError):
        doctwill.read_workbook(cut, filename="data.xlsx")


def test_a_missing_style_table_cannot_reveal_a_hidden_value():
    rows = (
        '<row r="1"><c r="A1" t="inlineStr"><is><t>Visible</t></is></c><c r="B1" s="2"><v>4711</v></c></row>'
    )
    files = parts(book(rows=rows))
    files["xl/_rels/workbook.xml.rels"] = files["xl/_rels/workbook.xml.rels"].replace(
        b"</Relationships>",
        b'<Relationship Id="style" Type="http://schemas.openxmlformats.org/officeDocument/2006/'
        b'relationships/styles" Target="styles.xml"/></Relationships>',
    )
    doc = doctwill.load_bytes("book.xlsx", damaged(pack(files), "directory", SHEET))
    assert "Visible" in doc.content and "4711" not in doc.content
    assert "missing xl/styles.xml" in str(doc.warnings)
    assert doc.metadata["incomplete"] and doc.metadata["hidden_content"] == {"cells": 1}


def test_corrupt_optional_picture_does_not_cost_the_document_body():
    raw, part = document("docx")
    files = parts(raw)
    files["word/media/art.png"] = b"picture" * 200
    raw = pack(files)
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        data = archive.getinfo("word/media/art.png").header_offset + 30 + len("word/media/art.png")
        cut = raw[:data] + b"\xff" + raw[data + 1 : archive.start_dir]
    doc = doctwill.load_bytes("out.docx", cut)
    assert "Visible" in doc.content and "Secret" not in doc.content
    assert doc.metadata["incomplete"] and "word/media/art.png" in str(doc.warnings)
    assert part in parts(_native._recover_package(cut, "out.docx", 1 << 22)[0])


@pytest.mark.parametrize("fmt", ["pptx", "docx"])
@pytest.mark.parametrize("cut_into", [2, 5, 35])
def test_package_truncated_inside_trailing_local_header_keeps_verified_parts(fmt, cut_into):
    raw, required = document(fmt)
    files = parts(raw)
    tail = "ppt/presProps.xml" if fmt == "pptx" else "word/webSettings.xml"
    files[tail] = b"<optional/>"
    ordered = {k: v for k, v in files.items() if k != tail}
    ordered[tail] = files[tail]
    packed = pack(ordered)
    with zipfile.ZipFile(io.BytesIO(packed)) as archive:
        offset = archive.getinfo(tail).header_offset
    cut = packed[: offset + cut_into]
    doc = doctwill.load_bytes(f"cut.{fmt}", cut)
    assert "Visible" in doc.content and "Secret" not in doc.content
    assert doc.metadata["incomplete"] and doc.metadata["package_recovered"]
    assert any("truncated" in w or "directory" in w for w in doc.warnings)

    # Cutting inside the local header of a required part (slide / document.xml) must still fail.
    req_last = {k: v for k, v in files.items() if k != required}
    req_last[required] = files[required]
    packed_req = pack(req_last)
    with zipfile.ZipFile(io.BytesIO(packed_req)) as archive:
        req_offset = archive.getinfo(required).header_offset
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes(f"missing.{fmt}", packed_req[: req_offset + cut_into])

    # An encrypted flag in a truncated trailing local header still reports password protection.
    if cut_into >= 10:
        encrypted = bytearray(cut)
        encrypted[offset + 6] |= 1
        with pytest.raises(doctwill.DocumentError, match="password"):
            doctwill.load_bytes(f"enc.{fmt}", bytes(encrypted))
