"""A drawing lettered in capitals is searched in lower case; its text and evidence keep the capitals."""

import re
from itertools import cycle, islice, permutations

import doctwill
import pytest
from doctwill._index import passage
from doctwill._native import cad_lettering

_WORDS = ["SUPPLY", "RETURN", "DUCT", "ALONG", "NORTH", "SOUTH", "WALL", "ABOVE", "CEILING", "GRILLE"]


def _drawing(path, texts, layer="NOTES", note=(), lines=(), at=()):
    """A DXF with a TEXT for each of `texts`, one below the other or at the points `at`, and LINEs."""
    fields = [(0, "SECTION"), (2, "HEADER"), (9, "$ACADVER"), (1, "AC1027"), (0, "ENDSEC")]
    fields += [(0, "SECTION"), (2, "ENTITIES")]
    for k, value in enumerate(texts):
        x, y = at[k] if at else (0, 10 * k)
        fields += [(0, "TEXT"), (5, f"{0x40 + k:X}"), (8, layer), (10, x), (20, y), (30, 0)]
        fields += [(40, 2.5), (1, value)]
    for k, ((x1, y1), (x2, y2)) in enumerate(lines):
        fields += [(0, "LINE"), (5, f"{0x800 + k:X}"), (8, "TABLE"), (10, x1), (20, y1), (30, 0)]
        fields += [(11, x2), (21, y2), (31, 0)]
    if note:
        # One text of many lines; a DXF file writes it in pieces of 250 characters.
        value = "\\P".join(note)
        pieces = [value[i : i + 250] for i in range(0, len(value), 250)]
        fields += [(0, "MTEXT"), (5, "3FF"), (8, layer), (10, 0), (20, -50), (30, 0), (40, 2.5), (41, 300)]
        fields += [(3, piece) for piece in pieces[:-1]] + [(1, pieces[-1])]
    fields += [(0, "ENDSEC"), (0, "EOF")]
    path.write_text("".join(f"{code}\n{value}\n" for code, value in fields))
    return path


def _placement(path, values):
    """A DXF with one placement of a block whose attributes have the tags of `values` and their values."""
    fields = [(0, "SECTION"), (2, "HEADER"), (9, "$ACADVER"), (1, "AC1027"), (0, "ENDSEC")]
    fields += [(0, "SECTION"), (2, "ENTITIES"), (0, "INSERT"), (2, "NOTES"), (8, "NOTES"), (5, "20"), (66, 1)]
    for tag, value in values:
        fields += [(0, "ATTRIB"), (2, tag), (1, value)]
    fields += [(0, "SEQEND"), (0, "ENDSEC"), (0, "EOF")]
    path.write_text("".join(f"{code}\n{value}\n" for code, value in fields))
    return path


def _capitals(text):
    """The words in capitals of a text, apart from codes."""
    return [
        token
        for token in text.split()
        if sum(c.isupper() for c in token) >= 2 and not any(c.isdigit() for c in token)
    ]


def _body(packet, text):
    """The lines of an index text below the title of the drawing and the heading of the packet."""
    heading = packet["text"].split("\n", 1)[0]
    above = {packet["document"].get("title"), heading, heading.lstrip("# ")}
    return [line for line in text.split("\n") if line not in above]


def _pieces(packets, start):
    """The packets that hold a piece of the lettering block whose text starts with `start`, in order."""
    first = next(p for p in _drawn(packets) if _body(p, p["text"])[0].startswith(start))
    cited = [e["id"] for e in first["evidence"]]
    return [p for p in _drawn(packets) if [e["id"] for e in p["evidence"]] == cited]


def _parts_list(path, rows, more=()):
    """A sheet border of 200 x 100 with a list of 3 x 3 places ruled by lines in its upper right corner, and
    `more` texts in the drawing."""
    lines = [((0, 0), (200, 0)), ((200, 0), (200, 100)), ((200, 100), (0, 100)), ((0, 100), (0, 0))]
    lines += [((140, 100 - 8 * k), (200, 100 - 8 * k)) for k in range(4)]
    lines += [((x, 100), (x, 76)) for x in (140, 155, 185)]
    texts = [value for row in rows for value in row] + list(more)
    at = [(x, 100 - 8 * r - 6) for r in range(len(rows)) for x in (141, 156, 186)]
    at += [(20, 20 + 10 * k) for k in range(len(more))]
    return _drawing(path, texts, lines=lines, at=at)


def _table(packets):
    (table,) = [p for p in packets if p["kind"] == "table"]
    return table


def _packets(path):
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok"
    return doc.chunks


def _drawn(packets):
    return [p for p in packets if p["category"] == "drawing"]


def _lettering(packets, line):
    """The packet that writes `line` as a line of its own, the way the drawing's texts are read."""
    (packet,) = [p for p in _drawn(packets) if line in p["text"].split("\n")]
    return packet


