"""Alternate OPC layouts and damaged headers. All samples are synthesized."""

import hashlib
import io
import zipfile

import doctwill
import pytest
from test_package_xml import MAIN, ROOT, ROWS, TITLE, parts, sample
from test_part_bounds import pack
from test_sheet_shapes import book


def moved(fmt, path):
    source, _ = sample(fmt)
    names = {"docx": "word/document.xml", "pptx": "ppt/presentation.xml", "xlsx": MAIN, "xlsm": MAIN}
    old = names[fmt]
    folder, leaf = old.split("/")
    if "/" in path:
        dest, filename = path.rsplit("/", 1)
        dest += "/"
    else:
        dest, filename = "", path
    files = {}
    for name, data in parts(source).items():
        if name.startswith(folder + "/"):
            name = dest + name[len(folder) + 1 :].replace(leaf, filename)
        if name in (ROOT, "[Content_Types].xml"):
            data = data.replace(old.encode(), path.encode()).replace(
                f'"/{folder}/'.encode(), f'"/{dest}'.encode()
            )
        files[name] = data
    return files


@pytest.mark.parametrize(
    ("fmt", "part"),
    [
        ("xlsx", "ledger.xml"),
        ("xlsm", "notes/summary.xml"),
        ("docx", "letter.xml"),
        ("docx", "parts/report/body.xml"),
        ("pptx", "show.xml"),
    ],
)
def test_package_main_part_is_named_by_its_relationship(tmp_path, fmt, part):
    data = pack(moved(fmt, part))
    path = tmp_path / "wrong.csv"
    path.write_bytes(data)
    doc = doctwill.load(path)
    assert doc.metadata["sha256"] == hashlib.sha256(data).hexdigest()
    assert TITLE in doc.content and "Not for display" not in doc.content
    (item,) = doctwill.ingest(path)
    assert TITLE in str(item.chunks) and "Not for display" not in str(item.chunks)


@pytest.mark.parametrize("problem", ["external", "missing", "other"])
def test_no_inferred_main_part_if_relationship_does_not_identify_one(problem):
    files = moved("xlsx", "top.xml")
    if problem == "external":
        files[ROOT] = files[ROOT].replace(b" Target=", b' TargetMode="External" Target=')
    if problem == "missing":
        files[ROOT] = files[ROOT].replace(b"top.xml", b"other.xml")
    if problem == "other":
        files[ROOT] = files[ROOT].replace(b'/officeDocument"', b'/other"')
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("empty.xlsx", pack(files))


def header_diff(data, name, at):
    with zipfile.ZipFile(io.BytesIO(data)) as source:
        offset = source.getinfo(name).header_offset
    changed = bytearray(data)
    assert data[offset : offset + 4] == b"PK\x03\x04"
    changed[offset + at] ^= 1
    return bytes(changed)


@pytest.mark.parametrize("fmt", ["xlsx", "docx", "ods", "pptx"])
@pytest.mark.parametrize("at", [10, 12])
def test_zip_local_modification_time_does_not_identify_the_part(tmp_path, fmt, at):
    data, name = sample(fmt)
    changed = header_diff(data, name, at)
    path = tmp_path / f"clock.{fmt}"
    path.write_bytes(changed)
    doc = doctwill.load(path)
    assert doc.metadata["sha256"] == hashlib.sha256(changed).hexdigest()
    assert doc.content == doctwill.load_bytes(path.name, data).content and TITLE in doc.content
    (item,) = doctwill.ingest(path)
    assert TITLE in str(item.chunks)


@pytest.mark.parametrize("at", [8, 14, 18, 22, 30])
def test_zip_disagreement_on_method_checksum_length_or_name_is_still_an_error(at):
    data, name = sample("xlsx")
    bad = header_diff(header_diff(data, name, 10), name, at)
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("changed.xlsx", bad)


@pytest.mark.parametrize("missing", ["", "hidden"])
def test_missing_sheet_id_does_not_cost_its_neighbors(tmp_path, missing):
    files = parts(book(rows=ROWS, more=[("No link", missing), ("Later", "")]))
    files[MAIN] = files[MAIN].replace(b' r:id="rId2"', b"")
    files["xl/worksheets/sheet2.xml"] = files["xl/worksheets/sheet2.xml"].replace(b"Pump", b"Lost value")
    path = tmp_path / "work.xlsx"
    path.write_bytes(pack(files))
    doc = doctwill.load(path)
    assert doc.metadata["sheet_names"] == ["Plan", "Later"]
    assert TITLE in doc.content and "Pump" in doc.content
    assert "Lost value" not in doc.content and "Not for display" not in doc.content
    assert any("No link" in message for message in doc.warnings) == (not missing)
    assert doc.metadata["incomplete"]
    (item,) = doctwill.ingest(path)
    # Omitting a hidden sheet alone loses nothing Excel displays.
    assert item.status == ("ok" if missing else "partial")
    assert "Lost value" not in str(item.chunks) and "No link" not in str(item.chunks)


def test_sole_visible_sheet_cannot_be_guessed_from_a_filename():
    files = parts(book(rows=ROWS, more=[("Hidden", "hidden")]))
    files[MAIN] = files[MAIN].replace(b' r:id="rId1"', b"")
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("sheet.xlsx", pack(files))


def test_unreadable_local_header_of_an_unused_part_does_not_cost_the_sheets(tmp_path):
    files = parts(book(rows=ROWS))
    files["xl/unused.xml"] = "<a/>"
    raw = pack(files)
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        pos = archive.getinfo("xl/unused.xml").header_offset
    path = tmp_path / "readable.xlsx"
    path.write_bytes(raw[:pos] + bytes(30) + raw[pos + 30 :])
    doc = doctwill.load(path)
    assert TITLE in doc.content and "Not for display" not in doc.content
    (item,) = doctwill.ingest(path)
    assert TITLE in str(item.chunks)
