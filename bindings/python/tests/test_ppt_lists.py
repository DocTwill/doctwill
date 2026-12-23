"""Bullets and automatic numbers of binary decks. [MS-PPT] keeps a bullet as a flag of a paragraph run or
of the master's style, and a number in the tag ___PPT9 of the shape or, for outline text, of the document."""

import struct

import doctwill
from test_hidden_pictures import compound_file, padded, ppt_holder, ppt_record
from test_ppt_outline import CLEAR, chars, header, ppt_table_group, shape

BODY, OTHER, HALF_BODY = 1, 4, 7
ROMAN, PERIOD, LETTER = 6, 3, 9


def style(text, runs, names=None):
    """StyleTextPropAtom: a level and a bullet flag (or None, to say nothing) for each paragraph, and the
    entry of `numbers` that each paragraph names."""
    lengths = [len(line) + 1 for line in text.split("\r")]
    body = b""
    for length, (level, bullet) in zip(lengths, runs, strict=True):
        body += struct.pack("<IHI", length, level, bullet is not None)
        body += b"" if bullet is None else struct.pack("<H", bullet)
    for length, name in zip(lengths, names or [0] * len(lengths), strict=True):
        body += struct.pack("<IIH", length, 0x3C00, name << 10)
    return ppt_record(0x0FA1, body)


def numbers(*entries):
    """StyleTextProp9Atom: for each entry a scheme and a start, () for a number that names neither, or None."""
    body = b""
    for entry in entries:
        mask = 0 if entry is None else 0x3000000 if entry else 0x2000000
        body += struct.pack("<I", mask) + b"".join(struct.pack("<H", n) for n in (1, *(entry or ())) if mask)
        body += bytes(8)
    return ppt_record(0x0FAC, body)


def tag(*records):
    data = ppt_record(0x138B, b"".join(records))
    return ppt_holder(0x1388, ppt_holder(0x138A, ppt_record(0x0FBA, "___PPT9".encode("utf-16-le")), data))


def box(kind, text, runs, names=None, entries=()):
    """A shape that keeps its text, with its numbers in its own tag."""
    fsp = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    data = [ppt_holder(0xF011, tag(numbers(*entries)))] if entries else []
    return ppt_holder(
        0xF004, fsp, *data, ppt_holder(0xF00D, header(kind), chars(text), style(text, runs, names))
    )


def master_style(kind, *bullets):
    """TextMasterStyleAtom: whether each level bears a bullet, or None where it does not say."""
    body = struct.pack("<H", len(bullets))
    for level, bullet in enumerate(bullets):
        body += struct.pack("<H", level) if kind >= 5 else b""
        body += struct.pack("<I", bullet is not None)
        body += (b"" if bullet is None else struct.pack("<H", bullet)) + bytes(4)
    return ppt_record(0x0FA3, body, instance=kind)


def deck(*shapes, outline=(), styles=(), info=b"", fonts=()):
    """One slide with a title, its outline texts, a main master with its styles, the document's tag and fonts."""

    def persist(place, name):
        return ppt_record(0x03F3, struct.pack("<IIiII", place, 0, 1, name, 0))

    lists = ppt_record(0x0FF0, persist(3, 0x80000000), instance=1, version=0xF)
    names = [name.encode("utf-16-le").ljust(64, b"\0") + b"\0\0\4\0" for name in fonts]
    entities = [ppt_record(0x0FB7, name, instance=place) for place, name in enumerate(names)]
    lists = ppt_holder(0x03F2, ppt_holder(0x07D5, *entities)) + lists + ppt_holder(0x07D0, info)
    lists += ppt_record(0x0FF0, persist(2, 256) + b"".join(outline), version=0xF)
    document = ppt_holder(0x03E8, lists)
    group = ppt_holder(0xF004, ppt_record(0xF00A, struct.pack("<II", 1024, 5), version=2))
    drawn = ppt_holder(0xF003, group, shape(header(0), chars("Harvest")), *shapes)
    atom = ppt_record(0x03EF, struct.pack("<I8xIII", 1, 0x80000000, 0, 7), version=2)
    slide = ppt_holder(0x03EE, atom, ppt_holder(0x040C, ppt_holder(0xF002, drawn)))
    master = ppt_holder(0x03F8, *styles)
    stream = document + slide + master
    stream += ppt_record(0x1772, struct.pack("<IIII", 1 | 3 << 20, 0, len(document), len(document + slide)))
    edit = len(stream)
    places = struct.pack("<IHBBIIIIHH", 256, 0, 0, 3, 0, len(document + slide + master), 1, 4, 1, 0)
    stream += ppt_record(0x0FF5, places)
    user = ppt_record(0x0FF6, struct.pack("<IIIHHBBHI", 0x14, CLEAR, edit, 0, 0x03F4, 3, 0, 0, 8))
    return compound_file({"PowerPoint Document": padded(stream), "Current User": user.ljust(4096, b"\0")})


def read(tmp_path, *shapes, **more):
    path = tmp_path / "deck.ppt"
    path.write_bytes(deck(*shapes, **more))
    title, _, text = doctwill.load(str(path)).content.partition("\n\n")
    assert title == "## Harvest"
    return text


