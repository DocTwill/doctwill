"""Text in simple static Office SVG pictures stays in the document, without OCR."""

import io

import doctwill
import pptx
import pytest
from test_metafile_text import picture, swapped, word
from test_ocr_objects import frame, opendocument


def drawing(kind, inner):
    svg = ('<svg xmlns="http://www.w3.org/2000/svg" width="400" height="160">' + inner + "</svg>").encode()
    if kind == "docx":
        return word(("svg", svg))
    if kind == "pptx":
        deck = pptx.Presentation()
        slide = deck.slides.add_slide(deck.slide_layouts[6])
        slide.shapes.add_picture(io.BytesIO(picture(8)), 100000, 100000, 4000000, 1600000)
        stream = io.BytesIO()
        deck.save(stream)
        return swapped(stream.getvalue(), [("svg", svg)], "ppt")
    path = "Pictures/plan.svg"
    placed = frame(path).replace(
        "<draw:frame>",
        '<draw:frame xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" svg:width="10cm" svg:height="4cm">',
    )
    return opendocument(kind, f"<text:p>Before {placed}</text:p><text:p>After</text:p>", {path: svg})


@pytest.mark.parametrize("kind", ["docx", "odt", "pptx"])
def test_an_embedded_drawing_shows_only_visible_labels(tmp_path, kind):
    path = tmp_path / ("map." + kind)
    path.write_bytes(
        drawing(
            kind,
            '<text x="22" y="45">Rail terminal</text>'
            '<g display="none"><text x="22" y="90">Private draft</text></g>',
        )
    )
    doc = doctwill.load(path)
    assert doc.content.count("Rail terminal") == 1
    assert "Private draft" not in doc.content
    (item,) = doctwill.ingest(path)
    assert any("Rail terminal" in p["text"] for p in item.chunks)
    assert all("Private draft" not in p["text"] for p in item.chunks)


@pytest.mark.parametrize("kind", ["docx", "odt", "pptx"])
@pytest.mark.parametrize(
    "hidden",
    [
        '<text x="30" y="40" opacity="0">Secret</text>',
        '<text x="30" y="40" fill="white">Secret</text>',
        '<text x="900" y="40">Secret</text>',
        '<text x="20" y="60">Secret</text><rect width="400" height="160"/>',
        '<defs><text x="10" y="45">Secret</text></defs>',
    ],
)
def test_unproven_svg_text_is_not_shown(kind, hidden):
    assert "Secret" not in doctwill.load_bytes("map." + kind, drawing(kind, hidden)).content
