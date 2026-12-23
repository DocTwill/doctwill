"""Tables of contents, lists of figures and indexes are search units of their own, and each of them says so."""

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


def stretch(packet, unit):
    return packet["text"][slice(*unit["span"])]


def test_contents_are_a_unit_apart_from_the_text_around_them(tmp_path):
    text = f"# Manual\n\nSecond edition\n\n# Contents\n\n{rows(TITLES, PAGES)}\n\n{sections()}\n"
    (packet,) = read(tmp_path, "a.md", text)
    entries = rows(TITLES, PAGES).replace("\n\n", "\n")
    # The passage stays whole and says where the list stands in it.
    assert [packet["text"][a:b] for a, b in packet["contents"]] == [entries]
    lists = [unit for unit in packet.units if unit.get("contents")]
    assert [stretch(packet, unit) for unit in lists] == [f"# Contents\n{entries}"]
    others = [unit for unit in packet.units if "contents" not in unit]
    assert not any("\t" in unit["text"] for unit in others)
    assert all(any(f"{title} come with" in unit["text"] for unit in others) for title in TITLES)
    assert "\n".join(stretch(packet, unit) for unit in packet.units) == packet["text"]


def test_a_stored_packet_and_convert_give_the_same_units(tmp_path):
    text = f"# Contents\n\n{rows(TITLES, PAGES)}\n\n{sections()}\n"
    (packet,) = read(tmp_path, "a.md", text)
    assert ChunkPacket(json.loads(json.dumps(packet))).units == packet.units
    (chunk,) = doctwill.convert(tmp_path / "a.md", to="chunks")
    said = [unit.get("contents", False) for unit in packet.units]
    assert [unit.get("contents", False) for unit in chunk["embed"]] == said == [True, False, False]
    (chunk,) = doctwill.convert(tmp_path / "a.md", to="chunks", layers=("content", "detail"))
    assert [unit.get("contents", False) for unit in chunk["embed"]] == [False, *said]


def test_contents_longer_than_a_passage_say_so_in_each(tmp_path):
    titles = [
        f"{title} of the {place} mill" for place in ("upper", "lower", "old", "new") for title in TITLES
    ]
    pages = [page + 60 * part for part in range(4) for page in PAGES]
    text = f"Contents\n\n{rows(titles, pages)}\n\n{TEXT}\n"
    packets = read(tmp_path, "a.txt", text, chunk_size=100)
    assert len(packets) > 3
    for packet in packets[:-1]:
        assert packet["contents"] == [[0, len(packet["text"])]]
        assert all(unit["contents"] for unit in packet.units)
    # The last entries share a passage with the text below them, and no unit.
    assert [stretch(packets[-1], unit) for unit in packets[-1].units if "contents" not in unit] == [TEXT]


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
    assert [stretch(packet, unit) for unit in packet.units if unit.get("contents")] == [
        "# Manual\n" + rows(TITLES, PAGES).replace("\n\n", "\n")
    ]
    # In another order they are a list of something else.
    (packet,) = read(tmp_path, "b.md", f"# Manual\n\n{rows(TITLES[::-1], PAGES)}\n\n{sections()}\n")
    assert "contents" not in packet


WORDS = ["Barn", "Cart", "Dam", "Flax", "Gate", "Hay", "Inn", "Jug", "Mill", "Oven", "Rye", "Sack", "Well"]


@pytest.mark.parametrize("name", ["Index", "Sachregister", "索引"])
def test_an_index_is_a_unit_apart(tmp_path, name):
    lines = "\n\n".join(f"{word}, {7 * n + 3}, {7 * n + 40}–{7 * n + 42}" for n, word in enumerate(WORDS))
    (packet,) = read(tmp_path, "a.md", f"# The mill\n\n{TEXT}\n\n# {name}\n\n{lines}\n")
    assert [stretch(packet, unit) for unit in packet.units if unit.get("contents")] == [
        f"# {name}\n" + lines.replace("\n\n", "\n")
    ]
    assert [stretch(packet, unit) for unit in packet.units if "contents" not in unit] == [
        f"# The mill\n{TEXT}"
    ]


def test_the_contents_of_a_pdf_are_a_unit_apart(tmp_path):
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
    lists, text = packet.units
    assert lists["contents"] and lists["text"].endswith(rows(TITLES, PAGES).replace("\n\n", "\n"))
    assert "contents" not in text and stretch(packet, text) == TEXT
