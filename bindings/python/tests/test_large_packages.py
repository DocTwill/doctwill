"""A package may have more parts than a batch has documents or OCR readings."""

import zipfile

import doctwill
import pytest
from test_ocr_objects import Reader, frame, opendocument, scan
from test_office_text import deck, shape
from test_package_xml import TITLE, parts, sample
from test_part_bounds import pack


def many(fmt, n, *, late=False):
    raw, _ = sample(fmt)
    content = parts(raw)
    pad = {f"media/picture{i}.bin": b"1234" for i in range(n - len(content))}
    return pack(pad | content if late else content | pad, zipfile.ZIP_STORED)


@pytest.mark.parametrize("fmt", ["docx", "xlsx", "xlsm", "pptx", "odt", "ods", "odp"])
def test_package_parts_have_a_separate_default(tmp_path, fmt):
    path = tmp_path / f"large.{fmt}"
    path.write_bytes(many(fmt, 4200))
    doc = doctwill.load(path, cache_dir=tmp_path / "cache")
    assert TITLE in doc.content and "Not for display" not in doc.content
    for cap in (25, 4096, 4199):
        with pytest.raises(doctwill.LimitError, match="max_entries"):
            doctwill.load(path, max_entries=cap, cache_dir=tmp_path / "cache")
    assert doctwill.load(path, max_entries=4200).content == doc.content
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load(path, max_archive_bytes=500)
    (item,) = doctwill.ingest(path)
    assert TITLE in str(item.chunks) and "Not for display" not in str(item.chunks)


def test_the_main_part_can_follow_many_pictures(tmp_path):
    path = tmp_path / "late.xlsx"
    path.write_bytes(many("xlsx", 5000, late=True))
    assert TITLE in doctwill.load(path).content
    (item,) = doctwill.ingest(path)
    assert TITLE in str(item.chunks)


def test_two_thousand_slides_have_more_than_four_thousand_parts():
    raw = deck(*(shape(f"Frame {n}") for n in range(2100)))
    doc = doctwill.load_bytes("album.pptx", raw)
    assert doc.metadata["slide_count"] == 2100 and "Frame 2099" in doc.content
    with pytest.raises(doctwill.LimitError, match="max_entries"):
        doctwill.load_bytes("album.pptx", raw, max_entries=4096)


def test_picture_readings_remain_bounded_by_the_ordinary_default():
    path = "Pictures/a.png"
    pictures = {path: scan("Plate")}
    text = f"<text:p>Page {frame(path)}</text:p>" * 4100
    raw = opendocument("odt", text, pictures)
    doc = doctwill.load_bytes("album.odt", raw, ocr=Reader())
    assert len(doc.to_dict()["readings"]) == 4096
    assert any("max_entries" in w for w in doc.warnings)
    doc = doctwill.load_bytes("album.odt", raw, ocr=Reader(), max_entries=5)
    assert len(doc.to_dict()["readings"]) == 5
