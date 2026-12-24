"""A rectangular picture cut into PDF image objects is read as one drawing."""

import base64
import io
import zlib

import doctwill
import pytest
from PIL import Image, ImageDraw
from test_ocr_reading import document, stream
from test_picture_files import Reader


def tiled(widths=(96, 96, 70), heights=(64, 64, 46), *, turn=0, gap=0, skip=None, clip=False):
    size = sum(widths), sum(heights)
    figure = Image.new("RGB", size, "white")
    draw = ImageDraw.Draw(figure)
    draw.line((0, 0, *size), fill="blue", width=3)
    names, images, parts = [], [], []
    y = 0
    for row, height in enumerate(heights):
        x = 0
        for column, width in enumerate(widths):
            tile = (row, column)
            draw.text((x + 5, y + 4), f"R{row} C{column}", fill="black")
            if tile != skip:
                sample = figure.crop((x, y, x + width, y + height))
                n = len(images)
                names.append(f"/T{n} {n + 6} 0 R")
                spec = f"/Type/XObject/Subtype/Image/Width {width}/Height {height}"
                spec += "/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/FlateDecode"
                images.append(stream(spec, zlib.compress(sample.tobytes())))
                left = 40 + x + column * gap
                bottom = 620 - y - height
                window = ""
                if clip and tile == (1, 1):
                    window = "0 0 1 1 re W n "
                    draw.rectangle((x, y, x + width - 1, y + height - 1), fill="white")
                parts.append(f"q {window}{width} 0 0 {height} {left} {bottom} cm /T{n} Do Q")
            x += width
        y += height
    # Paint out of order. Related pieces need not be neighbours in the stream.
    body = "BT /F 12 Tf 40 700 Td (Survey figures and measurements) Tj ET\n" + "\n".join(parts[::-1])
    source = document(
        [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            (
                f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Rotate {turn}/Contents 4 0 R"
                f"/Resources<</Font<</F 5 0 R>>/XObject<<{''.join(names)}>>>>>>"
            ),
            stream("", body.encode()),
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
            *images,
        ]
    )
    return source, figure.rotate(-turn, expand=True)


@pytest.mark.parametrize("turn", [0, 90, 180, 270])
@pytest.mark.parametrize(
    "widths, heights",
    [
        ((96, 96, 70), (64, 64, 46)),
        ((72, 72), (72, 72)),
        ((88, 88, 88, 88, 31), (56, 56, 56, 37)),
    ],
)
def test_tiled_figure_is_one_reading_with_the_right_pixels(turn, widths, heights):
    source, expected = tiled(widths, heights, turn=turn)
    reader = Reader()
    doc = doctwill.load_bytes("tiles.pdf", source, ocr=reader)
    assert len(reader.pages) == 1
    image = Image.open(io.BytesIO(reader.pages[0])).convert("RGB")
    assert image.size == expected.size
    assert image.tobytes() == expected.tobytes()
    assert "Survey" in doc.content and doc.content.count("Read the label") == 1
    (exported,) = doctwill.load_bytes("tiles.pdf", source, extract_images=True).images
    pixels = Image.open(io.BytesIO(base64.b64decode(exported["data"]))).convert("RGB")
    assert pixels.size == expected.size and pixels.tobytes() == expected.tobytes()
    estimate = doctwill.load_bytes("tiles.pdf", source, estimate_ocr=True)
    assert estimate.metadata["ocr_candidates"] == 1


@pytest.mark.parametrize("gap, skip", [(3, None), (0, (1, 1))])
def test_a_gap_or_a_hole_keeps_separate_pictures(gap, skip):
    source, _ = tiled(gap=gap, skip=skip)
    reader = Reader()
    doctwill.load_bytes("apart.pdf", source, ocr=reader)
    assert len(reader.pages) >= 3
    assert all(Image.open(io.BytesIO(page)).width <= 96 for page in reader.pages)


def test_an_edge_shared_by_two_resolutions_does_not_prove_a_grid():
    data, _ = tiled()
    # Increasing the horizontal pitch of one corner keeps its left edge
    # aligned but no longer agrees with the sample grid below it.
    original = b"96 0 0 64 40 556 cm /T0 Do"
    assert data.count(original) == 1
    data = data.replace(original, original.replace(b"96", b"91"))
    reader = Reader()
    doctwill.load_bytes("mismatch.pdf", data, ocr=reader)
    assert len(reader.pages) > 1
    assert all(Image.open(io.BytesIO(page)).width <= 96 for page in reader.pages)


def test_the_canvas_stays_within_the_pixel_limit():
    source, _ = tiled()
    reader = Reader()
    doctwill.load_bytes("bounded.pdf", source, ocr=reader, max_pixels=18_000)
    assert len(reader.pages) > 1
    for page in reader.pages:
        image = Image.open(io.BytesIO(page))
        assert image.width * image.height <= 18_000


def test_a_clipped_tile_has_no_pixels_in_the_reading():
    source, expected = tiled(clip=True)
    reader = Reader()
    doctwill.load_bytes("clipped.pdf", source, ocr=reader)
    assert len(reader.pages) == 1
    image = Image.open(io.BytesIO(reader.pages[0])).convert("RGB")
    assert image.tobytes() == expected.tobytes()
