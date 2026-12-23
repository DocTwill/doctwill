"""A long passage carries small search units, each with its own index text, citations and place."""

import itertools
import random
import re
import time

import doctwill
import pytest
from doctwill import _units
from doctwill._native import count_tokens
from doctwill._units import UNIT, place, units
from doctwill.layers import ChunkPacket


def _packet(head, blocks, title=None, kind="text"):
    """A packet as ingest() makes it: a heading line, then one line or more per cited block."""
    text = "\n".join([head, *blocks])
    evidence = [{"id": f"g{i}", "page": 1 + i // 10} for i in range(len(blocks))]
    packet = {"kind": kind, "text": text, "context": [head], "evidence": evidence, "document": {}}
    if title:
        packet["document"]["title"] = title
    assert place(packet, {f"g{i}": b for i, b in enumerate(blocks)})
    return packet


def _sentence(i, words=40):
    return f"Pump P-{i} " + " ".join(f"valve{i}x{k}" for k in range(words)) + "."


def test_a_passage_that_fits_is_one_unit_for_its_whole_text():
    packet = _packet("Pumps", ["P-1 runs at 12 l/s.", "P-2 is spare."])
    ((text, start, end, cited, names),) = units(packet)
    assert (text, start, end, cited, names) == (packet["text"], 0, len(packet["text"]), ["g0", "g1"], "")
    (unit,) = ChunkPacket(packet).units
    assert unit["kind"] == "content" and unit["span"] == [0, len(packet["text"])]


def test_a_long_passage_is_cut_where_blocks_end_and_each_unit_cites_its_own_blocks():
    blocks = [_sentence(i) for i in range(40)]
    packet = _packet("Pumps", blocks, title="Plant water manual")
    found = units(packet)
    assert len(found) > 3
    text = packet["text"]
    starts = {0} | {text.index(b) for b in blocks}
    ends = {text.index(b) + len(b) for b in blocks}
    for index_text, start, end, cited, _ in found:
        assert count_tokens(index_text) <= UNIT
        assert start in starts and end in ends
        assert cited == [f"g{i}" for i, b in enumerate(blocks) if start <= text.index(b) < end]
    # Units follow each other and leave out only the line breaks between them.
    assert "\n".join(text[a:b] for _, a, b, *_ in found) == text
    # A unit from the middle repeats the title and the heading that a reader of it alone would miss.
    later = found[2][0].split("\n")
    assert later[:2] == ["Plant water manual", "Pumps"]
    layers = ChunkPacket(packet).layers
    details = [x for x in layers if x["kind"] == "detail"]
    assert [x["span"] for x in details] == [[a, b] for _, a, b, *_ in found]
    found = ChunkPacket(packet).units
    assert [
        {k: v for k, v in x.items() if k not in ("excerpt", "lead", "excerpt_span", "excerpt_source_ids")}
        for x in found
    ] == details


def test_a_unit_names_the_title_once_when_the_heading_above_is_the_title():
    blocks = [_sentence(i) for i in range(40)]
    for head in ("Plant water manual", "Plant water manual › Pumps"):
        later = units(_packet(head, blocks, title="Plant water manual"))[2][0]
        assert later.split("\n")[0] == head
        assert later.count("Plant water manual") == 1


def test_a_heading_starts_a_unit_once_the_current_one_is_half_full():
    # About 170 tokens a sentence: the unit before the second heading holds two sentences, more than half.
    first = [_sentence(i) for i in range(6)]
    second = [_sentence(i) for i in range(6, 12)]
    text_blocks = [*first, *second]
    packet = _packet("Manual", text_blocks)
    # The joined passage carries the heading of its second section on a line of its own.
    packet["text"] = packet["text"].replace(second[0], "Valves\n" + second[0])
    for entry in packet["evidence"]:
        del entry["span"]
    assert place(packet, {f"g{i}": b for i, b in enumerate(text_blocks)})
    found = units(packet)
    assert any(packet["text"][a:b].startswith("Valves\n") for _, a, b, *_ in found)
    assert not any(packet["text"][a:b].endswith("\nValves") for _, a, b, *_ in found)
    after = [t for t, a, *_ in found if a > packet["text"].index("Valves")]
    assert all(t.split("\n")[0] == "Valves" for t in after[1:])


def test_a_heading_never_ends_a_unit_apart_from_its_text():
    # Under half full, the unit takes the next heading; the first sentence below it does not fit, so the
    # heading moves on with it.
    blocks = [_sentence(0), _sentence(1, 60), _sentence(2)]
    packet = _packet("Manual", blocks)
    packet["text"] = packet["text"].replace(blocks[1], "Valves\n" + blocks[1])
    for entry in packet["evidence"]:
        del entry["span"]
    assert place(packet, {f"g{i}": b for i, b in enumerate(blocks)})
    found = units(packet)
    stretches = [packet["text"][a:b] for _, a, b, *_ in found]
    assert stretches[0] == "Manual\n" + blocks[0]
    assert stretches[1].startswith("Valves\n" + blocks[1])
    assert "\n".join(stretches) == packet["text"]


@pytest.mark.parametrize(
    "heads", [["Pumps of the north"], ["Pumps of the north", "Spare parts, and who has them"]]
)
def test_a_heading_above_a_text_that_all_but_fills_a_unit_is_no_unit_of_its_own(heads):
    # From some length on, the text fits in a unit but not below its heading.
    for more in range(16):
        blocks = [" ".join([*(_sentence(i + k, 6) for k in range(11)), _sentence(i, more)]) for i in (0, 50)]
        packet = _packet("Plant", [*heads, *blocks])
        packet["evidence"] = packet["evidence"][-2:]
        text = packet["text"]
        found = units(packet)
        assert all("valve" in text[a:b] for _, a, b, *_ in found), (
            more,
            [text[a:b] for _, a, b, *_ in found],
        )
        # No word is lost, and no unit is longer than before.
        assert "".join("".join(text[a:b] for _, a, b, *_ in found).split()) == "".join(text.split())
        assert all(count_tokens(index) <= UNIT for index, *_ in found)


def test_a_list_of_headings_is_not_cut_inside_one():
    parts = "seals and filters, valves and hoses, belts and bearings, "
    blocks = [
        f"## Pump {i} of the north yard: {parts[: i % 7 * 9]}all of them spare| {i}"
        for i in range(1700, 1800)
    ]
    packet = _packet("Numbers", blocks)
    text, borders = packet["text"], {0, len(packet["text"]) + 1}
    borders |= {i + 1 for i, c in enumerate(text) if c == "\n"}
    found = units(packet)
    assert len(found) > 3
    assert all(a in borders and b + 1 in borders for _, a, b, *_ in found), [
        text[a:b][-30:] for _, a, b, *_ in found
    ]


def test_a_long_text_that_the_file_holds_in_its_heading_is_no_title():
    # The first paragraph belongs to the heading, so the passage cites no block for it.
    title = "# Work of the year › Pumps of the north"
    packet = _packet(
        f"{title}\n{' '.join(_sentence(i, 8) for i in range(15))}", [_sentence(i) for i in range(20, 26)]
    )
    text = packet["text"]
    (_, _, first, *_), *others = units(packet)
    assert "valve" in text[:first], text[:first]
    assert others and all(names.startswith(title) and "valve" not in names for *_, names in others)


@pytest.mark.parametrize(
    "title",
    [
        "**Valves**",
        "***Valves*, 2019**",
        "**3.** **Valves**",
        "The valves need these parts:",
        "**阀门**",
        "下表列出阀门：",
    ],
)
def test_a_title_in_the_text_never_ends_a_unit_apart_from_what_it_announces(title):
    # A bold line, or one with a colon at its end, is a title that the document does not mark as a heading.
    blocks = [_sentence(0), title, _sentence(1, 60), _sentence(2)]
    packet = _packet("Manual", blocks)
    first, second, *rest = [packet["text"][a:b] for _, a, b, *_ in units(packet)]
    assert first == f"Manual\n{blocks[0]}"
    assert second.startswith(f"{title}\n{blocks[2]}")
    assert "\n".join([first, second, *rest]) == packet["text"]


@pytest.mark.parametrize("size", [300, 700])
def test_a_paragraph_longer_than_a_passage_is_cut_where_sentences_end(tmp_path, size):
    said = " ".join(f"Cart {n} left the yard before noon." for n in range(150))
    path = tmp_path / "carts.md"
    path.write_text(f"# Carts\n\n{said}\n")
    (item,) = doctwill.ingest(path, chunk_size=size)
    parts = [chunk["text"].removeprefix("# Carts\n").strip() for chunk in item.chunks]
    assert len(parts) > 1 and " ".join(parts) == said
    assert all(part.endswith("noon.") for part in parts)


@pytest.mark.parametrize(("words", "goes"), [(15, True), (30, True), (48, False)])
def test_a_paragraph_that_introduces_the_next_one_goes_with_it(words, goes):
    # A colon at the end says that the next paragraph is what this one speaks of. One that takes more than half of a
    # unit stays: it says enough by itself, and what it introduces would have little room beside it.
    introduction = f"{_sentence(1, words)[:-1]}:"
    assert (UNIT // 8 < count_tokens(introduction) < UNIT // 2) == goes
    blocks = [_sentence(0), introduction, _sentence(2, 60), _sentence(3)]
    packet = _packet("Manual", blocks)
    first, second, *rest = [packet["text"][a:b] for _, a, b, *_ in units(packet)]
    assert "\n".join([first, second, *rest]) == packet["text"]
    assert first.endswith(blocks[0] if goes else introduction)


@pytest.mark.parametrize("line", ["**The valves are closed.**", "Valves", "**Valve** 7 is closed", "|", "**"])
def test_a_line_that_announces_nothing_stays_in_the_unit_above(line):
    blocks = [_sentence(0), line, _sentence(1, 60), _sentence(2)]
    packet = _packet("Manual", blocks)
    first, second, *_ = [packet["text"][a:b] for _, a, b, *_ in units(packet)]
    assert first == f"Manual\n{blocks[0]}\n{line}" and second.startswith(blocks[2])


def test_an_excerpt_never_ends_with_the_title_of_the_text_below_it():
    def given(*lines, size=40):
        """What an excerpt of `size` words gives for the first of these lines."""
        text = "\n".join(lines)
        a, b, _ = _units.widen(text, 0, len(lines[0]), size=size, measure=lambda text: len(text.split()))
        return text[a:b]

    above, title, below = _sentence(0, 28), "**Valves**", _sentence(1, 28)
    # The title has room, the text that it announces has none.
    assert given(above, title, below) == given(above, title, title, below) == above
    # A piece of that text comes with its title, and so does the last line of the passage.
    assert given(above, title, below, size=50).startswith(f"{above}\n{title}\nPump P-1 ")
    assert given(above, title) == f"{above}\n{title}"


def test_a_title_above_a_heading_goes_with_the_section_that_it_opens():
    # The unit is half full, so that the heading starts another one.
    blocks = [_sentence(0, 50), "**Part two**", _sentence(1, 20), _sentence(2)]
    assert count_tokens(blocks[0]) > UNIT // 2 > count_tokens(blocks[2])
    packet = _packet("Manual", blocks)
    packet["text"] = packet["text"].replace(blocks[2], f"Valves\n{blocks[2]}")
    for entry in packet["evidence"]:
        del entry["span"]
    assert place(packet, {f"g{i}": b for i, b in enumerate(blocks)})
    first, second, *_ = [packet["text"][a:b] for _, a, b, *_ in units(packet)]
    assert first == f"Manual\n{blocks[0]}" and second.startswith(f"**Part two**\nValves\n{blocks[2]}")


def test_a_unit_that_begins_with_a_title_stands_below_what_stood_above_it():
    # The unit is not half full where the title and the heading come, and has no room for the text below them.
    blocks = [_sentence(0), "**Part two**", _sentence(1, 60)]
    packet = _packet("Manual", blocks)
    packet["text"] = packet["text"].replace(blocks[2], f"Valves\n{blocks[2]}")
    for entry in packet["evidence"]:
        del entry["span"]
    assert place(packet, {f"g{i}": b for i, b in enumerate(blocks)})
    _, (text, start, _, _, names) = units(packet)
    assert packet["text"].startswith("**Part two**\nValves\n", start)
    assert text == f"Manual\nPart two\nValves\n{blocks[2]}" and names == "Manual"


def _deck(where):
    """A short passage of five small blocks on three slides or three pages: 1, 1, 2, 3, 3."""
    blocks = ["Quarterly review", "Sales rose in the north.", "Pilotprojekt Nord", "Coûts", "Budget 2,4 M€"]
    on = [1, 1, 2, 3, 3]
    text = "\n".join(blocks)
    evidence = [{"id": f"s{i}", where: n} for i, n in enumerate(on)]
    packet = {"kind": "text", "text": text, "context": [], "evidence": evidence, "document": {}}
    assert place(packet, {f"s{i}": b for i, b in enumerate(blocks)})
    return packet, blocks


def test_a_passage_is_cut_between_slides_even_if_it_fits_one_unit():
    packet, blocks = _deck("slide")
    found = units(packet)
    stretches = [packet["text"][a:b] for _, a, b, *_ in found]
    assert stretches == ["\n".join(blocks[:2]), blocks[2], "\n".join(blocks[3:])]
    assert [cited for _, _, _, cited, _ in found] == [["s0", "s1"], ["s2"], ["s3", "s4"]]
    # Each slide of so short a deck would give a reader all of it, so that they are one unit.
    (unit,) = ChunkPacket(packet).units
    assert unit["span"] == unit["excerpt_span"] == [0, len(packet["text"])]


def test_a_unit_on_a_later_slide_does_not_repeat_the_heading_of_the_first():
    # The chunker puts the heading path of the first block on the first line; later slides have titles of
    # their own.
    blocks = ["Sales rose in the north.", "Pilotprojekt Nord", "Coûts", "Budget 2,4 M€"]
    text = "\n".join(["Quarterly review", *blocks])
    evidence = [{"id": f"s{i}", "slide": n} for i, n in enumerate([1, 2, 3, 3])]
    packet = {
        "kind": "text",
        "text": text,
        "context": ["Quarterly review"],
        "evidence": evidence,
        "document": {},
    }
    assert place(packet, {f"s{i}": b for i, b in enumerate(blocks)})
    found = units(packet)
    assert [t for t, *_ in found] == [
        "Quarterly review\nSales rose in the north.",
        blocks[1],
        "Coûts\nBudget 2,4 M€",
    ]
    assert [packet["text"][a:b] for _, a, b, *_ in found] == [t for t, *_ in found]


def _odp(path, slides):
    """The one passage of a deck that has these slides, each a title and a text."""
    import zipfile

    spaces = " ".join(
        f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{v}:1.0"'
        for k, v in {
            "office": "office",
            "draw": "drawing",
            "text": "text",
            "presentation": "presentation",
        }.items()
    )
    pages = "".join(f"<draw:page><text:p>{t}</text:p><text:p>{b}</text:p></draw:page>" for t, b in slides)
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("mimetype", "application/vnd.oasis.opendocument.presentation")
        archive.writestr(
            "content.xml",
            f"<office:document-content {spaces}><office:body><office:presentation>{pages}"
            "</office:presentation></office:body></office:document-content>",
        )
    (doc,) = doctwill.ingest(path)
    (packet,) = [p for _, p in doc.records()]
    return packet


def _slides(count):
    """Slides of about 40 tokens each."""
    return [
        (
            f"Estación {k}",
            f"La bomba {k} dio {k * 13} litros y gastó {k * 7} kilovatios hora en marzo, sin parar.",
        )
        for k in range(1, count + 1)
    ]


def _given(packet):
    """The units of a passage, once it is known that no two give a reader the same text, that each gives its own
    stretch, and that together they hold every line."""
    found, text = packet.units, packet["text"]
    assert len({unit["excerpt"] for unit in found}) == len(found)
    assert len({tuple(unit["excerpt_span"]) for unit in found}) == len(found)
    held = set()
    for unit in found:
        (a, b), (x, y) = unit["span"], unit["excerpt_span"]
        assert x <= a < b <= y and unit["excerpt"].endswith(text[x:y])
        held.update(range(a, b))
    assert all(text[i].isspace() for i in range(len(text)) if i not in held)
    # The layers of an index that keeps several texts for a passage have the same units.
    if len(found) > 1:
        layers = [x for x in packet.layers if x["kind"] == "detail"]
        assert [(x["text"], x["span"]) for x in layers] == [(u["text"], u["span"]) for u in found]
    return found


@pytest.mark.parametrize("count", [2, 3, 5, 6, 7, 8, 9, 10, 12, 30])
def test_no_two_slides_give_the_same_text(tmp_path, count):
    slides = _slides(count)
    packet = _odp(tmp_path / "estaciones.odp", slides)
    found = _given(packet)
    on = {e["id"]: e["slide"] for e in packet["evidence"]}
    if count < 4:
        # Each slide would give the whole of so short a deck, so that it is one unit.
        (unit,) = found
        assert unit["excerpt"] == packet["text"] and {on[i] for i in unit["source_ids"]} == set(on.values())
        return
    # Slides in the middle of a deck that is not much longer would still give all of it. Else each is found for itself.
    cited = [sorted({on[i] for i in unit["source_ids"]}) for unit in found]
    assert [k for slides in cited for k in slides] == [*range(1, count + 1)]
    assert len(found) == count or count_tokens(packet["text"]) <= _units.EXCERPT
    assert all(
        len(slides) == 1 or unit["excerpt"] == packet["text"]
        for slides, unit in zip(cited, found, strict=True)
    )
    # Each gives slides beside its own, those below in at most half of the room that it leaves, as those above.
    for unit in found:
        (a, b), (x, y) = unit["span"], unit["excerpt_span"]
        text = packet["text"]
        assert y > b or b == len(text)
        room = _units.EXCERPT - count_tokens(text[a:b])
        assert count_tokens(text[x:a]) <= room // 2 + 1
        assert count_tokens(unit["excerpt"]) <= _units.EXCERPT
    assert len({unit["excerpt_span"][0] for unit in found}) > 1 or len(found) == 1


def test_speaker_notes_stay_a_unit_of_their_own_also_in_a_short_deck():
    def deck(*texts):
        """A stored passage of slides, each text as (slide, its words, whether they are notes)."""
        evidence, at = [], 0
        for slide, words, spoken in texts:
            place = {"id": f"b{len(evidence)}", "slide": slide, "span": [at, at + len(words)]}
            evidence.append({**place, "type": "notes" if spoken else "slide"})
            at += len(words) + 1
        text = "\n".join(words for _, words, _ in texts)
        return ChunkPacket(
            {"kind": "text", "text": text, "context": [], "evidence": evidence, "document": {}}
        )

    def parts(packet):
        return [(packet["text"][slice(*u["span"])], u["excerpt"]) for u in _given(packet)]

    # A slide and its notes: the first gives both, the second its own lines.
    both = deck((1, "Boats of the harbour", False), (1, "Say hello.", True))
    assert parts(both) == [("Boats of the harbour", both["text"]), ("Say hello.", "Say hello.")]
    # The slides below cannot be one with the slide above the notes.
    more = deck((1, "Boats", False), (1, "Say hello.", True), (2, "Piers", False), (3, "Cranes", False))
    assert parts(more) == [
        ("Boats", more["text"]),
        *((words, words) for words in ("Say hello.", "Piers", "Cranes")),
    ]
    # Without notes the slides are one unit.
    assert len(deck((1, "Boats", False), (2, "Piers", False), (3, "Cranes", False)).units) == 1


@pytest.mark.parametrize("rows", [0, 5])
@pytest.mark.parametrize("count", [1, 2, 3, 5, 12])
def test_the_slide_below_the_title_of_a_deck_is_found_by_its_words(tmp_path, count, rows):
    # The title of the deck leads the search text of that slide, which then reads like the passage of both slides.
    from pptx import Presentation

    book = Presentation()
    book.slides.add_slide(book.slide_layouts[5]).shapes.title.text = "Yearly talks with the crews of the harbour"
    slide = book.slides.add_slide(book.slide_layouts[1])
    slide.shapes.title.text = "How the talks were held until now"
    words = [f"Crew {k} was asked by post and answered {k + 2} weeks later, on one page" for k in range(count)]
    slide.placeholders[1].text = "\n".join(words)
    if rows:
        cells = [["Pier", "Talks held", "What was missing"]]
        cells += [[f"Pier {k}", f"All in week {k}, in groups", f"Time for {k} questions"] for k in range(rows)]
        table = slide.shapes.add_table(len(cells), 3, 0, 5000000, 8000000, 1500000).table
        for r, c in itertools.product(range(len(cells)), range(3)):
            table.cell(r, c).text = cells[r][c]
        words += itertools.chain(*cells)
    book.save(tmp_path / "talks.pptx")
    (item,) = doctwill.ingest(tmp_path / "talks.pptx")
    searched = "\n".join(unit["text"] for packet in item.chunks for unit in packet.units)
    assert [line for line in words if line not in searched] == []


def test_a_table_and_the_text_beside_it_never_give_the_same_text_twice(tmp_path):
    def words(topic, count):
        return " ".join(
            f"{topic} {k}: the scales of yard {k % 7} were out of order for {k + 2} days."
            for k in range(count)
        )

    counts = set()
    for above, rows, below in itertools.product((0, 1, 6, 12, 25), (2, 12, 30), (0, 1, 6, 12, 25)):
        table = "\n".join(
            ["| Yard | Tonnes |", "| --- | --- |", *(f"| Aldby {k} | {k * 37} |" for k in range(rows))]
        )
        parts = ["# Stock of the yards", words("May", above), table, words("June", below)]
        path = tmp_path / f"stock-{above}-{rows}-{below}.md"
        path.write_text("\n\n".join(part for part in parts if part), encoding="utf-8")
        (item,) = doctwill.ingest(path)
        for packet in item.chunks:
            found = _given(packet)
            counts.add(len(found))
            assert all(count_tokens(unit["text"]) <= UNIT for unit in found)
            assert all(count_tokens(unit["excerpt"]) <= _units.EXCERPT for unit in found)
    assert {1, 2, 3} <= counts


def test_units_that_would_give_the_same_text_share_the_room_around_them():
    table = "\n".join(["| Yard | Tonnes |", "| --- | --- |", *(f"| Yard {k} | {k * 37} |" for k in range(4))])
    above = " ".join(f"The yards were counted on day {k} by two people." for k in range(9))
    below = "\n".join(f"On day {k} the scales of yard {k % 5} were out of order." for k in range(12))
    text = f"{above}\n{table}\n\n{below}"
    assert UNIT // 2 < count_tokens(text) <= _units.EXCERPT
    start = text.index(table)
    of_table, of_text = (start, start + len(table)), (start + len(table) + 2, len(text))
    for a, b in (of_table, of_text):
        # The lines of the passage around a unit, all of them where they fit.
        assert _units.widen(text, a, b) == (0, len(text), "")
        # With `even`, those below take at most half of the room, as those above do.
        top, bottom, names = _units.widen(text, a, b, "Stock", size=200, even=True)
        room = 200 - count_tokens(text[a:b]) - count_tokens("Stock") - 1
        assert count_tokens(text[top:a]) <= room // 2 + 1 and count_tokens(text[b:bottom]) <= room // 2 + 1
        assert names == "Stock" and top <= a < b <= bottom
    # A table above joins as a whole, with the names of its columns, or not at all.
    a, b = of_text
    top, _, _ = _units.widen(text, a, b, even=True)
    assert text[top:].startswith("| Yard | Tonnes |\n| --- | --- |\n| Yard 0 |")
    small = count_tokens(text[a:b]) + count_tokens(table)
    assert _units.widen(text, a, b, size=small, even=True)[0] == a


def test_an_excerpt_that_begins_with_the_title_of_a_group_leaves_out_the_group_above():
    south = [f"| Yard {k} | {k * 37} | coal |" for k in range(4)]
    north = [f"| Pier {k} | {k * 11} | sand |" for k in range(60)]
    text = "\n".join(["| Place | Tonnes | Goods |", "| --- | --- | --- |", *south, "| North |  |  |", *north])
    start = text.index("| North |")
    end = text.index("| Pier 9 |")
    for even in (False, True):
        top, bottom, names = _units.widen(text, start, end, "| Place | Tonnes | Goods |", even=even)
        assert (top, names) == (start, "| Place | Tonnes | Goods |") and bottom > end


def test_the_text_of_two_units_as_one_says_what_leads_them_once():
    rows = [
        ("Stock\nYard  Tonnes\nAldby  31", 0, 9, ["a"], "Stock"),
        ("Stock\nYard  Tonnes\nBrack  7", 10, 19, ["a", "b"], ""),
    ]
    assert _units._joined(*rows) == ("Stock\nYard  Tonnes\nAldby  31\nBrack  7", 0, 19, ["a", "b"], "Stock")
    # A line of the second that stands further down in it stays.
    more = ("Brack  7\nAldby  31", 20, 29, ["c"], "")
    assert _units._joined(rows[0], more)[0] == "Stock\nYard  Tonnes\nAldby  31\nBrack  7\nAldby  31"


def test_an_excerpt_widens_the_unit_with_whole_lines_around_it_up_to_one_unit():
    # A Finnish report: short paragraphs, each a line; the unit is two of them in the middle.
    lines = [
        f"Kappale {k}: tehdas {k} tuotti {k * 13} tonnia ja käytti {k * 7} megawattituntia."
        for k in range(60)
    ]
    text = "\n".join(["Vuosiraportti › Tuotanto", *lines])
    start = text.index("Kappale 30:")
    end = text.index("\n", text.index("Kappale 31:"))
    a, b, names = _units.widen(text, start, end, "Vuosiraportti › Tuotanto")
    assert a < start and b > end and names == "Vuosiraportti › Tuotanto"
    assert count_tokens(f"{names}\n{text[a:b]}") <= _units.EXCERPT
    # Whole lines join above. Below, whole lines join, then a piece of the next line fills what is left, cut
    # between words, since that line holds no sentence end before its own.
    assert text[a - 1] == "\n"
    whole = text.rindex("\n", end, b)
    assert text[b - 1] == " " and "\n" not in text[whole + 1 : b] and "." not in text[whole + 1 : b]
    # The lines join one below and one above in turn, those above within half of the room; then those below go on.
    room = _units.EXCERPT - (count_tokens(names) + 1) - count_tokens(text[start:end])
    assert 0 < sum(count_tokens(line) + 1 for line in text[a : start - 1].split("\n")) <= room // 2
    assert text[end:whole].count("\n") >= text[a:start].count("\n")
    # Half a unit takes fewer lines; a unit that already fills the size takes none.
    half = _units.widen(text, start, end, "Vuosiraportti › Tuotanto", size=UNIT // 2)
    assert a <= half[0] < start and end < half[1] <= b
    assert _units.widen(text, start, end, "Vuosiraportti › Tuotanto", size=count_tokens(text[start:end])) == (
        start,
        end,
        "Vuosiraportti › Tuotanto",
    )


def test_a_hit_in_a_passage_that_one_excerpt_can_hold_gives_all_of_it():
    # A deck of short slides in one passage: a hit on the last one gives those before it too, more than half of the room.
    text = "\n".join(f"Dia {k}: la planta {k} produjo {k * 13} toneladas en marzo." for k in range(1, 19))
    assert UNIT // 2 < count_tokens(text) <= _units.EXCERPT
    start = text.index("Dia 18:")
    assert _units.widen(text, start, len(text), "Informe anual") == (0, len(text), "")


def test_the_lines_above_leave_half_of_the_room_to_the_text_that_follows():
    # Short Finnish notes above the found line, a long paragraph below it, one line of thousands of tokens.
    above = [f"Rivi {k}: lyhyt huomautus numero {k}." for k in range(60)]
    paragraph = " ".join(f"Lause {k} jatkaa löydettyä kohtaa." for k in range(400))
    text = "\n".join([*above, "Löydetty kohta.", paragraph])
    start = text.index("Löydetty")
    end = start + len("Löydetty kohta.")
    room = _units.EXCERPT - count_tokens(text[start:end])
    a, b, _ = _units.widen(text, start, end)
    spent = sum(count_tokens(line) + 1 for line in text[a : start - 1].split("\n"))
    # The notes above take at most half of the room; the paragraph gets a piece of the rest, cut at a sentence end.
    assert 0 < spent <= room // 2
    assert text[b - 1] == "." and count_tokens(text[end + 1 : b]) >= room // 4
    # A unit at the end of its passage has nothing below: the lines above still take at most half of the room.
    short = "\n".join([*above, "Löydetty kohta."])
    start = short.index("Löydetty")
    a, b, _ = _units.widen(short, start, len(short))
    spent = sum(count_tokens(line) + 1 for line in short[a : start - 1].split("\n"))
    assert b == len(short) and 0 < spent <= (_units.EXCERPT - count_tokens(short[start:])) // 2


def test_an_excerpt_that_reaches_the_heading_line_does_not_repeat_it_above():
    text = "Raport › Wnioski\nPierwszy wniosek jest krótki.\nDrugi wniosek też.\nTrzeci."
    start = text.index("Drugi")
    a, b, names = _units.widen(text, start, start + len("Drugi wniosek też."), "Raport › Wnioski")
    assert (a, b) == (0, len(text)) and names == ""


def test_an_excerpt_never_gives_rows_without_their_column_names():
    rows = [f"| Wiersz {k} | {k * 11} zł | magazyn {k % 4} |" for k in range(40)]
    table = ["| Pozycja | Kwota | Miejsce |", "| --- | --- | --- |", *rows]
    text = "\n".join(["Zamówienia", *table, "Uwagi: dostawy w piątki.", "Kontakt: biuro."])
    names = "Zamówienia\n| Pozycja | Kwota | Miejsce |"
    # A unit of rows in the middle takes rows of its own table above it, never its rule line or column names,
    # which its names repeat.
    start = text.index("| Wiersz 30 |")
    end = text.index("\n", start)
    a, b, kept = _units.widen(text, start, end, names, size=200)
    assert a < start and text.index("| Wiersz 1 |") <= a and kept == names
    # A unit of prose below the table takes nothing from the rows above it: they would lack their names.
    start = text.index("Uwagi")
    a, b, kept = _units.widen(text, start, start + len("Uwagi: dostawy w piątki."), "Zamówienia")
    assert a == start and b == len(text) and kept == "Zamówienia"
    # A unit that starts at the column names of a second table does not take the rows of the first.
    second = "\n".join([*table, "| Nazwa | Ilość |", "| --- | --- |", "| Śruba | 40 |"])
    start = second.index("| Nazwa |")
    a, _, _ = _units.widen(second, start, len(second), "")
    assert a == start


def test_an_excerpt_ends_in_a_long_line_at_a_sentence_end():
    sentences = " ".join(f"Zdanie numer {k} opisuje jeden krok procesu." for k in range(200))
    text = f"Instrukcja\nKrok pierwszy.\n{sentences}"
    start, end = text.index("Krok"), text.index("\n", text.index("Krok"))
    a, b, _ = _units.widen(text, start, end, "")
    assert a == 0 and end < b < len(text) and text[b - 1] == "." and text[b] == " "
    assert count_tokens(text[a:b]) <= _units.EXCERPT


def test_an_excerpt_that_reaches_up_to_the_row_that_opens_its_group_says_it_once():
    """The names say with a sign that its text is merged, where the row has it in each column. Above it other rows
    begin."""
    question = "Who carries the lantern to the gate?"
    text = "| Number | Letter | Text |\n| --- | --- | --- |\n"
    text += "".join(f"| 1.{n} | a | The kettle number {n} stands on the quay |\n" for n in range(40))
    text += f"| 2. | {question} | {question} |\n"
    text += "".join(f"|  | {letter} | The master of the yard {letter} |\n" for letter in "ABCDEFGH")
    text += "".join(f"| 3.{n} | a | The kettle number {n} stands on the quay |\n" for n in range(40))
    start, end = text.index("|  | F |"), text.index("\n| 3.0 |")
    names = "| Number | Letter | Text |"
    a, _, kept = _units.widen(text, start, end, f"{names}\n| 2. | {question} | ← |")
    assert text.startswith("| 2. |", a) and kept == names


def test_pages_and_unplaced_slides_share_a_unit_while_it_fits():
    # A page ends where the paper ends, not where the writer's point ends: pages share units.
    packet, _ = _deck("page")
    assert units(packet) == [(packet["text"], 0, len(packet["text"]), [f"s{i}" for i in range(5)], "")]
    # Without places, the units cannot tell where a slide starts, and the passage is one unit.
    packet, _ = _deck("slide")
    for entry in packet["evidence"]:
        del entry["span"]
    assert len(units(packet)) == 1


def test_passage_counter_is_local_and_exact_beyond_the_line_cache(monkeypatch):
    made = []
    new = _units._TokenCounter

    def start():
        made.append(new())
        return made[-1]

    monkeypatch.setattr(_units, "_TokenCounter", start)
    monkeypatch.setattr(_units, "_KEPT_ENTRIES", 1)
    lines = ["| Sheet | 4306 |", "| Sheet | 4307 |", "月報 12.0\nfévrier", "", " " * 1000]
    for _ in range(2):
        count = _units.counter()
        for line in lines + lines[::-1]:
            assert count(line) == count_tokens(line)
    assert len(made) == 2 and made[0] is not made[1]
    monkeypatch.setattr(_units, "count_tokens", len)
    assert _units.counter()("月報") == 2 and len(made) == 2


def test_each_unit_of_a_long_table_repeats_its_column_names_and_keeps_rows_whole():
    rows = [f"| P-{i} | {i * 7} l/s | valve V-{i % 13} checked |" for i in range(300)]
    text = "\n".join(["Flows", "| Pump | Flow | Note |", "| --- | --- | --- |", *rows])
    packet = {"kind": "table", "text": text, "context": ["Flows"], "evidence": [{"id": "g1"}]}
    found = units(packet)
    assert len(found) > 3
    lines = set(text.split("\n"))
    for index_text, start, end, cited, _ in found:
        assert count_tokens(index_text) <= UNIT and cited == ["g1"]
        assert all(line in lines for line in text[start:end].split("\n"))
        assert "Pump  Flow  Note" in index_text and "|" not in index_text
    assert "\n".join(text[a:b] for _, a, b, *_ in found) == text


def test_column_names_that_would_fill_half_a_unit_are_shorter_in_later_units():
    # Twenty long column names in German take more than half a unit.
    names = [f"Durchfluss der Pumpengruppe {k} in Litern je Sekunde" for k in range(20)]
    header = "| " + " | ".join(names) + " |"
    rows = ["| " + " | ".join(str(i * 20 + k) for k in range(20)) + " |" for i in range(120)]
    text = "\n".join([header, "|" + " --- |" * 20, *rows])
    assert UNIT // 2 < count_tokens(header) < UNIT
    found = units({"kind": "table", "text": text, "evidence": [{"id": "g1"}]})
    assert len(found) > 2 and "Durchfluss" in found[0][0]
    for index_text, *_, repeated in found[1:]:
        assert all(f"… {k} …" in index_text for k in range(1, 20))
        assert repeated.startswith(f"| {names[0]} | … 1 … | … 2 … | … 3 … | ")
        assert count_tokens(repeated) <= UNIT // 2 and count_tokens(index_text) <= UNIT
    assert "\n".join(text[a:b] for _, a, b, *_ in found) == text


def test_long_column_names_repeat_without_the_words_that_they_share():
    kinds = ("Plan in Millionen Euro", "Ist in Millionen Euro")
    names = [f"Haushaltsjahr {year} / {kind}" for year in range(2014, 2024) for kind in kinds]
    lines = [["Gemeinde", *names], ["---"] * 21]
    lines += [[f"Gemeinde {i}", *(f"{i * k},5" for k in range(20))] for i in range(90)]
    text = "\n".join(["Haushalt", *("| " + " | ".join(line) + " |" for line in lines)])
    packet = {"kind": "table", "text": text, "context": ["Haushalt"], "evidence": [{"id": "g1"}]}
    header = text.split("\n")[1]
    assert UNIT // 2 < count_tokens(header) < UNIT
    found = ChunkPacket(packet).units
    assert len(found) > 5
    for unit in found[1:]:
        heading, line = unit["excerpt"].split("\n")[:2]
        assert heading == "Haushalt" and line.count("|") == header.count("|")
        assert line.startswith(
            "| Gemeinde | Haushaltsjahr 2014 / Plan in Millionen Euro | … Ist in Millionen Euro | "
        )
        # The index text has the same names without the pipes.
        assert "… 2019 / Plan in Millionen Euro  … Ist in Millionen Euro" in unit["text"]
        assert count_tokens(unit["text"]) <= UNIT


def test_a_long_heading_takes_no_column_names_from_an_excerpt():
    # Thirty names need most of the room even where they are short, so that the heading has none.
    names = [f"{word}{k} der Pumpe" for k in range(10) for word in ("Zufluss", "Abfluss", "Leistung")]
    heading = "Messwerte " + " ".join(f"Anlage{k}" for k in range(38))
    lines = [names, ["---"] * 30, *([str(i * k) for k in range(30)] for i in range(90))]
    text = "\n".join([heading, *("| " + " | ".join(line) + " |" for line in lines)])
    header = text.split("\n")[1]
    assert UNIT // 6 < count_tokens(heading) < UNIT // 4
    assert not _units._shorter(header, UNIT // 3, count_tokens)
    found = ChunkPacket(
        {"kind": "table", "text": text, "context": [heading], "evidence": [{"id": "g1"}]}
    ).units
    assert len(found) > 5
    for unit in found[1:]:
        line = unit["excerpt"].split("\n")[0]
        assert line.startswith("| Zufluss0") and line.count("|") == 31 and "Zufluss9" in unit["text"]


def _sheet(names, lines):
    """The packet of a table, with its rows as lists of cells."""
    lines = ["| " + " | ".join(line) + " |" for line in [names, ["---"] * len(names), *lines]]
    text = "\n".join(["Pumps", *lines])
    return ChunkPacket({"kind": "table", "text": text, "context": ["Pumps"], "evidence": [{"id": "g1"}]})


@pytest.mark.parametrize("size", [12, 25, 90])
@pytest.mark.parametrize("titled", [True, False])
def test_a_unit_inside_a_group_of_rows_names_the_group(size, titled):
    # A group has a title alone in its row, or a label in its first row only.
    lines, owner = [], {}
    for group in ("North", "South", "East", "West", "Coast", "Islands"):
        lines += [[group, "", "", ""]] if titled else []
        for i in range(size):
            owner[f"valve {group[:2]}{i}"] = group
            label = f"Pump P-{i}" if titled else "" if i else group
            lines.append([label, f"valve {group[:2]}{i}", f"{i * 7}.5", f"{i * 3} h"])
    packet = _sheet(["Pump", "Part", "Flow", "Hours"], lines)
    assert len(packet.units) > 3
    for unit in packet.units:
        group = None
        for line in unit["excerpt"].split("\n"):
            cells = [cell.strip() for cell in line.strip("|").split("|")]
            if cells[0] and not (titled and any(cells[1:])):
                group = cells[0]
            if len(cells) > 1 and cells[1] in owner:
                assert group == owner[cells[1]], unit["excerpt"]
        a, b = unit["span"]
        parts = (line.split("|")[2].strip() for line in packet["text"][a:b].split("\n") if line[:1] == "|")
        first = next(owner[part] for part in parts if part in owner)
        assert unit["text"].count(first) == 1, unit["text"]
        assert count_tokens(unit["text"]) <= UNIT and count_tokens(unit["excerpt"]) <= UNIT + UNIT // 8


def test_rows_of_sums_repeat_no_label():
    rows = [["", "", f"2024-{i % 12 + 1:02}-{i % 28 + 1:02}", f"{i * 3}"] for i in range(400)]
    packet = _sheet(["Site", "Part", "Day", "Hours"], [["Ulm", "pumps", "2024-01-01", "13"], *rows])
    assert len(packet.units) > 3
    assert not any("Ulm" in unit["text"] + unit["excerpt"] for unit in packet.units[1:])


def test_a_table_without_names_repeats_the_label_of_its_rows():
    packet = _sheet([""] * 4, [["Ulm", "pumps", "1", "2"], *(["", f"v{i}", "3", "4"] for i in range(400))])
    assert len(packet.units) > 3
    for unit in packet.units[1:]:
        # The label, and not the values beside it, which are those of another row.
        assert "Ulm" in unit["text"] and "pumps" not in unit["text"] + unit["excerpt"], unit["text"][:200]


def test_a_line_of_names_keeps_every_column_or_none():
    def shorter(header, room):
        line = _units._shorter(header, room, count_tokens)
        assert count_tokens(line) <= room and line.count("|") in (0, header.count("|"))
        return line

    header = "| Site | Number of all the persons who left | Average age of all persons who came in |"
    assert shorter(header, count_tokens(header)) == header
    # Without words in common the longest names end early.
    cells = [cell.strip() for cell in shorter(header, 14).strip("|").split("|")]
    assert cells[0] == "Site" and cells[1].startswith("Number of") and cells[2].startswith("Average")
    assert cells[1].endswith("…") and cells[2].endswith("…")
    # More columns than a line has room for.
    assert shorter("| " + " | ".join(f"Station {i}" for i in range(40)) + " |", 60) == ""
    assert shorter("", 5) == ""


def test_a_heading_above_longer_than_a_quarter_of_a_unit_is_not_repeated():
    head = "Résultats des mesures " + " ".join(f"station{k}" for k in range(60))
    assert UNIT // 4 < count_tokens(head) < UNIT
    packet = _packet(head, [_sentence(i) for i in range(12)])
    found = units(packet)
    assert len(found) > 2 and packet["text"][found[0][1] : found[0][2]].startswith(head + "\n")
    assert not any(index_text.startswith(head) for index_text, *_ in found[1:])


def test_a_passage_in_a_script_without_spaces_is_cut_into_units_that_fit():
    sentence = "本廠抽水機每日檢查一次，閥門每週測試，流量紀錄保存五年。"
    packet = _packet("維護手冊", [sentence * 6 for _ in range(30)])
    found = units(packet)
    assert len(found) > 3 and all(count_tokens(index_text) <= UNIT for index_text, *_ in found)
    assert "\n".join(packet["text"][a:b] for _, a, b, *_ in found) == packet["text"]
    # A short passage is one unit; one long line without any mark between words is cut where tokens end.
    (one,) = units(_packet("維護手冊", [sentence]))
    assert one[1:3] == (0, len("維護手冊\n" + sentence))
    line = "抽水機閥門流量" * 600
    found = units({"kind": "text", "text": line, "evidence": [{"id": "g1"}]})
    assert len(found) > 3 and "".join(line[a:b] for _, a, b, *_ in found) == line
    assert all(count_tokens(index_text) <= UNIT for index_text, *_ in found)


def test_the_units_cover_a_table_header_that_the_scope_layer_would_repeat():
    # The first row is longer than a unit, so the column names stand in a unit of their own, which says
    # what the table's scope layer would say. The unit stays and the scope layer goes: a search that
    # embeds the units alone still reaches the column names, and no text is embedded twice.
    row = "| P-1 | " + " ".join(f"valve{k}" for k in range(3 * UNIT)) + " |"
    text = f"| Pump | Note |\n| --- | --- |\n{row}\n| P-2 | spare |"
    packet = ChunkPacket({"kind": "table", "text": text, "evidence": [{"id": "g1"}]})
    texts = [" ".join(x["text"].split()) for x in packet.layers]
    assert len(texts) == len(set(texts))
    covered = set()
    for unit in packet.units:
        covered.update(range(*unit["span"]))
    assert all(i in covered for i, c in enumerate(text) if not c.isspace())


def test_units_with_the_same_search_text_are_one_only_where_they_give_the_same_text(tmp_path):
    # The search text of a formula leaves its addresses out, so that the sums of two days read alike.
    from openpyxl import Workbook

    book = Workbook()
    sheet = book.active
    columns = ["Calls taken", "Calls missed", "Talking time", "Time after the call"]
    columns += ["Waiting time", "Breaks", "Training", "Total time"]
    sheet.append(["From", *(name for column in columns * 6 for name in (column, "Remark"))])
    for hour in range(20):
        sheet.append(
            [f"{7 + hour // 2}:{hour % 2 * 3}0", *((hour + k) % 23 if k % 2 else None for k in range(1, 97))]
        )
    letters = [cell.column_letter for cell in sheet[1][1::2]]
    sums = [f"{letter}22: =SUM({letter}2:{letter}21)" for letter in letters]
    sheet.append(["Sum", *(cell for line in sums for cell in (line.split(": ")[1], None))])
    book.save(tmp_path / "week.xlsx")
    (found,) = doctwill.ingest(tmp_path / "week.xlsx")
    assert len(sums) == 48 and all(any(line in chunk["text"] for chunk in found.chunks) for line in sums)
    given = [unit["excerpt"] for chunk in found.chunks for unit in chunk.units]
    assert [line for line in sums if not any(line in excerpt for excerpt in given)] == []


def test_a_stretch_that_stands_twice_in_its_passage_is_one_unit():
    packet = _packet("Pumps", [_sentence(1, 60), _sentence(2, 60), _sentence(1, 60)])
    assert len(units(packet)) == 3
    stretches = [packet["text"][slice(*unit["span"])] for unit in ChunkPacket(packet).units]
    assert stretches == [f"Pumps\n{_sentence(1, 60)}", _sentence(2, 60)]


def test_one_long_line_is_cut_between_words_into_units_that_fit():
    line = " ".join(f"word{i}" for i in range(4000))
    packet = {"kind": "text", "text": line, "evidence": [{"id": "g1"}]}
    found = units(packet)
    assert len(found) > 5
    assert "".join(line[a:b] for _, a, b, *_ in found) == line
    for index_text, start, end, *_ in found:
        assert count_tokens(index_text) <= UNIT
        assert end == len(line) or line[end - 1] == " "


def test_a_sentence_ends_where_the_plain_pattern_finds_it():
    from doctwill._units import sentence_end

    # The same rule read from left to right: what stands before a point, the sign, what closes behind it.
    plain = re.compile(r"(?:(?<!\b\w)(?<!\b\d\d)\.|[!?…])[\"'”’»)\]*_]*\s+(?=(\S))|[。！？][”’」』）]*")

    def last(text, start, end):
        found = None
        for m in plain.finditer(text, start, end + 1):
            if m.end() <= end and not (m[1] and (m[1].islower() or m[1].isnumeric())):
                found = m.end()
        return found

    pick = random.Random(1223)
    signs, words = (
        ".!?…。！？\"'”’»)]*_」』） \n\u00a07Aaéß水",
        ["12", " No", "Dr", ". ", "! ", "? ", "。」", "ab.", " J.", " 2."],
    )
    ends = 0
    for _ in range(20_000):
        text = "".join(pick.choices([*signs, *words], k=pick.randrange(1, 24)))
        start = pick.randrange(len(text) + 1)
        end = pick.randrange(start, len(text) + 1)
        assert sentence_end(text, start, end) == last(text, start, end), (text, start, end)
        ends += sentence_end(text, start, end) is not None
    assert ends > 5_000


@pytest.mark.parametrize(
    ("sentence", "ends"),
    [
        # No sentence ends before a number or a small letter.
        (
            "De pomp Nr. {k} levert ca. 3.5 liter (zie blz. 4) aan het bekken van Aldby.",
            ("bekken van Aldby.",),
        ),
        ("Is pump {k} safe? “It is,” says the report of the third year.", ("third year.", "safe?")),
        ("第{k}台水泵每天向水池供水十二升，并在夜间停止运行。", ("夜间停止运行。",)),
    ],
)
def test_one_long_line_is_cut_where_a_sentence_ends(sentence, ends):
    space = " " if sentence.isascii() or "“" in sentence else ""
    line = space.join(sentence.format(k=k) for k in range(1, 120))
    packet = {"kind": "text", "text": line, "evidence": [{"id": "g1"}]}
    found = units(packet)
    assert len(found) > 3 and "".join(line[a:b] for _, a, b, *_ in found) == line
    for index_text, start, end, *_ in found:
        assert count_tokens(index_text) <= UNIT and line[start:end].rstrip().endswith(ends)
    # Each unit is filled with as many sentences as it can hold.
    assert all(count_tokens(text) > UNIT - 40 for text, *_ in found[:-1])


def test_the_rest_of_a_long_line_shares_a_unit_with_the_lines_below_it():
    paragraph = " ".join(f"De pomp {k} levert twaalf liter per seconde aan het bekken." for k in range(32))
    below = ["Het bekken ligt in het noorden.", "Het is in 1998 gebouwd."]
    packet = _packet("Pompen", [paragraph, *below])
    text = packet["text"]
    found = units(packet)
    assert UNIT < count_tokens(paragraph) < 2 * UNIT and len(found) == 2
    assert text[found[1][1] :].startswith("De pomp") and found[1][2] == len(text)
    assert found[1][3] == ["g0", "g1", "g2"]


def test_short_lines_with_repeated_and_distinct_owners_keep_exact_unit_boundaries():
    lines = ["1"] * 301
    text = "\n".join(lines)
    for width in (1, 7, 43):
        entries = [
            {"id": f"g{i}", "span": [2 * i, min(2 * (i + width) - 1, len(text))]}
            for i in range(0, len(lines), width)
        ]
        pieces = units({"kind": "text", "text": text, "evidence": entries}, size=32)
        assert [len(text[a:b].splitlines()) for _, a, b, *_ in pieces] == [16] * 18 + [13]
        assert "\n".join(text[a:b] for _, a, b, *_ in pieces) == text


def test_units_count_each_line_and_each_unit_once(monkeypatch):
    from doctwill import _units

    seen = []

    def counted(text):
        seen.append(text)
        return count_tokens(text)

    monkeypatch.setattr(_units, "count_tokens", counted)
    rows = [f"| P-{i} | {i * 7} l/s | valve V-{i % 13} checked |" for i in range(300)]
    text = "\n".join(["Flows", "| Pump | Flow | Note |", "| --- | --- | --- |", *rows])
    packet = {"kind": "table", "text": text, "context": ["Flows"], "evidence": [{"id": "g1"}]}
    found = units(packet)
    # The passage once, each distinct line once, the column names that excerpts repeat once, and the index
    # text of each unit once.
    assert len(seen) <= 1 + len(set(text.split("\n"))) + 1 + len(found)
    seen.clear()
    line = " ".join(f"word{i}" for i in range(4000))
    found = units({"kind": "text", "text": line, "evidence": [{"id": "g1"}]})
    # A long line is measured while it is cut, and not again for its pieces.
    assert len(seen) <= 2 + 2 * len(found)
    assert len(seen) == len(set(seen)) + (seen.count(line) - 1)


def test_no_unit_is_left_with_the_empty_line_after_a_passage(monkeypatch):
    # Count words, so that the first two units are exactly full: the empty line after the passage's last
    # line break would then start a unit of its own, with no text of the passage and only the heading above.
    monkeypatch.setattr(_units, "count_tokens", lambda text: len(text.split()))
    packet = _packet("Pumps", [" ".join(f"a{k}" for k in range(381)), " ".join(f"b{k}" for k in range(381))])
    packet["text"] += "\n"
    found = units(packet)
    assert len(found) == 2
    assert all(packet["text"][a:b].strip() for _, a, b, *_ in found)


def test_citations_get_a_place_only_when_every_block_stands_whole_in_order():
    packet = {"text": "Title\nalpha beta\ngamma", "evidence": [{"id": "a"}, {"id": "b"}]}
    assert place(packet, {"a": "alpha beta", "b": "gamma"})
    assert [e["span"] for e in packet["evidence"]] == [[6, 16], [17, 22]]
    # A block that is only part of a line, or that is missing, gives no place to any block.
    for texts in ({"a": "alpha", "b": "gamma"}, {"a": "alpha beta", "b": "delta"}):
        packet = {"text": "Title\nalpha beta\ngamma", "evidence": [{"id": "a"}, {"id": "b"}]}
        assert not place(packet, texts)
        assert all("span" not in e for e in packet["evidence"])
    # Blocks out of order cannot be placed either.
    packet = {"text": "gamma\nalpha beta", "evidence": [{"id": "a"}, {"id": "b"}]}
    assert not place(packet, {"a": "alpha beta", "b": "gamma"})


def test_ingest_units_cover_each_passage_and_cite_only_its_blocks(tmp_path):
    f = tmp_path / "manual.md"
    sections = []
    for s in range(6):
        sections.append(f"# Section {s} of the plant water manual\n")
        sections.extend(f"{_sentence(s * 100 + i, 30)}\n" for i in range(12))
    f.write_text("\n".join(sections))
    (doc,) = doctwill.ingest(f)
    for text, packet in doc.records():
        found = packet.units
        assert text == packet["index_text"] or len(found) > 1
        cited = {e["id"] for e in packet["evidence"]}
        for unit in found:
            a, b = unit["span"]
            assert 0 <= a < b <= len(packet["text"]) and count_tokens(unit["text"]) <= UNIT
            assert set(unit["source_ids"]) <= cited
    assert any(len(p.units) > 1 for p in doc.chunks)


def _stretch(packet, unit):
    """The excerpt of a unit holds its stretch whole, after the names that it repeats, and its stretch holds the
    unit's own."""
    a, b = unit["excerpt_span"]
    assert a <= unit["span"][0] <= unit["span"][1] <= b
    assert unit["excerpt"][unit["lead"] :] == packet["text"][a:b]
    assert unit["lead"] == 0 or unit["excerpt"][unit["lead"] - 1] == "\n"
    return unit["excerpt"][: max(unit["lead"] - 1, 0)]


def test_a_hit_on_a_later_unit_of_a_table_gives_the_column_names_above_its_rows():
    rows = [f"| P-{i} | {i * 7} l/s | valve V-{i % 13} checked |" for i in range(300)]
    text = "\n".join(["Flows", "| Pump | Flow | Note |", "| --- | --- | --- |", *rows])
    packet = ChunkPacket(
        {"kind": "table", "text": text, "context": ["Flows"], "evidence": [{"id": "g1"}], "document": {}}
    )
    packet["document"]["title"] = "Plant water log"
    found = packet.units
    assert len(found) > 3
    # The first unit starts with the heading and the column names: it repeats nothing.
    assert _stretch(packet, found[0]) == "" and found[0]["excerpt"].startswith("Flows\n| Pump |")
    for unit in found[1:]:
        names = _stretch(packet, unit)
        # The column names as the passage writes them; the rule line below them names nothing.
        assert names == "Plant water log\nFlows\n| Pump | Flow | Note |"
        assert unit["text"].startswith("Plant water log\nFlows\nPump  Flow  Note")
    # The layers that a multi-vector index embeds carry no excerpts: the packet holds the text once.
    assert not any("excerpt" in x for x in packet.layers)


def test_units_of_a_table_far_below_the_start_of_its_passage_repeat_its_column_names():
    # A Spanish yearbook sheet: seven lines of titles and notes stand above the table.
    above = [
        "Anuario estadístico 2024",
        "Capítulo 4. Población",
        "Cuadro 4-2",
        "Población por municipio y sexo",
    ]
    above += ["Unidad: personas", "Fuente: padrón municipal", "Nota: cifras al 1 de enero"]
    rows = [f"| Municipio {i} | {i * 13} | {i * 11} |" for i in range(200)]
    text = "\n".join([*above, "| Municipio | Hombres | Mujeres |", "| --- | --- | --- |", *rows])
    packet = ChunkPacket({"kind": "table", "text": text, "evidence": [{"id": "g1"}], "document": {}})
    found = packet.units
    assert len(found) > 3 and found[0]["span"][0] == 0
    for unit in found[1:]:
        assert "Municipio  Hombres  Mujeres" in unit["text"]
        assert _stretch(packet, unit) == "| Municipio | Hombres | Mujeres |"
    assert "".join(text[slice(*u["span"])] + "\n" for u in found)[:-1] == text


def test_each_table_of_a_passage_names_its_own_rows_and_prose_after_a_table_names_none():
    # Two Spanish tables in one passage, each under a line of its own, then prose that no column names.
    flows = "\n".join(
        ["| Bomba | Caudal |", "| --- | --- |", *(f"| Bomba B-{i} | {i * 7} l/s |" for i in range(150))]
    )
    fees = "\n".join(
        ["| Cliente | Tarifa |", "| --- | --- |", *(f"| Cliente C-{i} | {i * 3} EUR |" for i in range(150))]
    )
    prose = [
        f"La bomba {i} se revisa cada mañana y la lectura se anota en el registro del turno."
        for i in range(60)
    ]
    packet = ChunkPacket(_packet("Planta de agua", [flows, "Tarifas", fees, *prose]))
    text = packet["text"]
    second, after = text.index("| Cliente | Tarifa |"), text.index(prose[0])
    found = packet.units
    seen = set()
    for unit in found:
        a = unit["span"][0]
        names = _stretch(packet, unit)
        if a <= text.index("| Bomba |"):
            continue
        part = "prose" if a >= after else "fees" if a >= second else "flows"
        seen.add(part)
        # The heading of the passage, then the column names of the table that the unit's rows belong to. A unit
        # that starts with the column names of its table has them already.
        if part == "flows":
            assert names == "Planta de agua\n| Bomba | Caudal |" and "Cliente" not in unit["text"]
        elif a == second:
            assert names == "Planta de agua" and "Bomba" not in unit["text"]
        elif part == "fees":
            assert names == "Planta de agua\n| Cliente | Tarifa |" and "Bomba  Caudal" not in unit["text"]
        else:
            assert names == "Planta de agua" and "Caudal" not in unit["text"] and "Tarifa" not in unit["text"]
    assert seen == {"flows", "fees", "prose"}


def test_an_excerpt_gives_the_column_names_as_a_drawing_in_capitals_writes_them():
    # A drawing lettered in capitals is searched in lower case, place for place; a reader of a hit gets the
    # column names and the rows as the drawing writes them.
    rows = [f"| P-{i} | {i * 7} L/S | VALVE V-{i % 13} CHECKED |" for i in range(300)]
    text = "\n".join(["PUMP ROOM", "| PUMP | FLOW | NOTE |", "| --- | --- | --- |", *rows])
    packet = ChunkPacket(
        {"kind": "table", "text": text, "context": ["PUMP ROOM"], "evidence": [{"id": "g1"}]}
    )
    packet._lettering = text.lower()
    found = packet.units
    assert len(found) > 3
    for unit in found[1:]:
        assert _stretch(packet, unit) == "PUMP ROOM\n| PUMP | FLOW | NOTE |"
        assert "valve" in unit["text"] and "VALVE" not in unit["text"]


def test_a_prose_unit_repeats_only_the_heading_that_its_index_text_repeats():
    blocks = [_sentence(i) for i in range(40)]
    packet = ChunkPacket(_packet("Pumps", blocks, title="Plant water manual"))
    found = packet.units
    assert len(found) > 3
    for unit in found:
        names = _stretch(packet, unit)
        # The heading comes from a line that leads the index text, and never twice. The index text names the
        # title too, so that a search finds the unit; prose reads on under its heading without it.
        assert unit["text"].startswith(("Plant water manual\n" + names) if names else "")
        a, b = unit["span"]
        assert not names or not any(line in packet["text"][a:b].split("\n") for line in names.split("\n"))
    assert _stretch(packet, found[0]) == ""
    assert all(_stretch(packet, u) == "Pumps" for u in found[1:])


def test_names_beyond_half_a_unit_are_left_out_farthest_first():
    # Column names that fill more than a quarter of a unit and at most half: the excerpt repeats them, with the
    # heading above the table, as the index text does.
    names = [f"Messwert der Station {k} in Kubikmetern" for k in range(9)]
    header = "| " + " | ".join(names) + " |"
    assert UNIT // 4 < count_tokens(header) <= _units.NAMES

    def measured(columns):
        rows = ["| " + " | ".join(f"Ort {i} Wert {k}" for k in range(columns)) + " |" for i in range(120)]
        line = "| " + " | ".join(f"Messwert der Station {k} in Kubikmetern" for k in range(columns)) + " |"
        text = "\n".join(["Messungen", line, "|" + " --- |" * columns, *rows])
        return ChunkPacket(
            {"kind": "table", "text": text, "context": ["Messungen"], "evidence": [{"id": "g1"}]}
        )

    packet = measured(9)
    found = packet.units
    assert len(found) > 2 and all("Messwert" in u["text"] for u in found)
    for unit in found[1:]:
        assert _stretch(packet, unit) == f"Messungen\n{header}"
    # Column names that would fill more than half a unit are shorter, so that the excerpt keeps the heading.
    packet = measured(20)
    assert count_tokens(packet["text"].split("\n")[1]) > _units.NAMES
    found = packet.units
    short = "| Messwert der Station 0 in Kubikmetern | "
    short += "".join(f"… {k} in Kubikmetern | " for k in range(1, 20))
    assert len(found) > 2 and all("… 19 in Kubikmetern" in u["text"] for u in found[1:])
    assert all(_stretch(packet, u) == f"Messungen\n{short.rstrip()}" for u in found[1:])
    # The title, farthest from the rows, goes first when it does not fit beside the heading and column names.
    near = ["Messungen", header]
    title = "Jahresbericht " + " ".join(f"Anlage{k}" for k in range(40))
    assert count_tokens("\n".join(near)) < _units.NAMES < count_tokens("\n".join([title, *near]))
    assert _units._names([title, *near], count_tokens) == "\n".join(near)
    assert _units._names(["Jahresbericht", *near], count_tokens) == "\n".join(["Jahresbericht", *near])


@pytest.mark.parametrize("name", ["Reading {c}", "Reading {c} of the main valve in the pump house", ""])
@pytest.mark.parametrize("label", [["Plant"], ["No.", "Plant"], ["", "Plant"]])
def test_a_part_of_a_long_row_says_which_row_it_is_and_names_its_columns(label, name):
    names = [*label, *(name.format(c=c) for c in range(150))]
    lines = ["Valves", f"| {' | '.join(names)} |", "| --- " * len(names) + "|"]
    for r, town in enumerate(("Kiel", "Bremen", "Ulm")):
        first = {"Plant": town, "No.": str(r), "": ""}
        # Every fifth value is missing.
        cells = [
            *(first[x] for x in label),
            *(f"{town.lower()}{c} open" if c % 5 else "" for c in range(150)),
        ]
        lines.append(f"| {' | '.join(cells)} |")
    text = "\n".join(lines)
    packet = {"kind": "table", "text": text, "context": ["Valves"], "evidence": [{"id": "g1"}]}
    seen = set()
    for unit in ChunkPacket(packet).units:
        start, end = unit["span"]
        assert count_tokens(unit["text"]) <= UNIT
        for town in ("Kiel", "Bremen", "Ulm"):
            held = [c for c in range(150) if f"{town.lower()}{c} open" in text[start:end]]
            seen |= {(town, c) for c in held}
            for told in (unit["text"], unit["excerpt"]):
                assert not held or (town in told and "Valves" in told), told
                assert all(name.format(c=c) in told for c in held), told
            above, stretch = unit["excerpt"][: unit["lead"]], unit["excerpt"][unit["lead"] :]
            if name and held and "---" not in stretch:
                # Each name of the excerpt stands above its own value.
                above, values = (x.strip().split("\n")[-1].strip("| ").split(" | ") for x in (above, stretch))
                for c in held:
                    assert above.index(name.format(c=c)) == values.index(f"{town.lower()}{c} open"), unit
    assert len(seen) == 3 * 120


@pytest.mark.parametrize(
    "cells",
    [["P-1", "12 l/s", "", "spare"], ["17:08", "", "spare"], ["", "", "spare"], ["", "12 l/s", "spare"]],
)
def test_a_piece_of_a_long_cell_has_its_label_and_name(cells):
    words = " ".join(f"valve{k}" for k in range(3 * UNIT))
    # The last empty cell holds the long text.
    at = max(k for k, cell in enumerate(cells) if not cell)
    names = [*("Pump", "Flow", "Notes of the last visit")[: len(cells) - 1], "State"]
    text = f"| {' | '.join(names)} |\n{'| --- ' * len(cells)}|\n"
    text += f"| {' | '.join([*cells[:at], words, *cells[at + 1 :]])} |\n| P-2 {'| none ' * (len(cells) - 1)}|"
    units = ChunkPacket({"kind": "table", "text": text, "evidence": [{"id": "g1"}]}).units
    a, b = text.index("valve0"), text.index(" valve1151") + len(" valve1151")
    pieces = [unit for unit in units if unit["span"][0] < b and unit["span"][1] > a]
    assert len(pieces) > 3
    for unit in pieces:
        for told in (unit["text"], unit["excerpt"]):
            assert all(cell in told for cell in cells[: min(at, 1)]), told[:200]
            assert names[at] in told and "P-2" not in told, told[:200]
    # The cells after it have the start of it, where nothing before it says which row it is.
    (last,) = [unit for unit in units if "spare" in text[slice(*unit["span"])]]
    label = next((cell for cell in cells[:at] if cell.startswith("P")), "valve0")
    assert all(label in last[key] and "State" in last[key] for key in ("text", "excerpt"))


def test_rows_are_also_cut_where_only_the_names_are_too_long_for_a_unit():
    names = ["Plant", *(f"Reading {c} of the main valve" for c in range(80))]
    towns = {"1": "Kiel", "2": "Bremen", "3": "Ulm"}
    rows = [[town, *(f"{r}{c:03}" for c in range(80))] for r, town in towns.items()]
    lines = [f"| {' | '.join(row)} |" for row in (names, *rows)]
    assert count_tokens(lines[1]) < UNIT
    text = "\n".join([lines[0], "| --- " * len(names) + "|", *lines[1:]])
    seen = set()
    for unit in ChunkPacket({"kind": "table", "text": text, "evidence": [{"id": "g1"}]}).units:
        start, end = unit["span"]
        assert count_tokens(unit["text"]) <= UNIT
        for value in re.findall(r"\b\d{4}\b", text[start:end]):
            seen.add(value)
            for told in (unit["text"], unit["excerpt"]):
                assert towns[value[0]] in told and f"Reading {int(value[1:])} of the main valve" in told, unit
    assert len(seen) == 240


@pytest.mark.parametrize("words", range(4, 40, 3))
def test_the_rows_below_long_column_names_all_stand_in_a_unit(words):
    # Names that fill a unit leave no room for the rule line below them, and the next unit begins with it.
    names = " | ".join(["Goods", *(f"{2015 + k} " + " ".join(["tonnes"] * words) for k in range(9))])
    rows = [f"| Cargo {k} | " + " | ".join(str(k * 7 + n) for n in range(9)) + " |" for k in range(12)]
    packet = _packet("Harbour", ["\n".join([f"| {names} |", "|" + " --- |" * 10, *rows])], kind="table")
    found = ChunkPacket(packet).units
    for row in rows:
        assert sum(row in packet["text"][slice(*unit["span"])] for unit in found) == 1
        assert any(row in unit["excerpt"] for unit in found)


@pytest.mark.parametrize(
    "labels", [("Westfield", "Steel"), ("7", "Westfield", "Steel"), ("Westfield", "Steel", "Rolled")]
)
def test_a_part_of_a_row_gives_all_the_labels_at_its_left(labels):
    names = [
        *(f"Key {k}" for k in range(len(labels))),
        *(f"Reading {c} of the main valve" for c in range(80)),
    ]
    rows = [
        [*labels, *(f"1{c:03}" for c in range(80))],
        ["8", "Kiel", "Brass", "Cast"][-len(labels) :] + ["2"] * 80,
    ]
    lines = [f"| {' | '.join(row)} |" for row in (names, *rows)]
    text = "\n".join([lines[0], "| --- " * len(names) + "|", *lines[1:]])
    seen = 0
    for unit in ChunkPacket({"kind": "table", "text": text, "evidence": [{"id": "g1"}]}).units:
        assert count_tokens(unit["text"]) <= UNIT
        if found := re.findall(r"\b1\d{3}\b", text[slice(*unit["span"])]):
            seen += len(found)
            assert all(label in unit[told] for label in labels for told in ("text", "excerpt")), unit
    assert seen == 80


def test_a_word_behind_an_amount_is_no_label_of_its_row():
    names = ["Yard", "Year", "Goods", *(f"Reading {c} of the main valve" for c in range(80))]
    row = ["Westfield", "12.5", "Steel", *(f"1{c:03}" for c in range(80))]
    text = f"| {' | '.join(names)} |\n{'| --- ' * len(names)}|\n| {' | '.join(row)} |"
    parts = [
        u
        for u in ChunkPacket({"kind": "table", "text": text, "evidence": [{"id": "g1"}]}).units
        if "Westfield" in u["text"]
    ]
    assert len(parts) > 2 and sum("Steel" in unit["text"] for unit in parts) == 1


def test_a_row_of_many_columns_is_cut_in_linear_time():
    def seconds(columns):
        row = " | ".join(f"v{c}" for c in range(columns))
        text = f"| {row.replace('v', 'Name ')} |\n{'| --- ' * columns}|\n" + f"| {row} |\n" * 4
        start = time.perf_counter()
        assert len(units({"kind": "table", "text": text, "evidence": [{"id": "g1"}]})) > columns // 100
        return time.perf_counter() - start

    seconds(500)
    assert seconds(16_000) < 40 * seconds(2_000) + 1


def test_a_whole_passage_is_its_own_excerpt():
    # The index text of a passage names the title that the passage does not show, so that a search finds it.
    # Its excerpt is the passage: its heading stands in it, and the packet names the document.
    packet = ChunkPacket(
        _packet("Pumps", ["P-1 runs at 12 l/s.", "P-2 is spare."], title="Plant water manual")
    )
    packet["index_text"] = "Plant water manual\n" + packet["text"]
    (unit,) = packet.units
    assert unit["kind"] == "content" and unit["lead"] == 0 and unit["excerpt"] == packet["text"]


def test_units_that_repeat_nothing_give_their_stretch_alone():
    line = " ".join(f"word{i}" for i in range(4000))
    packet = ChunkPacket({"kind": "text", "text": line, "evidence": [{"id": "g1"}]})
    found = packet.units
    assert len(found) > 5 and all(u["lead"] == 0 and _stretch(packet, u) == "" for u in found)
    rows = [f"| 抽水機 {i} | 每日檢查 | 閥門 {i % 7} |" for i in range(200)]
    packet = ChunkPacket({"kind": "table", "text": "\n".join(rows), "evidence": [{"id": "g1"}]})
    # A table without a rule line has no column names to repeat.
    assert all(_stretch(packet, u) == "" for u in packet.units)


def test_units_that_the_native_reader_cut_repeat_the_lines_that_all_their_index_texts_start_with():
    text = "Costs!A1:C9 › Budget\nItem | Cost | Year\nPump | 12 | 2024\nValve | 7 | 2024\nPipe | 3 | 2025"
    a = text.index("Valve")
    b = text.index("Pipe")
    pieces = [
        ("Costs › Budget\nItem | Cost | Year\nPump | 2024", 0, a - 1, ["g1"]),
        ("Costs › Budget\nItem | Cost | Year\nValve | 2024", a, b - 1, ["g1"]),
        ("Costs › Budget\nItem | Cost | Year\nPipe | 2025", b, len(text), ["g1"]),
    ]
    found = _units.heads(pieces, text)
    assert [x[4] for x in found] == [
        "",
        "Costs › Budget\nItem | Cost | Year",
        "Costs › Budget\nItem | Cost | Year",
    ]
    # A unit whose stretch starts with one of these lines, such as one of a joined passage, does not repeat it.
    text2 = text[:b] + "Costs › Budget\nPipe | 3 | 2025"
    found = _units.heads([*pieces[:2], (pieces[2][0], b, len(text2), ["g1"])], text2)
    assert found[2][4] == "Item | Cost | Year"
    # Units that start differently share no names; one unit alone has nobody to share them with.
    assert [x[4] for x in _units.heads([("A\nx", 0, 3, []), ("B\ny", 4, 7, [])], "A\nx\nB\ny")] == ["", ""]
    assert _units.heads([pieces[1]], text)[0][4] == ""
    # Names that the native reader gives a unit are taken as they are.
    given = [(*pieces[0], ""), (*pieces[1], "Item | Cost | Year"), (*pieces[2], ["Costs", "Item | Cost"])]
    assert [x[4] for x in _units.heads(given, text)] == ["", "Item | Cost | Year", "Costs\nItem | Cost"]


def test_a_line_longer_than_a_unit_fills_the_room_left_by_a_short_line_above_it():
    # A Dutch report: a running line under the heading path, then a paragraph longer than a unit. The paragraph
    # fills the unit of the running line before it goes on, so that no unit holds the path and that line alone.
    paragraph = " ".join(f"De pomp {k} levert twaalf liter per seconde aan het bekken." for k in range(80))
    assert count_tokens(paragraph) > UNIT
    packet = _packet("Jaarverslag › Pompen", ["Waterschap 2024, pagina 13 van 17", paragraph])
    text = packet["text"]
    found = units(packet)
    assert len(found) > 1 and found[0][1] == 0 and found[0][2] > text.index("De pomp 0")
    assert all(
        text[b:c] in ("", "\n", " ") or b == c for (_, _, b, *_), (_, c, *_) in itertools.pairwise(found)
    )
    assert found[-1][2] == len(text)
    # A line that fits stays whole beside the short line, as before.
    short = _packet(
        "Jaarverslag › Pompen", ["Waterschap 2024, pagina 13 van 17", "De pomp levert twaalf liter."]
    )
    assert len(units(short)) <= 1 or units(short)[0][2] == len(short["text"])


def test_a_long_link_after_a_short_line_fills_the_room_with_a_piece_of_it_never_an_empty_one():
    # A Portuguese register: a short line, then one link without a space that is longer than a unit. The room left
    # above holds no whole word of it, so the link is cut inside, as any line longer than a unit without a space is,
    # and the first unit takes a piece of it: no unit is empty, and every character stays in a unit.
    link = "https://dados.exemplo.pt/registo?" + "&".join(f"campo{k}=valor{k}" for k in range(400))
    assert count_tokens(link) > 2 * UNIT and " " not in link
    packet = _packet("Relatório › Fontes", ["Ver o registo completo em:", link])
    text = packet["text"]
    found = units(packet)
    assert len(found) > 2 and found[0][2] > text.index("https://")
    assert all(b < c and text[b:c].strip() for _, b, c, *_ in found)
    assert found[0][1] == 0 and found[-1][2] == len(text)
    assert all(c == d for (_, _, c, *_), (_, d, *_) in itertools.pairwise(found))


def _continued(first_row, names="| Kommun | Invånare | Yta km² |", link=True):
    """A Swedish yearbook page whose table goes on from the page before: its rows, without names of their own,
    and the reader's link to the table that names the columns."""
    rows = [first_row, *(f"| Kommun {k} i Norrbotten | {1000 + 37 * k} | {k}5,2 |" for k in range(1, 90))]
    packet = _packet("Statistisk årsbok › Befolkning", ["\n".join(rows)])
    if link:
        packet["context_nodes"] = [{"id": "t1", "kind": "table", "signal": "continues", "names": names}]
    return packet


def test_rows_that_continue_a_table_of_an_earlier_page_repeat_its_column_names():
    packet = _continued("| Arjeplog | 2 718 | 12 935,5 |")
    found = units(packet)
    assert len(found) > 1
    text = packet["text"]
    for index, *_, names in found:
        assert "Invånare" in index and names.endswith("| Kommun | Invånare | Yta km² |")
    excerpts = [unit["excerpt"] for unit in ChunkPacket(packet).units]
    assert all("| Kommun | Invånare | Yta km² |" in e for e in excerpts)
    # The units still hold every character of the passage.
    assert found[0][1] == 0 and found[-1][2] == len(text)
    # A first row that repeats a name in its column is a header of the part's own; another number of columns or
    # no link to an earlier table gives no names either.
    for other in (
        _continued("| Län | Invånare | Yta km² |"),
        _continued("| Arjeplog | 2 718 | 12 935,5 |", names="| Kommun | Invånare |"),
        _continued("| Arjeplog | 2 718 | 12 935,5 |", link=False),
    ):
        assert all("Invånare" not in index for index, *_ in units(other)[1:])
        assert all("Invånare" not in names for *_, names in units(other))


def _cited_words(packet):
    """Check the citation of every unit's excerpt and count the words checked: each word of the stretch
    excerpt[lead:] that a block holds stands, at its place, in a block that excerpt_source_ids cite; the passage
    writes the other lines itself (its heading path); they cite the blocks of the unit's own span, in passage
    order, and no block that the stretch does not touch."""
    text = packet["text"]
    order = [e["id"] for e in packet["evidence"]]
    placed = [(e["span"][0], e["span"][1], e["id"]) for e in packet["evidence"] if "span" in e]
    checked, wider = 0, 0
    for unit in ChunkPacket(packet).units:
        cited = unit["excerpt_source_ids"]
        assert set(unit["source_ids"]) <= set(cited)
        assert cited == [key for key in order if key in cited]
        a, b = unit["excerpt_span"]
        assert unit["excerpt"][unit["lead"] :] == text[a:b]
        wider += len(cited) > len(unit["source_ids"])
        if not placed:
            assert cited == order
            continue
        for s, e, key in placed:
            assert (key in cited) == (s < b and e > a or key in unit["source_ids"])
        for m in re.finditer(r"\w+", text[a:b]):
            at, to = a + m.start(), a + m.end()
            owner = next((key for s, e, key in placed if s <= at and to <= e), None)
            if owner is None:
                line = text[text.rfind("\n", 0, at) + 1 :].split("\n", 1)[0]
                assert line in packet["context"]
            else:
                assert owner in cited
                checked += 1
    return checked, wider


def test_an_excerpt_cites_the_blocks_of_every_line_that_it_adds():
    # Prose in Norwegian: each block a sentence, under a heading line that the passage writes itself.
    prose = _packet("Pumper", [f"Pumpe P-{i} går med {i * 3} l/s i hall {i % 5}. " * 3 for i in range(40)])
    words, wider = _cited_words(prose)
    assert words > 1000 and wider > 3
    # A table in Polish: the column names and the rule line are one block, each row one more, then prose.
    rows = [f"| Wiersz {k} | {k * 11} zł | magazyn {k % 4} |" for k in range(90)]
    head = "| Pozycja | Kwota | Miejsce |\n| --- | --- | --- |"
    table = _packet("Zamówienia", [head, *rows, "Uwagi: dostawy w piątki.", "Kontakt: biuro."], kind="table")
    words, wider = _cited_words(table)
    assert words > 400 and wider > 2
    # Slides: a unit holds one slide, its excerpt the lines of the slides around it, each cited.
    texts = [f"Folie {n}: Umsatz Nord {n * 7} Mio. € und Kosten {n * 3} Mio. €." for n in range(1, 31)]
    deck = {
        "kind": "text",
        "text": "\n".join(texts),
        "context": [],
        "evidence": [{"id": f"s{i}", "slide": n} for i, n in enumerate(range(1, 31))],
        "document": {},
    }
    assert place(deck, {f"s{i}": t for i, t in enumerate(texts)})
    found = ChunkPacket(deck).units
    assert len(found) == 30 and all(u["source_ids"] == [f"s{i}"] for i, u in enumerate(found))
    words, wider = _cited_words(deck)
    assert words > 300 and wider == 30
    # A drawing lettered in capitals, searched in lower case: each drawn row a block.
    drawn = [f"| P-{i} | {i * 7} L/S | VALVE V-{i % 13} CHECKED |" for i in range(200)]
    drawing = _packet("PUMP ROOM", ["| PUMP | FLOW | NOTE |\n| --- | --- | --- |", *drawn], kind="table")
    lowered = ChunkPacket(drawing)
    lowered._lettering = drawing["text"].lower()
    assert all(set(u["source_ids"]) <= set(u["excerpt_source_ids"]) for u in lowered.units)
    words, wider = _cited_words(drawing)
    assert words > 1000 and wider > 2


def test_an_excerpt_of_a_packet_whose_blocks_have_no_place_cites_all_of_them():
    rows = [f"| R-{i} | {i * 7} | ok |" for i in range(300)]
    text = "\n".join(["Taulukko", "| Nimi | Arvo | Tila |", "| --- | --- | --- |", *rows])
    packet = {"kind": "table", "text": text, "context": ["Taulukko"], "evidence": [{"id": "a"}, {"id": "b"}]}
    found = ChunkPacket(packet).units
    assert len(found) > 3
    assert all(u["excerpt_source_ids"] == ["a", "b"] == u["source_ids"] for u in found)
    _cited_words(packet)
