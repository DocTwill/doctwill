"""A clipped mark away from a PDF label, and similar pictures that hide letters."""

import struct

import doctwill
import pytest
from test_metafile_sight import (
    AND,
    BEGIN,
    BLACK,
    CLOSE,
    COPY,
    END,
    FONT,
    WHITE,
    deck,
    dib,
    everything,
    move,
    path_clip,
    pen,
    polyline,
    region,
    stock,
)
from test_metafile_text import HIDDEN, box, clip, edited, emf, emr, multiformats, pack, run
from test_pdf_order import page

# Hand-drawn capitals on a ten-unit advance. The origin is the top
# left of each letter, and the baseline lies fourteen units below it.
CAPITALS = {
    "L": [(1, 0), (3, 0), (3, 12), (9, 12), (9, 14), (1, 14)],
    "I": [
        (1, 0),
        (9, 0),
        (9, 2),
        (6, 2),
        (6, 12),
        (9, 12),
        (9, 14),
        (1, 14),
        (1, 12),
        (4, 12),
        (4, 2),
        (1, 2),
    ],
    "F": [(1, 0), (9, 0), (9, 2), (3, 2), (3, 6), (8, 6), (8, 8), (3, 8), (3, 14), (1, 14)],
    "E": [(1, 0), (9, 0), (9, 2), (3, 2), (3, 6), (8, 6), (8, 8), (3, 8), (3, 12), (9, 12), (9, 14), (1, 14)],
}


def figure(points, scale):
    start, *rest = [(x * scale, y * scale) for x, y in points]
    return move(*start) + polyline(89, *rest) + CLOSE


def filled(points, scale, kind=62):
    return BEGIN + figure(points, scale) + END + emr(kind, pack("4i", 0, 0, 319, 159))


def ring(x, scale):
    def oval(w, h):
        curve = [
            (w, -h),
            (w, -h),
            (w, 0),
            (w, h),
            (w, h),
            (0, h),
            (-w, h),
            (-w, h),
            (-w, 0),
            (-w, -h),
            (-w, -h),
            (0, -h),
        ]
        start = move((x + 5) * scale, (53 - h) * scale)
        return start + polyline(88, *[((x + 5 + u) * scale, (53 + v) * scale) for u, v in curve]) + CLOSE

    return BEGIN + oval(4, 7) + oval(2, 5) + END + emr(62, pack("4i", 0, 0, 319, 159))


def decoration(scale, mode, curved, near=False):
    # The small symbol crosses its own clipping boundary. It can be
    # beside the type, or on top of the letter at its second position.
    x, y = (56, 52) if near else (248, 116)
    shape = [(-6, -6), (6, -6), (6, 6), (-6, 6)]
    if curved:
        shape = [
            (0, -8),
            (3, -7),
            (6, -6),
            (7, -3),
            (8, 0),
            (7, 3),
            (6, 6),
            (3, 7),
            (0, 8),
            (-3, 7),
            (-6, 6),
            (-7, 3),
            (-8, 0),
            (-7, -3),
            (-6, -6),
            (-3, -7),
        ]
    contour = figure([(x + u, y + v) for u, v in shape], scale)
    mark = [(x - 8, y - 8), (x + 8, y - 8), (x + 8, y + 8), (x - 8, y + 8)]
    return path_clip(mode, contour) + filled(mark, scale, 63) + region(COPY)


def records(data):
    at = 0
    while at < len(data):
        size = struct.unpack_from("<I", data, at + 4)[0]
        assert 8 <= size <= len(data) - at
        yield data[at : at + size]
        at += size


