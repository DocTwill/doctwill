"""Which words of an EMF or WMF picture come out when the drawing clips itself, writes on its own colour or paints
over its text: each run by where it stands. Every word that the picture hides, or may hide, holds LEAK, and every
word that it surely shows holds SEEN."""

import io

import doctwill
import pptx
import pytest
from test_metafile_text import (
    WFONT,
    box,
    clip,
    emf,
    emr,
    exclude,
    font,
    ink,
    multiformats,
    one_page_pdf,
    pack,
    picture,
    run,
    swapped,
    wmf,
    wtext,
)

FONT = font(1, 20)
CLEAR = emr(18, pack("I", 1))
OPAQUE = emr(18, pack("I", 2))
SAVE, RESTORE = emr(33), emr(34, pack("i", -1))
BEGIN, END, CLOSE = emr(59), emr(60), emr(61)
AND, OR, XOR, DIFF, COPY = 1, 2, 3, 4, 5
WHITE, BLACK, HOLLOW = 0x80000000, 0x80000004, 0x80000005


def deck(*drawings):
    """A slide with these pictures."""
    file = pptx.Presentation()
    slide = file.slides.add_slide(file.slide_layouts[6])
    for i, _ in enumerate(drawings):
        slide.shapes.add_picture(io.BytesIO(picture(5 + i)), 0, i * 914400)
    out = io.BytesIO()
    file.save(out)
    return swapped(out.getvalue(), drawings, "ppt")


def everything(data, folder):
    """All that comes out of a deck: its text, its passages, their search units and the records."""
    path = folder / "deck.pptx"
    path.write_bytes(data)
    doc = doctwill.load(path)
    (whole,) = doctwill.ingest(path)
    records = [str(record) for record in whole.records()]
    chunks = [str(chunk) for chunk in doctwill.convert(path, to="chunks")]
    units = [str(unit) for packet in whole.chunks for unit in packet.units]
    return doc, [doc.content, str(doc.to_dict()), *records, *chunks, *units], records


def check(records, folder, kind="emf"):
    """The drawing gives exactly its words with SEEN."""
    drawing = emf(FONT, *records) if kind == "emf" else wmf(*WFONT, *records)
    doc, texts, passages = everything(deck((kind, drawing)), folder)
    words = b"".join(records if kind == "emf" else [data for _, data in records])
    for text in texts:
        assert "LEAK" not in text
    plain = (
        words.decode("utf-16-le", "ignore")
        + words[1:].decode("utf-16-le", "ignore")
        + words.decode("latin-1")
    )
    seen = {f"SEEN{c}" for c in "abcdefgh" if f"SEEN{c}" in plain}
    for word in seen:
        assert word in doc.content and any(word in passage for passage in passages), word
    hidden = "LEAK" in plain
    assert any("may be hidden" in note for note in doc.warnings) == hidden
    assert bool(doc.metadata.get("incomplete")) == hidden
    return doc


def points(*pairs):
    return b"".join(pack("ii", *pair) for pair in pairs)


def move(x, y):
    return emr(27, pack("ii", x, y))


def line(x, y):
    return emr(54, pack("ii", x, y))


def polygon(*pairs):
    return emr(3, pack("4iI", 0, 0, 0, 0, len(pairs)) + points(*pairs))


def polyline(kind, *pairs):
    """A record of lines or curves with small points."""
    head = pack("4iI", 0, 0, 0, 0, len(pairs))
    return emr(kind, head + b"".join(pack("hh", *pair) for pair in pairs))


def region(mode, *rects):
    if not rects:
        return emr(75, pack("II", 0, mode))
    data = pack("4I4i", 32, 1, len(rects), 16 * len(rects), 0, 0, 320, 160)
    data += b"".join(pack("4i", *rect) for rect in rects)
    return emr(75, pack("II", len(data), mode) + data)


def path_clip(mode, *figure):
    return BEGIN + b"".join(figure) + END + emr(67, pack("I", mode))


def square(left, top, right, bottom):
    return move(left, top) + line(right, top) + line(right, bottom) + line(left, bottom) + CLOSE


def brush(handle, colour, style=0):
    return emr(39, pack("IIII", handle, style, colour, 0)) + emr(37, pack("I", handle))


def stock(handle):
    return emr(37, pack("I", handle))


def pen(width, colour=0xFFFFFF, style=0):
    """A pen of this width, in use."""
    return emr(38, pack("IIiiI", 4, style, width, 0, colour)) + stock(4)


def dib(left, top, right, bottom, rop=0xCC0020):
    """A bitmap of one pixel stretched over a rectangle."""
    head = pack("IiiHHIIiiII", 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0)
    fields = pack("4i", 0, 0, 0, 0) + pack("6i", left, top, 0, 0, 1, 1)
    fields += pack("4I", 80, 40, 120, 4) + pack("IIii", 0, rop, right - left, bottom - top)
    return emr(81, fields + head + b"\xff\xff\xff\0")


def narrow(x, y, text, left, top, right, bottom, flags=4):
    """A run that brings its own rectangle: clipped to it, or painted below its letters."""
    raw = text.encode("utf-16-le") + bytes(len(text) % 2 * 2)
    head = pack("4iIff", 0, 0, 319, 159, 1, 1.0, 1.0)
    head += pack("iiIII", x, y, len(text), 76, flags) + pack("4iI", left, top, right, bottom, 76 + len(raw))
    return emr(84, head + raw + pack(f"{len(text)}I", *[10] * len(text)))


def unmeasured(x, y, text):
    """A run without the advances of its letters."""
    raw = text.encode("utf-16-le") + bytes(len(text) % 2 * 2)
    head = pack("4iIffiiIII4iI", 0, 0, 319, 159, 1, 1.0, 1.0, x, y, len(text), 76, 0, 0, 0, 0, 0, 0)
    return emr(84, head + raw)


