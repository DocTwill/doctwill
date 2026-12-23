"""The white letters of a drawing on a slide of a binary deck (.ppt, .pps). A table that came from Word is a
drawing without a ground of its own: on a dark slide its letters are white. The deck says what lies below it, by
the shapes drawn before it, those of the master and the ground of the slide. A word that shows holds SEEN, and
one that does not, or that nobody can be sure of, LEAK."""

import struct

import doctwill
import pytest
from test_hidden_pictures import ppt_holder, ppt_record
from test_metafile_text import WFONT, pack, wmf, wtext
from test_ppt_hidden_shapes import blip, build_deck, complex_fopt, entry, fopt
from test_ppt_order import SIZE, anchor, group
from test_ppt_picture_places import png
from test_ppt_titles import line, text

NOTE = "The text of a picture is not read: parts of it may be hidden."
PLACE, BESIDE = (600, 1200, 3000, 1500), (4000, 1200, 1500, 1500)
WHITE, BLACK, NAVY, GOLD = 0xFFFFFF, 0, 0x660000, 0x00CCFF
# What a slide takes from its master: its shapes, its colours, its ground.
SHAPES, COLOURS, GROUND = 1, 2, 4
KIND, COLOUR, OPACITY, BACK, SHADES, FLAGS = 0x0180, 0x0181, 0x0182, 0x0183, 0x0197, 0x01BF
FILE, PHOTO = 0x4104, (0x4186, 2)
FILLED, OPEN = 0x0010_0010, 0x0010_0000
SCHEME = 0x0800_0000
# "The colour of the fill, made darker".
DARKER = 0x1076_01F0


def drawing(words, colour=WHITE):
    """A WMF with these words in this colour, which paints no ground."""
    return wmf(*WFONT, (0x0102, pack("H", 1)), (0x0209, pack("I", colour)), wtext(10, 40, words.encode()))


def held(raw):
    """The record of a WMF in the Pictures stream."""
    head = pack("I4i2iIBB", len(raw), 0, 0, 320, 160, 320, 160, len(raw), 0xFE, 0xFE)
    return ppt_record(0xF01B, struct.pack("<16s", raw[-16:]) + head + raw, instance=0x216)


def named(record, at):
    """Its entry in the list of pictures."""
    fields = (3, 4, record[8:24], 0xFF, len(record), 1, at, 0)
    return ppt_record(0xF007, struct.pack("<BB16sH4I", *fields), instance=3, version=2)


def shape(place, *props, kind=1, flags=0xA00, data=b"", number=1024, inside=False):
    """A shape with these properties, and what PowerPoint adds to it."""
    own = ppt_record(0xF00A, struct.pack("<II", number, flags), instance=kind, version=2)
    parts = [own, *([fopt(sorted(props))] if props else ()), anchor(place, inside)]
    return ppt_holder(0xF004, *parts, *([ppt_holder(0xF011, data)] if data else ()))


def box(place, colour, *props):
    return shape(place, (COLOUR, colour), (FLAGS, FILLED), *props)


def picture(*props, place=PLACE, data=b""):
    return shape(place, (FILE, 1), *props, kind=75, data=data)


def ground(*props, more=b""):
    """The background of a slide, which stands beside the group of its shapes."""
    own = ppt_record(0xF00A, struct.pack("<II", 1025, 0xC00), instance=1, version=2)
    return ppt_holder(0x040C, ppt_holder(0xF002, ppt_holder(0xF004, own, fopt(sorted(props)), more)))


# A list of the colours between the two ends: how many, for how many there is room, and how long each is.
RAINBOW = complex_fopt(SHADES, struct.pack("<3H", 1, 1, 8) + struct.pack("<II", GOLD, 0x8000), 0xF121)


def plain(colour):
    return ground((COLOUR, colour), (FLAGS, FILLED))


def colours(ground=WHITE, text=BLACK):
    """The colours of a deck."""
    return ppt_record(0x07F0, struct.pack("<8I", ground, text, *[GOLD] * 6), instance=1)


def holder(kind):
    """That a shape is the placeholder for this."""
    return ppt_record(0x0BC3, struct.pack("<IBBH", 0, kind, 0, 0))


def deck(*shapes, below=None, scheme=None, takes=SHAPES | COLOURS | GROUND, words="SEEN", **more):
    """A slide with a title and these shapes. Picture 1 is a drawing with these words, and picture 2 a photo."""
    below = (plain(NAVY),) if below is None else below
    record, photo = held(drawing(words)), blip(png("white"))
    return build_deck(
        slide_shapes=[text((300, 200, 5000, 500), line("Yield", 40)), *shapes],
        follows_master=takes,
        styles=(scheme or colours(), *below),
        size=SIZE,
        pictures=(record, photo),
        listed=(named(record, 0), entry(photo, len(record))),
        **more,
    )


