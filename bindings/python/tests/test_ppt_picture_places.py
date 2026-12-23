"""The pictures of binary PowerPoint decks (.ppt, .pps) stand on the slides that name them.

A shape names its picture by a number in the list of the document, and an entry of the list says where
the picture stands in the Pictures stream. Neither need be in the order of the slides."""

import base64
import io
import json
import struct

import doctwill
import pytest
from test_hidden_pictures import ppt_holder, ppt_record
from test_metafile_text import emf, font, ppt_emf_blip, ppt_picture_shape, run
from test_ppt_hidden_shapes import FHIDDEN, FLAGS, blip, build_deck, entry, text_shape

FILL, FILL_TYPE, FILL_FLAGS = 0x4186, 0x0180, 0x01BF
COLOURS = {"red": (255, 0, 0), "green": (0, 128, 0), "blue": (0, 0, 255), "black": (0, 0, 0)}


def png(colour, width=40):
    image = pytest.importorskip("PIL.Image")
    image.new("RGB", (width, 30), colour).save(out := io.BytesIO(), format="PNG")
    return out.getvalue()


def shown(doc):
    """The slide, or the word `document`, and the colour of a picture, for each place that shows one."""
    image = pytest.importorskip("PIL.Image")
    out = []
    for each in doc.images:
        pixel = image.open(io.BytesIO(base64.b64decode(each["data"]))).convert("RGB").getpixel((5, 5))
        colour = next(name for name, value in COLOURS.items() if value == pixel)
        out += [(place["source"].get("slide") or place["source"]["type"], colour) for place in each["places"]]
    return sorted(out, key=lambda place: (place[0] == "document", place))


def load(data, **options):
    return doctwill.load_bytes("deck.ppt", data, extract_images=True, **options)


def words(text):
    """The record of a metafile that draws `text`."""
    name = text.encode().ljust(16, b".")[:16]
    return ppt_emf_blip(emf(font(1, 20), run(10, 40, text)), uid=name)


def filled(number, *more, kind=3, flags=None, background=False, anchor=(10, 10, 400, 300)):
    """A shape that a picture fills."""
    properties = [(FILL_TYPE, kind), (FILL, number)] + ([(FILL_FLAGS, flags)] if flags else []) + list(more)
    table = b"".join(struct.pack("<HI", *each) for each in properties)
    parts = [
        ppt_record(0xF00A, struct.pack("<II", 1024, 0xC00 if background else 0xA00), instance=1, version=2),
        ppt_record(0xF00B, table, instance=len(properties), version=3),
    ]
    if not background:
        parts.append(ppt_record(0xF010, struct.pack("<hhhh", *anchor)))
    return ppt_holder(0xF004, *parts)


def listed(records, order):
    """The entries of a list that names the records in another order."""
    return [entry(records[at], sum(map(len, records[:at]))) for at in order]


def test_each_slide_gets_the_pictures_that_the_list_of_the_deck_names():
    records = [blip(png(colour)) for colour in ("red", "green", "blue")]
    slides = [[text_shape(f"Slide {n}"), ppt_picture_shape(n)] for n in (1, 2, 3)]
    # One picture stands on two slides.
    slides.append([text_shape("Slide 4"), ppt_picture_shape(3), ppt_picture_shape(1)])
    data = build_deck(
        slide_shapes=slides[0], more_slides=slides[1:], pictures=records, listed=listed(records, [2, 0, 1])
    )
    doc = load(data)
    assert shown(doc) == [(1, "blue"), (2, "red"), (3, "green"), (4, "blue"), (4, "green")]
    # Each of them is there once.
    assert len(doc.images) == 3
    assert not doc.warnings and "hidden_content" not in doc.metadata


