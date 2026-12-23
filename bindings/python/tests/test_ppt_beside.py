"""Words of a PPT that stand wholly beside its slides, where templates keep what they say to their users."""

import struct

import doctwill
import pytest
from test_hidden_pictures import ppt_holder, ppt_record
from test_ppt_hidden_shapes import build_deck, chars, text_header, told
from test_ppt_order import SIZE, anchor, group

WIDTH, HEIGHT = SIZE
NOTE = "Change the ground here"
INSIDE = (500, 1500, 2000, 500)
RIGHT = (WIDTH + 50, 100, 2400, 900)


def shape(words, place, number=7, data=(), inside=False):
    """A text box whose number an animation can name, with `data` that PowerPoint adds."""
    own = ppt_record(0xF00A, struct.pack("<II", number, 0xA00), instance=202, version=2)
    box = ppt_holder(0xF00D, text_header(4), chars(words))
    more = [ppt_holder(0xF011, *data)] if data else []
    return ppt_holder(0xF004, own, anchor(place, inside), *more, box)


def placeholder(kind):
    return ppt_record(0x0BC3, struct.pack("<iBBH", -1, kind, 0, 0))


SEEN = shape("SEEN", INSIDE, 1)
ASIDE = {
    "on the right": shape(NOTE, RIGHT),
    "on the left": shape(NOTE, (-2500, 100, 2400, 900)),
    "above": shape(NOTE, (100, -950, 2400, 900)),
    "below": shape(NOTE, (100, HEIGHT + 50, 2400, 900)),
    "a group": group(
        RIGHT,
        (0, 0, 100, 50),
        shape(NOTE, (0, 0, 50, 50), inside=True),
        shape("and there", (50, 0, 50, 50), inside=True),
    ),
}


@pytest.mark.parametrize("where", ["slide", "master"])
@pytest.mark.parametrize("case", sorted(ASIDE))
def test_words_beside_the_slides_stay_out(tmp_path, where, case):
    shapes = {"slide": [SEEN], "master": []}
    shapes[where].append(ASIDE[case])
    data = build_deck(slide_shapes=shapes["slide"], master_shapes=shapes["master"], size=SIZE)
    doc, everything = told(tmp_path, data)
    assert doc.content.split() == ["SEEN"] and "ground" not in everything and not doc.warnings
    assert doc.metadata["hidden_content"] == {"shapes": 1}


def timed(*numbers):
    """What an animation of a slide says: it names shapes by their numbers."""
    named = [ppt_record(0x2AFB, struct.pack("<5I", 0, 1, number, 0, 0)) for number in numbers]
    blob = ppt_record(0x138B, ppt_holder(0xF144, ppt_holder(0x2B00, *named)))
    return ppt_holder(0x1388, ppt_holder(0x138A, ppt_record(0x0FBA, "___PPT10".encode("utf-16-le")), blob))


STAYS = {
    "in part on the slide": [shape(NOTE, (WIDTH - 10, 100, 2400, 900))],
    "words that hang into it": [shape(NOTE + " and more" * 40, (100, -400, 900, 300))],
    "a title": [shape(NOTE, RIGHT, data=[placeholder(0x0D)])],
    "a shape that moves by itself": [shape(NOTE, RIGHT, data=[ppt_holder(0x1014)])],
    "a shape that an animation names": [shape(NOTE, RIGHT, 9), timed(9)],
}


@pytest.mark.parametrize("case", sorted(STAYS))
def test_words_that_may_show_stay(tmp_path, case):
    doc, _ = told(tmp_path, build_deck(slide_shapes=[SEEN, *STAYS[case]], size=SIZE))
    assert "SEEN" in doc.content and NOTE in doc.content and "hidden_content" not in doc.metadata


def test_an_animation_of_other_shapes_brings_nothing_in(tmp_path):
    shapes = [SEEN, shape(NOTE, RIGHT, 9), timed(8, 1)]
    doc, everything = told(tmp_path, build_deck(slide_shapes=shapes, size=SIZE))
    assert "ground" not in everything and doc.metadata["hidden_content"] == {"shapes": 1}


def test_nobody_knows_what_stands_beside_slides_of_no_size(tmp_path):
    doc, _ = told(tmp_path, build_deck(slide_shapes=[SEEN, shape(NOTE, RIGHT)]))
    assert NOTE in doc.content


def test_many_shapes_beside_a_slide_take_bounded_time(tmp_path):
    many = [shape(NOTE, RIGHT, number) for number in range(10, 3000)]
    path = tmp_path / "a.ppt"
    path.write_bytes(build_deck(slide_shapes=[SEEN, *many, timed(*range(5000, 9000))], size=SIZE))
    doc = doctwill.load(path)
    assert doc.content.split() == ["SEEN"] and doc.metadata["hidden_content"] == {"shapes": len(many)}
