"""A passage shows a heading with its signs, as `load()` does, and each slide begins with its title."""

import doctwill
import pytest
from doctwill._native import count_tokens
from doctwill._units import UNIT, place, units
from doctwill.layers import ChunkPacket
from pptx import Presentation

COAL = "The depot at Aldby stores coal for the winter, and the yard behind it holds peat."
WOOD = "Wood comes by rail in the autumn and is dried in three barns near the river."


def deck(path, slides):
    book = Presentation()
    for title, text in slides:
        slide = book.slides.add_slide(book.slide_layouts[5 if title else 6])
        if title:
            slide.shapes.title.text = title
        slide.shapes.add_textbox(0, 2000000, 8000000, 900000).text_frame.text = text
    book.save(path)
    return path


@pytest.mark.parametrize(
    ("name", "text"),
    [
        ("yards.md", f"# Yards\n\n{COAL}\n\n## Depots\n\n{WOOD}\n\n## Barns\n"),
        ("yards.html", f"<h1>Yards</h1><p>{COAL}</p><h2>Depots</h2><p>{WOOD}</p><h2>Barns</h2>"),
    ],
)
def test_a_heading_line_has_the_signs_of_its_level(tmp_path, name, text):
    (tmp_path / name).write_text(text)
    (item,) = doctwill.ingest(tmp_path / name)
    (packet,) = item.chunks
    shown = ["# Yards", COAL, "## Yards › Depots", WOOD, "# Yards", "## Barns"]
    assert packet["text"].split("\n") == shown
    # A heading without text below it is a block of its own.
    assert [packet["text"][slice(*e["span"])] for e in packet["evidence"]] == [COAL, WOOD, "## Barns"]
    # Nobody asks for the signs, so the search does not get them.
    ((index, _),) = item.records()
    assert index.split("\n") == [line.lstrip("# ") for line in shown]
    assert [unit["text"] for unit in packet.units] == [index]


def test_a_title_that_its_section_says_again_stands_once(tmp_path):
    rows = "".join(f"<tr><td>Boat {n} of the northern yard</td><td>{n * 7}</td></tr>" for n in range(700))
    page = (
        f"<h1>Harbour</h1><h2>Harbour</h2><p>{COAL}</p><h3>Cranes</h3><p>{WOOD}</p>"
        f"<h3>Boats</h3><table><tr><th>Boat</th><th>Load</th></tr>{rows}</table>"
        f"<h2>Piers</h2><h3>Harbour</h3><p>{COAL}</p>"
    )
    (tmp_path / "harbour.html").write_text(page)
    (item,) = doctwill.ingest(tmp_path / "harbour.html")
    first, *tables, last = item.chunks
    assert first["text"] == f"## Harbour\n{COAL}\n### Harbour › Cranes\n{WOOD}"
    assert len(tables) > 1
    for packet in tables:
        assert packet["text"].startswith("### Harbour › Boats\n| Boat | Load |\n")
        assert all(unit["text"].startswith("Harbour › Boats\nBoat  Load\n") for unit in packet.units)
    # It counts again below another title.
    assert last["text"] == f"### Harbour › Piers › Harbour\n{COAL}"
    # The data name each heading of the document.
    assert first["context"] == ["Harbour", "Harbour"]


def test_each_slide_begins_with_its_title(tmp_path):
    slides = [("Yards", COAL), ("Yards", WOOD), ("", "Nobody asks."), ("Barns", "Three.")]
    (item,) = doctwill.ingest(deck(tmp_path / "yards.pptx", slides))
    (packet,) = item.chunks
    # An empty line parts two slides, so that no text seems to belong to the title of the slide before.
    slides = [f"## Yards\n{COAL}", f"## Yards\n{WOOD}", "Nobody asks.", "## Barns\nThree."]
    assert packet["text"] == "\n\n".join(slides)
    # Each slide is a search unit of its own, with its title.
    assert [packet["text"][slice(*unit["span"])] for unit in packet.units] == slides
    assert [unit["text"] for unit in packet.units] == [slide.removeprefix("## ") for slide in slides]