CLIPS = {
    "rectangle": [clip(0, 0, 150, 60), run(20, 20, "SEENa"), run(200, 20, "LEAKa"), run(20, 100, "LEAKb")],
    "cut in two": [clip(0, 0, 60, 160), run(20, 20, "LEAKa"), run(2, 60, "SEENa")],
    "two after another": [
        clip(0, 0, 150, 160),
        clip(0, 80, 320, 160),
        run(20, 20, "LEAKa"),
        run(20, 100, "SEENa"),
        run(200, 100, "LEAKb"),
    ],
    "hole": [
        exclude(100, 0, 200, 160),
        run(20, 20, "SEENa"),
        run(120, 20, "LEAKa"),
        run(80, 60, "LEAKb"),
        run(220, 20, "SEENb"),
    ],
    "saved": [
        SAVE,
        clip(0, 0, 80, 40),
        run(200, 100, "LEAKa"),
        SAVE,
        clip(0, 0, 10, 10),
        run(10, 10, "LEAKb"),
        RESTORE,
        run(10, 10, "SEENa"),
        RESTORE,
        run(200, 100, "SEENb"),
    ],
    "moved": [
        clip(0, 0, 100, 50),
        emr(26, pack("ii", 150, 80)),
        run(20, 20, "LEAKa"),
        run(160, 90, "SEENa"),
    ],
    "region": [region(COPY, (0, 0, 150, 60)), run(20, 20, "SEENa"), run(200, 20, "LEAKa")],
    "regions together": [
        region(COPY, (0, 0, 100, 60)),
        region(OR, (200, 0, 320, 60)),
        run(20, 20, "SEENa"),
        run(120, 20, "LEAKa"),
        run(220, 20, "SEENb"),
    ],
    "region less": [
        region(COPY, (0, 0, 320, 160)),
        region(DIFF, (150, 0, 320, 160)),
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
    ],
    "region that cannot be told": [
        region(XOR, (0, 0, 320, 160)),
        run(20, 20, "LEAKa"),
        region(COPY),
        run(20, 60, "SEENa"),
    ],
    "region of nothing": [region(COPY, (0, 0, 0, 0)), run(20, 20, "LEAKa")],
    "meta region stays": [
        clip(0, 0, 150, 160),
        emr(28),
        region(COPY),
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
    ],
    "path": [path_clip(COPY, square(0, 0, 150, 60)), run(20, 20, "SEENa"), run(200, 20, "LEAKa")],
    "path of a polygon": [
        path_clip(AND, polygon((0, 0), (0, 60), (150, 60), (150, 0))),
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
    ],
    "path that repeats a corner": [
        path_clip(COPY, move(0, 0), polyline(89, (0, 0), (0, 60), (150, 60), (150, 0))),
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
    ],
    "path of one line": [
        path_clip(COPY, polyline(87, (0, 0), (0, 60), (150, 60), (150, 0), (0, 0))),
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
    ],
    "path of a curve": [
        path_clip(COPY, polyline(85, (0, 0), (320, 0), (320, 160), (0, 160))),
        run(5, 20, "LEAKa"),
        run(250, 20, "LEAKb"),
    ],
    "slanted path": [
        path_clip(COPY, polygon((0, 0), (320, 0), (0, 160))),
        run(250, 130, "LEAKa"),
        run(5, 100, "LEAKb"),
    ],
    "path of two squares": [
        path_clip(COPY, square(0, 0, 100, 60), square(200, 0, 320, 60)),
        run(120, 20, "LEAKa"),
    ],
    "path taken out": [
        path_clip(DIFF, polygon((100, 0), (200, 0), (150, 160))),
        run(120, 20, "LEAKa"),
        run(20, 20, "SEENa"),
        run(220, 20, "SEENb"),
    ],
    "path that was given up": [
        BEGIN,
        square(0, 0, 9, 9),
        emr(68),
        path_clip(COPY, square(0, 0, 150, 60)),
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
    ],
    "own rectangle": [
        narrow(20, 20, "SEENa", 0, 0, 100, 60),
        narrow(100, 60, "LEAKa", 0, 60, 140, 100),
        narrow(200, 100, "LEAKb", 0, 100, 50, 140),
    ],
    "widths that are not stored": [
        clip(0, 0, 110, 160),
        unmeasured(10, 20, "SEENa"),
        unmeasured(10, 60, "LEAKa mmmm"),
    ],
}


@pytest.mark.parametrize("name", CLIPS)
def test_a_clip_leaves_the_words_that_it_surely_shows(name, tmp_path):
    check(CLIPS[name], tmp_path)


def test_a_line_that_the_clip_cuts_keeps_the_runs_before(tmp_path):
    records = [clip(0, 0, 125, 160), run(10, 20, "SEENa"), run(70, 20, "SEENb"), run(130, 20, "LEAKa")]
    doc = check(records, tmp_path)
    assert doc.content == "SEENa SEENb"
    assert doc.warnings == ["Left out 1 run of text in a picture: it may be hidden."]


def spaced(x, y, text, *widths):
    """A run whose letters are this wide."""
    return run(x, y, text)[: -4 * len(text)] + pack(f"{len(text)}I", *widths)


def wide(x, y, text):
    """One record of a WMF with letters 10 units wide."""
    return (
        0x0A32,
        pack("hhHH", y, x, len(text), 0) + text + bytes(len(text) % 2) + pack("h", 10) * len(text),
    )


CUT = {
    "at the right": ("SEENa SEENb", [clip(0, 0, 155, 160), run(20, 20, "SEENa SEENb LEAKa LEAKb")]),
    "at the left": ("SEENa", [clip(115, 0, 320, 160), run(20, 20, "LEAKa LEAKb SEENa")]),
    "at both ends": ("SEENa", [clip(75, 0, 135, 160), run(20, 20, "LEAKa SEENa LEAKb")]),
    "in the middle": ("SEENa SEENb", [exclude(75, 0, 135, 160), run(20, 20, "SEENa LEAKa SEENb")]),
    "by its own rectangle": ("SEENa", [narrow(20, 20, "SEENa LEAKa", 0, 0, 100, 60)]),
    "by two regions": (
        "SEENa SEENb",
        [region(COPY, (0, 0, 75, 160), (75, 0, 155, 160)), run(20, 20, "SEENa SEENb LEAKa")],
    ),
    # Letters of a script without spaces stand for themselves.
    "between ideographs": ("SEENa 表示文", [clip(0, 0, 112, 160), run(20, 20, "SEENa 表示文字LEAKa")]),
    "along its height": ("", [clip(0, 0, 320, 27), run(20, 20, "LEAKa LEAKb")]),
    "unmeasured": ("", [clip(0, 0, 90, 160), unmeasured(10, 20, "LEAKa LEAKb LEAKc")]),
    # The word that comes first in the record may stand at the other end.
    "with Hebrew": ("", [clip(0, 0, 75, 160), run(20, 20, "LEAKa \u05d0\u05d1\u05d2")]),
    "turned by a mark": ("", [clip(0, 0, 85, 160), run(20, 20, "LEAKa \u202eLEAKb")]),
    "read from the right": ("", [clip(0, 0, 75, 160), run(20, 20, "LEAKa LEAKb", options=0x80)]),
    "with letters on one spot": (
        "SEENa",
        [clip(0, 0, 90, 160), spaced(20, 20, "LEAKa SEENa LEAKb", *[0] * 6, *[10] * 11)],
    ),
    "and painted over": (
        "",
        [clip(0, 0, 155, 160), run(20, 20, "LEAKa LEAKb LEAKc"), box(75, 0, 135, 60)],
    ),
    "and white on white": ("", [CLEAR, clip(0, 0, 90, 160), ink(0xFFFFFF), run(20, 20, "LEAKa LEAKb")]),
}


