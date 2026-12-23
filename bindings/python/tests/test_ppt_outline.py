"""Outline texts of a legacy deck are named by their slot ([MS-PPT] OutlineTextRefAtom), and a slot may
have no text of its own when its shape keeps the text, as PowerPoint for Mac writes titles."""

import struct
import time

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


@pytest.mark.parametrize("more", [1, 100_000])
def test_a_stream_that_is_shorter_than_its_directory_says_is_read_in_full(tmp_path, more):
    entry = [header(0), header(1), chars("Rainfall fell in March\rHarvest came early")]
    whole = deck(entry, [1])
    data = bytearray(whole)
    # The length of a stream stands 120 bytes behind the beginning of its name.
    at = data.index("PowerPoint Document\0".encode("utf-16-le")) + 120
    (length,) = struct.unpack_from("<I", data, at)
    struct.pack_into("<I", data, at, length + more)
    text = read(tmp_path, bytes(data))
    assert "Rainfall fell in March" in text and text == read(tmp_path, whole)


def ppt_table_group(cells, borders=(), place=()):
    """An OfficeArtSpgrContainer marked fIsTable (0x039F=1) with cell shapes and border lines, and the
    records that say where the group stands."""
    # Group placeholder shape with TertiaryFOPT (0xF122) fIsTable (0x039F = 1).
    grp_fsp = ppt_record(0xF00A, struct.pack("<II", 2000, 1), instance=0, version=2)
    grp_tert = ppt_record(0xF122, struct.pack("<HI", 0x039F, 1), instance=1, version=3)
    members = [ppt_holder(0xF004, *place, grp_fsp, grp_tert)]
    for i, (bounds, text) in enumerate(cells):
        fsp = ppt_record(0xF00A, struct.pack("<II", 2001 + i, 0xA00), instance=1, version=2)
        anc = ppt_record(0xF00F, struct.pack("<4i", *bounds))
        parts = [fsp, anc]
        if text:
            parts.append(ppt_holder(0xF00D, header(4), chars(text)))
        members.append(ppt_holder(0xF004, *parts))
    for i, bounds in enumerate(borders):
        fsp = ppt_record(0xF00A, struct.pack("<II", 3000 + i, 0xA00), instance=20, version=2)
        anc = ppt_record(0xF00F, struct.pack("<4i", *bounds))
        members.append(ppt_holder(0xF004, fsp, anc))
    return ppt_holder(0xF003, *members)


def deck_with_table(group, title="Quarterly Summary"):
    persist = ppt_record(0x03F3, struct.pack("<IIiII", 2, 0, 1, 256, 0))
    document = ppt_holder(0x03E8, ppt_record(0x0FF0, persist, version=0xF))
    root_fsp = ppt_record(0xF00A, struct.pack("<II", 1024, 5), instance=0, version=2)
    shapes = [ppt_holder(0xF004, root_fsp), shape(header(0), chars(title)), group]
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


def test_ppt_table_with_border_lines_and_merged_cells_reconstructs_table():
    # Regular 2x3 table with PowerPoint border lines (zero-height/zero-width msosptLine shapes).
    regular = ppt_table_group(
        [
            ((0, 0, 100, 50), "Region"),
            ((100, 0, 200, 50), "Units"),
            ((200, 0, 300, 50), "Status"),
            ((0, 50, 100, 100), "North"),
            ((100, 50, 200, 100), "42"),
            ((200, 50, 300, 100), "Pass"),
        ],
        borders=[(0, 0, 300, 0), (0, 50, 300, 50), (0, 100, 300, 100), (0, 0, 0, 100), (300, 0, 300, 100)],
    )
    doc = doctwill.load_bytes("regular.ppt", deck_with_table(regular))
    assert len(doc.tables) == 1
    assert "| Region | Units | Status |" in doc.content
    assert "| North | 42 | Pass |" in doc.content

    # 3x3 table with colspan=2 on header and rowspan=2 on left column + border lines.
    merged = ppt_table_group(
        [
            ((0, 0, 200, 50), "Metric Group"),
            ((200, 0, 300, 50), "Score"),
            ((0, 50, 100, 150), "Core"),
            ((100, 50, 200, 100), "Thermal"),
            ((200, 50, 300, 100), "94%"),
            ((100, 100, 200, 150), "Acoustic"),
            ((200, 100, 300, 150), "91%"),
        ],
        borders=[(0, 0, 200, 0), (200, 0, 300, 0), (0, 50, 100, 50), (100, 100, 300, 100)],
    )
    doc_m = doctwill.load_bytes("merged.ppt", deck_with_table(merged))
    assert len(doc_m.tables) == 1
    assert 'colspan="2"' in doc_m.content and 'rowspan="2"' in doc_m.content
    assert "Metric Group" in doc_m.content and "Thermal" in doc_m.content and "Acoustic" in doc_m.content