def test_an_excerpt_ends_neither_with_a_heading_nor_with_an_empty_line(tmp_path):
    slides = [(f"Yard {n}", f"{COAL} {n}. " * (4 + n % 5)) for n in range(40)]
    (item,) = doctwill.ingest(deck(tmp_path / "yards.pptx", slides))
    ends = {unit["excerpt"].split("\n")[-1][:9] for packet in item.chunks for unit in packet.units}
    assert ends == {"The depot"}
    starts = {unit["excerpt"].split("\n")[0][:7] for packet in item.chunks for unit in packet.units}
    assert starts == {"## Yard"}


def test_the_title_of_a_slide_heads_the_text_of_its_groups_too(tmp_path):
    book = Presentation()
    slide = book.slides.add_slide(book.slide_layouts[5])
    slide.shapes.title.text = "Yards"

    def say(shapes, top, text):
        shapes.add_textbox(0, top, 8000000, 400000).text_frame.text = text

    say(slide.shapes, 1800000, COAL)
    group = slide.shapes.add_group_shape()
    say(group.shapes, 2600000, "Hall north")
    say(group.shapes.add_group_shape().shapes, 3400000, "Hall south")
    say(slide.shapes, 4200000, WOOD)
    book.save(tmp_path / "halls.pptx")
    (item,) = doctwill.ingest(tmp_path / "halls.pptx")
    (packet,) = item.chunks
    assert packet["text"].split("\n") == ["## Yards", COAL, "Hall north", "Hall south", WOOD]


def test_a_unit_names_its_own_section_also_in_a_passage_that_begins_inside_a_paragraph(tmp_path):
    """The places of the blocks are not known there: the first one is not there as a whole."""
    carts = " ".join(f"Cart {n} left the yard before noon." for n in range(95))
    barns = "\n\n".join(f"Barn {n} is dry. " + f"It holds {n} loads of hay. " * 4 for n in range(8))
    (tmp_path / "yards.md").write_text(f"# Yards\n\n{carts}\n\n# Barns\n\n{barns}\n")
    (item,) = doctwill.ingest(tmp_path / "yards.md", chunk_size=700)
    seen = 0
    for packet in item.chunks[1:]:
        for unit in packet.units:
            if packet["text"][slice(*unit["span"])].startswith("Barn "):
                assert unit["text"].startswith("Barns\n") and unit["excerpt"].startswith("# Barns\n")
                seen += 1
    assert seen


def test_the_signs_of_headings_take_no_room_of_a_unit():
    # A unit holds 384 tokens of what is searched, and the signs are not: it ends where it would end without them.
    def stretches(signs, words):
        heads = [f"{signs}The yard {n}" for n in range(6)]
        blocks = {f"g{n}": f"{n}" + " cart" * (words if n % 2 else 100) for n in range(6)}
        text = "\n".join(f"{head}\n{block}" for head, block in zip(heads, blocks.values(), strict=True))
        packet = {"kind": "text", "text": text, "evidence": [{"id": key, "page": 1} for key in blocks]}
        assert place(packet, blocks)
        packet = ChunkPacket(packet, headings=set(heads) if signs else ())
        return [text[a:b].replace("## ", "") for _, a, b, *_ in units(packet)]

    found = [stretches("", words) for words in range(265, 285)]
    # Two sections share a unit as long as there is room.
    assert {len(parts) for parts in found} == {3, 6}
    assert [stretches("## ", words) for words in range(265, 285)] == found


@pytest.mark.parametrize("words", range(29, 36))
def test_a_unit_of_headings_alone_has_the_size_of_all_others(tmp_path, words):
    # A book of songs whose reader takes each verse for a heading: the last one has text below it.
    verses = [f"## {n}" + " cart" * words for n in range(12)]
    path = tmp_path / "songs.md"
    path.write_text("# Songs\n\n" + "\n\n".join(verses) + f"\n\n{COAL}\n")
    (item,) = doctwill.ingest(path)
    found = [unit["text"] for packet in item.chunks for unit in packet.units]
    assert len(found) > 1 and max(count_tokens(text) for text in found) <= UNIT