def _index(packet):
    """What a search reads of a packet: its stored index text, or the view of its text."""
    return passage(packet)


def test_a_drawing_in_capitals_is_indexed_in_lower_case(tmp_path):
    path = _drawing(
        tmp_path / "plant.dxf", ["PUMP ROOM", "MAIN HALL", "VALVE P-101 BEHIND THE DOOR", "Store"]
    )
    assert doctwill.load(path).metadata["cad_lettering"] == "capitals"
    packets = _packets(path)
    packet = _lettering(packets, "PUMP ROOM")
    assert "pump room" not in packet["text"]
    index = _index(packet)
    assert "pump room" in index and "main hall" in index
    # A code keeps its letters, and a word written otherwise stays as it is.
    assert "valve P-101 behind the door" in index
    assert "Store" in index
    assert [u["text"] for u in packet.units] == [index]
    # What the reader writes about the drawing, such as the names of its layers, stays as it is, and so
    # does a record, which states the stored values.
    stated = [p for p in packets if p["category"] != "drawing" and "NOTES" in p["text"]]
    assert stated and all("NOTES" in _index(p) for p in stated)
    records = [p for p in _drawn(packets) if '"text":"PUMP ROOM"' in p["text"]]
    assert records and all('"text":"PUMP ROOM"' in _index(p) for p in records)


@pytest.mark.parametrize("count", [1, 12])
def test_drawing_references_are_literal_in_search_and_evidence(tmp_path, count):
    # A drawing names another sheet in plain lettering. Its reference is not a Markdown link.
    labels = [f"管線 [detail](west-{i}.dxf) 17 m² ```" for i in range(count)]
    path = _drawing(tmp_path / "layout.dxf", labels)
    doc = doctwill.load(path)
    raw = doc.content.encode()
    blocks = [b for b in doc.blocks if b["kind"] == "record"]
    assert len(blocks) == count
    for block in blocks:
        start, end = block["start"], block["end"]
        assert raw[:start].endswith(b"````\n") and raw[end:].startswith(b"\n````")
        assert any(label in raw[start:end].decode() for label in labels)

    packets = _drawn(_packets(path))
    records = [p for p in packets if '"type":"TEXT"' in p["text"]]
    assert records and (count == 1 or any(len(p.units) > 1 for p in records))
    assert all(any(label in p["text"] for p in records) for label in labels)
    for packet in packets:
        index = _index(packet)
        for label in labels:
            if label in packet["text"]:
                assert label.replace("²", "2") in index
        for unit in packet.units:
            for ref in re.findall(r"\[detail\]\([^)]+\)", packet["text"][slice(*unit["span"])]):
                assert ref in unit["text"]
            a, b = unit["excerpt_span"]
            assert unit["excerpt"][unit["lead"] :] == packet["text"][a:b]
            assert set(unit["source_ids"]) <= {e["id"] for e in packet["evidence"]}


def test_an_actual_markdown_link_is_still_indexed_by_its_label(tmp_path):
    path = tmp_path / "notes.md"
    path.write_text("See [detail](west.dxf) for the dimensions.")
    (packet,) = _packets(path)
    assert "detail" in _index(packet) and "west.dxf" not in _index(packet)


def test_a_drawing_that_mixes_both_keeps_its_capitals(tmp_path):
    path = _drawing(tmp_path / "mixed.dxf", ["Pump room", "MAIN HALL", "Store and plant"])
    assert "cad_lettering" not in doctwill.load(path).metadata
    packet = _lettering(_packets(path), "MAIN HALL")
    assert "MAIN HALL" in _index(packet)
    assert all("main hall" not in u["text"] for u in packet.units)


def test_the_search_units_of_a_long_passage_are_in_lower_case_too(tmp_path):
    lines = [" ".join(words) for words in islice(permutations(_WORDS, 5), 0, 3200, 20)]
    packet = _lettering(_packets(_drawing(tmp_path / "long.dxf", [], note=lines)), lines[1])
    units = [u["text"] for u in packet.units]
    assert len(units) > 1
    found = {line for text in units for line in text.split("\n")}
    assert {line.lower() for line in lines} <= found
    # The title of the drawing leads each unit as the reader writes it; no line of lettering keeps capitals.
    assert not (found & set(lines)) - {packet["document"].get("title")}
    # The text keeps every capital.
    assert all(line in packet["text"].split("\n") for line in lines)


