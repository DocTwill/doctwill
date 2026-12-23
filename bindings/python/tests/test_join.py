"""Small neighbouring passages join within one area. Every block stays cited once, in order."""

import doctwill
import pytest
from doctwill._join import join
from doctwill._native import count_tokens
from doctwill.agent import AgentDocument
from doctwill.layout import DocumentGraph, LayoutChunk


def sections():
    graph = DocumentGraph("report.pdf", "d")
    intro = graph.add("heading", "Introduction", {"page": 1})
    graph.add("normal", "Pumps move water.", {"page": 1}, intro)
    graph.add("normal", "They need power.", {"page": 2}, intro)
    method = graph.add("heading", "Method", {"page": 2})
    graph.add("normal", "We counted pumps.", {"page": 2}, method)
    return graph


def test_sections_and_pages_join_and_a_repeated_heading_is_not_repeated():
    graph = sections()
    alone = graph.chunks(200)
    assert [c.text for c in alone] == [
        "Introduction\nPumps move water.",
        "Introduction\nThey need power.",
        "Method\nWe counted pumps.",
    ]
    (joined,) = graph.chunks(200, pack_neighbors=True)
    assert joined.text == "Introduction\nPumps move water.\nThey need power.\nMethod\nWe counted pumps."
    assert joined.block_ids == [b for c in alone for b in c.block_ids]
    assert joined.sources == [{"page": 1}, {"page": 2}, {"page": 2}]
    # The joined text stays within the budget, and a passage that would not fit starts anew.
    parts = graph.chunks(len("Introduction\nPumps move water.\nThey need power."), pack_neighbors=True)
    assert [c.text for c in parts] == [
        "Introduction\nPumps move water.\nThey need power.",
        "Method\nWe counted pumps.",
    ]
    assert [c.index for c in parts] == [0, 1]


def evenings(kind="normal", text="Pensions for the self-employed."):
    """A programme in which two evenings have the same title, each below its date."""
    graph = DocumentGraph("programme.pdf", "d")
    main = graph.add("heading", "Programme", {"page": 1}, level=1)
    talk = graph.add("heading", "Evening with a talk", {"page": 1}, main, level=2)
    graph.add("normal", "Staying well in a loud world.", {"page": 1}, talk)
    graph.add("heading", "14 October", {"page": 1}, talk, level=3)
    talk = graph.add("heading", "Evening with a talk", {"page": 1}, main, level=2)
    graph.add(kind, text, {"page": 1}, talk)
    return graph


def test_a_heading_with_the_same_words_stands_again_behind_another_heading():
    talk = "## Programme › Evening with a talk"
    text = f"{talk}\nStaying well in a loud world.\n### 14 October\n{talk}\nPensions for the self-employed."
    (whole,) = evenings().chunks(400, pack_neighbors=True)
    assert whole.text == text
    # The date goes with the evening below it where the text of both does not fit.
    first, second = evenings().chunks(len(text) - 1, pack_neighbors=True)
    assert first.text == f"{talk}\nStaying well in a loud world."
    assert second.text == f"{talk}\n### 14 October\n{talk}\nPensions for the self-employed."


def test_each_section_shows_its_heading_when_the_next_one_has_the_same_words():
    graph = DocumentGraph("rooms.docx", "d")
    for name in ("Blue", "Tower", "Garden"):
        room = graph.add("heading", "Room", {}, level=2)
        graph.add("normal", f"Name: {name} room", {}, room)
        # A group without words of its own is no section.
        graph.add("normal", "Beds: 2", {}, graph.add("group", "", {}, room))
    (whole,) = graph.chunks(400, pack_neighbors=True)
    assert whole.text == "\n".join(
        f"## Room\nName: {name} room\nBeds: 2" for name in ("Blue", "Tower", "Garden")
    )


def test_a_table_below_a_heading_with_the_same_words_keeps_it():
    talk, table = "## Programme › Evening with a talk", "| Seat | Price |\n| --- | --- |\n| Hall | 12 |"
    (shared,) = evenings("table", table).chunks(400, measure=count_tokens, pack_neighbors=True)
    assert shared.text == f"{talk}\nStaying well in a loud world.\n### 14 October\n{talk}\n{table}"
    assert shared.text[slice(*shared.places["d:b6"])] == table