@pytest.mark.parametrize("name", CUT)
def test_the_words_inside_come_out_of_a_run_that_is_cut(name, tmp_path):
    words, records = CUT[name]
    doc = check(records, tmp_path)
    assert doc.content == words
    left = (
        "The text of a picture is not read: parts of it"
        if not words
        else "Left out 1 run of text in a picture: it"
    )
    assert doc.warnings[0] == f"{left} may be hidden."


def named(name, weight=400, width=0, italic=0):
    """A font of a WMF, 20 units high."""
    data = pack("5h8B", -20, width, 0, 0, weight, italic, 0, 0, 0, 0, 0, 0, 0)
    return [(0x02FB, data + name.ljust(32, b"\0")), (0x012D, pack("H", 1))]


# A record that does not say how wide its letters are: the font, where the clip ends, the letters.
NAMED = {
    "Arial": ([], 80, b"SEENa"),
    "Arial beyond the clip": ([], 60, b"LEAKa"),
    "bold": (named(b"Arial", weight=700), 74, b"LEAKa"),
    "stretched": (named(b"Arial", width=16), 80, b"LEAKa"),
    "narrow": (named(b"Arial", width=5), 50, b"SEENa"),
    "Times": (named(b"Times New Roman"), 72, b"SEENa"),
    "italic Times": (named(b"Times New Roman", italic=1), 72, b"LEAKa"),
    "a font that is not known": (named(b"Verdana"), 80, b"LEAKa"),
    "a letter that is not known": ([], 100, b"LEAKa\xc4"),
}


@pytest.mark.parametrize("name", NAMED)
def test_the_widths_of_a_known_font_tell_whether_a_run_is_cut(name, tmp_path):
    font, end, letters = NAMED[name]
    records = [*font, (0x0416, rect(0, 0, end, 160)), wtext(10, 20, letters)]
    assert check(records, tmp_path, "wmf").content == (letters.decode() if b"SEEN" in letters else "")


def test_the_words_inside_come_out_of_a_wmf_too(tmp_path):
    records = [(0x0416, rect(0, 0, 155, 160)), wide(20, 20, b"SEENa SEENb LEAKa LEAKb")]
    assert check(records, tmp_path, "wmf").content == "SEENa SEENb"


COLOURS = {
    "white on white": [
        CLEAR,
        box(0, 0, 320, 160, WHITE),
        ink(0xFFFFFF),
        run(20, 20, "LEAKa"),
        ink(0),
        run(20, 60, "SEENa"),
    ],
    "black on black": [CLEAR, box(0, 0, 150, 160, BLACK), run(20, 20, "LEAKa"), run(200, 20, "SEENa")],
    "black below white": [
        CLEAR,
        box(0, 0, 320, 160, BLACK),
        box(10, 10, 150, 60, WHITE),
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
        run(120, 20, "LEAKb"),
    ],
    "white on the page": [
        CLEAR,
        box(0, 0, 150, 160, BLACK),
        ink(0xFFFFFF),
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
    ],
    "a hollow box": [CLEAR, stock(HOLLOW), emr(43, pack("4i", 0, 0, 320, 160)), run(20, 20, "SEENa")],
    "a rounded box": [
        CLEAR,
        box(0, 0, 320, 160, WHITE),
        brush(2, 0x800000),
        emr(44, pack("6i", 10, 10, 150, 60, 20, 20)),
        ink(0xFFFFFF),
        run(30, 22, "SEENa"),
        run(200, 22, "LEAKa"),
    ],
    "a triangle that may not reach": [
        CLEAR,
        box(0, 0, 320, 160, WHITE),
        brush(2, 0x800000),
        polygon((0, 0), (320, 0), (0, 160)),
        ink(0xFFFFFF),
        run(250, 130, "LEAKa"),
    ],
    "a black path": [
        CLEAR,
        stock(BLACK),
        BEGIN,
        square(0, 0, 150, 160),
        END,
        emr(62, pack("4i", 0, 0, 0, 0)),
        run(20, 20, "LEAKa"),
        run(200, 20, "SEENa"),
    ],
    "the rectangle of another run": [
        CLEAR,
        emr(25, pack("I", 0)),
        narrow(0, 0, "", 0, 0, 150, 160, 2),
        run(20, 20, "LEAKa"),
        run(200, 20, "SEENa"),
    ],
    "a background of its own": [
        box(0, 0, 320, 160, BLACK),
        run(20, 20, "LEAKa"),
        OPAQUE,
        run(20, 60, "SEENa"),
        emr(25, pack("I", 0)),
        run(20, 100, "LEAKb"),
    ],
    "a pattern": [
        CLEAR,
        box(0, 0, 320, 160, BLACK),
        emr(93, pack("I", 3) + bytes(20)),
        stock(3),
        emr(43, pack("4i", 0, 0, 320, 160)),
        run(20, 20, "LEAKa"),
    ],
    "black through a small clip": [
        CLEAR,
        SAVE,
        clip(0, 0, 100, 160),
        box(0, 0, 320, 160, BLACK),
        RESTORE,
        run(20, 20, "LEAKa"),
        run(200, 20, "SEENa"),
    ],
    "white below through a small clip": [
        CLEAR,
        box(0, 0, 320, 160, BLACK),
        SAVE,
        clip(0, 0, 100, 160),
        box(0, 0, 320, 160, WHITE),
        RESTORE,
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
    ],
}


@pytest.mark.parametrize("name", COLOURS)
def test_letters_come_only_from_another_colour(name, tmp_path):
    check(COLOURS[name], tmp_path)


