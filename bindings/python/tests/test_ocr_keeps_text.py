"""Reading the pictures of a file never costs the text that it gives without them."""

import io
import struct
import time
import zipfile
import zlib

import doctwill
import pytest
from test_hidden_pictures import one_cell, sheet_picture, workbook
from test_ocr_objects import Reader, read, scan
from test_pdf_characters import stream, write


def book(change):
    """Two pictures on one sheet. `change` gives the new bytes of a part, or None to leave it out."""
    anchors = [one_cell(1, 1, sheet_picture(1)), one_cell(14, 1, sheet_picture(2))]
    data = workbook("xlsx", anchors, {1: scan("ONE 1"), 2: scan("TWO 2")})
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as old, zipfile.ZipFile(out, "w") as new:
        for name in old.namelist():
            body = change(name, old.read(name))
            if body is not None:
                new.writestr(name, body)
    return out.getvalue()


@pytest.mark.parametrize("damage", ["missing", "altered"])
def test_a_damaged_picture_in_a_workbook_costs_only_its_own_reading(damage):
    part = "xl/media/image1.png"
    data = book(lambda name, body: None if (name, damage) == (part, "missing") else body)
    if damage == "altered":
        first = zipfile.ZipFile(io.BytesIO(data)).read(part)
        assert data.count(first) == 1
        data = data.replace(first, first[:-1] + b"?")
    doc, _, reader = read("book.xlsx", data)
    assert "Shown sheet" in doc.content and "PICTURE 1" in doc.content
    assert len(reader.seen) == 1
    assert [r["status"] for r in doc.readings] == ["failed", "read"]
    assert doc.warnings
    assert "Shown sheet" in doctwill.load_bytes("book.xlsx", data).content


@pytest.mark.parametrize("damaged", [False, True])
def test_a_picture_with_many_anchors_is_unpacked_once(damaged):
    picture = scan("ONE 1")
    chunk = b"prVt" + bytes(20_000_000)
    size, check = struct.pack(">I", len(chunk) - 4), struct.pack(">I", zlib.crc32(chunk))
    picture = picture[:33] + size + chunk + check + picture[33:]
    seconds = []
    for count in (1, 500):
        anchors = [one_cell(row, 1, sheet_picture(1)) for row in range(count)]
        data = workbook("xlsx", anchors, {1: picture})
        if damaged:
            with zipfile.ZipFile(io.BytesIO(data)) as package:
                entry = package.getinfo("xl/media/image1.png")
            # Another checksum in the directory of the package.
            at = data.index(b"xl/media/image1.png", entry.header_offset + 60)
            data = data[: at - 30] + struct.pack("<I", entry.CRC ^ 1) + data[at - 26 :]
        start = time.process_time()
        doc, _, reader = read("book.xlsx", data)
        seconds.append(time.process_time() - start)
        states = [r["status"] for r in doc.readings]
        assert len(reader.seen) == (not damaged)
        if damaged:
            assert states == ["failed"] * count
            assert len({r["reason"] for r in doc.readings}) == 1
        else:
            assert states == ["read"] + ["repeat"] * (count - 1)
            assert all(r["same_as"] == 0 for r in doc.readings[1:])
        places = [r["source"]["row"] for r in doc.readings]
        assert places == list(range(1, count + 1))
    assert seconds[1] < 10 * seconds[0] + 1, seconds


@pytest.mark.parametrize(
    "part",
    [
        "xl/drawings/drawing1.xml",
        "xl/drawings/_rels/drawing1.xml.rels",
        "xl/worksheets/_rels/sheet1.xml.rels",
    ],
)
def test_a_damaged_drawing_part_costs_its_pictures_and_not_the_cells(part):
    data = book(lambda name, body: body[: len(body) * 2 // 3] if name == part else body)
    assert "Shown sheet" in doctwill.load_bytes("book.xlsx", data).content
    doc, _, reader = read("book.xlsx", data)
    assert "Shown sheet" in doc.content
    assert not reader.seen
    assert any("skipped" in warning for warning in doc.warnings), doc.warnings


def test_a_page_that_cannot_be_drawn_costs_only_its_own_reading(tmp_path):
    page = b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R/Resources<</Font<</F 9 0 R>>>>>>"
    words = b"BT /F 12 Tf 72 700 Td (%s) Tj ET"
    path = write(
        tmp_path / "pages.pdf",
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R 4 0 R 5 0 R]/Count 3>>",
            3: page % 6,
            4: page % 7,
            5: page % 8,
            6: stream(words % b"First page words"),
            7: stream(b"10 10 100 100 re f", b"/Filter/Unknown"),
            8: stream(words % b"Third page words"),
            9: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        },
    )
    doc = doctwill.load(path, ocr=Reader())
    assert doc.content == doctwill.load(path).content == "First page words\n\nThird page words"
    assert [r["status"] for r in doc.readings] == ["failed"]
    assert any("page 2" in warning for warning in doc.warnings)
    # The damaged page also stands beside the two others as their context.
    doc = doctwill.load(path, ocr=Reader(), force_ocr=True, context_pages=1)
    assert [r["status"] for r in doc.readings] == ["read", "failed", "read"]
    assert "PICTURE 1" in doc.content and "PICTURE 2" in doc.content
