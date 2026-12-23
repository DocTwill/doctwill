"""What a slide of a binary deck (.ppt, .pps) gives stands in the order in which one reads it: its texts, tables,
WordArt, the names of its objects and the signs of its pictures. The rules are those of PPTX slides."""

import struct
import time

import doctwill
import pytest
from test_hidden_pictures import ppt_holder, ppt_record
from test_metafile_text import ppt_picture_shape
from test_ppt_hidden_shapes import FHIDDEN, FLAGS, build_deck, chars, fopt, text_header
from test_ppt_outline import ppt_table_group
from test_ppt_picture_places import png

TITLE, OTHER = 0, 4
FLOW, UPRIGHT = 0x0088, 1
# Left, top, width and height on a slide of 5760 by 4320.
SIZE = (5760, 4320)
HEAD = (300, 200, 5000, 500)
LEFT, RIGHT = (300, 1200, 2400, 2200), (3000, 1200, 2400, 2200)
BELOW = (300, 3700, 5000, 400)
SIGN = "<!-- picture -->"


def anchor(place, inside=False):
    """The place of a shape on its slide, or `inside` a group."""
    left, top, width, height = place
    if inside:
        return ppt_record(0xF00F, struct.pack("<4i", left, top, left + width, top + height))
    return ppt_record(0xF010, struct.pack("<4h", top, left, left + width, top + height))


def form(kind=1, flags=0xA00):
    return ppt_record(0xF00A, struct.pack("<II", 1024, flags), instance=kind, version=2)


def text(words, place, kind=OTHER, props=(), inside=False):
    box = ppt_holder(0xF00D, text_header(kind), chars(words))
    return ppt_holder(0xF004, form(), *([fopt(props)] if props else ()), anchor(place, inside), box)


def group(place, inner, *members, props=()):
    """A group whose members count in the space `inner`: left, top, width and height."""
    left, top, width, height = inner
    space = ppt_record(0xF009, struct.pack("<4i", left, top, left + width, top + height), version=1)
    own = [fopt(props)] if props else []
    return ppt_holder(0xF003, ppt_holder(0xF004, space, form(0, 0x201), *own, anchor(place)), *members)


def picture(place, number=1, *more):
    left, top, width, height = place
    return ppt_picture_shape(number, *more, anchor=(top, left, left + width, top + height))


def wordart(words, place, props=()):
    data = (words + "\0").encode("utf-16-le")
    entries = sorted([(0xC0C0, len(data)), (0x00FF, 0x4000_4000), *props], key=lambda each: each[0] & 0x3FFF)
    table = b"".join(struct.pack("<HI", *each) for each in entries) + data
    return ppt_holder(
        0xF004, form(136), ppt_record(0xF00B, table, instance=len(entries), version=3), anchor(place)
    )


def embedded(place):
    """The shape of the worksheet that the list of the deck has as number 7."""
    reference = ppt_holder(0xF011, ppt_record(0x0BC1, struct.pack("<I", 7)))
    return ppt_holder(0xF004, form(75), anchor(place), reference)


def deck(*slides, **more):
    first, *others = map(list, slides)
    return build_deck(slide_shapes=first, more_slides=tuple(others), size=SIZE, **more)


def lines(*shapes, **more):
    content = doctwill.load_bytes("a.ppt", deck(shapes, **more)).content
    return [line for line in content.splitlines() if line]


LOWER = (300, 1900, 2400, 400)
READ_BY_PLACE = {
    "the head drawn last": (
        [text("Body", LEFT), text("Head", HEAD)],
        ["Head", "Body"],
    ),
    "the right column drawn first": (
        [text("Right", RIGHT), text("Left", LEFT), text("Head", HEAD)],
        ["Head", "Left", "Right"],
    ),
    "a title is the first, wherever it stands": (
        [text("Above", HEAD), text("Title", LEFT, TITLE)],
        ["## Title", "Above"],
    ),
    # The lower member of the group stands above the text on the right only in the space of the group.
    "a group is one shape with a space of its own": (
        [
            text("Below", BELOW),
            group(
                LEFT,
                (0, 0, 100, 100),
                text("Lower", (0, 50, 100, 40), inside=True),
                text("Upper", (0, 0, 100, 40), inside=True),
            ),
            text("Right", RIGHT),
        ],
        ["Upper", "Lower", "Right", "Below"],
    ),
    "the order of the file where the places agree": (
        [text("Head", HEAD), text("Left", LEFT), text("Right", RIGHT), text("Below", BELOW)],
        ["Head", "Left", "Right", "Below"],
    ),
}


@pytest.mark.parametrize("name", READ_BY_PLACE)
def test_the_shapes_of_a_slide_come_by_their_places(name):
    shapes, wanted = READ_BY_PLACE[name]
    assert lines(*shapes) == wanted