def test_headings_of_one_section_without_text_stand_below_its_line_once():
    graph = DocumentGraph("results.pdf", "d")
    main = graph.add("heading", "Results", {"page": 1}, level=1)
    for page, name in enumerate(("Juniors", "Seniors", "Veterans"), 1):
        graph.add("heading", name, {"page": page}, main, level=2)
    (whole,) = graph.chunks(400, pack_neighbors=True)
    assert whole.text == "# Results\n## Juniors\n## Seniors\n## Veterans"


def test_slides_join_and_records_keep_their_own_passages():
    graph = DocumentGraph("deck.pptx", "d")
    graph.add("text", "Agenda", {"slide": 1})
    graph.add("text", "Budget", {"slide": 2})
    graph.add("record", '{"a": 1}', {"slide": 2})
    graph.add("record", '{"a": 2}', {"slide": 2})
    graph.add("text", "Costs", {"slide": 3})
    graph.add("text", "Risks", {"slide": 4})
    chunks = list(graph.chunks(500, pack_neighbors=True))
    # A slide that says one word joins its neighbour, as a page does; each line keeps its own slide, below an empty line.
    assert [c.text for c in chunks] == ["Agenda\n\nBudget", '{"a": 1}', '{"a": 2}', "Costs\n\nRisks"]
    assert [s["slide"] for s in chunks[0].sources] == [1, 2]
    assert [s["slide"] for s in chunks[-1].sources] == [3, 4]


def test_passages_of_two_sheets_or_two_drawing_layers_never_join():
    graph = DocumentGraph("book.ods", "d")
    graph.add("text", "Notes", {"sheet": "2023"})
    graph.add("text", "Notes", {"sheet": "2024"})
    graph.add("text", "Walls", {"layer": "A-WALL"})
    graph.add("text", "Doors", {"layer": "A-DOOR"})
    chunks = list(graph.chunks(500, pack_neighbors=True))
    assert [c.text for c in chunks] == ["Notes", "Notes", "Walls", "Doors"]


@pytest.mark.parametrize("title", ["**Le valvole**", " ".join(["Così si legge nel manuale"] * 12) + ":"])
def test_a_title_at_the_end_of_a_passage_starts_the_next_one_with_the_text_that_it_announces(title):
    first, second = " ".join(["La pompa lavora."] * 10), " ".join(["La valvola chiude."] * 10)

    def texts(size, heads=(None, None), key="page"):
        graph = DocumentGraph("relazione.pdf", "d")
        one, two = (text and graph.add("heading", text, {key: 1}) for text in heads)
        for text, number, head in ((first, 1, one), (title, 1, one), (second, 2, two)):
            graph.add("normal", text, {key: number}, head)
        chunks = graph.chunks(size, measure=count_tokens, pack_neighbors=True)
        assert [key for c in chunks for key in c.block_ids] == [
            b.id for b in graph.blocks if b.kind != "heading"
        ]
        return [c.text for c in chunks]

    # The passage has room for the title, but not for the text below it.
    room = count_tokens(f"{first}\n{title}\n{second}")
    assert texts(room) == [f"{first}\n{title}\n{second}"]
    assert texts(room - 1) == [first, f"{title}\n{second}"]
    assert texts(room, ("Impianti", "Valvole")) == [
        f"Impianti\n{first}",
        f"Impianti\n{title}\nValvole\n{second}",
    ]
    # Where the next one has no room for the title either, it stays, and so does the last line of a slide.
    assert texts(count_tokens(f"{title}\n{second}") - 1) == [f"{first}\n{title}", second]
    assert texts(room - 1, key="slide") == [f"{first}\n{title}", second]


def test_code_lines_join_and_a_rule_without_words_does_not_cut_them():
    graph = DocumentGraph("rfc.html", "d")
    for n in range(1, 4):
        graph.add("code", f"line {n}", {"element": n})
    graph.add("text", "* * *", {"element": 4})
    graph.add("code", "line 5", {"element": 5})
    graph.add("text", "Notes follow.", {"element": 6})
    chunks = graph.chunks(500, pack_neighbors=True)
    assert [c.text for c in chunks] == ["line 1\nline 2\nline 3\nline 5", "Notes follow."]
    assert [s["element"] for s in chunks[0].sources] == [1, 2, 3, 5]
    assert len(graph.chunks(500)) == 6