def presentation(tmp_path, *, label="LIFE", scale=1, mode=COPY, curved=True, place=0, damage=None):
    start = 40
    stream = b"BT /F1 20 Tf 1 0 0 1 %d 100 Tm (%s) Tj ET" % (start, label.encode())
    pdf = page(tmp_path / "label.pdf", stream).read_bytes().replace(b"612 792", b"320 160")
    output = (0, 0, 260, 160) if damage == "extent" else (0, 0, 320, 160)
    comment = multiformats(pdf).replace(pack("4i", 0, 0, 300, 100), pack("4i", *output), 1)
    mapping = emr(17, pack("I", 8)) + emr(9, pack("ii", 320 * scale, 160 * scale))
    mapping += emr(11, pack("ii", 320, 160))
    full = path_clip(COPY, figure([(0, 0), (320, 0), (320, 160), (0, 160)], scale))
    extra = decoration(scale, mode, curved, damage == "overlap") + full
    draw = comment + mapping + stock(BLACK) + full
    if damage == "same ground":
        draw += filled([(20, 25), (120, 25), (120, 85), (20, 85)], scale)
    if damage == "permanent clip":
        draw += clip(0, 0, 55, 160) + emr(28)
    if damage == "large path":
        draw += BEGIN + move(245, 126) + polyline(89, *([(246, 126), (246, 127)] * 33000)) + END + emr(68)
    if damage == "shear":
        draw += emr(35, pack("6f", 1, 0.04, 0, 1, 0, 0))
    if damage == "native":
        draw += FONT + clip(0, 0, 80, 80) + run(142, 94, "HIDDEN") + region(COPY)
    for i, letter in enumerate(label):
        if i == place:
            draw += extra
        x = start + 10 * i
        if i == 1:
            if damage == "cut":
                draw += clip(0, 0, 54, 160)
            if damage == "missing":
                x += 110
            if damage == "same shape twice":
                x -= 10
            if damage == "same colour":
                draw += stock(WHITE)
            if damage == "unpainted":
                draw += BEGIN + figure([(x + u, 46 + v) for u, v in CAPITALS[letter]], scale) + END + emr(68)
                x += 110
        if damage == "blocks only":
            draw += filled([(x + 1, 46), (x + 9, 46), (x + 9, 60), (x + 1, 60)], scale)
        elif i == 1 and damage == "hairline":
            at = (x + 5) * scale
            draw += filled(
                [(at, 46 * scale), (at + 1, 46 * scale), (at + 1, 60 * scale), (at, 60 * scale)], 1
            )
        elif i == 1 and damage == "speck":
            # A retraced diagonal inflates the box of one small dot.
            draw += filled(
                [(x + 1, 46), (x + 2, 46), (x + 2, 47), (x + 1, 47), (x + 1, 46), (x + 9, 60), (x + 1, 46)],
                scale,
            )
        elif i == 1 and damage == "zero ink":
            draw += filled([(x + 1, 46), (x + 9, 60), (x + 1, 46)], scale)
        elif letter == "O":
            draw += ring(x, scale)
        else:
            draw += filled([(x + u, 46 + v) for u, v in CAPITALS[letter]], scale)
        if i == 1:
            draw += stock(BLACK) + region(COPY) + full
    if place == len(label):
        draw += extra
    if damage == "filled cover":
        draw += stock(WHITE) + filled([(50, 43), (62, 43), (62, 63), (50, 63)], scale)
    if damage == "box":
        draw += stock(WHITE) + box(40, 45, 84, 63)
    if damage == "bitmap":
        draw += dib(50, 45, 62, 62)
    if damage == "stroke":
        draw += emr(38, pack("IIiiI", 4, 0, 16, 0, 0xFFFFFF)) + stock(4)
        draw += BEGIN + move(40, 52) + polyline(89, (82, 52)) + END + emr(64, pack("4i", 0, 0, 319, 159))
    if damage == "duplicate":
        draw += filled([(51, 46), (59, 46), (59, 60), (51, 60)], scale)
    if damage in {"frame", "solid frame", "inner line", "thin border", "thick border"}:
        frame = figure([(22, 24), (110, 24), (110, 85), (22, 85)], scale)
        kind = 63 if damage == "solid frame" else 64
        if damage == "inner line":
            frame += move(22 * scale, 52 * scale) + polyline(89, (110 * scale, 52 * scale))
        if damage in {"thin border", "thick border"}:
            frame = figure([(36, 36), (84, 36), (84, 69), (36, 69)], scale)
            draw += pen(14 if damage == "thick border" else 1)
        draw += BEGIN + frame + END + emr(kind, pack("4i", 0, 0, 319, 159))
    if damage in {"neighbor", "near overlay"}:
        x = 83 if damage == "neighbor" else 75
        draw += stock(WHITE) + filled([(x, 46), (x + 8, 46), (x + 8, 60), (x, 60)], scale, 63)
    if damage in {"diagonal", "crossing"}:
        a, b = ((20, 64), (82, 5)) if damage == "diagonal" else ((20, 80), (92, 20))
        draw += (
            BEGIN
            + move(a[0] * scale, a[1] * scale)
            + polyline(89, (b[0] * scale, b[1] * scale))
            + END
            + emr(64, pack("4i", 0, 0, 319, 159))
        )
    data = deck(("emf", emf(*records(draw))))
    if damage == "crop":
        data = edited(
            data, "ppt/slides/slide1.xml", r'(<a:blip r:embed="[^"]+"\s*/>)', r'\1<a:srcRect l="25000"/>'
        )
    return data


