"""Routing must skip DXF's 999 comment pairs in the signature."""

import doctwill
import pytest


@pytest.mark.parametrize("count", [1, 80])
@pytest.mark.parametrize("extension", ["md", "bin", "pdf"])
def test_comments_before_section_are_part_of_the_drawing(tmp_path, count, extension):
    data = (
        "999\r\n# drafting note\r\n" * count
        + "  0\r\nSECTION\r\n  2\r\nENTITIES\r\n"
        + "  0\r\nTEXT\r\n  8\r\n0\r\n 10\r\n3\r\n 20\r\n1\r\n 40\r\n12\r\n  1\r\nGate label\r\n"
        + "  0\r\nENDSEC\r\n  0\r\nEOF\r\n"
    )
    path = tmp_path / f"sheet.{extension}"
    path.write_bytes(data.encode())
    doc = doctwill.load(path)
    assert doc.metadata["format"] == "dxf"
    assert "drafting note" not in doc.content and "Gate label" in doc.content
    (item,) = doctwill.ingest(path)
    assert item.format == "dxf" and "drafting note" not in str(item.chunks)


@pytest.mark.parametrize("text", ["999\n# Notes\n0\nSECTIONS\n", "999\n0\nSECTION\n", "# 999\n0\nSECTION"])
def test_number_in_markdown_is_not_a_drawing(text):
    assert doctwill.load_bytes("chapter.md", text.encode()).metadata["format"] == "md"
