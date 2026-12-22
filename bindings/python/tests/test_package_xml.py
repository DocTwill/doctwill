"""Native Office and OpenDocument XML parts in different Unicode encodings."""

import hashlib
import io
import zipfile

import doctwill
import pytest
from test_ocr_objects import opendocument
from test_office_text import deck, paragraph, shape, word
from test_part_bounds import pack
from test_sheet_shapes import book

SHEET = "xl/worksheets/sheet1.xml"
MAIN = "xl/workbook.xml"
LINKS = "xl/_rels/workbook.xml.rels"
ROOT = "_rels/.rels"
TITLE = "Ångström 東京 🔆"
ROWS = (
    f'<row r="1"><c r="A1" t="inlineStr"><is><t>{TITLE}</t></is></c></row>'
    '<row r="2" hidden="1"><c r="A2" t="inlineStr"><is><t>Not for display</t></is></c></row>'
)


def parts(data):
    with zipfile.ZipFile(io.BytesIO(data)) as package:
        return {info.filename: package.read(info) for info in package.infolist()}


def sample(fmt):
    if fmt in ("xlsx", "xlsm"):
        return book(fmt=fmt, rows=ROWS), SHEET
    if fmt == "docx":
        return word(paragraph(TITLE)), "word/document.xml"
    if fmt == "pptx":
        return deck(shape(TITLE)), "ppt/slides/slide1.xml"
    text = f"<text:p>{TITLE}</text:p>"
    if fmt == "ods":
        text = (
            '<table:table table:name="Glas"><table:table-row><table:table-cell>'
            + text
            + "</table:table-cell></table:table-row></table:table>"
        )
    if fmt == "odp":
        text = f'<draw:page draw:name="Map"><draw:frame><draw:text-box>{text}</draw:text-box></draw:frame></draw:page>'
    return opendocument(fmt, text), "content.xml"


def wide(data, order, bom, declare):
    header = "<?xml version='1.0' encoding = 'UTF-16' standalone='yes'?>" if declare else "\n  "
    return (("\ufeff" if bom else "") + header + data.decode()).encode("utf-16-" + order)


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm", "odt", "odp", "ods", "docx", "pptx"])
@pytest.mark.parametrize("order", ["le", "be"])
@pytest.mark.parametrize("bom,declare", [(True, True), (False, True), (True, False), (False, False)])
def test_unicode_in_a_content_part(tmp_path, fmt, order, bom, declare):
    original, name = sample(fmt)
    files = parts(original)
    files[name] = wide(files[name], order, bom, declare)
    raw = pack(files)
    path = tmp_path / f"Unicode.{fmt}"
    path.write_bytes(raw)
    doc = doctwill.load(path)
    assert TITLE in doc.content and "Not for display" not in doc.content
    assert doc.content == doctwill.load_bytes(path.name, original).content
    assert doc.metadata["sha256"] == hashlib.sha256(raw).hexdigest()
    (item,) = doctwill.ingest(path)
    assert item.status in {"ok", "partial"}
    assert TITLE in " ".join(c["text"] for c in item.chunks)
    assert "Not for display" not in str(item.chunks)


def test_several_utf16_parts_and_limits():
    files = parts(book(rows=ROWS))
    for i, name in enumerate((SHEET, MAIN, LINKS, ROOT)):
        files[name] = wide(files[name], "le" if i % 2 else "be", False, True)
    raw = pack(files)
    doc = doctwill.load_bytes("m.xlsx", raw)
    assert TITLE in doc.content and "Not for display" not in doc.content
    with pytest.raises(doctwill.LimitError):
        doctwill.load_bytes("m.xlsx", raw, max_archive_bytes=sum(map(len, files.values())) - 1)
    files[SHEET] = files[SHEET][:-1]
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("m.xlsx", pack(files))


@pytest.mark.parametrize("fmt", ["docx", "xlsx"])
@pytest.mark.parametrize("name", ["customXml/item1.xml", "docProps/custom.xml", "optional.xml"])
@pytest.mark.parametrize(
    "bad",
    [
        b"\xff\xfe<\x00x\x00>\x00\x01",
        b"\xff\xfe<\x00x\x00>\x00\x01\xd8",
        "<?xml version='1.0' encoding=broken?><x/>".encode("utf-16"),
    ],
)
def test_bad_optional_utf16_does_not_cost_the_document(fmt, name, bad):
    original, _ = sample(fmt)
    clean = doctwill.load_bytes(f"ordinary.{fmt}", original)
    files = parts(original)
    files[name] = bad
    doc = doctwill.load_bytes(f"ordinary.{fmt}", pack(files))
    assert doc.content == clean.content and TITLE in doc.content
    assert "Not for display" not in doc.content


@pytest.mark.parametrize("order", ["le", "be"])
@pytest.mark.parametrize("bom", [False, True])
def test_utf16_shared_values_are_read_in_the_right_cell(order, bom):
    files = parts(book(rows=ROWS))
    files[SHEET] = files[SHEET].replace(f't="inlineStr"><is><t>{TITLE}</t></is>'.encode(), b't="s"><v>0</v>')
    files[LINKS] = files[LINKS].replace(
        b"</Relationships>",
        b'<Relationship Id="values" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>',
    )
    values = f'<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>{TITLE}</t></si></sst>'
    files["xl/sharedStrings.xml"] = values.encode()
    plain = doctwill.load_bytes("table.xlsx", pack(files))
    assert TITLE in plain.content
    files["xl/sharedStrings.xml"] = wide(values.encode(), order, bom, False)
    doc = doctwill.load_bytes("table.xlsx", pack(files))
    assert plain.content == doc.content


def test_rich_text_runs_keep_boundary_whitespace_without_xml_space(tmp_path):
    rows = (
        '<row r="1">'
        '<c r="A1" t="s"><v>0</v></c>'
        '<c r="B1" t="s"><v>1</v></c>'
        '<c r="C1" t="s"><v>2</v></c>'
        '<c r="D1" t="inlineStr"><is><r><t>InlineA</t></r><r><t> InlineB</t></r></is></c>'
        '<c r="E1" t="inlineStr"><is><t>  TrimMe  </t></is></c>'
        "</row>"
    )
    files = parts(book(rows=rows))
    files[LINKS] = files[LINKS].replace(
        b"</Relationships>",
        b'<Relationship Id="values" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>',
    )
    files["xl/sharedStrings.xml"] = (
        b'<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="3" uniqueCount="3">'
        b"<si><r><t>Gamma</t></r><r><t> Delta</t></r></si>"
        b"<si><r><t>Epsilon </t></r><r><rPr><b/></rPr><t>Zeta</t></r></si>"
        b"<si><r><t>Eta</t></r><r><t> </t></r><r><t>Theta</t></r></si>"
        b"</sst>"
    )
    raw = pack(files)
    doc = doctwill.load_bytes("rich.xlsx", raw)
    assert not doc.warnings and "worksheet_metadata_repaired" not in doc.metadata
    for expected in ("Gamma Delta", "Epsilon Zeta", "Eta Theta", "InlineA InlineB"):
        assert expected in doc.content
    assert "| TrimMe |" in doc.content

    target = tmp_path / "rich.xlsx"
    target.write_bytes(raw)
    joined = "\n".join(str(c) for item in doctwill.ingest(target) for c in item.chunks)
    for expected in ("Gamma Delta", "Epsilon Zeta", "Eta Theta", "InlineA InlineB"):
        assert expected in joined
