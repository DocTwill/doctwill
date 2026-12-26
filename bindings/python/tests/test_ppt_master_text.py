"""Master text can live in an outline slot or a WordArt property."""

import struct

import doctwill
import pytest
from test_hidden_pictures import ppt_holder, ppt_record
from test_ppt_hidden_shapes import (
    HIDE,
    MASTER,
    chars,
    document,
    drawing,
    fopt,
    slide,
    text_header,
    text_shape,
)
from test_ppt_master_aliases import build, names
from test_ppt_order import SIZE, anchor, form, wordart


def master_file(
    *,
    hidden=False,
    follows=True,
    placeholder=False,
    outside=False,
    kind=4,
    art=False,
    placed=True,
    direct=False,
    hidden_ref=False,
):
    # Standalone boxes can name an entry of the master outline just like
    # a text box on a slide. It is the role, not the words, that matters.
    from test_ppt_hidden_shapes import persist

    record = document([3, 4], size=SIZE)
    data = [persist(2, MASTER, 1), text_header(kind), chars("Station announcement")]
    if direct:
        data = [persist(2, MASTER)]
    first = names([persist(2, MASTER)])
    updated = ppt_holder(0x03E8, record[8:].replace(first, names(data)))
    props = [fopt(HIDE)] if hidden else []
    position = (6000 if outside else 200, 3800, 3600, 400)
    if placeholder:
        props.append(ppt_holder(0xF011, ppt_record(0x0BC3, struct.pack("<iBBH", -1, 1, 0, 0))))
    text = ppt_holder(0xF00D, ppt_record(0x0F9E, struct.pack("<I", 0)))
    if direct:
        text = ppt_holder(0xF00D, text_header(kind), chars("Station announcement"))
    shown = ppt_holder(0xF004, form(), *props, anchor(position) if placed else b"", text)
    if art:
        shown = wordart("Station announcement", position, HIDE if hidden else ())
    master = ppt_holder(0x03F8, drawing(shown))
    pages = [slide(text_shape(f"Body {n}"), follows_master=follows) for n in (1, 2)]
    if hidden_ref:
        info = ppt_record(0x03F9, bytes(10) + struct.pack("<H", 4) + bytes(4))
        pages[0] = ppt_holder(0x03EE, pages[0][8:], info)
        pages[1] = slide(text_shape("Body 2"), follows_master=False)
    return build([updated, master, *pages])


@pytest.mark.parametrize("art", [False, True])
def test_a_visible_master_label_is_read_only_once_for_all_its_slides(tmp_path, art):
    path = tmp_path / "deck.ppt"
    path.write_bytes(master_file(art=art))
    doc = doctwill.load(path)
    assert doc.content.count("Station announcement") == 1
    assert doc.metadata["slide_count"] == 2
    assert doc.blocks[-1]["source"]["type"] == "document"
    (item,) = doctwill.ingest(path)
    assert sum(packet["text"].count("Station announcement") for packet in item.chunks) == 1


@pytest.mark.parametrize(
    "settings",
    [
        {"hidden": True},
        {"follows": False},
        {"placeholder": True},
        {"kind": 0},
        {"kind": 1},
        {"outside": True},
        {"placed": False},
        {"hidden_ref": True},
        {"art": True, "hidden_ref": True},
        {"art": True, "hidden": True},
        {"art": True, "follows": False},
        {"art": True, "outside": True},
    ],
)
def test_master_labels_require_a_visible_non_placeholder_and_a_live_reference(tmp_path, settings):
    path = tmp_path / "deck.ppt"
    path.write_bytes(master_file(**settings))
    assert "Station announcement" not in doctwill.load(path).content
    (item,) = doctwill.ingest(path)
    assert "Station announcement" not in str(item.chunks)


@pytest.mark.parametrize(
    "settings", [{}, {"hidden": True}, {"follows": False}, {"outside": True}, {"placeholder": True}]
)
def test_inline_master_text_still_follows_the_same_visibility_rules(settings):
    raw = master_file(direct=True, **settings)
    doc = doctwill.load_bytes("direct.pps", raw)
    assert doc.content.count("Station announcement") == (0 if settings else 1)