def everything(data, folder):
    """All that comes out of a deck, with and without its pictures."""
    path = folder / "deck.ppt"
    path.write_bytes(data)
    doc = doctwill.load(path)
    (whole,) = doctwill.ingest(path)
    texts = [doc.content, str(doc.to_dict()), *map(str, whole.records()), str(whole.hidden_content)]
    texts += [str(unit) for packet in whole.chunks for unit in packet.units]
    texts += [doctwill.load(path, extract_images=True).content, doctwill.convert(path, to="html")]
    return doc, texts


SEEN = {
    "a dark slide": lambda: deck(picture()),
    "a slide in the dark colour of its scheme": lambda: deck(
        picture(), below=(plain(SCHEME),), scheme=colours(NAVY, WHITE)
    ),
    "a change from dark to darker": lambda: deck(
        picture(), below=(ground((KIND, 7), (COLOUR, 0xFF6600), (BACK, DARKER), (FLAGS, FILLED)),)
    ),
    "a change between two dark colours": lambda: deck(
        picture(), below=(ground((KIND, 4), (COLOUR, NAVY), (BACK, BLACK), (FLAGS, FILLED)),)
    ),
    "a change with an empty list of other colours": lambda: deck(
        picture(), below=(ground((KIND, 7), (COLOUR, NAVY), (BACK, BLACK), (0xC197, 0), (FLAGS, FILLED)),)
    ),
    "a photo on which the deck writes in white": lambda: deck(
        picture(), below=(ground((KIND, 3), PHOTO, (FLAGS, FILLED)),), scheme=colours(NAVY, WHITE)
    ),
    "a dark box on a dark slide": lambda: deck(box((300, 900, 4000, 2500), 0x333333), picture()),
    "a light box beside it": lambda: deck(box(BESIDE, WHITE), picture()),
    "a light box of the master that the slide does not show": lambda: deck(
        picture(), master_shapes=[box(PLACE, WHITE)], takes=COLOURS | GROUND
    ),
    "a light place of the master for the texts of its slides": lambda: deck(
        picture(), master_shapes=[shape(PLACE, (COLOUR, WHITE), (FLAGS, FILLED), data=holder(2))]
    ),
    "an open box and a line below it": lambda: deck(
        shape(PLACE, (COLOUR, WHITE), (FLAGS, OPEN)), shape(PLACE, (COLOUR, WHITE), kind=20), picture()
    ),
    "a placeholder that is open on the master": lambda: deck(
        shape(PLACE, (0x0301, 77), data=holder(14)),
        picture(),
        master_shapes=[shape(PLACE, (COLOUR, WHITE), (FLAGS, OPEN), data=holder(2), number=77)],
    ),
    "a dark fill of its own on a light slide": lambda: deck(
        picture((COLOUR, NAVY), (FLAGS, FILLED)), below=(plain(WHITE),)
    ),
    "a dark fill of its own that one sees through, on a dark slide": lambda: deck(
        picture((COLOUR, NAVY), (OPACITY, 0x4000), (FLAGS, FILLED))
    ),
    "a dark ground of the slide itself": lambda: deck(
        shape(PLACE, (COLOUR, NAVY), (FLAGS, FILLED), flags=0xC00),
        picture(),
        below=(plain(WHITE),),
        takes=SHAPES | COLOURS,
    ),
}


@pytest.mark.parametrize("case", SEEN)
def test_white_letters_show_on_a_dark_ground(case, tmp_path):
    doc, texts = everything(SEEN[case](), tmp_path)
    assert doc.content == "## Yield\n\nSEEN"
    assert NOTE not in doc.warnings and "incomplete" not in doc.metadata
    assert sum("SEEN" in str(each) for each in texts) == len(texts) - 1