def test_a_ppt_table_keeps_its_grid_whatever_its_number_of_rows():
    # Each of more than a hundred rows is thinner than a hundredth of the table. The edges of the cells
    # of a row differ by a unit, as they do in real decks.
    def place(row, column):
        return column * 100, row * 30 + column % 2, column * 100 + 100, row * 30 + 30 + column % 2

    towns = [("Town", "People"), *((f"Town {n}", str(n * 1000)) for n in range(1, 400))]
    cells = [
        (place(row, column), text) for row, texts in enumerate(towns) for column, text in enumerate(texts)
    ]
    doc = doctwill.load_bytes("tall.ppt", deck_with_table(ppt_table_group(cells)), include_table_cells=True)
    (table,) = doc.tables
    assert [table["rows"], table["columns"], table["headers"]] == [400, 2, ["Town", "People"]]
    assert "| Town 399 | 399000 |" in doc.content
    # LibreOffice cuts the lower edge of a very high table to 16 bits. A group without height stays out.
    cells = [(place(row, column), f"{row}/{column}") for row in range(1200) for column in range(2)]
    for low, tables in ((36_000, 1), (0, 0)):
        space = ppt_record(0xF009, struct.pack("<4i", 0, 0, 200, low), version=1)
        edge = struct.pack("<3hH", 0, 0, 201, low + 1 & 0xFFFF)
        group = ppt_table_group(cells, place=(space, ppt_record(0xF010, edge)))
        assert len(doctwill.load_bytes("high.ppt", deck_with_table(group)).tables) == tables
    # A row that is hardly there, such as one that somebody uses as a line
    thin = [((0, 0, 500, 600), "Region"), ((500, 0, 1000, 600), "Units"), ((0, 600, 1000, 604), "")]
    thin += [((0, 604, 500, 1200), "North"), ((500, 604, 1000, 1200), "42")]
    doc = doctwill.load_bytes("thin.ppt", deck_with_table(ppt_table_group(thin)))
    assert len(doc.tables) == 1 and "Region" in doc.content and "42" in doc.content


def test_a_ppt_table_of_very_many_cells_takes_no_time():
    cells = [((0, 10 * n, 100, 10 * n + 10), f"T{n}") for n in range(60_000)]
    data = deck_with_table(ppt_table_group(cells))
    begin = time.perf_counter()
    doc = doctwill.load_bytes("many.ppt", data)
    assert time.perf_counter() - begin < 5
    assert "T59999" in doc.content


def ppt_wordart_shape(spid, text, *, hidden=False, gtext_disabled=False):
    raw = (text + "\x00").encode("utf-16le")
    entries = [(0x00C0 | 0xC000, len(raw))]
    if gtext_disabled:
        # [MS-ODRAW] §2.3.21.16: fUsefGtext (bit 30) = 1, fGtext (bit 14) = 0.
        entries.append((0x00FF, 0x4000_0000))
    else:
        entries.append((0x00FF, 0x4000_4000))
    if hidden:
        entries.append((0x03BF, 0x0002_0002))
    entries.sort(key=lambda pair: pair[0] & 0x3FFF)
    table = b"".join(struct.pack("<HI", pid, val) for pid, val in entries) + raw
    fsp = ppt_record(0xF00A, struct.pack("<II", spid, 0xA00), instance=136, version=2)
    fopt = ppt_record(0xF00B, table, instance=len(entries), version=3)
    anc = ppt_record(0xF010, struct.pack("<4h", 100, 100, 2000, 800))
    return ppt_holder(0xF004, fsp, fopt, anc)


