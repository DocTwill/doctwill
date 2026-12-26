"""Duplicate master IDs in the current directory name one stored shape tree."""

import struct
import time

import doctwill
import pytest
from test_hidden_pictures import compound_file, padded, ppt_holder, ppt_record
from test_ppt_hidden_shapes import CLEAR, HIDE, MASTER, SLIDE, document, drawing, persist, slide, text_shape


def build(parts):
    offsets, total = [], 0
    for part in parts:
        offsets.append(total)
        total += len(part)
    stream = b"".join(parts)
    directory = len(stream)
    stream += ppt_record(0x1772, struct.pack(f"<{1 + len(parts)}I", 1 | len(parts) << 20, *offsets))
    edit = len(stream)
    stream += ppt_record(
        0x0FF5, struct.pack("<IHBBIIIIHH", SLIDE, 0, 0, 3, 0, directory, 1, len(parts) + 1, 1, 0)
    )
    user = ppt_record(0x0FF6, struct.pack("<IIIHHBBHI", 0x14, CLEAR, edit, 0, 0x03F4, 3, 0, 0, 8))
    return compound_file({"PowerPoint Document": padded(stream), "Current User": user.ljust(4096, b"\0")})


def names(entries):
    return ppt_record(0x0FF0, b"".join(entries), instance=1, version=15)


def deck(n, m, mode, hidden=False):
    holders = [MASTER] if mode == "single" else [MASTER + i for i in range(n)]
    if mode == "repeat":
        holders = [MASTER] * n
    entries = [persist(2, holder) for holder in holders]
    label = document(range(3, 3 + n))
    label = ppt_holder(0x03E8, label[8:].replace(names([persist(2, MASTER)]), names(entries)))
    words = [text_shape(f"Fixed banner {i:03}") for i in range(m)]
    if hidden:
        words.append(text_shape("Invisible work", HIDE))
    master = ppt_holder(0x03F8, drawing(*words))
    details = [label, master]
    for i in range(n):
        page = bytearray(slide(text_shape(f"Body row {i:03}")))
        struct.pack_into("<I", page, 28, holders[i % len(holders)])
        details.append(bytes(page))
    return build(details)


@pytest.mark.parametrize("hidden", [False, True])
def test_many_names_for_one_master_retain_its_words_once_and_exclude_hidden_shapes(hidden):
    def read(mode):
        doc = doctwill.load_bytes("forms.ppt", deck(32, 36, mode, hidden))
        assert doc.content.count("Fixed banner") == 36
        assert doc.content.count("Body row") == 32
        assert "Invisible" not in doc.content
        return doc.content, doc.blocks, doc.warnings, doc.metadata.get("hidden_content")

    assert read("single") == read("many") == read("repeat")


def test_master_aliases_do_not_multiply_the_cost_of_its_shape_tree():
    # Same master, slide count and words. Measure process time and
    # compare the two inputs rather than requiring a particular CPU.
    single = deck(96, 72, "single")
    many = deck(96, 72, "many")

    def cost(raw):
        start = time.process_time()
        for n in range(1, 65):
            doc = doctwill.load_bytes("forms.ppt", raw)
            elapsed = time.process_time() - start
            if elapsed >= 0.025:
                break
        assert doc.content.count("Fixed banner") == 72
        return elapsed / n

    costs = [(cost(single), cost(many)) for _ in range(3)]
    baseline = sorted(plain for plain, _ in costs)[1]
    actual = sorted(aliases for _, aliases in costs)[1]
    assert actual < 4 * max(baseline, time.get_clock_info("process_time").resolution), costs


@pytest.mark.parametrize("follows", [False, True])
@pytest.mark.parametrize("distinct", [False, True])
def test_only_the_selected_master_can_supply_words(follows, distinct):
    # The slide names the last master. Its earlier alias may be the
    # first entry a reader encounters, but it need not be a copy.
    first = ppt_holder(0x03F8, drawing(text_shape("North gate"), text_shape("Old plan", HIDE)))
    second = ppt_holder(0x03F8, drawing(text_shape("South gate"), text_shape("Later plan", HIDE)))
    masters = [first, second] if distinct else [first]
    parts = document([2 + len(masters)])
    entries = names([persist(2, MASTER), persist(1 + len(masters), MASTER + 1)])
    changed = ppt_holder(0x03E8, parts[8:].replace(names([persist(2, MASTER)]), entries))
    page = bytearray(slide(text_shape("Open"), follows_master=follows))
    struct.pack_into("<I", page, 28, MASTER + 1)
    doc = doctwill.load_bytes("site.pps", build([changed, *masters, bytes(page)]))
    assert "Open" in doc.content and "plan" not in doc.content
    assert ("North gate" in doc.content) == (follows and not distinct)
    assert ("South gate" in doc.content) == (follows and distinct)
