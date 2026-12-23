"""A table smaller than a search unit shares its passage with the text beside it."""

import json

import doctwill
import pytest
from doctwill._index import passage
from doctwill._join import join
from doctwill._native import count_tokens
from doctwill._units import EXCERPT, UNIT, units
from doctwill.agent import AgentDocument
from doctwill.layers import ChunkPacket
from doctwill.layout import DocumentGraph, LayoutChunk

ENERGY = "| Impianto | Energia |\n| --- | --- |\n| Nord | 412 |\n| Sud | 388 |"


def long(topic, tokens=UNIT + 100):
    """A paragraph that no small table has room for."""
    text = ""
    k = 0
    while count_tokens(text) < tokens:
        k += 1
        text += f"{topic}, frase {k}: la pompa {k} lavora di notte. "
    return text.strip()


def cut(packet):
    """How a passage is cut for the search, before those pieces are one unit that would give a reader the same text."""
    return [{"text": text, "span": [a, b], "source_ids": ids} for text, a, b, ids, _ in units(packet)]


def passages(graph, size=4096):
    chunks = list(graph.chunks(size, measure=count_tokens, pack_neighbors=True))
    # Every block that is no heading stands in exactly one passage, in the order of the document.
    told = [b.id for b in graph.blocks if b.kind != "heading"]
    assert [key for c in chunks for key in c.block_ids] == told
    return chunks


def test_a_small_table_shares_its_passage_with_the_paragraphs_beside_it():
    graph = DocumentGraph("relazione.pdf", "d")
    head = graph.add("heading", "Consumi", {"page": 1})
    before = graph.add("normal", long("Prima"), {"page": 1}, head)
    intro = graph.add("normal", "Energia usata nel 2019, in megawattora:", {"page": 2}, head)
    table = graph.add("table", ENERGY, {"page": 2}, head)
    source = graph.add("normal", "Fonte: letture mensili dei contatori.", {"page": 2}, head)
    after = graph.add("normal", long("Dopo"), {"page": 3}, head)
    first, shared, last = passages(graph)
    assert shared.text == (
        f"Consumi\nEnergia usata nel 2019, in megawattora:\n{ENERGY}\n\nFonte: letture mensili dei contatori."
    )
    assert shared.block_ids == [intro, table, source] and [s["page"] for s in shared.sources] == [2, 2, 2]
    # Each block has its place in the text.
    texts = {b.id: b.text for b in graph.blocks}
    assert {key: shared.text[a:b] for key, (a, b) in shared.places.items()} == {
        key: texts[key] for key in shared.block_ids
    }
    assert first.block_ids == [before] and last.block_ids == [after]
    assert first.places is None and first.text.startswith("Consumi\nPrima")


def test_an_empty_line_ends_the_rows_of_a_table():
    # Markdown reads a line right below a row as one more row, also the names of another table.
    foot = "|  |  |\n| --- | --- |\n| Ufficio | piano 3 |"
    graph = DocumentGraph("relazione.docx", "d")
    head = graph.add("heading", "Consumi", {"page": 1})
    graph.add("normal", foot, {"page": 1}, head)
    graph.add("table", ENERGY, {"page": 1}, head)
    graph.add("normal", "Fonte: contatori.", {"page": 1}, head)
    graph.add("normal", "Letture mensili.", {"page": 1}, head)
    (shared,) = passages(graph)
    assert shared.text == f"Consumi\n{foot}\n\n{ENERGY}\n\nFonte: contatori.\nLetture mensili."
    texts = [shared.text[a:b] for a, b in shared.places.values()]
    assert texts == [foot, ENERGY, "Fonte: contatori.", "Letture mensili."]
    # So does a heading that the document gives no level, and each slide has its own empty line already.
    for place, line in (({"page": 1}, "Personale\n"), ({"slide": 2}, "Personale\n")):
        graph = DocumentGraph("relazione.pptx", "d")
        head = graph.add("heading", "Consumi", {"page": 1} if "page" in place else {"slide": 1})
        graph.add("table", ENERGY, {"page": 1} if "page" in place else {"slide": 1}, head)
        other = graph.add("heading", "Personale", place)
        graph.add("normal", "Due turni.", place, other)
        (shared,) = passages(graph)
        assert shared.text == f"Consumi\n{ENERGY}\n\n{line}Due turni."


def test_the_empty_line_below_a_table_counts_too():
    joined = 0
    for words in range(1, 48):
        graph = DocumentGraph("relazione.pdf", "d")
        graph.add("table", ENERGY, {"page": 1})
        graph.add("normal", " ".join(["due"] * words), {"page": 1})
        found = passages(graph, 48)
        assert all(count_tokens(chunk.text) <= 48 for chunk in found)
        joined += len(found) == 1
    assert 0 < joined < 47


def test_a_table_of_a_whole_unit_stays_alone():
    rows = "\n".join(f"| Impianto {k} | {k * 37} | {k * 11} |" for k in range(60))
    graph = DocumentGraph("relazione.pdf", "d")
    head = graph.add("heading", "Consumi", {"page": 1})
    graph.add("normal", long("Prima", 150), {"page": 1}, head)
    graph.add("table", f"| Impianto | Energia | Acqua |\n| --- | --- | --- |\n{rows}", {"page": 1}, head)
    graph.add("normal", long("Dopo", 150), {"page": 1}, head)
    assert [c.places for c in passages(graph)] == [None, None, None]