def test_the_words_of_a_metafile_stand_on_its_slide(tmp_path):
    records = [words(each) for each in ("SEENthree", "SEENone", "SEENtwo")]
    slides = [[text_shape(f"Slide {n}"), ppt_picture_shape(n)] for n in (1, 2, 3)]
    data = build_deck(
        slide_shapes=slides[0], more_slides=slides[1:], pictures=records, listed=listed(records, [1, 2, 0])
    )
    path = tmp_path / "deck.ppt"
    path.write_bytes(data)
    doc = doctwill.load(str(path))
    said = {b["source"]["slide"]: doc.content[b["start"] : b["end"]] for b in doc.to_dict()["blocks"]}
    assert said == {1: "SEENone", 2: "SEENtwo", 3: "SEENthree"}
    for unit in next(iter(doctwill.ingest(str(path)))).chunks:
        assert [n for n in ("one", "two", "three") if f"SEEN{n}" in unit["text"]]
    chunks = doctwill.convert(str(path), to="chunks")
    assert all(word in json.dumps(chunks, default=str) for word in ("SEENone", "SEENtwo", "SEENthree"))


def test_a_picture_that_fills_a_shape_stands_on_its_slide_if_it_shows():
    pictures = [png(colour) for colour in ("red", "green", "blue", "black")]
    slides = [
        [text_shape("Slide 1"), filled(1), filled(1)],
        # A pattern is no picture, one that is switched off does not show, nor one that has no size.
        [
            text_shape("Slide 2"),
            filled(4, kind=1),
            filled(4, flags=0x0010_0000),
            filled(4, anchor=(9, 9, 9, 9)),
        ],
        [text_shape("Slide 3"), filled(2, kind=2, flags=0x0010_0010), filled(4, (FLAGS, FHIDDEN))],
        [text_shape("Slide 4"), filled(3, background=True)],
        [text_shape("Slide 5")],
    ]
    data = build_deck(slide_shapes=slides[0], more_slides=slides[1:], pictures=pictures)
    doc = load(data)
    assert shown(doc) == [(1, "red"), (3, "green"), (4, "blue")]
    assert doc.metadata["hidden_content"] == {"pictures": 1} and not doc.warnings


def test_the_pictures_of_a_master_come_once_for_the_whole_deck(tmp_path):
    slides = [[text_shape("Slide 1")], [text_shape("Slide 2"), ppt_picture_shape(2)], [text_shape("Slide 3")]]
    master = [ppt_picture_shape(1), ppt_picture_shape(2), filled(3, background=True)]
    pictures = [png("red"), png("green"), png("blue")]
    deck = {"slide_shapes": slides[0], "more_slides": slides[1:], "master_shapes": master}
    # The second picture stands on a slide as well. No slide shows the background of the master.
    doc = load(build_deck(**deck, pictures=pictures))
    assert shown(doc) == [(2, "green"), ("document", "red")]
    assert doc.metadata["slide_count"] == 3 and not doc.warnings
    data = build_deck(**deck, pictures=[words(f"SEEN{n}") for n in ("one", "two")] + [words("LEAKground")])
    doc = doctwill.load_bytes("deck.ppt", data)
    assert "LEAK" not in doc.content and doc.content.index("SEENtwo") < doc.content.index("SEENone")
    last = doc.to_dict()["blocks"][-1]
    assert last["source"] == {"type": "document"} and doc.content[last["start"] :].strip() == "SEENone"
    # Slides that do not follow the master show none of it.
    doc = load(build_deck(**deck, pictures=pictures, follows_master=False))
    assert shown(doc) == [(2, "green")]


def test_a_deleted_picture_does_not_come_back(tmp_path):
    slides = [[text_shape("Slide 1"), ppt_picture_shape(2)], [text_shape("Slide 2")]]
    data = build_deck(slide_shapes=slides[0], more_slides=slides[1:], pictures=[png("red"), png("green")])
    doc = load(data)
    assert shown(doc) == [(1, "green")] and not doc.warnings
    data = build_deck(
        slide_shapes=slides[0], more_slides=slides[1:], pictures=[words("LEAKold"), words("SEENnew")]
    )
    path = tmp_path / "deck.ppt"
    path.write_bytes(data)
    found = [doctwill.load(str(path)).content, doctwill.convert(str(path), to="chunks")]
    found += [each.chunks for each in doctwill.ingest(str(path))]
    everything = json.dumps(found, default=str)
    assert "LEAK" not in everything and "SEENnew" in everything