def test_a_heading_of_two_lines_stands_once_above_its_passage():
    graph = DocumentGraph("relazione.pdf", "d")
    head = graph.add("heading", "Consumi\ndel 2019", {"page": 1})
    for page in (1, 2):
        graph.add("normal", f"Pagina {page}.", {"page": page}, head)
    (chunk,) = graph.chunks(500, pack_neighbors=True)
    assert chunk.text == "Consumi\ndel 2019\nPagina 1.\nPagina 2."
    # A table joins below it, and the heading is no part of the table.
    table = graph.add("table", "| Nord | 412 |\n| --- | --- |\n| Sud | 388 |", {"page": 3}, head)
    (chunk,) = graph.chunks(500, pack_neighbors=True)
    assert chunk.text.count("Consumi") == 1
    assert chunk.text[slice(*chunk.places[table])] == "| Nord | 412 |\n| --- | --- |\n| Sud | 388 |"


def test_an_empty_table_with_merged_cells_goes_like_one_without():
    # Without a value, the addresses of its cells say nothing.
    for table in (
        "|  |  |\n| --- | --- |\n|  |  |",
        "R1C1:R1C3=\nR2C1= | R2C2:R2C3=",
        "R1C1:R1C3=* * *\nR2C1=+)",
    ):
        graph = DocumentGraph("modulo.docx", "d")
        graph.add("normal", "Nome e cognome:", {})
        graph.add("table", table, {})
        graph.add("normal", "Firma:", {})
        assert [c.text for c in graph.chunks(500, pack_neighbors=True)] == ["Nome e cognome:\nFirma:"]


def test_signs_that_are_text_stay_and_only_drawn_rules_go():
    kept = ["Poll", "⠓⠑⠇⠇⠕ ⠺⠕⠗⠇⠙", "∀ ∃ ∈ → ≥", "👍👍👎", "★★★★☆", "☑ ☐ ☑", "$ € ¥", "♪ ♫ 𝄞", "< >", "End"]
    drawn = [
        "* * *",
        "= = =",
        "~ ~ ~",
        "+ - +",
        "| | |",
        "^ ^ ^",
        "` ` `",
        "— — —",
        "• • •",
        "_ _ _",
        "…",
        "「」、。",
    ]
    # One part a page, as in a PDF whose pages a rule of asterisks separates.
    graph = DocumentGraph("notes.pdf", "d")
    for n, text in enumerate([kept[0], *[x for pair in zip(drawn, kept[1:]) for x in pair], *drawn[9:]], 1):
        graph.add("normal", text, {"page": n})
    (chunk,) = graph.chunks(500, pack_neighbors=True)
    assert chunk.text == "\n".join(kept)
    assert len(graph.chunks(500)) == len(kept) + len(drawn)


def test_a_heading_whose_only_line_draws_a_rule_stays_and_a_rule_beside_its_heading_goes():
    # A Portuguese report: the annex holds only a dash. Its heading stands in no other part, so both stay.
    graph = DocumentGraph("relatorio.pdf", "d")
    intro = graph.add("heading", "Introdução", {"page": 1})
    graph.add("normal", "As bombas movem a água.", {"page": 1}, intro)
    annex = graph.add("heading", "Anexo B", {"page": 2})
    graph.add("normal", "—", {"page": 2}, annex)
    end = graph.add("heading", "Conclusão", {"page": 3})
    graph.add("normal", "Contamos as bombas.", {"page": 3}, end)
    (joined,) = graph.chunks(500, pack_neighbors=True)
    assert joined.text == "Introdução\nAs bombas movem a água.\nAnexo B\n—\nConclusão\nContamos as bombas."
    assert len(joined.block_ids) == 3
    # A rule on a page of its own between two paragraphs of one section goes: they show its heading.
    graph = DocumentGraph("relatorio.pdf", "d")
    method = graph.add("heading", "Método", {"page": 1})
    graph.add("normal", "Contamos as bombas.", {"page": 1}, method)
    graph.add("normal", "* * *", {"page": 2}, method)
    graph.add("normal", "Medimos o caudal.", {"page": 3}, method)
    (joined,) = graph.chunks(500, pack_neighbors=True)
    assert joined.text == "Método\nContamos as bombas.\nMedimos o caudal."