def test_a_paragraph_joins_whole_or_not_at_all():
    graph = DocumentGraph("relazione.pdf", "d")
    head = graph.add("heading", "Consumi", {"page": 1})
    graph.add("normal", long("Prima", 200), {"page": 1}, head)
    graph.add("normal", long("Seconda", 150), {"page": 1}, head)
    graph.add("table", ENERGY, {"page": 1}, head)
    graph.add("normal", long("Terza", 250), {"page": 1}, head)
    # The nearest paragraph above joins. The next one above and the one below do not fit beside it.
    first, shared, last = passages(graph)
    assert first.text.startswith("Consumi\nPrima") and last.text.startswith("Consumi\nTerza")
    assert shared.text.startswith("Consumi\nSeconda") and shared.text.endswith("| Sud | 388 |")
    assert count_tokens(shared.text) <= UNIT
    # A passage never exceeds the size that the caller asks for.
    assert all(
        count_tokens(c.text) <= 100 for c in graph.chunks(100, measure=count_tokens, pack_neighbors=True)
    )


def test_the_lines_right_above_and_right_below_a_table_are_its_own():
    graph = DocumentGraph("relazione.pdf", "d")
    page = {"page": 1}
    graph.add("normal", "Energia usata nel 2018:", page)
    graph.add("table", ENERGY, page)
    graph.add("normal", "Fonte: contatori del 2018.", page)
    graph.add("normal", "Energia usata nel 2019:", page)
    graph.add("table", ENERGY, page)
    graph.add("normal", "Fonte: contatori del 2019.", page)
    assert [c.text for c in passages(graph)] == [
        f"Energia usata nel {year}:\n{ENERGY}\n\nFonte: contatori del {year}." for year in (2018, 2019)
    ]


def test_text_of_another_section_joins_a_table_only_as_a_whole():
    graph = DocumentGraph("rapport.pdf", "d")
    goal = graph.add("heading", "But", {"page": 1})
    graph.add("normal", "Mesurer la production.", {"page": 1}, goal)
    graph.add("normal", "Réduire les pertes.", {"page": 1}, goal)
    result = graph.add("heading", "Résultats", {"page": 1})
    graph.add("table", ENERGY, {"page": 1}, result)
    end = graph.add("heading", "Suite", {"page": 1})
    graph.add("normal", "Deux essais sont prévus.", {"page": 1}, end)
    graph.add("normal", long("Suite"), {"page": 1}, end)
    shared, last = passages(graph)
    # The short section above stands in the passage under its own heading. The section below is longer than the
    # room: it stays whole, and its first line does not go to the table.
    assert shared.text == f"But\nMesurer la production.\nRéduire les pertes.\nRésultats\n{ENERGY}"
    assert last.text.startswith("Suite\nDeux essais sont prévus.\nSuite, frase 1")