def test_what_the_library_cannot_read_moves_no_other_picture():
    red, green, blue = (blip(png(colour)) for colour in ("red", "green", "blue"))
    # A record that is no picture, a picture of a kind that is not read, and a metafile that is damaged.
    other = ppt_record(0x7FFE, bytes(40))
    bad = bytearray(words("SEENbad"))
    bad[8 + 16 + 32] = 0  # Compressed, says the header, but it is not.
    records = [other, bytes(bad), red, green, other, blue]
    slides = [[text_shape(f"Slide {n}"), ppt_picture_shape(n)] for n in (1, 2, 3, 4)]
    data = build_deck(
        slide_shapes=slides[0], more_slides=slides[1:], pictures=records, listed=listed(records, [5, 2, 3, 1])
    )
    doc = load(data)
    assert shown(doc) == [(1, "blue"), (2, "red"), (3, "green")]
    assert doc.warnings == ["Left out a picture: a shape names it, but it cannot be read."]
    assert doc.metadata["incomplete"] is True


def test_a_picture_that_is_not_found_for_certain_is_left_out_with_a_notice():
    red, green = blip(png("red")), blip(png("green", 600))
    records = [red, green]
    odd = [
        entry(red, 0),
        # Behind the stream, inside a picture, at another picture than the entry describes, nowhere.
        entry(green, 1 << 20),
        entry(green, len(red) + 30),
        entry(green, 0),
        entry(green, len(red), size=0),
        # Where one of its size and its digest is wrong, the other tells the picture.
        entry(green, len(red), name=bytes(16)),
        entry(green, len(red), size=7),
    ]
    # The last shape names a picture behind the end of the list.
    slides = [[text_shape(f"Slide {n}"), ppt_picture_shape(n)] for n in range(1, 9)]
    data = build_deck(slide_shapes=slides[0], more_slides=slides[1:], pictures=records, listed=odd)
    doc = load(data)
    assert shown(doc) == [(1, "red"), (6, "green"), (7, "green")]
    assert doc.warnings == ["Left out 5 pictures: shapes name them, but they cannot be read."]
    # A deck that was saved and has no list names no picture for certain.
    doc = load(build_deck(slide_shapes=slides[0], pictures=records, listed=()))
    assert shown(doc) == [] and doc.metadata["incomplete"] is True and len(doc.warnings) == 1


def test_a_picture_that_a_walk_through_the_stream_does_not_reach_is_read_at_its_place():
    red, green = blip(png("red")), blip(png("green"))
    # The first record claims the whole stream.
    first = struct.pack("<HHI", 0x6E00, 0xF01E, 1 << 20)
    data = build_deck(
        slide_shapes=[text_shape("Slide 1"), ppt_picture_shape(1)],
        more_slides=[[text_shape("Slide 2"), ppt_picture_shape(2)]],
        pictures=[first, green, red],
        listed=[entry(red, 8 + len(green)), entry(green, 8)],
    )
    doc = load(data)
    assert shown(doc) == [(1, "red"), (2, "green")] and not doc.warnings


def test_a_hidden_slide_keeps_its_pictures_and_the_others_theirs():
    records = [blip(png(colour)) for colour in ("red", "green", "blue")]
    slides = [[text_shape(f"Slide {n}"), ppt_picture_shape(n)] for n in (1, 2, 3)]
    slides[1].append(filled(2))
    data = build_deck(
        slide_shapes=slides[0], more_slides=slides[1:], pictures=records, listed=listed(records, [1, 0, 2])
    )
    doc = load(hide_second(data))
    assert shown(doc) == [(1, "green"), (3, "blue")]
    assert doc.metadata["hidden_content"] == {"slides": 1} and not doc.warnings


def hide_second(data):
    """The deck with its second slide hidden: the spare record behind its shapes gives way."""
    spare = ppt_record(0x07F0, bytes(32), instance=1)
    at = data.index(spare, data.index(spare) + 1)
    info = ppt_record(0x03F9, bytes(10) + struct.pack("<H", 4) + bytes(4))
    rest = ppt_record(0x7FFF, bytes(len(spare) - len(info) - 8))
    return data[:at] + info + rest + data[at + len(spare) :]