FRAME = ((0, 0), (320, 0), (320, 160), (0, 160))
COVERS = {
    "box": [CLEAR, run(20, 20, "LEAKa"), run(200, 20, "SEENa"), box(0, 0, 150, 160, WHITE)],
    "one word": [CLEAR, run(20, 20, "the LEAKa"), run(200, 20, "SEENa"), box(60, 0, 110, 160, BLACK)],
    "line": [CLEAR, run(20, 20, "SEENa"), box(0, 30, 320, 31, BLACK), box(40, 0, 41, 160, BLACK)],
    "strips": [CLEAR, run(20, 20, "LEAKa"), *[box(0, y, 150, y + 1, WHITE) for y in range(15, 45)]],
    "polygon": [CLEAR, run(20, 20, "LEAKa"), stock(WHITE), polygon((0, 0), (150, 0), (150, 90), (0, 80))],
    "curve": [
        CLEAR,
        run(20, 20, "SEENa"),
        run(200, 20, "LEAKa"),
        stock(WHITE),
        BEGIN,
        polyline(85, (180, 10), (320, 10), (320, 90), (180, 90)),
        END,
        emr(62, bytes(16)),
    ],
    "polygon without corners": [CLEAR, run(20, 20, "SEENa"), stock(WHITE), polygon()],
    "frame of two sides": [
        CLEAR,
        run(20, 20, "LEAKa"),
        run(40, 90, "SEENa"),
        stock(WHITE),
        polygon((0, 0), (320, 0), (320, 50), (12, 50), (12, 160), (0, 160)),
    ],
    "frame of four sides": [
        CLEAR,
        run(20, 20, "SEENa"),
        stock(WHITE),
        polygon(*FRAME, (0, 0), (12, 12), (12, 148), (308, 148), (308, 12), (12, 12)),
    ],
    "triangle": [
        CLEAR,
        run(10, 10, "LEAKa"),
        run(150, 60, "LEAKb"),
        run(240, 120, "SEENa"),
        stock(WHITE),
        polygon((0, 0), (320, 0), (0, 160)),
    ],
    "thick side of a triangle": [
        CLEAR,
        run(200, 65, "LEAKa"),
        run(265, 135, "SEENa"),
        stock(WHITE),
        emr(38, pack("IIiiI", 4, 0, 90, 0, 0xFFFFFF)),
        stock(4),
        polygon((0, 0), (320, 0), (0, 160)),
    ],
    # One of the two rules that fill a polygon leaves its middle free, and the other one does not.
    "star": [
        CLEAR,
        run(20, 10, "SEENa"),
        run(140, 75, "LEAKa"),
        stock(WHITE),
        polygon((160, 0), (250, 158), (10, 60), (310, 60), (70, 158)),
    ],
    "polygon that goes around twice": [
        CLEAR,
        run(20, 20, "LEAKa"),
        stock(WHITE),
        polygon(*FRAME, *FRAME),
    ],
    "bitmap": [CLEAR, run(20, 20, "LEAKa"), run(200, 20, "SEENa"), dib(0, 0, 150, 160)],
    "pattern": [
        CLEAR,
        run(20, 20, "LEAKa"),
        emr(93, pack("I", 3) + bytes(20)),
        stock(3),
        emr(43, pack("4i", 0, 0, 150, 160)),
    ],
    "hollow": [CLEAR, run(20, 20, "SEENa"), stock(HOLLOW), emr(43, pack("4i", 0, 0, 150, 160))],
    "empty path": [
        CLEAR,
        run(20, 20, "SEENa"),
        stock(WHITE),
        BEGIN,
        END,
        emr(62, bytes(16)),
        emr(62, bytes(16)),
    ],
    "path": [
        CLEAR,
        run(20, 20, "LEAKa"),
        stock(WHITE),
        BEGIN,
        square(0, 0, 150, 160),
        END,
        emr(62, bytes(16)),
    ],
    "blackness": [
        CLEAR,
        run(20, 20, "LEAKa"),
        emr(76, pack("4i", 0, 0, 0, 0) + pack("4iI", 0, 0, 150, 160, 0x42) + bytes(56)),
    ],
    "other words": [OPAQUE, run(20, 20, "LEAKa"), run(20, 20, "SEENa"), run(200, 20, "SEENb")],
    "blanks": [OPAQUE, run(20, 20, "LEAKa"), run(200, 20, "SEENa"), run(20, 20, "          ")],
    "blanks without a ground": [CLEAR, run(20, 20, "SEENa"), run(20, 20, "          ")],
    "signs that cannot be read": [
        OPAQUE,
        run(20, 20, "LEAKa"),
        run(200, 20, "SEENa"),
        font(3, 20, charset=2),
        run(20, 20, "0123456789"),
    ],
    "clipped away": [
        CLEAR,
        run(20, 20, "LEAKa"),
        run(200, 20, "SEENa"),
        clip(0, 0, 150, 160),
        box(0, 0, 320, 160, WHITE),
    ],
}


@pytest.mark.parametrize("name", COVERS)
def test_words_that_are_painted_over_stay_out(name, tmp_path):
    check(COVERS[name], tmp_path)


LETTERS = {
    "filled": [
        CLEAR,
        box(0, 0, 320, 160, WHITE),
        stock(BLACK),
        BEGIN,
        run(20, 20, "SEENa"),
        END,
        emr(62, bytes(16)),
    ],
    "filled white": [CLEAR, box(0, 0, 320, 160, WHITE), BEGIN, run(20, 20, "LEAKa"), END, emr(62, bytes(16))],
    "drawn": [CLEAR, BEGIN, run(20, 20, "SEENa"), END, emr(64, bytes(16)), run(20, 60, "SEENb")],
    "given up": [CLEAR, BEGIN, run(20, 20, "LEAKa"), emr(68), run(20, 60, "SEENa")],
    "never used": [CLEAR, run(20, 60, "SEENa"), BEGIN, run(20, 20, "LEAKa"), END],
    "a clip": [CLEAR, BEGIN, run(20, 20, "LEAKa"), END, emr(67, pack("I", COPY)), run(20, 60, "LEAKb")],
    "covered": [
        CLEAR,
        stock(BLACK),
        BEGIN,
        run(20, 20, "LEAKa"),
        END,
        emr(62, bytes(16)),
        box(0, 0, 150, 160, WHITE),
    ],
}


@pytest.mark.parametrize("name", LETTERS)
def test_letters_of_a_path_show_once_it_is_painted(name, tmp_path):
    check(LETTERS[name], tmp_path)


def test_a_run_drawn_twice_is_no_loss(tmp_path):
    doc = check([OPAQUE, run(20, 20, "SEENa"), run(21, 21, "SEENa")], tmp_path)
    assert doc.content == "SEENa" and not doc.warnings


