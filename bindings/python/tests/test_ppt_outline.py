"""Outline texts of a legacy deck are named by their slot ([MS-PPT] OutlineTextRefAtom), and a slot may
have no text of its own when its shape keeps the text, as PowerPoint for Mac writes titles."""

import struct

import doctwill
import pytest
from test_hidden_pictures import compound_file, padded, ppt_holder, ppt_record

CLEAR = 0xE391C05F


def chars(text):
    return ppt_record(0x0FA0, text.encode("utf-16-le"))


def header(kind):
    return ppt_record(0x0F9F, struct.pack("<I", kind))


def shape(*records):
    fsp = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    return ppt_holder(0xF004, fsp, ppt_holder(0xF00D, *records))


def deck(entry, refs, title="Seasonal wheat yields"):
    """One slide whose title stands in its shape and whose other shapes name the outline slots `refs`
    of the slide list entry `entry`. The persist directory and the edit stand behind both, and the
    current user names the edit, so every offset must move with the slide list."""
    persist = ppt_record(0x03F3, struct.pack("<IIiII", 2, 0, 2, 256, 0))
    document = ppt_holder(0x03E8, ppt_record(0x0FF0, persist + b"".join(entry), version=0xF))
    group = ppt_record(0xF00A, struct.pack("<II", 1024, 1), instance=1, version=2)
    shapes = [ppt_holder(0xF004, group), shape(header(0), chars(title))]
    shapes += [shape(ppt_record(0x0F9E, struct.pack("<i", ref))) for ref in refs]
    drawing = ppt_holder(0x040C, ppt_holder(0xF002, ppt_holder(0xF003, *shapes)))
    slide = ppt_holder(0x03EE, ppt_record(0x03EF, bytes(24), version=2), drawing)
    stream = document + slide
    stream += ppt_record(0x1772, struct.pack("<III", 1 | 2 << 20, 0, len(document)))
    edit = len(stream)
    stream += ppt_record(
        0x0FF5, struct.pack("<IHBBIIIIHH", 256, 0, 0, 3, 0, len(document) + len(slide), 1, 3, 1, 0)
    )
    user = ppt_record(0x0FF6, struct.pack("<IIIHHBBHI", 0x14, CLEAR, edit, 0, 0x03F4, 3, 0, 0, 8))
    return compound_file({"PowerPoint Document": padded(stream), "Current User": user.ljust(4096, b"\0")})


def read(tmp_path, data, ext="ppt"):
    path = tmp_path / f"deck.{ext}"
    path.write_bytes(data)
    return doctwill.load(str(path)).content


@pytest.mark.parametrize("ext", ["ppt", "pps"])
def test_a_title_slot_without_text_keeps_the_body_that_follows_it(tmp_path, ext):
    entry = [header(0), header(1), chars("Rainfall fell in March\rHarvest came early")]
    text = read(tmp_path, deck(entry, [1]), ext)
    assert "Seasonal wheat yields" in text
    assert "Rainfall fell in March" in text and "Harvest came early" in text
    assert text.index("Seasonal wheat yields") < text.index("Rainfall fell in March")


def test_each_reference_gets_its_own_slot_not_the_next_text(tmp_path):
    # Kind 1 is body text, kind 2 would be notes (TextHeaderAtom.textType), which the slide leaves out.
    entry = [header(0), header(1), chars("Erste Zeile des Inhalts"), header(1), chars("Notiz am Rand")]
    text = read(tmp_path, deck(entry, [1, 2]))
    assert text.count("Erste Zeile des Inhalts") == 1
    assert text.count("Notiz am Rand") == 1
    assert text.index("Erste Zeile des Inhalts") < text.index("Notiz am Rand")


def test_slots_that_hold_their_text_read_as_before(tmp_path):
    # Every header has its text: nothing moves, and the unnamed title of the list stays out.
    entry = [header(0), chars("Listed title"), header(1), chars("Body of the slide")]
    text = read(tmp_path, deck(entry, [1]))
    assert "Body of the slide" in text
    assert "Listed title" not in text
    # A reference past the last slot names nothing, with or without empty slots.
    entry = [header(0), header(1), chars("Only body")]
    text = read(tmp_path, deck(entry, [5]))
    assert "Only body" not in text and "Seasonal wheat yields" in text


def test_a_cut_deck_is_read_as_before(tmp_path):
    entry = [header(0), header(1), chars("Rainfall fell in March")]
    data = bytearray(deck(entry, [1]))
    # The slide list claims more than its document holds: the deck is left to the shared reader.
    at = data.index(struct.pack("<HHI", 0xF, 0x0FF0, 0)[:4])
    struct.pack_into("<I", data, at + 4, 0x7FFFFFF0)
    path = tmp_path / "cut.ppt"
    path.write_bytes(bytes(data))
    try:
        doctwill.load(str(path))
    except doctwill.DocumentError:
        pass


def test_a_corrupt_tail_record_in_slide_list_still_pads_earlier_empty_slots(tmp_path):
    # A malformed record later in SlideListWithText (whose length runs past the container)
    # causes office_oxide to stop at that record while still reading all earlier slides.
    # Earlier empty TextHeaderAtom slots must still be padded so OutlineTextRefAtom resolves.
    corrupt_tail = struct.pack("<HHI", 0, 0x0FAA, 0x0010_0000) + b"\x00" * 16
    entry = [header(0), header(1), chars("First bullet line\rSecond bullet line"), corrupt_tail]
    text = read(tmp_path, deck(entry, [1]))
    assert "Seasonal wheat yields" in text
    assert "First bullet line" in text and "Second bullet line" in text
