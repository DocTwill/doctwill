"""BIFF8 shapes. Generate interleaved OfficeArt records, Obj and TxO as MS-XLS 2.4.170 specifies."""

import struct

import doctwill
import pytest
from test_damaged_xls import CONTINUE, EOF, OBJECT, TEXT, atom, note, told, wages, workbook

DRAWING = 0x00EC
TEXTBOX = atom(0, 0xF00D, b"")
CLIENT = atom(0, 0xF011, b"")


def properties(values):
    table = bytearray()
    extra = bytearray()
    for key, value in values:
        if isinstance(value, str):
            data = (value + "\0").encode("utf-16-le")
            extra.extend(data)
            key, value = key | 0x8000, len(data)
        table.extend(struct.pack("<HI", key, value))
    return atom(3 | (len(values) << 4), 0xF00B, table + extra)


def box(
    ident,
    text,
    *,
    row=1,
    col=1,
    last=None,
    flags=0,
    props=(),
    kind=6,
    secret=False,
    child=False,
    deleted=False,
    continued=False,
):
    """The shape owns both markers. The object's id and text live outside the OfficeArt stream."""
    shape_flags = 0x0A00 | (kind == 0) | (child << 1) | (deleted << 3)
    parts = atom(0x0CA2, 0xF00A, struct.pack("<II", 1024 + ident, shape_flags))
    parts += properties(props)
    if child:
        parts += atom(0, 0xF00F, struct.pack("<4i", 10, 20, 30, 40))
    else:
        right, bottom = last or (col + 1, row + 1)
        parts += atom(0, 0xF010, struct.pack("<9H", flags, col, 0, row, 0, right, 0, bottom, 0))
    parts += CLIENT
    drawing = atom(15, 0xF004, parts + (TEXTBOX if text is not None else b""))
    obj = (OBJECT, struct.pack("<HHHHH16x", 0x15, 0x12, kind, ident, 0))
    if text is None:
        return [(DRAWING, drawing), obj]
    drawing = drawing[: -len(TEXTBOX)]
    seq = [(DRAWING, drawing), obj, (CONTINUE if continued else DRAWING, TEXTBOX)]
    chunks = [b"\1" + text.encode("utf-16-le")] if isinstance(text, str) else text
    units = sum((len(chunk) - 1) // (1 + chunk[0]) for chunk in chunks)
    seq.append((TEXT, struct.pack("<H8xHH4x", secret << 15, units, 16 if units else 0)))
    if units:
        seq.extend((CONTINUE, chunk) for chunk in chunks)
        seq.append((CONTINUE, struct.pack("<8xH6x", units)))
    return seq


def group(parent, *members):
    records = [item for shape in (parent, *members) for item in shape]
    size = sum(len(data) for tag, data in records if tag == DRAWING)
    records[0] = DRAWING, struct.pack("<HHI", 15, 0xF003, size) + records[0][1]
    return records


def book(*shapes, hidden=(), hide=None):
    records = wages()
    ends = [i for i, (tag, _) in enumerate(records) if tag == EOF]
    records[ends[3] : ends[3]] = hidden
    records[ends[1] : ends[1]] = [item for shape in shapes for item in shape]
    if hide is not None:
        records.insert(ends[0], (0x008D, struct.pack("<H", hide)))
    return workbook(records)


def texts(doc):
    source = doc.content.encode()
    return [
        (b["source"]["row"], b["source"]["column"], source[b["start"] : b["end"]].decode())
        for b in doc.blocks
        if b["kind"] == "text" and b["source"].get("column")
    ]


def test_boxes_controls_and_other_shapes_keep_their_words_and_cell(tmp_path):
    # A surrogate pair crosses the boundary. Unicode compression also switches twice.
    symbol = "🦀".encode("utf-16-le")
    chunks = [b"\0caf\xe9 ", b"\1" + symbol[:2], b"\1" + symbol[2:], b"\0!"]
    first = box(1, "  水車\r\n  出口 ", row=0, props=[(0x380, "name"), (0x4381, "水路")])
    # Split inside the property table of the drawing itself.
    drawing = first[0][1]
    first[:1] = [(DRAWING, drawing[:29]), (CONTINUE, drawing[29:])]
    second = box(2, chunks, kind=30, continued=True, props=[(0x381, "café 🦀!")])
    third = box(3, "GO", kind=7, row=7, props=[(0x381, "photo.jpg")])
    # A writer can resume the drawing in a Continue after the formatting runs.
    third[0] = CONTINUE, third[0][1]
    data = book(
        box(4, None, col=0, props=[(0x381, "出発")]),
        first,
        second,
        third,
        box(5, None, col=4, props=[(0xC0, "Décor"), (0xFF, 0x40004000)]),
        box(6, "", col=5, props=[(0x381, "C:\\secrets\\path")]),
    )
    path = tmp_path / "places.xls"
    said = told(path, data)
    doc = doctwill.load(path)
    assert doc.warnings == []
    assert texts(doc) == [
        (1, 2, "Alt text: 水路"),
        (1, 2, "水車  \n出口"),
        (2, 1, "Alt text: 出発"),
        (2, 2, "café 🦀!"),
        (2, 5, "Décor"),
        (8, 2, "GO"),
    ]
    assert doc.content.index("Person 8") < doc.content.index("水車") < doc.content.index("Orte")
    assert "水車" in said["ingest"] and "水路" in doctwill.convert(path, to="text")


def test_a_hidden_box_or_group_hides_all_of_its_text_once(tmp_path):
    # The first group is the patriarch. Each nested group has one anchor for all of its children.
    root = [(DRAWING, atom(15, 0xF004, atom(2, 0xF00A, struct.pack("<II", 1024, 5))))]
    closed = group(
        box(8, None, kind=0, props=[(0x3BF, 0x20002)]),
        box(9, "secret group", child=True),
        box(10, "secret group", child=True),
    )
    open_group = group(box(11, None, row=3, col=5, kind=0), box(12, "開", child=True))
    data = book(
        group(root, closed, open_group),
        box(1, "secret", props=[(0x3BF, 0x20002), (0x381, "secret description")]),
        box(2, "secret", col=2),
        box(3, "secret", row=4),
        box(4, "secret", secret=True, kind=13),
        box(5, "secret", deleted=True),
        box(6, "fixed", row=4, flags=2),
        box(7, "partial", col=2, last=(4, 2), props=[(0x3BF, 2)]),
        hidden=box(8, "secret sheet"),
    )
    path = tmp_path / "folds.xls"
    told(path, data)
    doc = doctwill.load(path)
    assert doc.warnings == []
    assert doc.metadata["hidden_content"]["shapes"] == 6
    assert doc.metadata["hidden_content"]["sheets"] == 1
    assert texts(doc) == [(2, 3, "partial"), (4, 6, "開"), (5, 2, "fixed")]


@pytest.mark.parametrize("mode", [1, 2])
def test_placeholders_and_hidden_workbook_objects_withhold_text(mode):
    data = book(box(1, "secret"), box(2, None, props=[(0x381, "secret")]), hide=mode)
    doc = doctwill.load_bytes("closed.xls", data)
    assert doc.metadata["hidden_content"]["shapes"] == 2 and not doc.warnings
    assert "secret" not in str(doc.to_dict())


def noted(path):
    """The notes in the passages of a file."""
    (given,) = doctwill.ingest(path)
    return [chunk["text"] for chunk in given.chunks if chunk["kind"] == "note"]


def test_a_cell_comment_is_not_a_second_text_box(tmp_path):
    path = tmp_path / "note.xls"
    path.write_bytes(book(box(1, "once", kind=25), box(2, "twice"), note(1, 1, 1, "once")[-1:]))
    doc = doctwill.load(path)
    assert "once" not in doc.content and doc.metadata["hidden_content"]["notes"] == 1
    assert texts(doc) == [(2, 2, "twice")] and not doc.warnings
    assert noted(path) == ["Löhne › Notes\nPerson 1 · Level (B2, Ann): once"]


@pytest.mark.parametrize(
    "damage",
    [
        "drawing",
        "object",
        "anchor",
        "length",
        "marker",
        "txo",
        "missing",
        "flag",
        "extra",
        "text",
        "runs",
        "duplicate",
        "count",
    ],
)
def test_a_broken_drawing_costs_only_its_shape(damage):
    records = box(2, "not for release", props=[(0x381, "private")])
    if damage == "duplicate":
        records += box(2, "other private")
    elif damage == "missing":
        records = records[:3]
    else:
        index = {
            "object": 1,
            "marker": 2,
            "txo": 3,
            "flag": 4,
            "text": 4,
            "extra": 4,
            "runs": 5,
            "count": 3,
        }.get(damage, 0)
        tag, data = records[index]
        if damage == "anchor":
            at = data.index(b"\x10\xf0") + 8
            data = data[:at] + b"\xff\xff" + data[at + 2 :]
        elif damage == "length":
            data = data[:4] + b"\xff" * 4 + data[8:]
        elif damage == "count":
            data = data[:10] + b"\xff\xff" + data[12:]
        elif damage == "flag":
            data = b"\x02" + data[1:]
        elif damage == "extra":
            data += b"\0\0"
        else:
            data = data[:7]
        records[index] = tag, data
    doc = doctwill.load_bytes("cut.xls", book(box(1, "before"), records, box(3, "after")))
    assert texts(doc) == [(2, 2, "before"), (2, 2, "after")]
    assert "Person 5" in doc.content and "Tainan" in doc.content
    assert "private" not in str(doc.to_dict()) and "not for release" not in doc.content
    assert doc.metadata["incomplete"] and len(doc.warnings) == 1
    assert "drawing records" in doc.warnings[0] and "Löhne" in doc.warnings[0]


def test_a_note_cannot_publish_a_hidden_shape_with_the_same_id(tmp_path):
    data = book(
        box(1, "secret", props=[(0x3BF, 0x20002)]),
        note(1, 1, 1, "ignored")[-1:],
        box(2, "visible"),
        note(2, 1, 3, "normal note"),
    )
    path = tmp_path / "conflict.xls"
    path.write_bytes(data)
    doc = doctwill.load(path)
    assert "secret" not in str(doc.to_dict())
    assert "visible" in doc.content and "normal note" not in doc.content
    assert len(doc.warnings) == 1 and "drawing records" in doc.warnings[0]
    assert noted(path) == ["Löhne › Notes\nPerson 2 · Level (B3, Ann): normal note"]


def test_each_chart_has_its_own_ids_and_coordinates():
    from test_damaged_xls import BOF

    def in_chart(text):
        records = box(1, text)
        before, after = records[0][1].split(struct.pack("<HHI", 0, 0xF010, 18))
        anchor = struct.pack("<Hiiii", 2, 500, 450, 900, 730)
        records[0] = DRAWING, before + atom(0, 0xF010, anchor) + after[18:]
        return records

    def embedded(ident, text, row):
        chart = box(ident, None, kind=5, row=row, col=5)
        return chart + [(BOF, struct.pack("<4H", 0x600, 0x20, 0, 0)), *in_chart(text), (EOF, b"")]

    data = book(box(1, "caption"), embedded(2, "開", 3), embedded(3, "secret", 4))
    doc = doctwill.load_bytes("embedded.xls", data)
    assert texts(doc) == [(2, 2, "caption"), (4, 6, "開")]
    assert not doc.warnings and doc.metadata["hidden_content"]["shapes"] == 1
    assert "secret" not in str(doc.to_dict())
    # A chart tab has no grid. There is no row or column to cite.
    records = wages()
    start = [i for i, (tag, _) in enumerate(records) if tag == BOF][2]
    end = [i for i, (tag, _) in enumerate(records) if tag == EOF][2]
    records[start:end] = [(BOF, struct.pack("<4H", 0x600, 0x20, 0, 0)), *in_chart("Chart box")]
    doc = doctwill.load_bytes("tab.xls", workbook(records))
    assert not doc.warnings and "Chart box" in doc.content
    (source,) = [
        b["source"] for b in doc.blocks if b["kind"] == "text" and b["source"].get("sheet") == "Orte"
    ]
    assert source["sheet"] == "Orte" and source.get("column") is None and source.get("row") is None


def test_a_drawing_without_cells_and_formatting_in_several_records():
    from test_damaged_xls import BOF

    records = wages()
    start = [i for i, (tag, _) in enumerate(records) if tag == BOF][1]
    end = [i for i, (tag, _) in enumerate(records) if tag == EOF][1]
    shape = box(1, "standalone")
    runs = shape.pop()[1]
    shape.extend([(CONTINUE, runs[:8]), (CONTINUE, runs[8:])])
    records[start + 1 : end] = shape
    doc = doctwill.load_bytes("standalone.xls", workbook(records))
    assert texts(doc) == [(2, 2, "standalone")] and not doc.warnings


def test_a_short_description_cannot_take_bytes_from_the_caption_or_next_shape():
    bad = box(2, "private", props=[(0x381, "hidden")])
    drawing = bad[0][1]
    key = struct.pack("<HI", 0x8381, 14)
    assert key in drawing
    bad[0] = DRAWING, drawing.replace(key, struct.pack("<HI", 0x8381, 0xFFFFFFFF))
    doc = doctwill.load_bytes("short.xls", book(bad, box(3, "visible")))
    assert texts(doc) == [(2, 2, "visible")] and len(doc.warnings) == 1
    assert "private" not in str(doc.to_dict()) and "hidden" not in doc.content


def test_drawing_text_obeys_the_output_budget():
    data = book(box(1, "x" * 3000))
    doc = doctwill.load_bytes("long.xls", data, max_output_bytes=1024)
    assert "Tainan" in doc.content and "xxx" not in doc.content and doc.metadata["incomplete"]
    assert doc.warnings == ["Left out a text box of sheet Löhne: max_output_bytes (1024) is reached."]


@pytest.mark.parametrize("index", [1, 2, 3])
def test_even_a_fixed_length_cell_interrupts_a_drawing_link(index):
    records = box(1, "unplaced")
    records.insert(index, (0x0203, struct.pack("<HHHd", 12, 0, 0, 98.25)))
    doc = doctwill.load_bytes("interrupted.xls", book(records, box(2, "visible")))
    assert texts(doc) == [(2, 2, "visible")]
    assert "98.25" in doc.content and "unplaced" not in doc.content
    assert len(doc.warnings) == 1 and "drawing records" in doc.warnings[0]