def plus(*records):
    data = b"EMF+" + b"".join(records)
    return emr(70, pack("I", len(data)) + data)


def step(kind, flags=0, data=b""):
    return pack("HHII", kind, flags, 12 + len(data), len(data)) + data


DUAL = plus(step(0x4001, 1, pack("4I", 0xDBC01002, 1, 96, 96)))


def test_the_clip_of_emf_plus_records_beside_the_others_counts_too(tmp_path):
    both = [DUAL, clip(0, 0, 150, 160)]
    words = [run(20, 20, "SEENa"), run(200, 20, "LEAKa")]
    check([*both, plus(step(0x4032, 0, pack("4f", 0, 0, 150, 160))), *words], tmp_path)
    # Its own clip alone hides as much.
    check([DUAL, plus(step(0x4032, 0, pack("4f", 0, 0, 150, 160))), *words], tmp_path)
    # Twice as large on the page, moved, saved, and by a region and a path.
    scaled = plus(step(0x402E, 0, pack("2f", 2, 1)), step(0x4032, 0, pack("4f", 0, 0, 75, 160)))
    check([DUAL, scaled, *words], tmp_path)
    moved = plus(step(0x4032, 0, pack("4f", 0, 0, 150, 160)), step(0x4035, 0, pack("2f", 170, 0)))
    check([DUAL, moved, run(20, 20, "LEAKa"), run(200, 20, "SEENa")], tmp_path)
    saved = plus(step(0x4025, 0, pack("I", 7)), step(0x4032, 0, pack("4f", 0, 0, 9, 9)))
    back = plus(step(0x4026, 0, pack("I", 7)))
    check([DUAL, saved, run(20, 20, "LEAKa"), back, run(200, 20, "SEENa")], tmp_path)
    area = pack("III4f", 0xDBC01002, 0, 0x10000000, 0, 0, 150, 160)
    check([DUAL, plus(step(0x4008, 0x0405, area), step(0x4034, 5)), *words], tmp_path)
    corners = pack("8f", 0, 0, 150, 0, 150, 160, 0, 160)
    path = pack("III", 0xDBC01002, 4, 0) + corners + bytes([0, 1, 1, 0x81])
    check([DUAL, plus(step(0x4008, 0x0305, path), step(0x4033, 5)), *words], tmp_path)
    # What cannot be told hides: an ellipse as a path, a container, a record that breaks off.
    curve = pack("III", 0xDBC01002, 4, 0) + corners + bytes([0, 3, 3, 3])
    for unknown in (
        plus(step(0x4008, 0x0305, curve), step(0x4033, 5)),
        plus(step(0x4028, 0, pack("I", 1))),
        plus(step(0x4034, 9)),
        plus(step(0x4032, 0, pack("2f", 0, 0))),
    ):
        check([DUAL, unknown, run(20, 20, "LEAKa")], tmp_path)
    # Without other records beside them, a clip still withholds every word.
    alone = plus(
        step(0x4001, 0, pack("4I", 0xDBC01002, 1, 96, 96)), step(0x4032, 0, pack("4f", 0, 0, 150, 160))
    )
    check([alone, run(20, 20, "LEAKa"), run(200, 20, "LEAKb")], tmp_path)