@pytest.mark.parametrize(
    "case", ["placeholder", "group", "field", "missing type", "unknown", "unused", "extra"]
)
def test_ambiguous_master_records_and_legacy_field_text_stay_out(case):
    from test_ppt_hidden_shapes import group_shape, persist
    from test_ppt_order import wordart

    frame = (200, 3700, 3000, 400)
    label = "Unused template"
    atom = text_header(4) if case != "missing type" else ppt_record(0x0F9F, b"")
    outline = [persist(2, MASTER, 1), atom, chars(label)]
    if case == "field":
        outline.append(ppt_record(0x0FFA, struct.pack("<I", 0)))
    reference = ppt_record(0x0F9E, struct.pack("<I", 2 if case == "unknown" else 0))
    text = ppt_holder(0xF00D, reference, reference if case == "extra" else b"")
    shown = ppt_holder(0xF004, form(), anchor(frame), text)
    if case == "unused":
        shown = b""
    if case == "group":
        shown = group_shape(shown, wordart(label, frame), props=HIDE)
    if case == "placeholder":
        info = ppt_holder(0xF011, ppt_record(0x0BC3, struct.pack("<iBBH", -1, 1, 0, 0)))
        shown = ppt_holder(0xF004, wordart(label, frame)[8:], info)
    part = document([3], size=SIZE)
    updated = ppt_holder(0x03E8, part[8:].replace(names([persist(2, MASTER)]), names(outline)))
    raw = build([updated, ppt_holder(0x03F8, drawing(shown)), slide(text_shape("Page"))])
    assert label not in doctwill.load_bytes("example.ppt", raw).content


@pytest.mark.parametrize("follows", [False, True])
def test_a_title_master_follows_its_own_show_master_objects_flag(follows):
    from test_ppt_hidden_shapes import persist

    base = document([4, 5], size=SIZE)
    entries = names([persist(2, MASTER), persist(3, MASTER + 1)])
    doc = ppt_holder(0x03E8, base[8:].replace(names([persist(2, MASTER)]), entries))
    main = ppt_holder(0x03F8, drawing(wordart("Base stamp", (200, 3800, 3500, 300))))
    title = slide(wordart("Top stamp", (200, 3200, 3500, 300)), follows_master=follows)
    pages = []
    for i in (1, 2):
        page = bytearray(slide(text_shape(f"Summary {i}")))
        struct.pack_into("<I", page, 28, MASTER + 1)
        pages.append(bytes(page))
    result = doctwill.load_bytes("report.pps", build([doc, main, title, *pages]))
    assert result.content.count("Top stamp") == 1
    assert result.content.count("Base stamp") == int(follows)


def test_a_master_keeps_a_shared_inline_and_wordart_label_once():
    from test_ppt_order import deck as legacy_deck
    from test_ppt_order import text

    frame = (200, 3700, 3000, 400)
    label = "Centre stamp"
    master = [text(label, frame), wordart(label, frame), wordart("Second stamp", (200, 3100, 3000, 400))]
    raw = legacy_deck([text_shape("First")], [text_shape("Second")], master_shapes=master)
    doc = doctwill.load_bytes("deck.ppt", raw)
    assert doc.content.count(label) == doc.content.count("Second stamp") == 1


def test_a_slide_named_in_the_master_list_is_not_a_second_copy_of_its_own_art():
    from test_ppt_hidden_shapes import persist

    part = document([3], size=SIZE)
    updated = ppt_holder(0x03E8, part[8:].replace(names([persist(2, MASTER)]), names([persist(3, MASTER)])))
    page = slide(text_shape("First"), wordart("Side note", (200, 3700, 3000, 400)))
    raw = build([updated, ppt_holder(0x03F8, drawing()), page])
    doc = doctwill.load_bytes("deck.ppt", raw)
    assert doc.content.count("Side note") == 1