def test_a_paragraph_bears_the_bullet_of_its_run_or_of_the_master(tmp_path):
    text = "Wheat\rWinter\rSpring\rA remark\rBarley"
    runs = [(0, None), (1, None), (1, None), (0, False), (0, None)]
    outline = [header(0), header(BODY), chars(text), style(text, runs)]
    shown = "- Wheat\n  - Winter\n  - Spring\n\nA remark\n\n- Barley"
    ref = shape(ppt_record(0x0F9E, struct.pack("<i", 1)))
    assert read(tmp_path, ref, outline=outline, styles=[master_style(BODY, True, True)]) == shown
    # Without the master's word there is no bullet, and the paragraphs are as they were.
    plain = "Wheat\n\nWinter\n\nSpring\n\nA remark\n\nBarley"
    assert read(tmp_path, ref, outline=outline) == plain
    assert read(tmp_path, ref, outline=outline, styles=[master_style(OTHER, True, True)]) == plain
    # A box bears bullets of its own.
    assert read(tmp_path, box(OTHER, "Oats\rRye", [(0, True), (0, True)])) == "- Oats\n- Rye"


def test_half_a_body_leaves_open_what_the_whole_body_says(tmp_path):
    half = box(HALF_BODY, "Wheat\rWinter", [(0, None), (1, None)])
    body, own = master_style(BODY, True, True), master_style(HALF_BODY, None, None)
    assert read(tmp_path, half, styles=[body, own]) == "- Wheat\n  - Winter"
    off = master_style(HALF_BODY, False, None)
    assert read(tmp_path, half, styles=[body, off]) == "Wheat\n\nWinter"


def test_a_number_is_shown_in_its_scheme_and_from_its_start(tmp_path):
    text = "Plough\rin March\rin April\rSow\rReap\rThresh"
    runs = [(0, True), (1, True), (1, True), (0, True), (0, True), (0, True)]
    # Each run of characters names the next entry. The first entry of this box belongs to no run.
    entries = [None, (PERIOD, 1), (LETTER, 1), (PERIOD, 1), (ROMAN, 4)]
    shapes = [box(OTHER, text, runs, [1, 2, 2, 3, 4, 4], entries)]
    shown = "1. Plough\n   - a) in March\n   - b) in April\n2. Sow\n- iv. Reap\n- v. Thresh"
    assert read(tmp_path, *shapes) == shown
    # A number without a scheme is `1.`, and a bullet that is off takes its number with it.
    shapes = [box(OTHER, "Plough\rSow\rReap", [(0, True), (0, True), (0, False)], [0, 0, 0], [()])]
    assert read(tmp_path, *shapes) == "1. Plough\n2. Sow\n\nReap"


def test_the_numbers_of_an_outline_text_stand_in_the_document(tmp_path):
    first, second = "Plough\rSow", "Reap\rThresh"
    runs = [(0, True), (0, True)]
    outline = [
        header(BODY),
        chars(first),
        style(first, runs),
        header(BODY),
        chars(second),
        style(second, runs),
    ]

    def entry(slide, place):
        return ppt_record(0x0FAF, struct.pack("<II", slide, BODY), instance=place) + numbers((LETTER, 3))

    refs = [shape(ppt_record(0x0F9E, struct.pack("<i", place))) for place in (0, 1)]
    # The first entry is for another slide, the second one for the second text of this slide.
    info = tag(ppt_holder(0x0FAE, entry(257, 0), entry(256, 1)))
    shown = "- Plough\n- Sow\n\n- c) Reap\n- d) Thresh"
    assert read(tmp_path, *refs, outline=outline, info=info) == shown


def test_a_table_keeps_the_numbers_of_its_cells(tmp_path):
    cells = [((0, 0, 100, 50), "Step"), ((100, 0, 200, 50), "Month"), ((0, 50, 100, 100), None)]
    cells.append(((100, 50, 200, 100), "March"))
    borders = [(0, 50, 200, 50), (100, 0, 100, 100)]
    group = ppt_table_group(cells, borders)
    # The cell without text gets two numbered lines in place of nothing.
    fsp = ppt_record(0xF00A, struct.pack("<II", 2003, 0xA00), instance=1, version=2)
    anchor = ppt_record(0xF00F, struct.pack("<4i", 0, 50, 100, 100))
    text, runs = "Plough\rSow", [(0, True), (0, True)]
    data = ppt_holder(0xF011, tag(numbers((PERIOD, 1))))
    words = ppt_holder(0xF00D, header(OTHER), chars(text), style(text, runs))
    empty, full = ppt_holder(0xF004, fsp, anchor), ppt_holder(0xF004, fsp, anchor, data, words)
    assert empty in group
    group = ppt_holder(0xF003, group[8:].replace(empty, full))
    shown = "| Step | Month |\n| --- | --- |\n| 1. Plough<br>2. Sow | March |"
    assert read(tmp_path, group) == shown


def test_passages_and_search_units_show_the_marks(tmp_path):
    path = tmp_path / "deck.ppt"
    text = "Plough\rSow"
    path.write_bytes(deck(box(OTHER, text, [(0, True), (0, True)], [0, 0], [(LETTER, 1)])))
    passage = doctwill.convert(str(path), to="chunks")[0]
    assert "- a) Plough\n- b) Sow" in passage["text"]
    assert any("a) Plough" in unit["text"] and "b) Sow" in unit["text"] for unit in passage["embed"])


def test_a_style_that_breaks_off_keeps_the_words(tmp_path):
    fsp = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    whole = style("Oats\rRye", [(0, True), (0, True)])
    for size in range(9, len(whole)):
        cut = ppt_record(0x0FA1, whole[8:size])
        data = ppt_holder(0xF011, tag(ppt_record(0x0FAC, bytes(range(size)))))
        found = ppt_holder(0xF004, fsp, data, ppt_holder(0xF00D, header(OTHER), chars("Oats\rRye"), cut))
        assert "Oats" in (text := read(tmp_path, found)) and "Rye" in text
