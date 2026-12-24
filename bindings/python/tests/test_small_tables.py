"""Small tables that follow each other share a passage, so that one hit gives what a page shows side by side."""

import json

import doctwill
import pytest
from doctwill._native import count_tokens
from doctwill._units import UNIT, units
from doctwill.agent import AgentDocument
from doctwill.layout import DocumentGraph


def table(names, *rows):
    lines = [names, ["---"] * len(names), *rows]
    return "\n".join(f"| {' | '.join(line)} |" for line in lines)


PUMPS = table(("Pump", "Flow"), ("North", "412"), ("South", "388"))
CREW = table(("Shift", "Leader"), ("Day", "the smith"), ("Night", "the baker"))
PARTS = table(("Part", "Price"), ("Seal", "40"), ("Valve", "95"))


def passages(graph, size=4096):
    chunks = list(graph.chunks(size, measure=count_tokens, pack_neighbors=True))
    # Every block that is no heading stands in exactly one passage, in the order of the document.
    told = [b.id for b in graph.blocks if b.kind != "heading"]
    assert [key for c in chunks for key in c.block_ids] == told
    return chunks


def test_small_tables_that_follow_each_other_share_a_passage():
    graph = DocumentGraph("station.docx", "d")
    head = graph.add("heading", "Station", {"page": 1})
    ids = [graph.add("table", text, {"page": 1}, head) for text in (PUMPS, CREW, PARTS)]
    (shared,) = passages(graph)
    # An empty line ends the rows of each.
    assert shared.text == f"Station\n{PUMPS}\n\n{CREW}\n\n{PARTS}"
    assert shared.block_ids == ids
    assert [shared.text[a:b] for a, b in shared.places.values()] == [PUMPS, CREW, PARTS]


def test_each_of_several_tables_keeps_its_heading_and_the_text_beside_it():
    graph = DocumentGraph("station.docx", "d")
    first = graph.add("heading", "Pumps", {"page": 1})
    graph.add("normal", "Flow in litres each second:", {"page": 1}, first)
    graph.add("table", PUMPS, {"page": 1}, first)
    other = graph.add("heading", "Staff", {"page": 2})
    graph.add("table", CREW, {"page": 2}, other)
    graph.add("normal", "Source: the rota of May.", {"page": 2}, other)
    (shared,) = passages(graph)
    assert shared.text == (
        f"Pumps\nFlow in litres each second:\n{PUMPS}\n\nStaff\n{CREW}\n\nSource: the rota of May."
    )
    assert [s["page"] for s in shared.sources] == [1, 1, 2, 2]
    texts = {b.id: b.text for b in graph.blocks}
    assert {key: shared.text[a:b] for key, (a, b) in shared.places.items()} == {
        key: texts[key] for key in shared.block_ids
    }


@pytest.mark.parametrize("key", ["slide", "sheet", "layout", "layer"])
def test_tables_of_another_slide_sheet_or_layer_stay_apart(key):
    graph = DocumentGraph("station.pptx", "d")
    for place, text in enumerate((PUMPS, CREW, PARTS), 1):
        graph.add("table", text, {key: place if key == "slide" else f"S{min(place, 2)}"})
    texts = [c.text for c in passages(graph)]
    assert texts == ([PUMPS, CREW, PARTS] if key == "slide" else [PUMPS, f"{CREW}\n\n{PARTS}"])