ELLIPSE = pack("4i", -100, 70, 420, 900)
BROAD = {
    "line": [CLEAR, run(40, 60, "LEAKa"), run(40, 120, "SEENa"), pen(60), move(0, 70), line(320, 70)],
    "slanted line": [CLEAR, run(40, 60, "LEAKa"), run(220, 60, "SEENa"), pen(40), move(0, 0), line(160, 160)],
    "three lines": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 120, "SEENa"),
        pen(6),
        *[move(0, y) + line(320, y) for y in (62, 67, 72, 77)],
    ],
    "dot": [CLEAR, run(40, 60, "LEAKa"), run(200, 60, "SEENa"), pen(60), move(60, 70), line(60, 70)],
    "line of several points": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 120, "SEENa"),
        pen(60),
        polyline(87, (0, 70), (160, 70), (320, 70)),
    ],
    "line that goes on": [
        CLEAR,
        run(200, 60, "LEAKa"),
        run(40, 10, "SEENa"),
        run(200, 120, "SEENb"),
        pen(1),
        move(0, 0),
        polyline(89, (0, 70), (160, 70)),
        pen(60),
        line(320, 70),
    ],
    "several lines": [
        CLEAR,
        run(40, 10, "LEAKa"),
        run(40, 70, "SEENa"),
        run(40, 130, "LEAKb"),
        pen(40),
        emr(90, pack("4i4I", 0, 0, 0, 0, 2, 4, 2, 2) + pack("8h", 0, 20, 320, 20, 0, 140, 320, 140)),
    ],
    "curve": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 120, "SEENa"),
        pen(60),
        polyline(85, (0, 70), (100, 70), (200, 70), (320, 70)),
    ],
    # Its points lie around the words, but not the curve.
    "curve beside the words": [
        CLEAR,
        run(130, 20, "SEENa"),
        run(130, 105, "LEAKa"),
        pen(30),
        polyline(85, (0, 0), (0, 150), (320, 150), (320, 0)),
    ],
    "arc": [
        CLEAR,
        run(130, 60, "LEAKa"),
        run(130, 120, "SEENa"),
        pen(60),
        emr(45, ELLIPSE + pack("4i", 420, 70, -100, 70)),
    ],
    "ellipse": [
        CLEAR,
        run(130, 60, "LEAKa"),
        run(130, 120, "SEENa"),
        stock(HOLLOW),
        pen(60),
        emr(42, ELLIPSE),
    ],
    "box": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 140, "SEENa"),
        stock(WHITE),
        pen(60),
        emr(43, pack("4i", 0, 90, 320, 100)),
    ],
    "round box": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 10, "SEENa"),
        stock(HOLLOW),
        pen(60),
        emr(44, pack("4i", 0, 90, 320, 300) + pack("ii", 20, 20)),
    ],
    # The pen of this style stays inside of a box, with its whole width.
    "box with its frame inside": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 120, "SEENa"),
        stock(HOLLOW),
        pen(50, style=6),
        emr(43, pack("4i", -100, 40, 420, 400)),
    ],
    "polygon": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 140, "SEENa"),
        stock(WHITE),
        pen(60),
        polygon((0, 90), (320, 90), (320, 100), (160, 104), (0, 100)),
    ],
    "path": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 120, "SEENa"),
        BEGIN,
        move(0, 70),
        polyline(89, (160, 70), (320, 70)),
        END,
        pen(60),
        emr(64, bytes(16)),
    ],
    "path with a curve that is filled too": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 10, "SEENa"),
        BEGIN,
        polyline(85, (0, 90), (100, 90), (200, 90), (320, 90)),
        END,
        stock(WHITE),
        pen(60),
        emr(63, bytes(16)),
    ],
    "path that is only filled": [
        CLEAR,
        run(40, 60, "SEENa"),
        pen(60),
        BEGIN,
        polyline(85, (0, 90), (100, 90), (200, 90), (320, 90)),
        END,
        stock(WHITE),
        emr(62, bytes(16)),
    ],
    "line between the end of a path and its use": [
        CLEAR,
        run(40, 60, "LEAKa"),
        run(40, 120, "SEENa"),
        pen(60),
        BEGIN,
        square(0, 0, 320, 160),
        END,
        move(0, 70),
        line(160, 70),
        polyline(89, (320, 70)),
        emr(67, pack("I", COPY)),
    ],
    "corner that is a point": [
        CLEAR,
        run(30, 60, "LEAKa"),
        run(30, 120, "SEENa"),
        pen(30, style=0x2000),
        polyline(87, (300, 10), (110, 70), (300, 130)),
    ],
    "corner that is round": [
        CLEAR,
        run(30, 60, "SEENa"),
        run(130, 60, "LEAKa"),
        pen(30),
        polyline(87, (300, 10), (110, 70), (300, 130)),
    ],
    "ends that are squares": [
        CLEAR,
        run(200, 60, "LEAKa"),
        pen(100, style=0x0100),
        move(0, 110),
        line(162, 110),
    ],
    "own colour below": [
        CLEAR,
        box(0, 0, 320, 160, BLACK),
        pen(60),
        move(0, 70),
        line(320, 70),
        ink(0xFFFFFF),
        run(40, 60, "LEAKa"),
        run(40, 120, "SEENa"),
    ],
    "other colour below": [CLEAR, pen(60), move(0, 70), line(320, 70), run(40, 60, "SEENa")],
    "line through the letters": [CLEAR, run(40, 60, "SEENa"), pen(2, 0), move(0, 70), line(320, 70)],
    "line below the letters": [CLEAR, run(40, 60, "SEENa"), pen(5, 0), move(0, 82), line(320, 82)],
    "no pen": [CLEAR, run(40, 60, "SEENa"), pen(60, style=5), move(0, 70), line(320, 70)],
    "pen that changes nothing": [
        CLEAR,
        run(40, 60, "SEENa"),
        pen(60),
        emr(20, pack("I", 11)),
        move(0, 70),
        line(320, 70),
    ],
    "path that is never drawn": [
        CLEAR,
        run(40, 60, "SEENa"),
        pen(60),
        BEGIN,
        move(0, 70),
        line(320, 70),
        END,
    ],
    "clipped away": [
        CLEAR,
        run(40, 60, "SEENa"),
        run(200, 60, "LEAKa"),
        clip(180, 0, 320, 160),
        pen(60),
        move(0, 70),
        line(320, 70),
    ],
    "curve of a kind that is not read": [CLEAR, run(40, 60, "LEAKa"), pen(60), emr(41, bytes(20))],
    "record that breaks off": [CLEAR, run(40, 60, "LEAKa"), pen(60), emr(87, pack("4iI", 0, 0, 0, 0, 9))],
}


@pytest.mark.parametrize("name", BROAD)
def test_words_below_a_broad_pen_stay_out(name, tmp_path):
    check(BROAD[name], tmp_path)


def rect(left, top, right, bottom):
    return pack("4h", bottom, right, top, left)


SEE_THROUGH = (0x0102, pack("H", 1))
WPEN = [(0x02FA, pack("HhhI", 0, 60, 0, 0xFFFFFF)), (0x012D, pack("H", 1))]
WMFS = {
    "rectangle": [(0x0416, rect(0, 0, 150, 60)), wtext(10, 20, b"SEENa"), wtext(200, 20, b"LEAKa")],
    "hole": [(0x0415, rect(100, 0, 320, 160)), wtext(10, 20, b"SEENa"), wtext(200, 20, b"LEAKa")],
    "moved": [
        (0x0416, rect(0, 0, 100, 60)),
        (0x0220, pack("hh", 60, 150)),
        wtext(10, 20, b"LEAKa"),
        wtext(155, 80, b"SEENa"),
    ],
    "no region": [
        (0x0416, rect(0, 0, 9, 9)),
        wtext(10, 20, b"LEAKa"),
        (0x012C, pack("H", 0)),
        wtext(10, 60, b"SEENa"),
    ],
    "region": [(0x06FF, bytes(22)), (0x012C, pack("H", 1)), wtext(10, 20, b"LEAKa")],
    "white on white": [
        SEE_THROUGH,
        (0x02FC, pack("HIH", 0, 0xFFFFFF, 0)),
        (0x012D, pack("H", 1)),
        (0x041B, rect(0, 0, 150, 160)),
        (0x0209, pack("I", 0xFFFFFF)),
        wtext(10, 20, b"LEAKa"),
        (0x0209, pack("I", 0)),
        wtext(10, 60, b"SEENa"),
    ],
    "covered": [
        SEE_THROUGH,
        wtext(10, 20, b"LEAKa"),
        wtext(200, 20, b"SEENa"),
        (0x061D, pack("I4h", 0xFF0062, 160, 150, 0, 0)),
    ],
    "covered by a polygon": [
        SEE_THROUGH,
        wtext(10, 20, b"LEAKa"),
        (0x0324, pack("H8h", 4, 0, 0, 150, 0, 150, 90, 0, 80)),
    ],
    "in a frame of polygons": [
        SEE_THROUGH,
        wtext(10, 20, b"SEENa"),
        (0x0324, pack("H12h", 6, 0, 160, 0, 0, 320, 0, 319, 1, 1, 1, 1, 159)),
        (0x0324, pack("H12h", 6, 0, 160, 320, 160, 320, 0, 319, 1, 319, 159, 1, 159)),
    ],
    "below a broad line": [
        SEE_THROUGH,
        wtext(40, 60, b"LEAKaa"),
        wtext(40, 120, b"SEENa"),
        *WPEN,
        (0x0214, pack("hh", 70, 0)),
        (0x0213, pack("hh", 70, 320)),
    ],
    "below broad lines": [
        SEE_THROUGH,
        wtext(40, 60, b"LEAKaa"),
        wtext(40, 120, b"SEENa"),
        *WPEN,
        (0x0325, pack("H6h", 3, 0, 70, 160, 70, 320, 70)),
    ],
    "below the broad side of a box": [
        SEE_THROUGH,
        wtext(40, 60, b"LEAKaa"),
        wtext(40, 10, b"SEENa"),
        *WPEN,
        (0x041B, rect(0, 90, 320, 300)),
    ],
    "below the broad side of a polygon": [
        SEE_THROUGH,
        wtext(40, 60, b"LEAKaa"),
        wtext(40, 10, b"SEENa"),
        *WPEN,
        (0x0538, pack("HH8h", 1, 4, 0, 90, 320, 90, 320, 300, 0, 310)),
    ],
    # A brush that is not read keeps its place among the objects: the second font is object 2.
    "objects": [
        (0x01F9, bytes(40)),
        (0x02FB, pack("5h8B", -20, 0, 0, 0, 400, 0, 0, 0, 2, 0, 0, 0, 0) + b"Symbol".ljust(32, b"\0")),
        (0x012D, pack("H", 0)),
        wtext(10, 20, b"SEENa"),
    ],
}


