"""The two descriptions in a dual EMF can share text on a coloured shape."""

import pytest
from test_metafile_sight import CLEAR, DUAL, WHITE, box, check, clip, ink, pack, plus, run, step

LIGHT = ink(0xFFFFFF)
BLUE = 0xFF1236B0
GET_DC = step(0x4004)


def fill(area=(0, 0, 116, 80), colour=BLUE, *, brush=False, short=False, oval=False):
    flags = (0 if brush else 0x8000) | (0x4000 if short else 0)
    data = pack("I", colour)
    if not oval:
        data += pack("I", 1)
    data += pack("4h" if short else "4f", *area)
    return step(0x400E if oval else 0x400A, flags, data)


def label(text, left=16, colour=0xFFFFFFFF):
    value = text.encode("utf-16-le")
    data = pack("3I4f", colour, 0xFFFFFFFF, len(text), left, 16, 80, 50) + value
    return step(0x401C, 0x8003, data + bytes(-len(data) % 4))


def face():
    data = pack("If4I", 0xDBC01002, 20, 2, 0, 0, 4) + "Sans".encode("utf-16-le")
    return step(0x4008, 0x603, data)


@pytest.mark.parametrize("short", [True, False])
@pytest.mark.parametrize("brush", [True, False])
def test_white_words_on_the_box_of_the_other_description(tmp_path, brush, short):
    records = [DUAL, CLEAR, LIGHT]
    if brush:
        records += [plus(step(0x4008, 0x107, pack("3I", 0xDBC01002, 0, BLUE)))]
    records.extend([plus(fill(colour=7 if brush else BLUE, brush=brush, short=short), GET_DC)])
    check([*records, run(20, 28, "SEENa"), run(192, 28, "LEAKa")], tmp_path)


def test_box_painted_as_a_path(tmp_path):
    corners = pack("8f", 0, 0, 130, 0, 130, 90, 0, 90)
    path = pack("III", 0xDBC01002, 4, 0) + corners + bytes([0, 1, 1, 0x81])
    a = plus(step(0x4008, 0x0305, path), step(0x4014, 0x8005, pack("I", BLUE)), GET_DC)
    check([DUAL, CLEAR, LIGHT, a, run(20, 28, "SEENd")], tmp_path)


def test_light_words_also_drawn_as_a_string(tmp_path):
    a = plus(face(), fill(), label("SEENb"))
    doc = check([DUAL, CLEAR, LIGHT, a, run(20, 28, "SEENb"), run(20, 53, "LEAKa")], tmp_path)
    assert doc.content.count("SEENb") == 1


def test_ellipse_and_saved_transform(tmp_path):
    save = step(0x4025, 0, pack("I", 42))
    shift = step(0x402D, 0, pack("2f", 128, 0))
    back = step(0x4026, 0, pack("I", 42))
    a = plus(save, shift, fill(oval=True), back, GET_DC)
    check([DUAL, CLEAR, LIGHT, a, run(158, 29, "SEENc"), run(16, 28, "LEAKa")], tmp_path)


@pytest.mark.parametrize(
    "records",
    [
        [plus(fill())],  # No evidence of this word in the other description.
        [plus(fill((0, 0, 40, 80)), GET_DC)],
        [plus(fill(colour=0xFFFFFFFF), GET_DC)],
        [plus(fill(colour=0x01000000), GET_DC)],
        [plus(fill(), fill(colour=0xFFFFFFFF), GET_DC)],
        [plus(fill(), GET_DC), box(0, 0, 116, 80, WHITE)],
        [clip(0, 0, 12, 10), plus(fill(), GET_DC)],
        [plus(step(0x4032, 0, pack("4f", 0, 0, 10, 10)), fill(), step(0x4031), GET_DC)],
        [plus(fill(oval=True, area=(0, 0, 70, 140)), GET_DC)],
        [plus(fill(), face(), label("other"))],
        [plus(fill(), GET_DC, step(0x402B))],
        [plus(fill(), GET_DC), plus(step(0x4002))],
        [plus(fill(brush=True, colour=4), GET_DC)],
        [plus(fill(), face(), label("LEAKa", left=196))],
        [plus(fill(), face(), label("LEAKa", colour=BLUE))],
        [plus(fill(), face(), label("LEAKa", colour=0x00FFFFFF))],
        [plus(fill(), face(), label("LEAKa"), fill(colour=0xFF000000))],
        [plus(fill(), step(0x4008, 0x107, bytes(2)), GET_DC)],
    ],
)
def test_a_shape_alone_is_no_evidence(tmp_path, records):
    check([DUAL, CLEAR, LIGHT, *records, run(20, 28, "LEAKa")], tmp_path)


@pytest.mark.parametrize("cover", [box(0, 0, 116, 80, WHITE), plus(fill()), plus(step(0x401A))])
def test_new_ink_over_the_letters_still_hides_them(tmp_path, cover):
    check([DUAL, CLEAR, LIGHT, plus(fill(), GET_DC), run(20, 28, "LEAKb"), cover], tmp_path)
