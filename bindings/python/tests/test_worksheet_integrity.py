"""Even readable worksheet XML needs to agree with its ZIP checksum."""

import zipfile

import doctwill
import pytest
from test_package_xml import ROWS, SHEET, parts
from test_part_bounds import pack
from test_sheet_shapes import book


def changed_value(more):
    files = parts(book(rows=ROWS, more=more))
    files[SHEET] = files[SHEET].replace("Ångström 東京 🔆".encode(), b"Invoice 314")
    raw = pack(files, zipfile.ZIP_STORED)
    assert raw.count(b"Invoice 314") == 1
    return raw.replace(b"Invoice 314", b"Invoice 315")


def test_wrong_checksum_leaves_valid_visible_sibling(tmp_path):
    path = tmp_path / "counts.xlsx"
    path.write_bytes(changed_value([("Other", ""), ("Private", "hidden")]))
    doc = doctwill.load(path)
    assert "Invoice" not in doc.content and "Pump" in doc.content
    assert doc.metadata["sheet_names"] == ["Other"]
    assert all("Private" not in w for w in doc.warnings)
    assert any("checksum" in w.lower() and "Plan" in w for w in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial"
    assert "Pump" in str(item.chunks) and "Invoice" not in str(item.chunks)


def test_no_verified_sheet_is_a_document_error():
    with pytest.raises(doctwill.DocumentError, match="(?i)checksum"):
        doctwill.load_bytes("one.xlsx", changed_value([]))