def test_a_passage_of_small_tables_is_no_longer_than_one_search_unit():
    graph = DocumentGraph("station.pdf", "d")
    for k in range(40):
        graph.add(
            "table", table((f"Pump {k}", "Flow"), (f"North {k}", "4"), (f"South {k}", "3")), {"page": 1}
        )
    found = passages(graph)
    assert all(UNIT // 2 < count_tokens(c.text) <= UNIT for c in found[:-1])
    assert count_tokens(found[-1].text) <= UNIT and len(found) < 10
    # A passage never exceeds the size that the caller asks for.
    small = passages(graph, 60)
    assert all(count_tokens(c.text) <= 60 for c in small) and len(small) < 40


def test_a_table_joins_the_ones_above_it_only_where_all_fit_in_one_search_unit():
    def rows(count):
        return table(("Name", "Place"), *((f"Pump {k}", f"hall {k}") for k in range(count)))

    graph = DocumentGraph("station.pdf", "d")
    for text in (PUMPS, rows(30), rows(31), CREW, rows(60), PARTS):
        graph.add("table", text, {"page": 1})
    assert count_tokens(rows(30)) > UNIT // 2 and count_tokens(rows(60)) > UNIT
    texts = [c.text for c in passages(graph)]
    assert texts == [f"{PUMPS}\n\n{rows(30)}", f"{rows(31)}\n\n{CREW}", rows(60), PARTS]


def test_a_text_that_no_table_has_room_for_parts_them():
    text = " ".join(f"Pump {k} stood still on day {k}." for k in range(60))
    graph = DocumentGraph("station.pdf", "d")
    for kind, body in (("table", PUMPS), ("normal", text), ("table", CREW)):
        graph.add(kind, body, {"page": 1})
    assert [c.text for c in passages(graph)] == [PUMPS, text, CREW]
    assert [c.places for c in passages(graph)] == [None, None, None]


PAGE = """<html><body><h1>Station</h1>
<table><tr><th>Pump</th><th>Flow</th></tr><tr><td>North</td><td>412</td></tr><tr><td>South</td><td>388</td></tr></table>
<p>Rota of May | second half</p>
<table><tr><th>Shift</th><th>Leader</th></tr><tr><td>Day</td><td>the smith</td></tr></table>
<table><tr><th>Part</th><th>Price</th></tr><tr><td>Seal</td><td>40</td></tr></table>
</body></html>"""


def _packets(tmp_path, page):
    path = tmp_path / "station.html"
    path.write_text(page, encoding="utf-8")
    (doc,) = doctwill.ingest(path)
    return doc.chunks


def test_the_packet_of_several_tables_has_the_cells_of_each(tmp_path):
    (packet,) = _packets(tmp_path, PAGE)
    assert packet["kind"] == "table" and packet["category"] == "data"
    first, further = packet["data"], packet["data"]["further"]
    data = [first, *further]
    assert [d["table"] for d in data] == ["table:1", "table:2", "table:3"]
    assert [d["header_rows"] for d in data] == [[1], [1], [1]]
    assert [d["rows"] for d in data] == [[1, 3], [1, 2], [1, 2]]
    assert [d["shape"] for d in data] == [[3, 2], [2, 2], [2, 2]]
    cells = [[c["text"] for c in d["cells"]] for d in data]
    assert cells == [
        ["Pump", "Flow", "North", "412", "South", "388"],
        ["Shift", "Leader", "Day", "the smith"],
        ["Part", "Price", "Seal", "40"],
    ]
    # Each block says what it is and where it stands.
    assert [e["kind"] for e in packet["evidence"]] == ["table", "text", "table", "table"]
    text = packet["text"]
    shown = [text[slice(*e["span"])] for e in packet["evidence"]]
    assert shown[0].startswith("| Pump | Flow |") and shown[1] == "Rota of May | second half"
    assert shown[3] == "| Part | Price |\n| --- | --- |\n| Seal | 40 |"
    # A stored packet gives the same units.
    stored = json.loads(json.dumps(packet))
    assert [x["text"] for x in doctwill.embedding_layers(stored)] == [x["text"] for x in packet.layers]


def test_the_words_for_people_name_no_rows_of_one_table_for_several(tmp_path):
    path = tmp_path / "station.html"
    path.write_text(PAGE, encoding="utf-8")
    (chunk,) = doctwill.convert(path, to="chunks")
    assert "rows" not in chunk["source"] and "row" not in chunk["cite"]
    # Of a single one they do.
    path.write_text("<table><tr><th>Pump</th><th>Flow</th></tr><tr><td>North</td><td>412</td></tr></table>")
    (chunk,) = doctwill.convert(path, to="chunks")
    assert chunk["cite"].endswith("rows 1-2")


def test_several_small_tables_are_one_search_unit(tmp_path):
    (packet,) = _packets(tmp_path, PAGE)
    (unit,) = packet.units
    assert unit["excerpt"] == packet["text"] and unit["span"] == [0, len(packet["text"])]
    assert unit["source_ids"] == [e["id"] for e in packet["evidence"]]
    # The rows are searched without their marks, and the line between two tables as the text that it is.
    assert unit["text"].split("\n") == [
        "Station",
        "Pump  Flow",
        "North",
        "South",
        "Rota of May | second half",
        "Shift  Leader",
        "Day  the smith",
        "Part  Price",
        "Seal",
    ]


def test_a_unit_repeats_names_only_for_the_rows_of_its_own_table(tmp_path):
    rows = "".join(f"<tr><td>Pump {k}</td><td>hall {k}</td></tr>" for k in range(12))
    crew = "".join(f"<tr><td>the smith {k}</td><td>day {k}</td></tr>" for k in range(12))
    page = f"<table><tr><th>Name</th><th>Place</th></tr>{rows}</table><p>Rota</p><table>{crew}</table>"
    (packet,) = _packets(tmp_path, f"<html><body>{page}</body></html>")
    assert packet["data"]["header_rows"] == [1] and packet["data"]["further"][0]["header_rows"] == []
    found = [text.split("\n") for text, *_ in units(packet, size=60)]
    named = ["Name  Place" in lines for lines in found]
    pumps = [any(line.startswith("Pump") for line in lines) for lines in found]
    assert named == pumps and pumps.count(True) > 1 and pumps.count(False) > 1
    # Each row stands in one unit.
    assert sorted(line for lines in found for line in lines if "smith" in line) == sorted(
        f"the smith {k}  day {k}" for k in range(12)
    )


def test_boxes_of_one_cell_in_a_text_document_share_a_passage(tmp_path):
    docx = pytest.importorskip("docx")
    page = docx.Document()
    for text in ("Pumps stand in the north hall.", "The rota begins in May.", "Seals cost forty."):
        page.add_table(1, 1).cell(0, 0).text = text
        page.add_paragraph()
    path = tmp_path / "boxes.docx"
    page.save(path)
    (doc,) = doctwill.ingest(path)
    (packet,) = doc.chunks
    assert [text in packet["text"] for text in ("north hall", "rota", "forty")] == [True] * 3
    assert len(packet.units) == 1


@pytest.mark.parametrize("title", ["", "<p>Yards in month {}</p>"])
def test_tables_that_only_their_amounts_tell_apart_stay_apart(tmp_path, title):
    # The search finds each by its title, or else by its amounts, which nothing else tells apart.
    rows = "<table><tr><th>Yard</th><th>Tonnes</th></tr><tr><td>East</td><td>{}</td></tr><tr><td>West</td><td>{}</td></tr></table>"
    page = "".join(title.format(k) + rows.format(100 + k, 200 + k) for k in range(4))
    packets = _packets(tmp_path, f"<html><body>{page}</body></html>")
    assert len(packets) == 4 and all("further" not in p["data"] for p in packets)
    texts = [u["text"] for p in packets for u in p.units]
    assert len(set(texts)) == 4 and all(title or str(100 + k) in text for k, text in enumerate(texts))
    # So do copies: a hit gives no text twice.
    packets = _packets(tmp_path, f"<html><body>{rows.format(7, 8) * 3}</body></html>")
    assert [p["text"].count("East") for p in packets] == [1, 1, 1]


def test_a_passage_of_several_tables_without_room_comes_apart_at_each(tmp_path):
    path = tmp_path / "note.txt"
    path.write_text("pumps")
    doc = doctwill.load(path)
    graph = DocumentGraph("note.txt", doc.metadata["sha256"])
    box = {"page": 1, "bbox": [10.25, 20.5, 300.75, 40.125]}
    head = graph.add("heading", "Station", box)
    graph.add("normal", "Flow:", box, head)
    graph.add("table", PUMPS, box, head)
    graph.add("normal", "Rota:", box, head)
    graph.add("table", CREW, box, head)
    graph.add("table", PARTS, box, head)
    graph.add("normal", "Source: May.", box, head)
    agent = AgentDocument(doc, graph)
    options = {"max_text_size": 400, "measure": len, "graph_aided": True, "pack_neighbors": True}
    (whole,) = agent.chunks(6000, **options)
    assert whole["text"] == f"Station\nFlow:\n{PUMPS}\n\nRota:\n{CREW}\n\n{PARTS}\n\nSource: May."
    packets = list(agent.chunks(1200, **options))
    assert [p["text"] for p in packets] == [
        "Station\nFlow:",
        f"Station\n{PUMPS}",
        "Station\nRota:",
        f"Station\n{CREW}",
        f"Station\n{PARTS}",
        "Station\nSource: May.",
    ]
    assert [p["kind"] for p in packets] == ["normal", "table", "normal", "table", "table", "normal"]
    assert [e["id"] for p in packets for e in p["evidence"]] == [e["id"] for e in whole["evidence"]]
    assert all("data" in p and "further" not in p["data"] for p in packets if p["kind"] == "table")


def test_without_room_for_the_context_the_cells_of_all_tables_go(tmp_path):
    path = tmp_path / "station.html"
    path.write_text(PAGE, encoding="utf-8")
    options = {"max_text_size": 1000, "graph_aided": True, "pack_neighbors": True}
    agent = doctwill.read_agent(path)
    (whole,) = agent.chunks(20_000, **options)
    data = [whole["data"], *whole["data"]["further"]]
    assert [len(table["cells"]) for table in data] == [6, 4, 4]
    size = len(json.dumps(whole, ensure_ascii=False, separators=(",", ":")))
    (packet,) = agent.chunks(size - 1, **options)
    data = [packet["data"], *packet["data"]["further"]]
    assert packet["text"] == whole["text"] and not any("cells" in table for table in data)
    assert [table["rows"] for table in data] == [[1, 3], [1, 2], [1, 2]]


def test_runs_of_tables_between_texts_preserve_each_source_and_its_span():
    graph = DocumentGraph("records.docx", "d")
    head = graph.add("heading", "Measurements", {"page": 1})
    texts = {}
    for n in range(72):
        source = {"page": n // 12 + 1}
        if n % 6 == 0:
            for line in (f"Survey district {n}.", "**Pressure readings**", "Units:"):
                texts[graph.add("normal", line, source, head)] = line
        grid = table(("Station", "KPa"), (f"S{chr(65 + n // 26)}{chr(65 + n % 26)}", str(101 + n)))
        texts[graph.add("table", grid, source, head)] = grid
    chunks = passages(graph, 180)
    assert len(chunks) > 3
    for chunk in chunks:
        assert count_tokens(chunk.text) <= 180
        if chunk.places:
            assert [chunk.text[a:b] for a, b in chunk.places.values()] == [
                texts[key] for key in chunk.block_ids
            ]
