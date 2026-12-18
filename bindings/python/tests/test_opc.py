"""OPC part equivalence is ASCII-only and applies to internal package paths."""

import hashlib

import doctwill
import pytest
from test_package_xml import LINKS, MAIN, ROOT, ROWS, SHEET, TITLE, parts, sample, wide
from test_part_bounds import pack, rels
from test_sheet_shapes import book


@pytest.mark.parametrize("separator", ["/", "\\"])
@pytest.mark.parametrize("references", [True, False])
def test_workbook_part_names_are_ascii_case_insensitive(tmp_path, separator, references):
    files = parts(book(rows=ROWS, more=[("Omit", "hidden")]))
    if references:
        files[LINKS] = files[LINKS].replace(
            b"worksheets/sheet1.xml", f"WorkSheets{separator}SHEET1.XML".encode()
        )
        files[ROOT] = files[ROOT].replace(b"xl/workbook.xml", f"XL{separator}WORKBOOK.xml".encode())
    else:
        files = {n.swapcase().replace("/", separator): data for n, data in files.items()}
    path = tmp_path / "journey.xlsx"
    raw = pack(files)
    path.write_bytes(raw)
    doc = doctwill.load(path)
    assert doc.metadata["sha256"] == hashlib.sha256(raw).hexdigest()
    assert "Not for display" not in doc.content and TITLE in doc.content
    assert doc.metadata["sheet_names"] == ["Plan"]
    assert "Omit" not in doc.content
    (item,) = doctwill.ingest(path)
    assert TITLE in str(item.chunks) and "Not for display" not in str(item.chunks)
    assert item.status in ("ok", "partial")


@pytest.mark.parametrize("conflict", [MAIN, SHEET, ROOT, LINKS])
def test_equivalent_names_are_ambiguous(conflict):
    files = parts(book(rows=ROWS))
    files[conflict.upper()] = b"<x/>"
    with pytest.raises(doctwill.DocumentError, match="(?i)(duplicate|ambiguous)"):
        doctwill.load_bytes("both.xlsx", pack(files))


def test_non_ascii_is_not_folded():
    files = parts(book(rows=ROWS))
    files["xl/worksheets/Ö.xml"] = files.pop(SHEET)
    files[LINKS] = files[LINKS].replace(b"sheet1.xml", "ö.xml".encode())
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("different.xlsx", pack(files))


@pytest.mark.parametrize("fmt", ["docx", "xlsx", "xlsm", "pptx"])
def test_mixed_case_wide_part_routes_as_one_document(tmp_path, fmt):
    raw, name = sample(fmt)
    files = parts(raw)
    files[name] = wide(files[name], "be", False, False)
    data = pack({n.swapcase().replace("/", "\\"): v for n, v in files.items()})
    path = tmp_path / "misnamed.txt"
    path.write_bytes(data)
    doc = doctwill.load(path)
    assert TITLE in doc.content and "Not for display" not in doc.content
    (item,) = doctwill.ingest(path)
    assert TITLE in str(item.chunks)
    assert "Not for display" not in str(item.chunks)


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
@pytest.mark.parametrize("broken", [b"<?xml version='1.0'?>CORRUPTED", b"<Relationships>", None])
def test_recover_workbook_from_declared_part(tmp_path, broken, fmt):
    files = parts(book(fmt=fmt, rows=ROWS, more=[("Omit", "veryHidden"), ("Others", "")]))
    if broken is None:
        del files[ROOT]
    else:
        files[ROOT] = broken
    path = tmp_path / f"recovered.{fmt}"
    path.write_bytes(pack(files))
    doc = doctwill.load(path)
    assert TITLE in doc.content and "Pump" in doc.content
    assert "Not for display" not in doc.content and "Omit" not in doc.content
    assert doc.metadata["sheet_names"] == ["Plan", "Others"]
    assert doc.metadata["incomplete"]
    assert any(ROOT in message for message in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and TITLE in str(item.chunks)


def test_damaged_package_relationship_needs_a_declared_workbook():
    files = parts(book(rows=ROWS))
    files[ROOT] = b"<?xml version='1.0'?>CORRUPTED"
    files["[Content_Types].xml"] = files["[Content_Types].xml"].replace(b"workbook.xml", b"other.xml")
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("unknown.xlsx", pack(files))


def test_preserve_only_sheets_with_intact_links(tmp_path):
    files = parts(book(rows=ROWS, more=[("Omit", "hidden"), ("Unlinked", "")]))
    files["xl/worksheets/Elsewhere.xml"] = files.pop(SHEET)
    files[LINKS] = files[LINKS].replace(b"sheet1.xml", b"Elsewhere.xml").split(b"sheet3.xml")[0]
    path = tmp_path / "short.xlsx"
    path.write_bytes(pack(files))
    doc = doctwill.load(path)
    assert TITLE in doc.content and "Not for display" not in doc.content
    assert doc.metadata["sheet_names"] == ["Plan"]
    assert "Pump" not in doc.content and "Unlinked" not in doc.content
    assert any(LINKS in warning for warning in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and TITLE in str(item.chunks)
    assert "Pump" not in str(item.chunks)


@pytest.mark.parametrize("invalid", ["missing", "external", "ambiguous", "hidden"])
def test_no_usable_sheet_relationship(invalid):
    files = parts(book(rows=ROWS, more=[("Omit", "hidden")]))
    links = [("rId1", "worksheet", "worksheets/sheet1.xml")]
    if invalid == "missing":
        links = []
    if invalid == "hidden":
        links = [("rId2", "worksheet", "worksheets/sheet2.xml")]
    if invalid == "ambiguous":
        links.append(("rId1", "worksheet", "worksheets/sheet2.xml"))
    raw = rels(*links).split("</Relationships>")[0]
    if invalid == "external":
        raw = raw.replace(" Target=", ' TargetMode="External" Target=')
    files[LINKS] = raw + "<Relati"
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("unknown.xlsx", pack(files))


@pytest.mark.parametrize("part", [SHEET, LINKS, ROOT, MAIN, "customXml/item.xml"])
def test_harmless_duplicate_spelling_is_reported(part):
    files = parts(book(rows=ROWS))
    if part.startswith("customXml"):
        files[part] = b"<a/>"
        files[part.upper()] = b"<b/>"
    else:
        files[part.upper()] = files[part]
    doc = doctwill.load_bytes("doubled.xlsx", pack(files))
    assert TITLE in doc.content and "Not for display" not in doc.content
    assert any("duplicate" in w.lower() for w in doc.warnings)


@pytest.mark.parametrize("name", ["unreferenced.xml", "xl/unused.xml", "docProps/photo.xml"])
def test_unused_parts_cannot_make_the_visible_workbook_ambiguous(name):
    files = parts(book(rows=ROWS))
    files[name] = b"<one/>"
    files[name.upper()] = b"<two/>"
    doc = doctwill.load_bytes("archive.xlsx", pack(files))
    assert TITLE in doc.content and "Not for display" not in doc.content
    assert any("duplicate" in w.lower() for w in doc.warnings)