def test_ppt_escher_wordart_gtextunicode_is_extracted_and_respects_hidden():
    persist = ppt_record(0x03F3, struct.pack("<IIiII", 2, 0, 1, 256, 0))
    document = ppt_holder(0x03E8, ppt_record(0x0FF0, persist, version=0xF))
    root_fsp = ppt_record(0xF00A, struct.pack("<II", 1024, 5), instance=0, version=2)
    hidden_grp_fsp = ppt_record(0xF00A, struct.pack("<II", 2000, 1), instance=0, version=2)
    hidden_grp_fopt = ppt_record(0xF00B, struct.pack("<HI", 0x03BF, 0x0002_0002), instance=1, version=3)
    hidden_grp = ppt_holder(
        0xF003,
        ppt_holder(0xF004, hidden_grp_fsp, hidden_grp_fopt),
        ppt_wordart_shape(2001, "HIDDEN_GROUP_ART"),
    )
    shapes = [
        ppt_holder(0xF004, root_fsp),
        ppt_wordart_shape(1025, "בדיקה\r\nLaunch Banner"),
        ppt_wordart_shape(1026, "HIDDEN_SHAPE_ART", hidden=True),
        ppt_wordart_shape(1027, "DISABLED_ART", gtext_disabled=True),
        hidden_grp,
    ]
    drawing = ppt_holder(0x040C, ppt_holder(0xF002, ppt_holder(0xF003, *shapes)))
    slide = ppt_holder(0x03EE, ppt_record(0x03EF, bytes(24), version=2), drawing)
    stream = document + slide
    stream += ppt_record(0x1772, struct.pack("<III", 1 | 2 << 20, 0, len(document)))
    edit = len(stream)
    stream += ppt_record(
        0x0FF5, struct.pack("<IHBBIIIIHH", 256, 0, 0, 3, 0, len(document) + len(slide), 1, 3, 1, 0)
    )
    user = ppt_record(0x0FF6, struct.pack("<IIIHHBBHI", 0x14, CLEAR, edit, 0, 0x03F4, 3, 0, 0, 8))
    raw = compound_file({"PowerPoint Document": padded(stream), "Current User": user.ljust(4096, b"\0")})
    doc = doctwill.load_bytes("wordart.ppt", raw)
    assert "בדיקה" in doc.content
    assert "Launch Banner" in doc.content
    for banned in ("HIDDEN_SHAPE_ART", "DISABLED_ART", "HIDDEN_GROUP_ART"):
        assert banned not in doc.content


def ppt95_rec(kind, payload, *, version=0, inst=0):
    return struct.pack("<IIII", kind, version, len(payload), inst) + payload


def ppt95_container(kind, *children, inst=0):
    return ppt95_rec(kind, b"".join(children), version=0xFFFF, inst=inst)


def ppt95_textbox(text_type, text):
    fa3 = ppt95_rec(0x0FA3, struct.pack("<I", text_type) + bytes(32))
    text_atom = ppt95_rec(0x07EE, text.encode("cp1252"), version=0, inst=53)
    fe0 = ppt95_container(0x0FE0, text_atom)
    fa2 = ppt95_container(0x0FA2, fa3, fe0)
    fa1 = ppt95_container(0x0FA1, fa2, inst=30)
    return ppt95_container(0x0BC2, fa1, inst=19)


def test_ppt95_16byte_records_extract_titles_body_and_notes():
    slide1 = ppt95_container(
        0x03EE,
        ppt95_container(
            0x03F0, ppt95_container(0x0BB8, ppt95_textbox(2, "Speaker note for slide one")), inst=37
        ),
        ppt95_container(
            0x0BB8,
            ppt95_textbox(6, "PowerPoint 95 Deck"),
            ppt95_textbox(5, "Subtitle line one\rSubtitle line two"),
            inst=20,
        ),
        inst=16,
    )
    slide2 = ppt95_container(
        0x03EE,
        ppt95_container(
            0x0BB8,
            ppt95_textbox(0, "Overview"),
            ppt95_textbox(1, "Café summary – item…"),
            inst=20,
        ),
        inst=16,
    )
    master = ppt95_container(
        0x03EE,
        ppt95_container(0x0BB8, ppt95_textbox(0, "Click to edit Master title style"), inst=20),
        inst=16,
    )
    doc_container = ppt95_container(
        0x03E8,
        ppt95_container(0x07D0, slide1, slide2, inst=10),
        ppt95_container(0x07D0, master, inst=11),
    )
    root = ppt95_container(0x0003, doc_container)
    header_stream = b"Microsoft (R) PowerPoint (R) Windows  \x00\x07\x01\x00\x00"
    raw = compound_file(
        {
            "Header": header_stream,
            "PersistentStorage Directory": b"\x07\x00\x22\x04" + bytes(24),
            "PowerPoint Document": root,
        }
    )
    doc = doctwill.load_bytes("legacy95.ppt", raw)
    assert "## PowerPoint 95 Deck" in doc.content
    assert "Subtitle line one" in doc.content and "Subtitle line two" in doc.content
    assert "## Overview" in doc.content
    assert "Café summary – item…" in doc.content
    assert "Click to edit Master title style" not in doc.content
    assert "Speaker note for slide one" not in doc.content
    assert doc.metadata["slide_count"] == 2
    assert doc.metadata["hidden_content"] == {"notes": 1}
