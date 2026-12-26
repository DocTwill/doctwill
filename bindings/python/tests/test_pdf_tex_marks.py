"""A numbered TeX bitmap can prove an accent by the dots it adds to a known base."""

import zlib

import doctwill
import pytest
from test_pdf_bitmap import computer_modern, numbered_font, ot1_widths
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import page

BASE = [0b01111000, 0b11001100, 0b11111100, 0b11000000, 0b11000100, 0b01111000]
ACUTE = [0b00001100, 0b00011000, 0b00110000]
GRAVE = ACUTE[::-1]
DOTS = [0b01100110, 0b01100110]
HAT = [0b00011000, 0b00100100, 0b01000010]


def mask(rows, *, compressed=False, invert=False, size=1, x=0, y=0, advance=444, wrap=False):
    samples = bytearray()
    for row in rows:
        bits = "".join(bit * size for bit in f"{row:08b}")
        sample = int(bits, 2).to_bytes(size, "big")
        samples.extend(sample * size)
    decode = b"/D [1 0]"
    if invert:
        samples = bytes(255 ^ b for b in samples)
        decode = b"/D [0 1]"
    if compressed:
        samples = zlib.compress(samples)
        decode += b" /F /Fl"
    width, height = size * 8, size * len(rows)
    drawing = b"%d 0 0 %d 400 %d d1 q 400 0 0 %d %d %d cm BI /W %d /H %d /IM true /BPC 1 "
    top = 50 * len(rows)
    content = (
        drawing % (advance, y, top + y, top, x, y, width, height) + decode + b" ID " + samples + b" EI Q"
    )
    return stream(zlib.compress(content), b"/Filter /FlateDecode") if wrap else stream(content)


def printed(tmp_path, code, mark, *, change=False, move=False, dvips=False, **opts):
    font, objects = numbered_font(computer_modern(**{f"x{code:02x}": 444}), dvips=dvips)
    base = BASE.copy()
    if change:
        base[-2] ^= 8
    objects[10 + ord("e")] = mask(BASE, **opts)
    objects[10 + code] = mask(mark + [0] + base, x=50 if move else 0, **opts)
    path = page(tmp_path / "dots.pdf", font, b"<65%02x65> Tj" % code, objects)
    return doctwill.load(path)


@pytest.mark.parametrize("code,expected,mark", [(232, "è", GRAVE), (234, "ê", HAT), (235, "ë", DOTS)])
@pytest.mark.parametrize("size", [1, 2, 3])
@pytest.mark.parametrize("compressed", [False, True])
def test_matching_base_and_accent_in_a_small_tex_alphabet(tmp_path, code, expected, mark, size, compressed):
    doc = printed(tmp_path, code, mark, size=size, compressed=compressed, invert=size == 2, dvips=size == 3)
    assert f"e{expected}e" in doc.content
    assert not any("no Unicode mapping" in w for w in doc.warnings)


@pytest.mark.parametrize(
    "mark,options",
    [(ACUTE, {}), (DOTS, {}), (GRAVE, {"change": True}), (GRAVE, {"move": True}), ([255, 255], {})],
)
def test_a_slot_alone_does_not_prove_its_mark(tmp_path, mark, options):
    doc = printed(tmp_path, 232, mark, **options)
    assert "è" not in doc.content and any("no Unicode mapping" in w for w in doc.warnings)


@pytest.mark.parametrize(
    "code,mark,letter",
    [(18, GRAVE, "è"), (19, ACUTE, "é"), (94, HAT, "ê"), (127, DOTS, "ë")],
)
@pytest.mark.parametrize("dvips", [False, True])
def test_a_separate_mark_shown_on_its_letter(tmp_path, code, mark, letter, dvips):
    font, objects = numbered_font(ot1_widths() | {code: 510}, dvips=dvips)
    objects[10 + code] = mask(mark, y=400, advance=510, wrap=True)
    objects[10 + ord("e")] = mask(BASE, advance=510, wrap=True)
    shown = b"[(a) <%02x> 510 (ea)] TJ" % code
    doc = doctwill.load(page(tmp_path / "over.pdf", font, shown, objects))
    assert f"a{letter}a" in doc.content


@pytest.mark.parametrize("code,mark,y", [(18, ACUTE, 400), (18, GRAVE, 0), (94, DOTS, 400), (19, HAT, 400)])
def test_an_unproved_loose_picture_cannot_change_a_word(tmp_path, code, mark, y):
    font, objects = numbered_font(ot1_widths() | {code: 510})
    objects[10 + code] = mask(mark, y=y, advance=510)
    doc = doctwill.load(page(tmp_path / "plain.pdf", font, b"[(a) <%02x> 510 (ea)] TJ" % code, objects))
    assert not set(doc.content).intersection("èéêë")


def test_explicit_unicode_beats_the_bitmap(tmp_path):
    font, objects = numbered_font(computer_modern(xe8=444))
    objects[8] = stream(to_unicode(b"2 beginbfchar\n<65> <0065>\n<E8> <0051>\nendbfchar", width=1))
    objects[10 + ord("e")] = mask(BASE)
    objects[10 + 232] = mask(GRAVE + [0] + BASE)
    path = page(tmp_path / "explicit.pdf", font + b"/ToUnicode 8 0 R", b"<65e865> Tj", objects)
    assert "eQe" in doctwill.load(path).content
