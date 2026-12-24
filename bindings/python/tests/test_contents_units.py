"""A passage tells where tables of contents, lists of figures and indexes stand in it. Long ones are search units of their
own, and each of them says so."""

import json
import textwrap

import doctwill
import pytest
from doctwill.layers import ChunkPacket
from reportlab.pdfgen.canvas import Canvas
from test_pdf_contents import FONT, LEFT, SIZE, entry

TITLES = [
    "Introduction",
    "Water supply",
    "Pumps and valves",
    "Tanks",
    "Maintenance",
    "Spare parts",
    "Safety rules",
    "Annex",
]
PAGES = [4, 9, 17, 17, 28, 31, 40, 52]
TEXT = "The pump starts when the level in the tank falls below the lower mark and stops at the upper one."


def read(path, name, text, **options):
    (path / name).write_text(text, encoding="utf-8")
    (document,) = doctwill.ingest(path / name, **options)
    return document.chunks


def rows(titles, numbers, between="\t"):
    return "\n\n".join(f"{title}{between}{number}" for title, number in zip(titles, numbers, strict=True))


def sections(titles=TITLES):
    return "\n\n".join(f"# {title}\n\n{TEXT} {title} come with every order." for title in titles)


def long(parts):
    """The titles and pages of a list with eight entries for each part of a manual, 384 tokens from the sixth part on."""
    titles = [f"{title} of mill {part + 1}" for part in range(parts) for title in TITLES]
    return titles, [page + 60 * part for part in range(parts) for page in PAGES]


def stretch(packet, unit):
    return packet["text"][slice(*unit["span"])]


def places(packet):
    return [packet["text"][a:b] for a, b in packet.get("contents", ())]


def test_contents_are_units_apart_from_the_text_around_them(tmp_path):
    titles, pages = long(8)
    text = f"# Manual\n\nSecond edition\n\n# Contents\n\n{rows(titles, pages)}\n\n{sections()}\n"
    (packet,) = read(tmp_path, "a.md", text)
    entries = rows(titles, pages).replace("\n\n", "\n")
    # The passage stays whole and says where the list stands in it.
    assert places(packet) == [entries]
    lists = [unit for unit in packet.units if unit.get("contents")]
    assert "\n".join(stretch(packet, unit) for unit in lists) == f"# Contents\n{entries}"
    others = [unit for unit in packet.units if "contents" not in unit]
    assert not any("\t" in unit["text"] for unit in others)
    assert all(any(f"{title} come with" in unit["text"] for unit in others) for title in TITLES)
    assert "\n".join(stretch(packet, unit) for unit in packet.units) == packet["text"]


def test_short_contents_stay_with_the_text_around_them(tmp_path):
    entries = rows(TITLES, PAGES)
    text = f"# Manual\n\nSecond edition\n\n# Contents\n\n{entries}\n\n{sections()}\n"
    (packet,) = read(tmp_path, "a.md", text)
    assert places(packet) == [entries.replace("\n\n", "\n")]
    first = packet.units[0]
    assert "Second edition" in first["text"] and f"{TEXT} Introduction" in first["text"]
    assert not any("contents" in unit for unit in packet.units)
    # Alone in a passage they are the unit of that passage.
    (packet,) = read(tmp_path, "b.md", f"# Contents\n\n{entries}\n")
    assert [unit["contents"] for unit in packet.units] == [True]


def test_the_last_few_entries_stay_with_the_text_below_them(tmp_path):
    for parts in range(6, 14):
        titles, pages = long(parts)
        (packet,) = read(tmp_path, "a.md", f"# Contents\n\n{rows(titles, pages)}\n\n{sections()}\n")
        *lists, last = [unit for unit in packet.units if "\t" in stretch(packet, unit)]
        assert lists and all(unit["contents"] for unit in lists)
        few = [line for line in stretch(packet, last).split("\n") if "\t" in line]
        assert (TEXT in last["text"]) == ("contents" not in last)
        assert len(few) < 13 if TEXT in last["text"] else len(few) > 9, (parts, len(few))


def test_a_stored_packet_and_convert_give_the_same_units(tmp_path):
    (tmp_path / "a.md").write_text(f"# Contents\n\n{rows(*long(8))}\n\n{sections()}\n", encoding="utf-8")
    (document,) = doctwill.ingest(tmp_path / "a.md")
    (packet,) = document.chunks
    assert ChunkPacket(json.loads(json.dumps(packet))).units == packet.units
    (chunk,) = doctwill.convert(tmp_path / "a.md", to="chunks")
    said = [unit.get("contents", False) for unit in packet.units]
    assert [unit.get("contents", False) for unit in chunk["embed"]] == said
    assert said[0] and not said[-1]
    (chunk,) = doctwill.convert(tmp_path / "a.md", to="chunks", layers=("content", "detail"))
    assert [unit.get("contents", False) for unit in chunk["embed"]] == [False, *said]