LEAK = {
    "a white slide": {"below": (plain(WHITE),)},
    "a slide that says nothing of its ground": {"below": ()},
    "a slide in the light colour of its scheme": {"below": (plain(SCHEME),)},
    "a colour in the middle": {"below": (plain(0x999999),)},
    "a number that the scheme does not have": {"below": (plain(SCHEME | 9),), "scheme": colours(NAVY, WHITE)},
    "a change from dark to white": {
        "below": (ground((KIND, 7), (COLOUR, NAVY), (BACK, WHITE), (FLAGS, FILLED)),)
    },
    "a change over other colours": {
        "below": (ground((KIND, 7), (COLOUR, NAVY), (BACK, BLACK), (FLAGS, FILLED), more=RAINBOW),)
    },
    "a dark ground that one sees through": {
        "below": (ground((KIND, 0), (COLOUR, NAVY), (OPACITY, 0x4000), (FLAGS, FILLED)),)
    },
    "a photo on which the deck writes in black": {
        "below": (ground((KIND, 3), PHOTO, (FLAGS, FILLED)),),
    },
    "a light ground of the slide itself": {
        "shapes": [shape(PLACE, (COLOUR, WHITE), (FLAGS, FILLED), flags=0xC00)],
        "takes": SHAPES | COLOURS,
    },
    "a white box below it": {"shapes": [box((300, 900, 4000, 2500), WHITE)]},
    "a mirrored white box": {"shapes": [box((4300, 3400, -4000, -2500), WHITE)]},
    "a box that says no colour": {"shapes": [shape(PLACE, (FLAGS, FILLED))]},
    "a box that says nothing": {"shapes": [shape(PLACE)]},
    "a white box in a group": {
        "shapes": [
            group((300, 900, 4000, 2500), (0, 0, 9, 9), shape((0, 0, 9, 9), (COLOUR, WHITE), inside=True))
        ]
    },
    "a turned box": {"shapes": [box(BESIDE, WHITE, (0x0004, 45 << 16))]},
    "a photo below it": {"shapes": [shape(PLACE, (FILE, 2), kind=75)]},
    "a white line as broad as a word": {
        "shapes": [shape(PLACE, (0x01C0, WHITE), (0x01CB, 1_270_000), (0x01FF, 0x0008_0008), kind=20)]
    },
    "a white panel of the master": {"master_shapes": [box(PLACE, WHITE)]},
    "a placeholder that is white on the master": {
        "shapes": [shape(PLACE, (0x0301, 77), data=holder(14))],
        "master_shapes": [shape(BESIDE, (COLOUR, WHITE), (FLAGS, FILLED), data=holder(2), number=77)],
    },
}


@pytest.mark.parametrize("case", LEAK)
def test_white_letters_stay_out_where_the_ground_may_be_light(case, tmp_path):
    more = dict(LEAK[case])
    doc, texts = everything(deck(*more.pop("shapes", ()), picture(), words="LEAK", **more), tmp_path)
    assert "LEAK" not in "".join(map(str, texts))
    assert NOTE in doc.warnings or "Left out" in "".join(doc.warnings)
    assert doc.metadata["incomplete"]


OWN = {
    "a white fill": lambda: deck(picture((COLOUR, WHITE), (FLAGS, FILLED)), words="LEAK"),
    "a dark fill that one sees through": lambda: deck(
        picture((COLOUR, NAVY), (OPACITY, 0x4000), (FLAGS, FILLED)), words="LEAK", below=(plain(WHITE),)
    ),
    "other colours": lambda: deck(picture(data=ppt_record(0x0FE7, b"")), words="LEAK"),
}


@pytest.mark.parametrize("case", OWN)
def test_a_picture_with_a_light_fill_or_other_colours_stays_out(case, tmp_path):
    doc, texts = everything(OWN[case](), tmp_path)
    assert "LEAK" not in "".join(map(str, texts)) and NOTE in doc.warnings


@pytest.mark.parametrize("dark", [0, 1])
def test_a_drawing_gives_its_words_on_the_slide_that_shows_them(dark, tmp_path):
    light = [box((300, 900, 4000, 2500), WHITE), picture()]
    second = text((300, 200, 5000, 500), line("Again", 40))
    if dark:
        data = deck(*light, more_slides=([second, picture()],))
    else:
        data = deck(picture(), more_slides=([second, *light],))
    doc, _ = everything(data, tmp_path)
    texts = [(block["source"]["slide"], doc.content[block["start"] : block["end"]]) for block in doc.blocks]
    assert [slide for slide, said in texts if "SEEN" in said] == [dark + 1]
    assert doc.warnings == [] and "incomplete" not in doc.metadata


def test_dark_letters_stay_as_they_are(tmp_path):
    record = held(drawing("SEEN", BLACK))
    shapes = [text((300, 200, 5000, 500), line("Yield", 40)), picture()]
    for below in (plain(WHITE), plain(NAVY)):
        data = build_deck(
            slide_shapes=shapes,
            follows_master=SHAPES | COLOURS | GROUND,
            styles=(colours(), below),
            size=SIZE,
            pictures=(record,),
            listed=(named(record, 0),),
        )
        assert everything(data, tmp_path)[0].content == "## Yield\n\nSEEN"