def test_a_table_drawn_in_a_drawing_in_capitals_is_indexed_in_lower_case(tmp_path):
    rows = [["ITEM", "PART", "QTY"], ["1", "FLANGE P-101", "2"], ["2", "GASKET", "4"]]
    path = _parts_list(tmp_path / "list.dxf", rows, ["PUMP DETAIL"])
    assert doctwill.load(path).metadata["cad_lettering"] == "capitals"
    table = _table(_packets(path))
    # Below the heading, which keeps the title as the drawing writes it, the rows are in lower case.
    rows = _index(table).split("\n")[1:]
    assert "2  gasket" in rows and not any("GASKET" in row for row in rows)
    # A code keeps its letters; the text keeps every capital.
    assert "1  flange P-101" in rows
    assert "| GASKET |" in table["text"]
    assert all("2  gasket" in u["text"].split("\n") for u in table.units)


def test_a_table_drawn_in_a_mixed_drawing_keeps_its_capitals(tmp_path):
    rows = [["ITEM", "PART", "QTY"], ["1", "FLANGE", "2"], ["2", "GASKET", "4"]]
    more = ["Keep the spare gaskets dry and away from the sun"]
    path = _parts_list(tmp_path / "mixed-list.dxf", rows, more)
    assert "cad_lettering" not in doctwill.load(path).metadata
    assert "2  GASKET" in _index(_table(_packets(path))).split("\n")


def test_each_place_of_a_lowered_word_counts_code_points():
    assert cad_lettering("ÄUSSERE WAND P-1 Store", "TEXT") == [(0, 7), (8, 12)]
    assert cad_lettering("Block NOTES\nREMARK = NORTH WALL", "INSERT") == [(21, 26), (27, 31)]


def test_a_text_cut_over_several_passages_is_lowered_in_each_piece(tmp_path):
    # One text on one line, longer than a passage: each passage holds a piece of it.
    words = [f"{word} P-{k}" for k, word in zip(range(400), cycle(_WORDS), strict=False)]
    path = _drawing(tmp_path / "note.dxf", [], note=[" ".join(words)])
    (doc,) = doctwill.ingest(path, chunk_size=256)
    pieces = _pieces(doc.chunks, "SUPPLY P-0 RETURN")
    assert len(pieces) > 3
    for packet in pieces:
        assert _capitals(packet["text"])
        body = _body(packet, _index(packet))
        assert body and not _capitals("\n".join(body))
        # A code keeps its letters.
        assert any(token.startswith("P-") for line in body for token in line.split())
        for unit in packet.units:
            assert not _capitals("\n".join(_body(packet, unit["text"])))


def test_a_long_line_cut_into_search_units_is_lowered_in_each_unit(tmp_path):
    line = " ".join(" ".join(words) for words in islice(permutations(_WORDS, 6), 0, 6000, 40))
    packet = _lettering(_packets(_drawing(tmp_path / "wrapped.dxf", [], note=[line, "PUMP ROOM"])), line)
    # Each unit holds a part of the line, below the heading that it repeats.
    bodies = [body for unit in packet.units if (body := _body(packet, unit["text"]))]
    assert len(bodies) > 1
    assert not any(_capitals("\n".join(body)) for body in bodies)
    assert line in packet["text"].split("\n")


def test_a_placement_cut_over_passages_keeps_its_tags_and_lowers_its_values(tmp_path):
    tags = [f"REMARK{letter}" for letter in "ABCDEFGHIJKLMNOPQRST"]
    values = [(tag, " ".join(islice(cycle(_WORDS), k, k + 14)) + f" P-{k}") for k, tag in enumerate(tags)]
    (doc,) = doctwill.ingest(_placement(tmp_path / "placement.dxf", values), chunk_size=256)
    pieces = _pieces(doc.chunks, "Block NOTES")
    assert len(pieces) > 2
    # Passages start inside a value, where no tag tells what the words are.
    starts = [_body(p, p["text"])[0] for p in pieces]
    assert any(not line.startswith(("REMARK", "Block ")) for line in starts)
    for packet in pieces:
        for text in [_index(packet), *(unit["text"] for unit in packet.units)]:
            body = "\n".join(_body(packet, text))
            # The tag of an attribute is the reader's name for it and keeps its capitals, and so does the
            # name of the block; the values are lowered, also where a passage starts or ends inside one.
            assert not re.search(r"\bremark[a-t]\b", body)
            assert not [word for word in _capitals(body) if word not in tags and word != "NOTES"]
    whole = "\n".join(line for p in pieces for line in _body(p, _index(p)))
    assert "REMARKA = supply return duct" in whole and "P-3" in whole


def test_identical_native_drawing_bytes_across_reads_and_workers(tmp_path):
    path = _drawing(
        tmp_path / "layout.dxf",
        [f"Valve {n}" for n in range(32)],
        lines=[((n, 4), (n + 3, 7)) for n in range(16)],
    )
    first = doctwill.load(path)
    assert first.cad["native"] and len(first.cad["occurrences"]) >= 32
    expected = first.render("json").encode()
    assert doctwill.load(path).render("json").encode() == expected
    for item in doctwill.Loader().batch_files([path] * 8, workers=4):
        assert item.document.render("json").encode() == expected