@pytest.mark.parametrize("scale", [1, 3])
@pytest.mark.parametrize("mode", [COPY, AND])
@pytest.mark.parametrize("curved", [True, False])
@pytest.mark.parametrize("place", [0, 2, 4])
def test_an_independent_clipped_symbol_leaves_every_letter_visible(tmp_path, scale, mode, curved, place):
    data = presentation(tmp_path, scale=scale, mode=mode, curved=curved, place=place)
    doc, texts, records = everything(data, tmp_path)
    assert doc.content.strip("*") == "LIFE"
    assert not doc.warnings and not doc.metadata.get("incomplete")
    assert [r["model"] for r in doc.to_dict()["readings"]] == ["PDF in EMF"]
    assert records and all("LIFE" in text for text in texts)


@pytest.mark.parametrize("label", ["FOIL", "FOLIO"])
def test_curved_letter_paths_survive_a_separate_symbol_clip(tmp_path, label):
    data = presentation(tmp_path, label=label, scale=2, mode=AND, place=1)
    doc = doctwill.load_bytes("labels.pptx", data)
    assert doc.content.strip("*") == label and not doc.warnings
    assert doc.to_dict()["readings"][0]["model"] == "PDF in EMF"


@pytest.mark.parametrize(
    "damage",
    [
        "overlap",
        "cut",
        "missing",
        "same shape twice",
        "same colour",
        "unpainted",
        "filled cover",
        "box",
        "bitmap",
        "crop",
        "shear",
        "extent",
        "native",
        "blocks only",
        "zero ink",
        "stroke",
        "duplicate",
        "same ground",
        "permanent clip",
        "large path",
    ],
)
def test_an_ambiguous_or_hidden_letter_keeps_the_entire_preview_private(tmp_path, damage):
    data = presentation(tmp_path, damage=damage)
    doc, texts, _ = everything(data, tmp_path)
    assert not doc.content and not doc.to_dict().get("readings")
    assert all("LIFE" not in text and "HIDDEN" not in text for text in texts)
    assert HIDDEN in doc.warnings or any("may be hidden" in note for note in doc.warnings)
    assert doc.metadata["incomplete"]


@pytest.mark.parametrize("place", [2, 4])
def test_a_clipped_mark_can_still_hide_a_letter_that_was_painted_first(tmp_path, place):
    data = presentation(tmp_path, place=place, damage="overlap")
    doc, texts, _ = everything(data, tmp_path)
    assert not doc.content and not any("LIFE" in value for value in texts)
    assert HIDDEN in doc.warnings and doc.metadata["incomplete"]


@pytest.mark.parametrize("damage", ["hairline", "speck"])
def test_a_mark_with_a_letters_bounds_still_needs_visible_ink(tmp_path, damage):
    data = presentation(tmp_path, scale=32, damage=damage)
    doc, texts, _ = everything(data, tmp_path)
    assert not doc.content and not any("LIFE" in value for value in texts)
    assert HIDDEN in doc.warnings


@pytest.mark.parametrize("scale", [1, 3])
@pytest.mark.parametrize("situation", ["frame", "neighbor", "diagonal", "thin border"])
def test_the_inside_of_a_stroked_border_can_still_show_a_preview(tmp_path, situation, scale):
    doc, texts, _ = everything(presentation(tmp_path, damage=situation, scale=scale), tmp_path)
    assert doc.content.strip("*") == "LIFE" and not doc.warnings
    assert all("LIFE" in text for text in texts)


@pytest.mark.parametrize("damage", ["solid frame", "inner line", "near overlay", "crossing", "thick border"])
def test_a_crossing_stroke_or_a_filled_interior_blocks_the_preview(tmp_path, damage):
    doc, texts, _ = everything(presentation(tmp_path, damage=damage), tmp_path)
    assert not doc.content and not any("LIFE" in text for text in texts)
    assert HIDDEN in doc.warnings