def test_a_table_keeps_the_order_of_its_cells_between_the_texts():
    # The cells stand in the space of their group. By the places of the slide the second row would come first.
    cells = [
        ((0, 0, 100, 50), "a"),
        ((100, 0, 200, 50), "b"),
        ((0, 50, 100, 100), "1"),
        ((100, 50, 200, 100), "2"),
    ]
    table = ppt_table_group(cells)
    # The first shape of the group says where it stands.
    head = ppt_record(0xF00A, struct.pack("<II", 2000, 1), instance=0, version=2)
    space = ppt_record(0xF009, struct.pack("<4i", 0, 0, 200, 100), version=1)
    old = ppt_holder(0xF004, head, ppt_record(0xF122, struct.pack("<HI", 0x039F, 1), instance=1, version=3))
    new = ppt_holder(0xF004, space, old[8:], anchor(LEFT))
    members = table[8:].replace(old, new)
    assert members != table[8:]
    said = lines(text("Below", BELOW), ppt_holder(0xF003, members), text("Head", HEAD))
    assert said == ["Head", "| a | b |", "| --- | --- |", "| 1 | 2 |", "Below"]


def test_pictures_wordart_and_objects_stand_at_their_places(tmp_path):
    shapes = [
        text("Below", BELOW),
        wordart("Curved", (3000, 2400, 2400, 900)),
        embedded((3000, 1200, 2400, 900)),
        picture(LEFT),
        text("Head", HEAD),
    ]
    data = deck(shapes, pictures=[png("red")])
    path = tmp_path / "a.ppt"
    path.write_bytes(data)
    name = "<!-- picture: Embedded Microsoft Excel worksheet -->"
    said = [line for line in doctwill.load(path).content.splitlines() if line]
    assert said == ["Head", SIGN, name, "Curved", "Below"]
    # Whoever takes the pictures finds them at the same places.
    doc = doctwill.load(path, extract_images=True)
    assert len(doc.images) == 1 and doc.content.index("Head") < doc.content.index("Curved")
    (item,) = doctwill.ingest(path)
    assert all(SIGN not in unit["text"] for unit in item.chunks)
    assert any("Pictures on slide 1 were not read" in each for each in item.warnings)


def test_only_a_picture_that_one_sees_and_misses_gets_a_sign():
    pictures = [png("red"), png("green"), png("blue")]
    logo = picture((4800, 100, 900, 800), 2)
    slides = [
        [text("One", HEAD), logo, picture(LEFT, 1, (FLAGS, FHIDDEN))],
        [text("Two", HEAD), logo, picture((300, 1200, 500, 500), 3)],
        [text("Three", HEAD), logo, picture(LEFT, 3)],
        [text("Four", HEAD), logo],
    ]
    content = doctwill.load_bytes("a.ppt", deck(*slides, pictures=pictures)).content
    # The logo is on all slides, the first picture is hidden, and the second is too small.
    assert [line for line in content.splitlines() if line] == ["One", "Two", "Three", SIGN, "Four"]


def test_the_scripts_and_the_upright_lines_of_a_slide_say_from_which_side_one_reads():
    hebrew = [text("\u05e9\u05de\u05d0\u05dc", LEFT), text("\u05d9\u05de\u05d9\u05df", RIGHT)]
    assert lines(*hebrew) == ["\u05d9\u05de\u05d9\u05df", "\u05e9\u05de\u05d0\u05dc"]
    upright = [(FLOW, UPRIGHT)]
    japanese = [
        text("\u5de6\u306e\u6587", LEFT, props=upright),
        text("\u53f3\u306e\u6587", RIGHT, props=upright),
    ]
    assert lines(*japanese) == ["\u53f3\u306e\u6587", "\u5de6\u306e\u6587"]
    # Turned lines of European letters bear the same mark.
    turned = [text("Left", LEFT, props=upright), text("Right", RIGHT, props=upright)]
    assert lines(*turned) == ["Left", "Right"]


def test_very_many_tables_and_pictures_on_a_slide_take_no_time():
    cells = [
        ((0, 0, 100, 50), "a"),
        ((100, 0, 200, 50), "a"),
        ((0, 50, 100, 100), "a"),
        ((100, 50, 200, 100), "b"),
    ]
    texts = [text("a", (10 * (at % 500), 10 * (at // 500), 9, 6)) for at in range(12_000)]
    data = deck(texts + [ppt_table_group(cells)] * 6_000)
    began = time.perf_counter()
    doc = doctwill.load_bytes("a.ppt", data)
    assert doc.content.count("| a | b |") == 6_000 and time.perf_counter() - began < 3