def test_a_few_lines_between_two_large_tables_join_the_table_below():
    def large(name):
        rows = "\n".join(f"| {name} {k} | {k * 37} | {k * 11} |" for k in range(80))
        return f"| {name} | Energia | Acqua |\n| --- | --- | --- |\n{rows}"

    graph = DocumentGraph("relazione.pdf", "d")
    head = graph.add("heading", "Consumi", {"page": 1})
    graph.add("table", large("Pompa"), {"page": 1}, head)
    graph.add("normal", "Fonte: contatori.", {"page": 1}, head)
    graph.add("normal", "Le valvole, invece:", {"page": 1}, head)
    graph.add("table", large("Valvola"), {"page": 2}, head)
    graph.add("normal", "Fine della relazione.", {"page": 2}, head)
    first, second = passages(graph)
    assert first.places is None and first.text.startswith("Consumi\n| Pompa |")
    assert second.text.startswith("Consumi\nFonte: contatori.\nLe valvole, invece:\n| Valvola |")
    assert second.text.endswith("\nFine della relazione.")
    # More text than a quarter of a unit is a passage of its own.
    graph = DocumentGraph("relazione.pdf", "d")
    head = graph.add("heading", "Consumi", {"page": 1})
    graph.add("table", large("Pompa"), {"page": 1}, head)
    graph.add("normal", long("Le valvole", UNIT // 4), {"page": 1}, head)
    graph.add("table", large("Valvola"), {"page": 2}, head)
    assert [c.places for c in passages(graph)] == [None, None, None]


TITLE = "**Le valvole nel 2020**"


def test_a_table_leaves_the_title_of_the_text_below_it():
    graph = DocumentGraph("relazione.pdf", "d")
    page = {"page": 1}
    graph.add("table", ENERGY, page)
    graph.add("normal", "Fonte: contatori.", page)
    graph.add("normal", TITLE, page)
    after = graph.add("normal", long("Dopo"), page)
    shared, last = passages(graph)
    assert shared.text == f"{ENERGY}\n\nFonte: contatori."
    assert last.text.startswith(f"{TITLE}\nDopo") and last.block_ids[-1] == after
    # A title that announces a short text comes with it, and one that announces nothing stays.
    for texts in ([TITLE, "Sono dodici."], [TITLE]):
        graph = DocumentGraph("relazione.pdf", "d")
        for kind, text in (("table", ENERGY), *(("normal", text) for text in texts)):
            graph.add(kind, text, page)
        (shared,) = passages(graph)
        assert shared.text == "\n".join([ENERGY, "", *texts])


def test_a_title_goes_to_the_table_below_it_also_where_the_table_has_little_room():
    page = {"page": 1}
    room = UNIT - count_tokens(ENERGY)
    # Above a paragraph that fills what the table has left.
    for heads in ((None, None), ("Impianti", "Consumi")):
        graph = DocumentGraph("relazione.pdf", "d")
        one, two = (text and graph.add("heading", text, page) for text in heads)
        before = graph.add("normal", long("Prima"), page, one)
        graph.add("normal", TITLE, page, one)
        graph.add("normal", long("Qui", room - 30), page, two)
        graph.add("table", ENERGY, page, two)
        first, shared = passages(graph)
        assert first.block_ids == [before]
        assert shared.text.removeprefix("Impianti\n").startswith(TITLE)
        assert shared.text.endswith(ENERGY)
        assert count_tokens(shared.text) > UNIT - 30
    # Between two tables of which the second one is nearly a unit, or more.
    for size in (UNIT - 12, 2 * UNIT):
        second = "| Valvola | Energia |\n| --- | --- |"
        while count_tokens(second) < size:
            second += f"\n| Valvola | {len(second)} |"
        graph = DocumentGraph("relazione.pdf", "d")
        graph.add("table", ENERGY, page)
        graph.add("normal", "**Impianti**", page)
        graph.add("normal", TITLE, page)
        graph.add("table", second, page)
        first, shared = graph.chunks(4096, measure=count_tokens, pack_neighbors=True)
        assert first.text == ENERGY and shared.text == f"**Impianti**\n{TITLE}\n{second}"


def large(name):
    rows = "\n".join(f"| {name} {k} | {k * 37} | {k * 11} |" for k in range(80))
    return f"| {name} | Energia | Acqua |\n| --- | --- | --- |\n{rows}"


def test_the_line_right_above_a_large_table_is_its_title():
    graph = DocumentGraph("relazione.pdf", "d")
    page = {"page": 1}
    head = graph.add("heading", "Consumi", page)
    graph.add("normal", long("Prima"), page, head)
    graph.add("normal", "Le pompe", page, head)
    graph.add("table", ENERGY, page, head)
    graph.add("normal", "Fonte: contatori.", page, head)
    title = graph.add("normal", "**Le valvole nel 2019**", page, head)
    table = graph.add("table", large("Valvola"), page, head)
    chunks = list(graph.chunks(700, measure=count_tokens, pack_neighbors=True))
    parts = [c for c in chunks if table in c.block_ids]
    # The small table before it has its own title and its note, and leaves the title of the next one alone.
    assert [c.text for c in chunks if c.places] == [f"Consumi\nLe pompe\n{ENERGY}\n\nFonte: contatori."]
    # Each part says what its rows are about.
    assert len(parts) > 1
    for part in parts:
        assert part.text.startswith("Consumi\n**Le valvole nel 2019**\n| Valvola | Energia | Acqua |\n")
        assert part.block_ids == [table, title]


def test_a_line_that_is_no_title_is_not_repeated():
    for line, where in (
        (long("Le valvole", 60), {"page": 2}),
        ("Le valvole\nnel 2019", {"page": 2}),
        ("* * *", {"page": 2}),
        ("Le valvole", {"page": 1}),
    ):
        graph = DocumentGraph("relazione.pdf", "d")
        graph.add("normal", line, where)
        graph.add("table", large("Valvola"), {"page": 2})
        parts = list(graph.chunks(500, measure=count_tokens, pack_neighbors=True))
        assert len(parts) > 2 and sum(line in c.text for c in parts) == (line != "* * *")
    # The title of a section stands above its tables already, and a caption is nearer than any other line.
    graph = DocumentGraph("relazione.pdf", "d")
    page = {"page": 1}
    head = graph.add("heading", "Consumi", page)
    graph.add("normal", "Tutti gli impianti", page, head)
    caption = graph.add("caption", "Tabella 1. Le valvole", page, head)
    table = graph.add("table", large("Valvola"), page, head)
    graph.link(table, "caption", caption)
    first, *parts = graph.chunks(700, measure=count_tokens, pack_neighbors=True)
    assert first.text == "Consumi\nTutti gli impianti"
    assert all(c.text.startswith("Consumi\nTabella 1. Le valvole\n| Valvola |") for c in parts)


def test_text_of_another_sheet_or_layer_never_joins_a_table():
    graph = DocumentGraph("libro.ods", "d")
    graph.add("text", "Note del 2018", {"sheet": "2018"})
    graph.add("table", ENERGY, {"sheet": "2019"})
    graph.add("text", "Note del 2020", {"sheet": "2020"})
    assert [c.text for c in passages(graph)] == ["Note del 2018", ENERGY, "Note del 2020"]


def test_a_table_takes_the_text_of_its_own_slide_first():
    graph = DocumentGraph("presentazione.pptx", "d")
    graph.add("text", "Agenda", {"slide": 1})
    graph.add("text", long("Agenda"), {"slide": 1})
    graph.add("text", "Energia usata nel 2019", {"slide": 2})
    graph.add("table", ENERGY, {"slide": 2})
    graph.add("text", "Fonte: contatori", {"slide": 2})
    graph.add("text", "Prossimi passi", {"slide": 3})
    graph.add("text", long("Passi"), {"slide": 3})
    texts = [c.text for c in passages(graph)]
    assert texts[1] == f"Energia usata nel 2019\n{ENERGY}\n\nFonte: contatori"
    assert texts[0].startswith("Agenda\nAgenda, frase 1") and texts[2].startswith("Prossimi passi\nPassi")


PAGE = """<html><body><h1>Zużycie</h1>
<p>{before}</p>
<p>Energia zużyta w 2019 roku przez oba zakłady, w megawatogodzinach, według odczytów z ostatniego dnia każdego
miesiąca i bez strat w sieci, które podaje rozdział trzeci tego raportu razem z ich przyczynami i kosztem.</p>
<table><tr><th>Zakład</th><th>Energia</th></tr><tr><td>Północ</td><td>412</td></tr>
<tr><td>Południe</td><td>388</td></tr></table>
<p>{note}</p>
<p>{after}</p></body></html>"""


def _page(tmp_path, note):
    path = tmp_path / "raport.html"
    path.write_text(PAGE.format(before=long("Wstęp"), note=note, after=long("Dalej")), encoding="utf-8")
    (doc,) = doctwill.ingest(path)
    (packet,) = [p for p in doc.chunks if p["kind"] == "table"]
    return doc, packet


def test_a_shared_passage_keeps_the_kind_and_the_cells_of_its_table_and_names_each_block(tmp_path):
    doc, packet = _page(tmp_path, "Źródło: liczniki.")
    text = packet["text"]
    assert packet["category"] == "data" and packet["context"] == ["Zużycie"]
    assert text.startswith("# Zużycie\nEnergia zużyta w 2019 roku") and text.endswith("\n\nŹródło: liczniki.")
    assert [c["text"] for c in packet["data"]["cells"]] == [
        "Zakład",
        "Energia",
        "Północ",
        "412",
        "Południe",
        "388",
    ]
    assert [e["kind"] for e in packet["evidence"]] == ["text", "table", "text"]
    intro, table, note = (text[slice(*e["span"])] for e in packet["evidence"])
    assert intro.startswith("Energia zużyta") and note == "Źródło: liczniki."
    assert table == "| Zakład | Energia |\n| --- | --- |\n| Północ | 412 |\n| Południe | 388 |"
    # The evidence of all other passages stays as it was.
    assert all("kind" not in e for p in doc.chunks if p is not packet for e in p["evidence"])
    # A stored packet gives the same units.
    stored = json.loads(json.dumps(packet))
    (unit,) = packet.units
    assert [x["text"] for x in doctwill.embedding_layers(stored)] == [x["text"] for x in packet.layers]
    assert unit["text"] == packet["index_text"] and unit["excerpt"] == text


def test_the_search_finds_the_table_and_the_text_beside_it_each_for_itself(tmp_path):
    note = long("Uwaga", 240)
    _, packet = _page(tmp_path, note)
    text = packet["text"]
    assert UNIT * 2 // 3 < count_tokens(text) <= EXCERPT
    above, table, below = packet.units
    # Each unit reads as if it stood alone, under the heading.
    assert above["text"].startswith("Zużycie\nEnergia zużyta w 2019") and above["text"].endswith("i kosztem.")
    assert table["text"] == "Zużycie\nZakład  Energia\nPółnoc\nPołudnie"
    assert below["text"] == "Zużycie\n" + note
    # The empty line below the table is part of neither.
    a, b = packet["evidence"][1]["span"]
    assert [u["span"] for u in (table, below)] == [[a, b], [b + 2, len(text)]]
    # It cites its own block, and a hit gives the table with the text that was found, or the text with the table.
    ids = [e["id"] for e in packet["evidence"]]
    assert [u["source_ids"] for u in packet.units] == [[key] for key in ids]
    rows = text[a:b]
    assert all(rows in unit["excerpt"] for unit in packet.units)
    assert above["excerpt"].startswith("# Zużycie\nEnergia zużyta") and "frase 1:" in above["excerpt"]
    assert below["excerpt"].startswith(f"# Zużycie\n{rows}\n\nUwaga") and below["excerpt"].endswith(note)
    # No two give the same text.
    assert len({u["excerpt"] for u in packet.units}) == 3


@pytest.mark.parametrize("size", [40, 150, 230])
def test_a_small_table_and_a_short_text_are_one_unit(tmp_path, size):
    # Each of them would give a reader the whole passage, so that the second hit would tell nothing.
    _, packet = _page(tmp_path, long("Uwaga", size))
    text = packet["text"]
    assert len(cut(packet)) == 3 and count_tokens(text) <= EXCERPT
    if size > UNIT // 2:
        # A text that fills half a unit by itself is found better alone, and gives a part of the passage.
        assert len(packet.units) == 3
        return
    (unit,) = packet.units
    assert unit["text"] == packet["index_text"] and unit["excerpt"] == text
    assert unit["source_ids"] == unit["excerpt_source_ids"] == [e["id"] for e in packet["evidence"]]
    # An index that keeps several texts for a passage says the same.
    assert [x["text"] for x in packet.layers if x["kind"] == "detail"] == []


def test_a_few_words_beside_a_table_are_no_unit_of_their_own(tmp_path):
    _, packet = _page(tmp_path, "Źródło: liczniki.")
    above, table = cut(packet)
    assert "Energia zużyta" in above["text"]
    assert table["text"].endswith("Południe\nŹródło: liczniki.")


def test_a_passage_without_room_for_its_citations_comes_apart_at_the_table(tmp_path):
    path = tmp_path / "nota.txt"
    path.write_text("pompe")
    doc = doctwill.load(path)
    graph = DocumentGraph("nota.txt", doc.metadata["sha256"])
    box = {"page": 1, "bbox": [10.25, 20.5, 300.75, 40.125]}
    head = graph.add("heading", "Consumi", box)
    for n in range(3):
        graph.add("normal", f"P{n}", box, head)
    graph.add("table", ENERGY, box, head)
    for n in range(3):
        graph.add("normal", f"V{n}", box, head)
    agent = AgentDocument(doc, graph)
    options = {"max_text_size": 200, "measure": len, "graph_aided": True, "pack_neighbors": True}
    (whole,) = agent.chunks(4000, **options)
    assert whole["text"] == f"Consumi\nP0\nP1\nP2\n{ENERGY}\n\nV0\nV1\nV2" and whole["kind"] == "table"
    packets = list(agent.chunks(700, **options))
    assert [p["text"] for p in packets] == [
        "Consumi\nP0\nP1\nP2",
        f"Consumi\n{ENERGY}",
        "Consumi\nV0\nV1\nV2",
    ]
    assert [p["kind"] for p in packets] == ["normal", "table", "normal"]
    assert [e["id"] for p in packets for e in p["evidence"]] == [e["id"] for e in whole["evidence"]]
    assert all("data" in p for p in packets if p["kind"] == "table")
    assert not any(p["limitations"] for p in packets)


def test_a_caption_and_a_label_beside_a_table_keep_their_own_lines():
    graph = DocumentGraph("relazione.pdf", "d")
    intro = graph.add("normal", long("Energia usata nel 2019", 60), {"page": 1})
    caption = graph.add("caption", "Tabella 1: due impianti", {"page": 1})
    table = graph.add("table", ENERGY, {"page": 1})
    notes = graph.add("notes", long("Dire il prezzo", 60), {"page": 1})
    texts = {b.id: b.text for b in graph.blocks}
    # A chunk of a table cites its caption after it, and speaker notes stand under a label.
    page = {"page": 1}
    parts = [
        LayoutChunk(texts[intro], [intro], [page], None, 0),
        LayoutChunk(f"Tabella 1: due impianti\n{ENERGY}", [table, caption], [page, page], None, 1),
        LayoutChunk(f"Notes\n{texts[notes]}", [notes], [page], None, 2),
    ]
    (shared,) = join(graph, parts, 4096, count_tokens)
    assert shared.text == f"{texts[intro]}\nTabella 1: due impianti\n{ENERGY}\n\nNotes\n{texts[notes]}"
    assert shared.block_ids == [intro, table, caption, notes]
    # The table stands with its caption, and each of the others on its own lines.
    assert {key: shared.text[a:b] for key, (a, b) in shared.places.items()} == {
        **texts,
        table: f"Tabella 1: due impianti\n{ENERGY}",
    }
    packet = ChunkPacket(
        {
            "text": shared.text,
            "kind": "table",
            "category": "data",
            "document": {"name": "relazione.pdf"},
            "evidence": [
                {"id": key, "kind": lookup.kind, "page": 1, "span": list(shared.places[key])}
                for key in shared.block_ids
                for lookup in graph.blocks
                if lookup.id == key
            ],
        }
    )
    assert [set(u["source_ids"]) for u in cut(packet)] == [{intro}, {table, caption}, {notes}]
    assert cut(packet)[2]["text"].startswith("Notes\nDire il prezzo")
    (unit,) = packet.units
    assert unit["excerpt_source_ids"] == shared.block_ids


def test_the_unit_of_a_table_with_a_caption_cites_both(tmp_path):
    """The heading and the caption have a line each, so the citation of the caption is the caption alone."""
    html = (
        f"<h1>Stock of the depot</h1><p>{long('Coal', 90)}</p>"
        "<table><caption>Table 1: Stock at the end of May</caption><tr><th>Item</th><th>Pieces</th></tr>"
        "<tr><td>Bolt M8</td><td>4120</td></tr><tr><td>Nut M8</td><td>3975</td></tr></table>"
    )
    (tmp_path / "stock.html").write_text(html)
    (item,) = doctwill.ingest(tmp_path / "stock.html")
    (packet,) = item.chunks
    spans = {e["kind"]: packet["text"][slice(*e["span"])] for e in packet["evidence"]}
    ids = {e["kind"]: e["id"] for e in packet["evidence"]}
    title = "Table 1: Stock at the end of May"
    assert spans["caption"] == title and spans["table"].startswith(f"{title}\n| Item | Pieces |")
    assert packet["text"].count("Stock of the depot") == 1
    (unit,) = (u for u in cut(packet) if "Nut M8" in packet["text"][slice(*u["span"])])
    assert set(unit["source_ids"]) == {ids["table"], ids["caption"]}
    assert unit["text"].split("\n")[:2] == ["Stock of the depot", title] and "#" not in unit["text"]


def test_both_lines_of_a_caption_are_cited_with_the_line_that_joins_them(tmp_path):
    file = pytest.importorskip("docx").Document()
    file.add_heading("Stock of the depot", 1)
    file.add_paragraph(long("Coal", 90))
    file.add_paragraph("Table 1: Stock at the end of May", style="Caption")
    file.add_paragraph("In pieces")
    table = file.add_table(3, 2)
    for row, texts in zip(
        table.rows, (("Item", "Pieces"), ("Bolt M8", "4120"), ("Nut M8", "3975")), strict=True
    ):
        for cell, text in zip(row.cells, texts, strict=True):
            cell.text = text
    file.save(tmp_path / "stock.docx")
    (item,) = doctwill.ingest(tmp_path / "stock.docx")
    (packet,) = item.chunks
    title = "**Table 1: Stock at the end of May** In pieces"
    shown = [packet["text"][slice(*e["span"])] for e in packet["evidence"]]
    assert shown[2:] == [title, title] and shown[1].startswith(f"{title}\n| Item | Pieces |")


def test_a_block_that_is_found_nowhere_leaves_the_table_its_lines():
    before, title = long("Coal", 90), "| **Stock** |\n| --- |"
    graph = DocumentGraph("stock.html", "d")
    text = graph.add("normal", before, {"page": 1})
    label = graph.add("table", title, {"page": 1})
    table = graph.add("table", f"Stock\n{ENERGY}", {"page": 1})
    chunks = [
        LayoutChunk(before, [text], [{"page": 1}], None, 0),
        LayoutChunk(f"Stock\n{ENERGY}", [table, label], [{"page": 1}] * 2, None, 1),
    ]
    (chunk,) = join(graph, chunks, 4096, count_tokens)
    evidence = [
        {"id": key, "kind": graph.blocks[int(key.split("b")[-1]) - 1].kind, "span": list(span)}
        for key, span in chunk.places.items()
    ]
    packet = ChunkPacket({"text": chunk.text, "kind": "table", "category": "data", "evidence": evidence})
    assert [u["source_ids"] for u in cut(packet)] == [[text], [table, label]]


def test_a_table_keeps_the_headings_above_it_beside_text_of_another_section(tmp_path):
    path = tmp_path / "rapport.html"
    path.write_text(
        "<h1>Rapport annuel</h1><h2>But de la mesure</h2><p>Mesurer la production.</p><h2>Énergie produite</h2>"
        "<table><tr><th>Usine</th><th>Énergie</th></tr><tr><td>Nord</td><td>412</td></tr></table>",
        encoding="utf-8",
    )
    (doc,) = doctwill.ingest(path)
    (packet,) = doc.chunks
    assert packet["text"].split("\n")[:3] == [
        "## Rapport annuel › But de la mesure",
        "Mesurer la production.",
        "## Rapport annuel › Énergie produite",
    ]
    assert packet["context"] == ["Rapport annuel", "Énergie produite"]
    headings = [n["title"] for n in packet["context_nodes"] if n["kind"] == "heading"]
    assert headings == ["Rapport annuel", "Énergie produite"]


def test_the_text_of_each_slide_and_speaker_notes_stay_units_of_their_own_beside_a_table():
    texts = [
        ("text", "Agenda", 1, "slide"),
        ("table", ENERGY, 2, "slide"),
        ("notes", "Parlare piano.", 2, "notes"),
    ]
    evidence, at = [], 0
    for key, text, slide, place in texts:
        evidence.append({"id": key, "kind": key, "type": place, "slide": slide, "span": [at, at + len(text)]})
        at += len(text) + 1
    text = "\n".join(text for _, text, *_ in texts)
    packet = ChunkPacket({"text": text, "kind": "table", "category": "data", "evidence": evidence})
    assert [u["source_ids"] for u in cut(packet)] == [["text"], ["table"], ["notes"]]


def _packet(texts):
    """A stored passage of a table and what stands beside it, each as (ID, text, slide), where one without an ID is a
    heading line or empty."""
    evidence, at = [], 0
    for key, text, slide in texts:
        if key:
            place = {"id": key, "kind": "table" if text == ENERGY else "normal", "span": [at, at + len(text)]}
            evidence.append(place if slide is None else {**place, "slide": slide})
        at += len(text) + 1
    text = "\n".join(text for _, text, _ in texts)
    return ChunkPacket({"text": text, "kind": "table", "category": "data", "evidence": evidence})


def test_a_heading_stands_above_the_units_on_both_sides_of_an_empty_line():
    # The header of a Word file can hold a table, which the reader gives as text right above the first table.
    letterhead = "\n".join(["|  |  |", "| --- | --- |", *(f"| Ufficio {k} | piano {k} |" for k in range(12))])
    packet = _packet(
        [
            (None, "Consumi", None),
            ("letterhead", letterhead, None),
            (None, "", None),
            ("table", ENERGY, None),
            (None, "", None),
            ("note", long("Nota", 90), None),
        ]
    )
    assert [u["source_ids"] for u in cut(packet)] == [["letterhead"], ["table"], ["note"]]
    assert all(u["text"].startswith("Consumi\n") for u in cut(packet))
    text = packet["text"]
    assert [text[slice(*u["span"])] for u in cut(packet)[1:]] == [ENERGY, long("Nota", 90)]
    # An empty line has no word to search for.
    assert "\n\n" not in passage(packet) and passage(packet).count("Ufficio") == 12


def test_a_heading_does_not_stand_above_the_text_of_the_next_slide():
    packet = _packet(
        [
            (None, "Consumi", None),
            ("table", ENERGY, 1),
            (None, "", None),
            ("next", long("Turni", 90), 2),
        ]
    )
    table, below = cut(packet)
    assert table["text"].startswith("Consumi\n") and table["source_ids"] == ["table"]
    assert below["text"] == long("Turni", 90) and below["source_ids"] == ["next"]


def test_the_unit_of_a_small_table_begins_with_the_line_right_above_it():
    def of_table(*above):
        """The first line of the unit that holds the table."""
        texts = [*above, ENERGY]
        starts = [sum(len(t) + 1 for t in texts[:k]) for k in range(len(texts))]
        evidence = [
            {"id": f"b{k}", "kind": "table" if text == ENERGY else "normal", "span": [at, at + len(text)]}
            for k, (at, text) in enumerate(zip(starts, texts, strict=True))
        ]
        text = "\n".join(texts)
        packet = ChunkPacket({"text": text, "kind": "table", "category": "data", "evidence": evidence})
        (unit,) = (u for u in cut(packet) if f"b{len(above)}" in u["source_ids"])
        assert text[slice(*unit["span"])].endswith("| Sud | 388 |")
        return text[slice(*unit["span"])].split("\n")[0]

    before = long("Prima", 90)
    # A line of its own says what the table shows.
    assert of_table(before, "Le pompe nel 2019") == "Le pompe nel 2019"
    # A paragraph, or the last line of one, is a unit apart.
    names = "| Impianto | Energia |"
    assert of_table(before) == names
    assert of_table(f"{before}\ndi questo impianto.") == names


def test_a_text_that_is_a_table_itself_has_no_names_of_the_table_above_it():
    # The footer of a Word file can hold a table, which the reader gives as text right below the last table.
    foot = "\n".join(["|  |  |", "| --- | --- |", *(f"| Ufficio {k} | piano {k} |" for k in range(12))])
    texts = [("table", ENERGY), ("footer", foot)]
    evidence, at = [], 0
    for key, text in texts:
        evidence.append({"id": key, "kind": key, "span": [at, at + len(text)]})
        at += len(text) + 1
    packet = ChunkPacket(
        {"text": f"{ENERGY}\n{foot}", "kind": "table", "category": "data", "evidence": evidence}
    )
    _, below = cut(packet)
    assert below["source_ids"] == ["footer"] and "Impianto" not in below["text"]


def test_the_scope_of_a_shared_passage_names_the_columns_of_its_table(tmp_path):
    _, packet = _page(tmp_path, "Źródło: liczniki.\n" * 7)
    (scope,) = [v["text"] for v in packet.layers if v["kind"] == "scope"]
    assert scope == "Zużycie\nZakład  Energia"


def test_text_beside_a_table_is_searched_as_text(tmp_path):
    # A bar between two words of a paragraph or a footer makes no row of a table, whose numbers stay out.
    note = "**Raport** 2019 | strona 17"
    _, packet = _page(tmp_path, note.replace("**", ""))
    assert packet["index_text"].endswith("\nZakład  Energia\nPółnoc\nPołudnie\nRaport 2019 | strona 17")
    above, table = cut(packet)
    assert table["text"] == "Zużycie\nZakład  Energia\nPółnoc\nPołudnie\nRaport 2019 | strona 17"
    # The same in a passage of a Markdown file and in one whose table has merged cells.
    path = tmp_path / "raport.md"
    path.write_text(f"# Zużycie\n\nEnergia **w roku** 2019 | 2020\n\n{ENERGY}\n\n{note}\n", encoding="utf-8")
    (doc,) = doctwill.ingest(path)
    (packet,) = doc.chunks
    assert packet["index_text"] == (
        "Zużycie\nEnergia w roku 2019 | 2020\nImpianto  Energia\nNord\nSud\nRaport 2019 | strona 17"
    )
    above, table = "**Energia** 2019 | 2020", "Zakład R1C1:R2C1=Północ | Rok R1C2=2019 | Energia R1C3=412"
    packet = {
        "kind": "table",
        "text": f"{above}\n{table}",
        "evidence": [
            {"id": "p", "kind": "text", "span": [0, len(above)]},
            {"id": "t", "kind": "table", "span": [len(above) + 1, len(above) + 1 + len(table)]},
        ],
    }
    assert passage(packet) == "Energia 2019 | 2020\nZakład Północ  Rok 2019  Energia 412"


def test_an_empty_table_beside_text_adds_nothing_to_the_search(tmp_path):
    path = tmp_path / "formularz.md"
    path.write_text("Nazwisko i imię\n\n|  |  |\n| --- | --- |\n|  |  |\n\nPodpis\n", encoding="utf-8")
    (doc,) = doctwill.ingest(path)
    assert [p["index_text"] for p in doc.chunks] == ["Nazwisko i imię\nPodpis"]


LONG = (
    "The yards were counted at the end of each month by two people, one of whom wrote and the other called out. "
    * 3
)


@pytest.mark.parametrize("words", ["Coal by yard, in tonnes", LONG.strip()])
def test_a_small_chart_shares_its_passage_with_the_text_of_its_slide(tmp_path, words):
    """Alone, a chart says little: which numbers stand at which names, but not of what."""
    charts, enums, util = (
        pytest.importorskip(f"pptx.{name}") for name in ("chart.data", "enum.chart", "util")
    )
    book = pytest.importorskip("pptx").Presentation()
    slide = book.slides.add_slide(book.slide_layouts[5])
    slide.shapes.title.text = "Yards"
    slide.shapes.add_textbox(0, 1600000, 8000000, 400000).text_frame.text = words
    data = charts.CategoryChartData()
    data.categories = ["Aldby", "Borve"]
    data.add_series("May", (420, 95))
    box = (util.Inches(1), util.Inches(3), util.Inches(6), util.Inches(3))
    slide.shapes.add_chart(enums.XL_CHART_TYPE.COLUMN_CLUSTERED, *box, data)
    book.save(tmp_path / "yards.pptx")
    (item,) = doctwill.ingest(tmp_path / "yards.pptx")
    (packet,) = item.chunks
    title, text, *chart = packet["text"].split("\n")
    assert (title, text) == ("## Yards", words)
    assert chart[0].startswith("Column chart") and "| Aldby | 420 |" in chart
    assert (packet["kind"], packet["context"]) == ("chart", ["Yards"])
    # Each block is cited with its kind and its place, so the numbers are told from the text beside them.
    shown = {e["kind"]: packet["text"][slice(*e["span"])] for e in packet["evidence"]}
    assert shown == {"text": words, "chart": "\n".join(chart)}
    # The search finds a longer text for itself, as beside a table.
    texts = [packet["text"][slice(*unit["span"])] for unit in cut(packet)]
    assert texts == ([packet["text"]] if words != LONG.strip() else [f"## Yards\n{words}", "\n".join(chart)])
    assert all("Yards" in unit["text"] and "#" not in unit["text"] for unit in cut(packet))


@pytest.mark.parametrize("top", [1.2, 6.9])
@pytest.mark.parametrize("words", ["", "The yards after the storm.", LONG.strip()])
def test_each_chart_of_a_slide_is_cited_with_its_own_lines(tmp_path, words, top):
    charts, enums, util = (
        pytest.importorskip(f"pptx.{name}") for name in ("chart.data", "enum.chart", "util")
    )
    book = pytest.importorskip("pptx").Presentation()
    slide = book.slides.add_slide(book.slide_layouts[5])
    slide.shapes.title.text = "Yards"
    towns = ("Aldby", "Borve", "Corrie")
    if words:
        slide.shapes.add_textbox(*(util.Inches(x) for x in (1, top, 8, 0.6))).text_frame.text = words
    for n, town in enumerate(towns):
        data = charts.CategoryChartData()
        data.categories = [f"{town} east", f"{town} west"]
        data.add_series(f"Peat of {town}", (n + 11, n + 21))
        box = (util.Inches(x) for x in (1, 2 + 1.6 * n, 6, 1.5))
        slide.shapes.add_chart(enums.XL_CHART_TYPE.COLUMN_CLUSTERED, *box, data)
    book.save(tmp_path / "a.pptx")
    (item,) = doctwill.ingest(tmp_path / "a.pptx")
    cited = {}
    for packet in item.chunks:
        for entry in packet["evidence"]:
            span = entry.get("span") or [0, len(packet["text"])]
            cited.setdefault(packet["text"][slice(*span)], entry)
    for town in towns:
        (lines,) = [text for text in cited if f"Peat of {town}" in text]
        assert not any(other in lines for other in towns if other != town), lines
    # The search finds the charts together, and a longer text beside them for itself.
    texts = [packet["text"][slice(*unit["span"])] for packet in item.chunks for unit in cut(packet)]
    (charts,) = [text for text in texts if any(town in text for town in towns)]
    assert all(f"Peat of {town}" in charts for town in towns)
    assert len(texts) == 1 + (words == LONG.strip()) and (LONG.strip() not in charts)