def test_a_document_of_nothing_but_rules_keeps_them():
    graph = DocumentGraph("rule.pdf", "d")
    graph.add("normal", "* * *", {"page": 1})
    graph.add("normal", "= = =", {"page": 2})
    assert [c.text for c in graph.chunks(500, pack_neighbors=True)] == ["* * *\n= = ="]


def test_ingest_keeps_a_part_of_signs_that_stands_alone(tmp_path):
    cases = {
        "braille.txt": ("⠓⠑⠇⠇⠕ ⠺⠕⠗⠇⠙\n\n⠞⠓⠊⠎ ⠊⠎ ⠃⠗⠁⠊⠇⠇⠑\n", ["⠓⠑⠇⠇⠕ ⠺⠕⠗⠇⠙", "⠞⠓⠊⠎ ⠊⠎ ⠃⠗⠁⠊⠇⠇⠑"]),
        "signs.txt": ("∀ ∃ ∈ → ≥\n", ["∀ ∃ ∈ → ≥"]),
        "votes.txt": ("👍👍👎\n", ["👍👍👎"]),
        "rating.txt": ("★★★★☆\n", ["★★★★☆"]),
        "ballot.txt": ("☑ ☐\n", ["☑ ☐"]),
        "money.txt": ("$ € ¥ ₹\n", ["$ € ¥ ₹"]),
        "music.txt": ("♪ ♫ 𝄞\n", ["♪ ♫ 𝄞"]),
        "rule.txt": ("* * *\n", ["* * *"]),
        "brackets.txt": ("[" * 300, ["[" * 300]),
        "rating.html": ("<h1>Rating</h1><p>★★★★☆</p><p>by readers</p>", ["★★★★☆", "by readers"]),
    }
    for name, (body, shown) in cases.items():
        path = tmp_path / name
        path.write_text(body, encoding="utf-8")
        (doc,) = doctwill.ingest(path)
        text = "\n".join(c["text"] for c in doc.chunks)
        assert doc.status == "ok" and all(x in text for x in shown), (name, doc.status, text)


def test_parts_of_one_table_join_without_repeating_heading_or_header():
    graph = sections()
    table = graph.add("table", "", {"page": 3}, graph.blocks[0].id)
    other = graph.add("table", "", {"page": 3}, graph.blocks[0].id)
    labelled = [
        LayoutChunk("Introduction\nR1C1=Pump | R1C2=Flow", [table], [{"page": 3}], None, 0),
        LayoutChunk("Introduction\nPump R2C1=P-1 | Flow R2C2=12", [table], [{"page": 3}], None, 1),
        LayoutChunk("Introduction\nPump R3C1=P-2 | Flow R3C2=9", [table], [{"page": 3}], None, 2),
        LayoutChunk("Introduction\nR1C1=Valve", [other], [{"page": 3}], None, 3),
    ]
    joined = join(graph, labelled, 100, len)
    assert [c.text for c in joined] == [
        "Introduction\nR1C1=Pump | R1C2=Flow\nPump R2C1=P-1 | Flow R2C2=12\nPump R3C1=P-2 | Flow R3C2=9",
        "Introduction\nR1C1=Valve",
    ]
    assert joined[0].block_ids == [table]
    # Below the rule of a Markdown header, an equal data row is data and stays.
    header = "Introduction\n| Pump | Flow |\n| --- | --- |\n"
    rows = [LayoutChunk(header + "| P-1 | 12 |", [table], [{"page": 3}], None, i) for i in range(2)]
    (both,) = join(graph, rows, 200, len)
    assert both.text == header + "| P-1 | 12 |\n| P-1 | 12 |"