def test_contents_longer_than_a_passage_say_so_in_each(tmp_path):
    shared = 0
    for parts in range(3, 7):
        titles, pages = long(parts)
        text = f"Contents\n\n{rows(titles, pages)}\n\n{TEXT}\n"
        *lists, last = read(tmp_path, "a.txt", text, chunk_size=100)
        assert lists
        for packet in lists:
            assert packet["contents"] == [[0, len(packet["text"])]]
            assert all(unit["contents"] for unit in packet.units)
        # The last entries can share a passage with the text below them.
        assert not any("contents" in unit for unit in last.units)
        if last["text"] != TEXT:
            shared += 1
            ((start, end),) = last["contents"]
            assert (start, last["text"][end:]) == (0, f"\n{TEXT}")
    assert shared


@pytest.mark.parametrize(
    ("titles", "numbers", "between"),
    [
        # Prices, results, a cast and the rooms of a house.
        (["Adults", "Children", "Families", "Groups", "Schools"], [12, 8, 30, 25, 5], " .......... "),
        (["Red team", "Blue team", "Green team", "White team", "Black team"], [61, 54, 47, 33, 12], "\t"),
        (["The miller", "His wife", "A child", "Two farmers"], ["R. Oak", "L. Ash", "M. Elm", "all"], "\t"),
        (["Kitchen", "Office", "Library", "Store", "Workshop"], [101, 102, 103, 104, 105], "\t"),
        (["Meeting", "Lunch", "Tour of the mill"], ["9:00", "12:30", "14:00"], "\t"),
    ],
)
def test_other_lists_with_numbers_are_no_contents(tmp_path, titles, numbers, between):
    text = f"# The mill\n\n{rows(titles, numbers, between)}\n\n{TEXT}\n"
    (packet,) = read(tmp_path, "a.md", text)
    assert "contents" not in packet
    (unit,) = packet.units
    assert unit["kind"] == "content" and "contents" not in unit


def test_titles_that_stand_again_make_contents_without_a_name(tmp_path):
    (packet,) = read(tmp_path, "a.md", f"# Manual\n\n{rows(TITLES, PAGES)}\n\n{sections()}\n")
    assert places(packet) == [rows(TITLES, PAGES).replace("\n\n", "\n")]
    # In another order they are a list of something else.
    (packet,) = read(tmp_path, "b.md", f"# Manual\n\n{rows(TITLES[::-1], PAGES)}\n\n{sections()}\n")
    assert "contents" not in packet


WORDS = ["Barn", "Cart", "Dam", "Flax", "Gate", "Hay", "Inn", "Jug", "Mill", "Oven", "Rye", "Sack", "Well"]


@pytest.mark.parametrize("name", ["Index", "Sachregister", "索引"])
def test_an_index_is_told_by_the_order_of_its_words(tmp_path, name):
    def index(words):
        return "\n\n".join(f"{word}, {3 * n + 3}, {3 * n + 40}–{3 * n + 42}" for n, word in enumerate(words))

    lines = index(WORDS)
    (packet,) = read(tmp_path, "a.md", f"# The mill\n\n{TEXT}\n\n# {name}\n\n{lines}\n")
    assert places(packet) == [lines.replace("\n\n", "\n")]
    assert not any("contents" in unit for unit in packet.units)
    # A long one is found apart from the text.
    lines = index(f"{word}{part}" for word in WORDS for part in ("", " doors", " keys", " walls"))
    (packet,) = read(tmp_path, "b.md", f"# The mill\n\n{TEXT}\n\n# {name}\n\n{lines}\n")
    text, *lists = packet.units
    assert stretch(packet, text) == f"# The mill\n{TEXT}" and "contents" not in text
    assert "\n".join(stretch(packet, unit) for unit in lists) == f"# {name}\n" + lines.replace("\n\n", "\n")
    assert lists and all(unit["contents"] for unit in lists)


def test_plain_last_numbers_still_distinguish_an_index_from_other_lists(tmp_path):
    # Repeated labels with amounts, then an alphabetical index with single pages in no particular order.
    amounts = [f"Bin {n}: {399 - n % 91}" for n in range(160)]
    pages = [str(30 - n) for n in range(len(WORDS))]
    pages[2] = "0028"
    entries = rows(WORDS, pages, " ")
    text = "\n\n".join([*amounts, TEXT * 3, "# Index", entries])
    (packet,) = read(tmp_path, "a.md", text)
    assert places(packet) == [entries.replace("\n\n", "\n")]


def test_the_last_of_several_pages_is_part_of_the_entry(tmp_path):
    # No heading. The second page of an entry is the only indication of an index.
    entries = rows(WORDS, (f"{60 - n}, {80 - n}" for n in range(len(WORDS))), " ")
    (packet,) = read(tmp_path, "a.md", entries)
    assert places(packet) == [entries.replace("\n\n", "\n")]


def test_the_contents_of_a_pdf_are_told(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Times-Bold", 18)
    canvas.drawString(LEFT, 790, "Contents")
    canvas.setFont(FONT, SIZE)
    for n, (title, number) in enumerate(zip(TITLES, PAGES, strict=True)):
        canvas.drawString(LEFT, 760 - 14 * n, entry(title, number))
    canvas.showPage()
    canvas.setFont(FONT, SIZE)
    for n, line in enumerate(textwrap.wrap(TEXT, 64)):
        canvas.drawString(LEFT, 760 - 14 * n, line)
    canvas.save()
    (document,) = doctwill.ingest(tmp_path / "a.pdf")
    (packet,) = document.chunks
    assert places(packet) == [rows(TITLES, PAGES).replace("\n\n", "\n")]