@pytest.mark.parametrize("name", WMFS)
def test_a_wmf_gives_its_words_run_by_run_too(name, tmp_path):
    check(WMFS[name], tmp_path, "wmf")


def test_a_clip_beside_a_pdf_leaves_the_words_of_the_records(tmp_path):
    pdf = multiformats(one_page_pdf("LEAK in the PDF"))
    show = [clip(0, 0, 150, 160), run(20, 20, "SEENa")]
    doc, texts, _ = everything(deck(("emf", emf(FONT, pdf, *show))), tmp_path)
    assert doc.content == "SEENa" and not any("LEAK" in text for text in texts)
    (reading,) = doc.to_dict()["readings"]
    assert reading["model"] == "EMF text records" and not doc.warnings
    # Without words of their own, the records leave nothing.
    doc, texts, _ = everything(deck(("emf", emf(FONT, pdf, show[0]))), tmp_path)
    assert doc.content == "" and not any("LEAK" in text for text in texts)
    assert "The text of a picture is not read: parts of it may be hidden." in doc.warnings


def glyphs(count, left, top, wide=8):
    """As many small shapes in a row, as a Mac draws the letters of a text."""
    path = []
    for n in range(count):
        at = left + 10 * n
        path += [BEGIN, square(at, top, at + wide, top + 12), END, emr(62, pack("4i", 0, 0, 319, 159))]
    return b"".join(path)


SAYS = "SEEN in the PDF"
WHOLE, PART = path_clip(5, square(0, 0, 320, 160)), path_clip(5, square(20, 20, 300, 120))
TOLD = {
    "a clip along the sides of the drawing": [WHOLE, WHOLE],
    "one a little larger": [path_clip(5, square(-1, -1, 322, 162))],
    "a part that holds all letters": [WHOLE, PART, glyphs(12, 40, 40)],
    "a part, and nine shapes for ten letters": [PART, glyphs(11, 40, 40)],
    "the same part as a region": [region(5, (20, 20, 300, 120)), glyphs(12, 40, 40)],
    "a line that leaves the part": [PART, glyphs(12, 40, 40), pen(1), polyline(4, (0, 60), (320, 60))],
}
SILENT = {
    "a part and no letters": [PART],
    "a part and too few letters": [PART, glyphs(10, 40, 40)],
    "a letter that the clip cuts": [PART, glyphs(12, 40, 40), glyphs(1, 40, 112)],
    "a letter outside of the clip": [PART, glyphs(12, 40, 40), glyphs(1, 40, 140)],
    "a clip along a curve or a corner less": [
        path_clip(5, move(0, 0), line(320, 0), line(320, 160)),
        glyphs(12, 40, 40),
    ],
    "the drawing without a part": [path_clip(4, square(0, 0, 320, 160)), glyphs(12, 40, 40)],
}


@pytest.mark.parametrize("name", sorted(TOLD))
def test_the_pdf_of_a_mac_speaks_where_a_clip_cuts_nothing_off(name, tmp_path):
    drawing = emf(multiformats(one_page_pdf(SAYS)), *TOLD[name])
    doc, _, _ = everything(deck(("emf", drawing)), tmp_path)
    assert doc.content == SAYS and not doc.warnings
    (reading,) = doc.to_dict()["readings"]
    assert reading["model"] == "PDF in EMF"


@pytest.mark.parametrize("name", sorted(SILENT))
def test_the_pdf_of_a_mac_is_silent_where_something_may_not_show(name, tmp_path):
    drawing = emf(multiformats(one_page_pdf(SAYS)), *SILENT[name])
    doc, texts, _ = everything(deck(("emf", drawing)), tmp_path)
    assert doc.content == "" and not any("SEEN" in text for text in texts)
    assert "The text of a picture is not read: parts of it may be hidden." in doc.warnings
    assert not doc.to_dict().get("readings")


def tiny(drawing):
    """The same drawing on a device a hundred times as fine: 3.2 by 1.6 pixels."""
    return drawing[:24] + pack("4i", 0, 0, 85, 42) + drawing[40:72] + pack("2i", 96000, 96000) + drawing[80:]


def test_a_drawing_of_a_few_pixels_is_looked_at_as_closely(tmp_path):
    words = [clip(0, 0, 100, 160), run(20, 20, "SEENa"), run(90, 60, "LEAKa"), run(98, 100, "LEAKb")]
    pdf = multiformats(one_page_pdf("LEAK in the PDF"))
    for records in (words, [pdf, clip(0, 0, 250, 160), run(20, 20, "SEENa")]):
        doc, texts, _ = everything(deck(("emf", tiny(emf(FONT, *records)))), tmp_path)
        assert doc.content == "SEENa" and not any("LEAK" in text for text in texts)


def scaled(by):
    """What follows is drawn this much larger or smaller."""
    return emr(35, pack("6f", by, 0, 0, by, 0, 0))


def test_letters_too_small_to_read_stay_out(tmp_path):
    # The drawing is 320 pixels wide. On a slide of 720 points, 0.44 of them are one point.
    small = [scaled(0.01), run(2000, 2000, "LEAKa"), scaled(0.02), run(1000, 4000, "LEAKb")]
    check([*small, scaled(0.03), run(1000, 4000, "SEENa")], tmp_path)
    fine = [(0x020C, pack("hh", 16000, 32000)), wtext(2000, 2000, b"LEAKa")]
    check([*fine, (0x020C, pack("hh", 160, 320)), wtext(20, 60, b"SEENa")], tmp_path, "wmf")