def test_joined_parts_of_one_table_keep_the_rows_and_the_place_of_both():
    graph = sections()
    table = graph.add("table", "", {"sheet": "Pumps"}, graph.blocks[0].id)
    header = "Introduction\n| Pump | Flow |\n| --- | --- |\n"
    parts = [
        LayoutChunk(
            header + "| P-1 | 12 |",
            [table],
            [{"sheet": "Pumps", "row": 2, "last_row": 2}],
            None,
            0,
            rows=(2, 2),
        ),
        LayoutChunk(
            header + "| P-2 | 9 |",
            [table],
            [{"sheet": "Pumps", "row": 3, "last_row": 3}],
            None,
            1,
            rows=(3, 3),
        ),
    ]
    (both,) = join(graph, parts, 200, len)
    assert both.text == header + "| P-1 | 12 |\n| P-2 | 9 |"
    assert both.rows == (2, 3) and both.sources == [{"sheet": "Pumps", "row": 2, "last_row": 3}]
    # A part that does not fit stays apart, with its own rows.
    apart = join(graph, parts, len(parts[0].text) + 5, len)
    assert [c.rows for c in apart] == [(2, 2), (3, 3)]


def test_nothing_to_join_and_an_oversized_part_stay_as_they_are():
    graph = sections()
    assert join(graph, [], 10, len) == []
    big = graph.chunks(10_000)[0]
    (same,) = join(graph, [big], 5, len)
    assert same.text == big.text and same.block_ids == big.block_ids


def test_joining_many_short_slides_does_not_recount_each_prefix():
    graph = DocumentGraph("small.pptx", "d")
    parts = []
    for i in range(3001):
        source = {"slide": i + 1}
        key = graph.add("text", "1", source)
        parts.append(LayoutChunk("1", [key], [source], None, i))

    def measure(text):
        raise AssertionError("The measure already supplies exact line counts")

    measure._line_tokens = len
    joined = join(graph, parts, 2000, measure)
    assert [len(c.block_ids) for c in joined] == [667, 667, 667, 667, 333]
    assert [s for c in joined for s in c.sources] == [c.sources[0] for c in parts]
    assert all(c.text == "1" and len(c.block_ids) == 1 for c in parts)
    # A custom measure can merge tokens across newlines.
    assert len(join(graph, parts[:3], 3, lambda text: len(text.replace("\n", "")))) == 1


def test_ingest_joins_short_neighbours_and_keeps_every_source(tmp_path):
    lines = "\n".join(f"{n:02} The pump curve shows flow against head." for n in range(40))
    paragraphs = "".join(f"<p>Pump {n} moves water.</p>" for n in range(6))
    path = tmp_path / "spec.html"
    path.write_text(f"<h1>Pumps</h1>{paragraphs}<pre>{lines}</pre><hr><pre>end of listing</pre>")
    (doc,) = doctwill.ingest(path, chunk_size=200)
    packets = [p for _, p in doc.records()]
    texts = [p["text"] for p in packets]
    assert texts[0].startswith("# Pumps\nPump 0 moves water.\nPump 1") and "Pump 5 moves water." in texts[0]
    assert all(t.strip("`\n *") for t in texts)
    assert sum(len(p["evidence"]) for p in packets) == 6 + 40 + 1
    assert all(count_tokens(t) <= 200 for t in texts)
    assert len(packets) <= 6


def test_a_joined_passage_whose_citations_do_not_fit_is_cut_between_two_blocks(tmp_path):
    path = tmp_path / "note.txt"
    path.write_text("pumps")
    doc = doctwill.load(path)
    graph = DocumentGraph("note.txt", doc.metadata["sha256"])
    box = {"page": 1, "bbox": [10.25, 20.5, 300.75, 40.125]}
    for title in ("Pumps", "Valves"):
        head = graph.add("heading", title, box)
        for n in range(6):
            graph.add("normal", f"{title[0]}{n}", box, head)
    agent = AgentDocument(doc, graph)
    (joined,) = graph.chunks(200, pack_neighbors=True)
    assert joined.text == "Pumps\nP0\nP1\nP2\nP3\nP4\nP5\nValves\nV0\nV1\nV2\nV3\nV4\nV5"
    # Twelve citations do not fit 700 characters of packet: each half keeps the heading above it.
    packets = list(agent.chunks(700, max_text_size=200, measure=len, graph_aided=True, pack_neighbors=True))
    assert [p["text"] for p in packets] == ["Pumps\nP0\nP1\nP2\nP3\nP4\nP5", "Valves\nV0\nV1\nV2\nV3\nV4\nV5"]
    assert [len(p["evidence"]) for p in packets] == [6, 6]
    assert [e["id"] for p in packets for e in p["evidence"]] == [
        e["id"] for e in agent._packet(joined, 1)["evidence"]
    ]
