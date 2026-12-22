"""A drawing whose axes point up or to the left. Its letters stand upright and run to the right all the same, as GDI
writes them. Words that are covered or stand beyond the edge hold LEAK and must not come out; words that show hold SEEN
and must."""

import base64
import io

import doctwill
import pytest
from PIL import Image, ImageChops
from test_metafile_sight import FONT, deck, emf, everything
from test_metafile_text import WFONT, box, emr, pack, run, wmf, wtext
from test_picture_drawings import at

AXES = [(1, 1), (1, -1), (-1, 1), (-1, -1)]
HEADER = pack("IH4hHIH", 0x9AC6CDD7, 0, 0, 0, 320, 160, 96, 0, 0)
HIDDEN = "Left out 1 run of text in a picture: it may be hidden."


def places(right, down, origin=(0, 0)):
    """The units of a place of the picture whose axes point to the right and down, or the other way with -1."""

    def place(across, below):
        return (
            origin[0] + (across if right > 0 else 320 - across),
            origin[1] + (below if down > 0 else 160 - below),
        )

    return place


def drawing(right, down, origin=(0, 0), turned=False):
    """A WMF of 320 by 160 without a file header."""
    place = places(right, down, origin)

    def filled(brush, left, top, end, bottom):
        (x, y), (u, v) = place(left, top), place(end, bottom)
        return [(0x012D, pack("H", brush)), (0x041B, pack("4h", v, u, y, x))]

    def said(across, below, text):
        return wtext(*place(across, below), text)

    # A font at an angle is turned the other way round where one axis is mirrored.
    angle = pack("h", 900 if right == down else 2700)
    font = [(WFONT[0][0], WFONT[0][1][:4] + angle + WFONT[0][1][6:]), (0x012D, pack("H", 1))]
    first = pack("IHhh", 5, 0x020C, 160, 320)
    data = wmf(
        (0x020B, pack("hh", *place(0, 0)[::-1])),
        *WFONT,
        said(120, 20, b"SEENa"),
        said(120, 60, b"LEAKa"),
        said(120, 200, b"LEAKb"),
        *filled(0x8000, 100, 55, 210, 95),
        *filled(0x8004, 220, 110, 310, 150),
        *([*font, said(20, 140, b"SEENb")] if turned else []),
    )
    assert data.count(first) == 1
    return data.replace(first, pack("IHhh", 5, 0x020C, 160 * down, 320 * right))


def enhanced(right, down, mode, *words):
    """An EMF with these words, one of them below a white box."""
    place = places(right, down)
    (x, y), (u, v) = place(60, 55), place(210, 95)
    axes = [emr(17, pack("I", 8)), emr(9, pack("ii", 320 * right, 160 * down)), emr(11, pack("ii", 320, 160))]
    axes.append(emr(10, pack("ii", *place(0, 0))))
    said = [run(*place(across, below), text) for across, below, text in words]
    assert all(record[24:28] == pack("I", 1) for record in said)
    said = [record[:24] + pack("I", mode) + record[28:] for record in said]
    return emf(*axes, FONT, *said, box(x, y, u, v, 0x80000000))


def shown(kind, data):
    """The picture that a deck with this drawing hands out."""
    (image,) = doctwill.load_bytes("deck.pptx", deck((kind, data)), extract_images=True).images
    return Image.open(io.BytesIO(base64.b64decode(image["data"]))).convert("L")


def same(one, other):
    """Two pictures differ in no more than the rounding at the edge of a few letters."""
    return one.size == other.size and ImageChops.difference(one, other).getextrema()[1] <= 32


@pytest.mark.parametrize(("right", "down"), AXES)
def test_the_picture_is_the_same_whatever_its_axes(right, down):
    image = shown("wmf", HEADER + drawing(right, down, turned=True))
    assert same(image, shown("wmf", HEADER + drawing(1, 1, turned=True)))
    assert at(image, 265, 130) < 10
    assert min(at(image, 265, 30), at(image, 80, 130), at(image, 80, 30)) > 240
    words = (120, 20, "Seen"), (20, 120, "Shown")
    assert same(shown("emf", enhanced(right, down, 1, *words)), shown("emf", enhanced(1, 1, 1, *words)))


@pytest.mark.parametrize(("right", "down"), AXES)
def test_only_the_words_that_show_come_out_whatever_the_axes(right, down, tmp_path):
    doc, texts, passages = everything(deck(("wmf", HEADER + drawing(right, down))), tmp_path)
    assert not any("LEAK" in text for text in texts)
    assert "SEENa" in doc.content and any("SEENa" in passage for passage in passages)
    assert HIDDEN in doc.warnings


@pytest.mark.parametrize("mode", [1, 2])
@pytest.mark.parametrize(("right", "down"), AXES)
def test_mirrored_letters_of_an_emf_stay_out(right, down, mode, tmp_path):
    """The advanced mode of a text record mirrors its letters where one axis is mirrored."""
    mirrored = mode == 2 and right != down
    words = [(120, 20, "LEAKb" if mirrored else "SEENa"), (120, 60, "LEAKa")]
    if mode == 2 and right == down == -1:
        # Turned round, the letters stand above the place and to the left of it.
        words = [(120, 20, "SEENa"), (120, 95, "LEAKa")]
    doc, texts, _ = everything(deck(("emf", enhanced(right, down, mode, *words))), tmp_path)
    assert not any("LEAK" in text for text in texts)
    assert ("SEENa" in doc.content) != mirrored


@pytest.mark.parametrize(("right", "down"), AXES)
def test_a_wmf_without_a_file_header_shows_what_it_shows_with_one(right, down, tmp_path):
    """Binary decks, old Word files and RTF keep no header. The window alone tells how large the picture is."""
    for origin in ((0, 0), (-700, 4000)):
        image = shown("wmf", drawing(right, down, origin, turned=True))
        assert same(image, shown("wmf", HEADER + drawing(1, 1, turned=True)))
        doc, texts, passages = everything(deck(("wmf", drawing(right, down, origin))), tmp_path)
        assert not any("LEAK" in text for text in texts)
        assert "SEENa" in doc.content and any("SEENa" in passage for passage in passages)
        assert HIDDEN in doc.warnings