MIRROR = emr(115, pack("I", 1))


def test_a_mirrored_drawing_is_not_compared_with_what_stood_before(tmp_path):
    check([MIRROR, run(20, 20, "SEENa"), run(200, 20, "SEENb")], tmp_path)
    check([MIRROR, clip(0, 0, 150, 160), run(20, 20, "SEENa"), run(200, 20, "LEAKa")], tmp_path)
    check([clip(0, 0, 150, 160), MIRROR, run(20, 20, "LEAKa"), run(200, 20, "LEAKb")], tmp_path)
    check([run(20, 20, "LEAKa"), MIRROR, box(180, 0, 320, 160)], tmp_path)
    clipped = [(0x0416, rect(0, 0, 150, 160)), (0x0149, pack("HH", 1, 0)), wtext(20, 20, b"LEAKa")]
    check(clipped, tmp_path, "wmf")


def test_pictures_count_their_hidden_runs_together(tmp_path):
    first = emf(
        FONT, clip(0, 0, 150, 160), run(20, 20, "SEENa"), run(200, 20, "LEAKa"), run(200, 60, "LEAKb")
    )
    second = emf(FONT, clip(0, 0, 150, 160), run(20, 20, "SEENb"), run(200, 20, "LEAKc"))
    third = emf(FONT, clip(0, 0, 150, 160), run(200, 20, "LEAKd"))
    doc, texts, _ = everything(deck(("emf", first), ("emf", second), ("emf", third)), tmp_path)
    assert not any("LEAK" in text for text in texts) and doc.content == "SEENa\n\nSEENb"
    assert doc.warnings == [
        "Left out 3 runs of text in 2 pictures: they may be hidden.",
        "The text of a picture is not read: parts of it may be hidden.",
    ]


@pytest.mark.parametrize("edge", [0, 10])
@pytest.mark.parametrize("shape", ["straight", "split", "bands"])
def test_a_complete_mac_pdf_clip_can_divide_an_edge_or_the_region(tmp_path, edge, shape):
    left, top, right, bottom = -edge, -edge, 320 + edge, 160 + edge
    if shape == "straight":
        kept = path_clip(5, square(left, top, right, bottom))
    elif shape == "split":
        kept = path_clip(
            5,
            move(left, top),
            line(100, top),
            line(right, top),
            line(right, 75),
            line(right, bottom),
            line(left, bottom),
            CLOSE,
        )
    else:
        kept = region(5, (left, top, 90, 70), (90, top, right, 70), (left, 70, right, bottom))
    drawing = emf(multiformats(one_page_pdf("Harbour route")), kept)
    doc, texts, records = everything(deck(("emf", drawing)), tmp_path)
    assert doc.content == "Harbour route" and not doc.warnings
    assert doc.to_dict()["readings"][0]["model"] == "PDF in EMF"
    assert records and all("Harbour route" in record for record in records)
    assert all("Harbour route" in text for text in texts)


@pytest.mark.parametrize(
    "kept",
    [
        path_clip(5, move(0, 0), line(100, 4), line(320, 0), line(320, 160), line(0, 160), CLOSE),
        path_clip(5, move(0, 0), line(90, 0), line(80, 0), line(320, 0), line(320, 160), line(0, 160), CLOSE),
        region(5, (0, 0, 80, 160), (81, 0, 320, 160)),
        region(5, (0, 0, 320, 70), (0, 71, 320, 160)),
        region(5, (0, 0, 100, 80), (0, 80, 320, 160)),
        region(4, (0, 0, 320, 70), (0, 70, 320, 160)),
    ],
    ids=["dent", "reversal", "column-gap", "row-gap", "missing corner", "exclusion"],
)
def test_a_box_around_an_incomplete_clip_never_proves_pdf_visibility(tmp_path, kept):
    drawing = emf(multiformats(one_page_pdf("Hidden route")), kept)
    doc, texts, _ = everything(deck(("emf", drawing)), tmp_path)
    assert not doc.content and not any("Hidden route" in text for text in texts)
    assert any("may be hidden" in note for note in doc.warnings)


@pytest.mark.parametrize("mode", [AND, COPY])
def test_a_mac_clip_can_start_on_a_rectangular_edge(tmp_path, mode):
    kept = path_clip(mode, move(120, 0), line(320, 0), line(320, 160), line(0, 160), line(0, 0), CLOSE)
    drawing = emf(multiformats(one_page_pdf("Shipping lanes")), kept)
    doc, texts, _ = everything(deck(("emf", drawing)), tmp_path)
    assert doc.content == "Shipping lanes" and not doc.warnings
    assert all("Shipping lanes" in text for text in texts)


@pytest.mark.parametrize(
    "kept",
    [
        region(COPY, (0, 0, 130, 160), (130, 0, 160, 160)),
        path_clip(COPY, move(0, 0), line(70, 0), line(120, 0), line(120, 160), line(0, 160), CLOSE),
        region(COPY, (0, 0, 130, 160), (130, 0, 320, 160)) + clip(0, 0, 120, 160),
    ],
    ids=["short region", "short split edge", "following clip"],
)
def test_a_proved_box_can_still_cut_a_word(tmp_path, kept):
    drawing = emf(
        FONT, multiformats(one_page_pdf("LEAK pdf")), kept, run(5, 20, "Label"), run(205, 20, "LEAK")
    )
    doc, texts, _ = everything(deck(("emf", drawing)), tmp_path)
    assert doc.content == "Label" and all("LEAK" not in text for text in texts)
    assert doc.to_dict()["readings"][0]["model"] == "EMF text records"


@pytest.mark.parametrize(("offset", "value"), [(16, 12), (20, 0), (28, 16)])
def test_a_malformed_region_cannot_prove_a_mac_clip_is_complete(tmp_path, offset, value):
    kept = region(COPY, (0, 0, 80, 160), (80, 0, 320, 160))
    damaged = kept[:offset] + pack("I", value) + kept[offset + 4 :]
    drawing = emf(multiformats(one_page_pdf("LEAK in damaged region")), damaged)
    doc, texts, _ = everything(deck(("emf", drawing)), tmp_path)
    assert not doc.content and all("LEAK" not in text for text in texts)
    assert any("may be hidden" in note for note in doc.warnings)
