"""Words sometimes have only a filled outline, alongside ordinary PDF text."""

import base64
import io

import doctwill
import pytest
from PIL import Image
from test_ocr_objects import Reader
from test_ocr_reading import document, stream

# A small block alphabet, each letter traced in one path in its own units.
LETTERS = {
    "L": "0 0 5 0 5 1 1 1 1 8 0 8",
    "T": "2 0 3 0 3 7 5 7 5 8 0 8 0 7 2 7",
    "E": "0 0 5 0 5 1 1 1 1 4 4 4 4 5 1 5 1 7 5 7 5 8 0 8",
    "F": "0 0 1 0 1 4 4 4 4 5 1 5 1 7 5 7 5 8 0 8",
    "H": "0 0 1 0 1 4 4 4 4 0 5 0 5 8 4 8 4 5 1 5 1 8 0 8",
}


def shapes(label="THE LEFT FLEET", *, bars=False):
    parts = []
    for i, letter in enumerate(label):
        x = 52 + 7 * i
        if letter == " ":
            continue
        if bars:
            parts.append(f"{x} 420 {2 + i % 4} {5 + i % 7} re")
            continue
        coords = list(map(int, LETTERS[letter].split()))
        for j in range(0, len(coords), 2):
            parts.append(f"{x + coords[j]} {420 + coords[j + 1]} {'l' if j else 'm'}")
        parts.append("h")
    return " ".join(parts) + " f"


def file(ink, *, pages=1, turn=0):
    children = " ".join(f"{i * 2 + 4} 0 R" for i in range(pages))
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        f"<</Type/Pages/Count {pages}/Kids[{children}]>>",
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    ]
    for i in range(pages):
        body = f"BT /F 11 Tf 28 520 Td (Weather report for station {i + 1}.) Tj ET\n{ink}"
        objects.append(
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 390 600]/Rotate {turn}"
            f"/Contents {i * 2 + 5} 0 R/Resources<</Font<</F 3 0 R>>>>>>"
        )
        objects.append(stream("", body.encode()))
    return document(objects)


def test_text_drawn_as_outlines_has_a_page_warning_and_an_estimate():
    data = file(shapes(), pages=2)
    doc = doctwill.load_bytes("weather.pdf", data)
    assert "Weather report" in doc.content
    assert any("outlines" in w and "pages 1-2" in w for w in doc.warnings)
    assert not doc.readings and not doc.images
    estimate = doctwill.load_bytes("weather.pdf", file(shapes()), estimate_ocr=True)
    assert estimate.metadata["ocr_candidates"] == 1


@pytest.mark.parametrize("turn", [0, 90, 180, 270])
def test_a_repeated_outline_is_one_cropped_picture_with_its_own_placement(turn):
    data = file(shapes(), pages=2, turn=turn)
    reader = Reader()
    doc = doctwill.load_bytes("weather.pdf", data, ocr=reader)
    (piece,) = reader.seen
    crop = Image.open(io.BytesIO(piece))
    assert (crop.width > crop.height) == (turn in (0, 180))
    assert min(crop.size) < 200 and max(crop.size) < 700
    assert crop.convert("L").getextrema() == (0, 255)
    assert doc.content.count("PICTURE 1") == 1 and "Weather report" in doc.content
    assert [r["status"] for r in doc.readings] == ["read", "repeat"]
    exported = doctwill.load_bytes("weather.pdf", data, extract_images=True)
    (image,) = exported.images
    assert base64.b64decode(image["data"]) == piece
    assert [p["source"]["page"] for p in image["places"]] == [1, 2]


@pytest.mark.parametrize(
    "ink",
    [
        shapes("LEFT"),
        shapes("T" * 24),
        shapes("THE LEFT FLEET", bars=True),
        "q 1 0 0 1 600 0 cm " + shapes() + " Q",
        shapes() + " BT /F 10 Tf 52 420 Td (THE LEFT FLEET) Tj ET",
    ],
    ids=["short", "marks", "bars", "outside", "native text"],
)
def test_marks_and_words_already_present_are_not_ocr_candidates(ink):
    data = file(ink)
    reader = Reader()
    doctwill.load_bytes("controls.pdf", data, ocr=reader)
    assert not reader.seen
    doc = doctwill.load_bytes("controls.pdf", data, estimate_ocr=True)
    assert doc.metadata["ocr_candidates"] == 0
    assert not any("outlines" in w for w in doc.warnings)
