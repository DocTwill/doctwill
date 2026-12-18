"""Complete ZIP members can contain interrupted SpreadsheetML."""

import hashlib

import doctwill
import pytest
from test_package_xml import LINKS, SHEET, parts
from test_part_bounds import pack
from test_sheet_shapes import book

STRINGS = "xl/sharedStrings.xml"
ROWS = (
    '<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c>'
    '<c r="C1"><v>456</v></c></row>'
    '<row r="2" hidden="1"><c r="A2" t="s"><v>2</v></c></row>'
)
OPEN = b'<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
FIRST = b"<si><t>Orchard</t></si>"
LAST = b"<si><t>Bridge</t></si><si><t>Not for display</t></si>"


def package(fmt="xlsx"):
    files = parts(book(fmt=fmt, rows=ROWS, more=[("Elsewhere", "")]))
    files[LINKS] = files[LINKS].replace(
        b"</Relationships>",
        b'<Relationship Id="values" Type="http://schemas.openxmlformats.org/officeDocument/2006/'
        b'relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>',
    )
    files[STRINGS] = OPEN + FIRST + LAST + b"</sst>"
    return files


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
@pytest.mark.parametrize(
    "part,tail",
    [
        (SHEET, b""),
        (SHEET, b"<!-- </worksheet> -->"),
        (SHEET, b'<dataValidations count="1"><dataValidation sqref="B1"'),
        (STRINGS, LAST),
        (STRINGS, b"<si><t>Unfinished"),
        (STRINGS, b"<si><t>Unfinished\xe3\x81"),
        (STRINGS, b"<si><r><t>Unfinished</t></r>"),
        (STRINGS, b"<!-- </sst> -->"),
    ],
)
def test_interrupted_part_names_the_sheet_once(tmp_path, fmt, part, tail):
    files = package(fmt)
    files[part] = (files[SHEET].split(b"</worksheet>")[0] if part == SHEET else OPEN + FIRST) + tail
    raw = pack(files)
    path = tmp_path / f"interrupted.{fmt}"
    path.write_bytes(raw)
    doc = doctwill.load(path)
    assert doc.metadata["sha256"] == hashlib.sha256(raw).hexdigest()
    assert doc.metadata["incomplete"]
    for word in ["Orchard", "456", "Elsewhere"]:
        assert word in doc.content
    assert ("Bridge" in doc.content) == (part == SHEET or tail == LAST)
    assert "Not for display" not in doc.content and "Unfinished" not in doc.content
    (item,) = doctwill.ingest(path)
    assert item.status == "partial"
    assert "Orchard" in str(item.chunks) and "Unfinished" not in str(item.chunks)
    assert "Not for display" not in str(item.chunks)
    with doctwill.read_workbook(path) as typed:
        assert typed.incomplete
        for notices in [doc.warnings, item.warnings, typed.warnings]:
            (notice,) = notices
            assert "Plan" in notice and part in notice and "Elsewhere" not in notice
        for sheet in typed.sheets:
            for table in sheet.tables:
                list(table.iter_rows())


def test_xml_comments_and_whitespace_after_the_end_are_allowed(tmp_path):
    files = package()
    for part in (SHEET, STRINGS):
        files[part] += b"\r\n<!-- trailing comment -->\n"
    path = tmp_path / "complete.xlsx"
    path.write_bytes(pack(files))
    doc = doctwill.load(path)
    assert not doc.warnings and not doc.metadata.get("incomplete")
    assert "Orchard" in doc.content and "Bridge" in doc.content
    with doctwill.read_workbook(path) as typed:
        assert not typed.incomplete and not typed.warnings
    (item,) = doctwill.ingest(path)
    assert item.status == "ok" and not item.warnings
