"""A slide list and a table may repeat a label but carry different styles and positions."""

import struct

import doctwill
import pytest
from test_hidden_pictures import ppt_record
from test_ppt_hidden_shapes import HIDE
from test_ppt_order import HEAD, TITLE, anchor, wordart
from test_ppt_outline import ppt_table_group
from test_ppt_titles import deck, line, text

TOPIC = "Water requirements"
SECTION = "Cooling"
POINTS = [
    "The north turbine needs a continuous flow of water during the entire inspection period while the return line is isolated for cleaning.",
    "A second pump must be available throughout the summer to keep the pressure stable in both sections of the circuit during operating hours.",
]


def comparison(label, place=(300, 2550, 5000, 1000)):
    space = ppt_record(0xF009, struct.pack("<4i", 0, 0, 200, 100), version=1)
    cells = [
        ((0, 0, 100, 50), "Circuit"),
        ((100, 0, 200, 50), "Flow"),
        ((0, 50, 100, 100), label),
        ((100, 50, 200, 100), "7 L/s"),
    ]
    return ppt_table_group(cells, place=[space, anchor(place)])


@pytest.mark.parametrize("table_first", [True, False])
@pytest.mark.parametrize("label", [SECTION, "Drains"])
def test_table_cells_do_not_take_the_place_of_a_section(tmp_path, table_first, label):
    title = text(HEAD, line(TOPIC, 32), kind=TITLE)
    head = text((300, 900, 5000, 350), line(SECTION, 22, True))
    body = text((300, 1300, 5000, 1100), *(line(words, bullet=True) for words in POINTS))
    table = comparison(label)
    parts = [table, head, body] if table_first else [head, body, table]
    path = tmp_path / "systems.ppt"
    path.write_bytes(deck(title, *parts, master_shapes=[wordart("Operating limits", (200, 3900, 3200, 300))]))
    doc = doctwill.load(path)
    assert len(doc.tables) == 1
    assert doc.content.count("Operating limits") == 1
    lines = [s for s in doc.content.splitlines() if s]
    assert lines[:4] == [f"## {TOPIC}", f"### {SECTION}", *(f"- {p}" for p in POINTS)], lines
    assert f"| {label} | 7 L/s |" in lines
    (item,) = doctwill.ingest(path)
    words = "\n".join(p["text"] for p in item.chunks)
    assert words.index(SECTION) < words.index(POINTS[0]) < words.index("7 L/s")


@pytest.mark.parametrize("hidden", [True, False])
def test_identical_table_and_slide_labels_keep_their_own_marks(tmp_path, hidden):
    path = tmp_path / "ports.pps"
    label = "Auxiliary circuit"
    note = text((300, 1000, 5000, 400), line(label, bullet=True), props=HIDE if hidden else ())
    first = comparison(label, (300, 1650, 2300, 1000))
    second = comparison(label, (3000, 1650, 2300, 1000))
    path.write_bytes(deck(first, note, second, text(HEAD, line(TOPIC, 32), kind=TITLE)))
    doc = doctwill.load(path)
    assert len(doc.tables) == 2
    assert doc.content.count(f"| {label} | 7 L/s |") == 2
    assert doc.content.count(f"- {label}") == int(not hidden)
    if not hidden:
        assert doc.content.index(f"- {label}") < doc.content.index("| Circuit |")


def test_a_table_without_a_matching_group_keeps_its_own_bullets(tmp_path):
    from test_hidden_pictures import ppt_holder
    from test_ppt_hidden_shapes import chars, text_header
    from test_ppt_order import form
    from test_ppt_titles import TEXT

    # An extra text on the group itself has no cell. The grid reader
    # can still recover the four cells even without matching the group.
    space = ppt_record(0xF009, struct.pack("<4i", 0, 0, 200, 100), version=1)
    flag = ppt_record(0xF122, struct.pack("<HI", 0x039F, 1), instance=1, version=3)
    extra = ppt_holder(0xF00D, text_header(4), chars("Spare"))
    group = ppt_holder(0xF004, space, form(0, 0x201), flag, anchor(TEXT), extra)
    cells = [
        text((x * 100, y * 50, 100, 50), line(value, bullet=y == 1), inside=True)
        for y, items in enumerate([["Location", "Quantity"], ["North", "East"]])
        for x, value in enumerate(items)
    ]
    path = tmp_path / "extra.ppt"
    title = text(HEAD, line(TOPIC, 32), kind=TITLE)
    path.write_bytes(deck(title, comparison("Return"), ppt_holder(0xF003, group, *cells)))
    doc = doctwill.load(path)
    assert len(doc.tables) == 2
    assert "| - North | - East |" in doc.content
