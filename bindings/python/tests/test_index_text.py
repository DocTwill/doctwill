"""Text for an index is a separate view. It never changes what a packet shows, cites or costs."""

import doctwill
import pytest
from doctwill import index_text
from doctwill._native import count_tokens, index_rows
from doctwill.agent import AgentDocument
from doctwill.ingestion import IngestedDocument
from doctwill.layers import ChunkPacket

PLAN = """# Plan **2024**

| Item | EUR |
| --- | --- |
| Pump | -5.2 |
| A \\| B | 1e-6 |

See **note** and `a | b`.

```sh
cat a | grep **b**
```
"""


def ingest(path, size=4096):
    (doc,) = doctwill.ingest(path, chunk_size=size)
    assert doc.status == "ok"
    return doc


def bare(doc):
    return [{k: v for k, v in p.items() if k != "index_text"} for p in doc.chunks]


def test_public_function_returns_the_same_object_when_nothing_is_layout():
    for text in ("", "cat a | grep b", '{"a": "x | y"}', "P(A | B)", "2**3**4", "台北｜台南", "|  |  |"):
        assert index_text(text) is text
    # An amount that fills a cell is left out. The names of the columns and the keys stay.
    assert (
        index_text("| 台北 | -5 °C | 10 |\n| --- | --- | --- |\n| **A-1/3** | 5 °C | 1,200.50 |")
        == "台北  -5 °C  10\nA-1/3  5 °C"
    )
    assert index_rows("Sheet\n0 | -5 | a") == "Sheet\n0  a"
    with pytest.raises(TypeError):
        index_text(None)


def test_evidence_is_unchanged_and_layers_start_with_the_index_view(tmp_path):
    f = tmp_path / "plan.md"
    f.write_text(PLAN)
    doc = ingest(f)
    first, second, *rest = doc.chunks
    assert first["text"] == (
        "Plan **2024**\n| Item | EUR |\n| --- | --- |\n| Pump | -5.2 |\n| A \\| B | 1e-6 |"
    )
    assert first["index_text"] == "Plan 2024\nItem  EUR\nPump\nA | B"
    assert second["text"] == "Plan **2024**\nSee **note** and `a | b`."
    assert second["index_text"] == "Plan 2024\nSee note and `a | b`."
    assert {p["kind"] for p in rest} == {"code"}
    assert all(p["index_text"] == p["text"] for p in rest)
    for (text, packet), record in zip(doc.records(), doc.layered_records(), strict=True):
        assert record["layers"][0]["text"] == text == packet["index_text"]
    # A passage that fits in one search unit is that unit.
    for packet in (first, second):
        assert not [v for v in packet.layers if v["kind"] == "detail"]
        (unit,) = packet.units
        assert unit["text"] == packet["index_text"] and unit["span"] == [0, len(packet["text"])]


@pytest.mark.parametrize("size", [40, 90, 4096])
def test_cut_rows_keep_their_values_and_the_token_budget(tmp_path, size):
    f = tmp_path / "wide.csv"
    rows = [f"A-{i}/3,pump & seal,{'steel pipe ' * 60}<{i} bar|" for i in range(3)]
    f.write_text("id,name,note\n" + "\n".join(rows))
    doc = ingest(f, size)
    assert size == 4096 or len(doc.chunks) > 3
    texts = [text for text, _ in doc.records()]
    assert all(0 < count_tokens(text) <= size for text in texts)
    assert not any(" | " in text or "---" in text or "&amp;" in text for text in texts)
    assert all(any(f"{value} bar|" in text for text in texts) for value in ("<0", "<1", "<2"))
    # Whole rows stand below the names of their columns. The parts of a long one repeat its key, and
    # each value in them follows its name.
    for text in texts:
        first, *lines = text.split("\n")
        parts = first.startswith("id: A-") and all(v.startswith(("name: ", "note: ")) for v in lines)
        assert first == "id  name  note" or parts


def test_index_view_does_not_move_a_packet_boundary(tmp_path, monkeypatch):
    f = tmp_path / "wide.csv"
    f.write_text("id,name,note\n" + "\n".join(f"{i},pump & seal,{'steel ' * (i % 40)}" for i in range(80)))
    for size in (60, 200, 4096):
        new = ingest(f, size)
        with monkeypatch.context() as m:
            m.setattr("doctwill.agent.project", lambda packet, text: text)
            old = ingest(f, size)
        assert bare(new) == bare(old)
        assert new.chunks != old.chunks


def test_the_view_never_costs_a_packet_its_context(tmp_path, monkeypatch):
    f = tmp_path / "plan.md"
    f.write_text(PLAN)
    doc = doctwill.read_agent(f)

    def costly(text):
        # A tokenizer that charges for every run of spaces.
        return len(text) + 150 * text.count("  ")

    def table(budget, measure=costly):
        return next(p for p in doc.chunks(budget, measure=measure, graph_aided=True) if "Pump" in p["text"])

    fallback = view = 0
    for budget in range(450, 2000, 50):
        new = table(budget)
        with monkeypatch.context() as m:
            m.setattr("doctwill.agent.project", lambda packet, text: text)
            old = table(budget)
        assert new.get("context_nodes") == old.get("context_nodes")
        assert costly(new.get("index_text", "")) <= budget // 3
        if "index_text" in old:
            fallback += new["index_text"] == old["index_text"]
            view += new["index_text"] != old["index_text"]
    # Some budgets hold the context only with the original text, and the larger ones hold the view.
    assert fallback and view
    assert table(30000, len)["index_text"] == "Plan 2024\nItem  EUR\nPump\nA | B"


def test_a_short_view_is_held_to_the_budget_and_not_to_a_token_count(tmp_path):
    # Ingestion counts the bytes of a short text, an upper bound, and the tokens of a longer one.
    f = tmp_path / "words.csv"
    f.write_text("alpha beta gamma,delta epsilon\nzeta eta theta,iota kappa\n")
    (packet,) = ingest(f, 256).chunks
    view = "alpha beta gamma  delta epsilon\nzeta eta theta  iota kappa"
    assert len(packet["text"].encode()) > 256 // 4 >= len(view.encode()) > count_tokens(packet["text"])
    assert packet["index_text"] == view


def test_a_table_without_values_is_not_indexed_by_its_title(tmp_path):
    f = tmp_path / "empty.csv"
    f.write_text("a,b\n,\n,\n")
    (packet,) = ingest(f).chunks
    assert packet["index_text"] == "a  b"
    blank = {"kind": "table", "text": "Costs\n|  |  |\n| --- | --- |\n|  |  |", "evidence": [{"id": "g1"}]}
    ((text, _),) = IngestedDocument("a", "ok", chunks=[ChunkPacket(blank)]).records()
    assert text == blank["text"]


@pytest.mark.parametrize("kind", ["code", "procedure", "control", "formula", "record", "row"])
def test_syntax_and_labelled_rows_are_verbatim(kind):
    text = "Sheet\n| Load: **44** | Cost: 9 |\n| --- | --- |\n| a | b |"
    packet = ChunkPacket({"kind": kind, "text": text, "evidence": [{"id": "g1"}]})
    ((index, same),) = IngestedDocument("a", "ok", chunks=[packet]).records()
    assert index == text and same is packet
    assert packet.layers[0]["text"] == text


def test_packet_without_room_for_index_text_gets_the_same_view():
    packet = ChunkPacket({"kind": "table", "text": "Costs\nump | -5 m | ", "evidence": [{"id": "g1"}]})
    ((index, same),) = IngestedDocument("a", "ok", chunks=[packet]).records()
    assert index == "Costs\nump  -5 m" and same is packet and "index_text" not in packet
    assert packet.layers[0]["text"] == index


def test_the_index_of_a_word_table_with_merged_cells_has_its_names_and_words_only(tmp_path):
    docx = pytest.importorskip("docx")
    document = docx.Document()
    rows = [
        ["Item", "Place", "Load"],
        ["Northern depots"] * 3,
        ["Pump", "hall | yard", "44"],
        ["Valve", "", "9"],
    ]
    grid = document.add_table(rows=len(rows), cols=3)
    for r, row in enumerate(rows):
        for c, value in enumerate(row):
            grid.cell(r, c).text = value
    grid.cell(1, 0).merge(grid.cell(1, 2)).text = "Northern depots"
    document.save(tmp_path / "site.docx")
    (packet,) = ingest(tmp_path / "site.docx").chunks
    assert packet["text"].split("\n") == [
        "| Item | Place | Load |",
        "| --- | --- | --- |",
        "| Northern depots |",
        "| Pump | hall \\| yard | 44 |",
        "| Valve |  | 9 |",
    ]
    said = "Item  Place  Load\nNorthern depots\nPump  hall | yard\nValve"
    ((index, _),) = IngestedDocument("a", "ok", chunks=[packet]).records()
    assert index == said and [unit["text"] for unit in packet.units] == [said]
    assert packet.units[0]["excerpt"] == packet["text"]
    # The layout graph of the same file tells where each cell stands.
    chunk = next(
        chunk for chunk in doctwill.read_layout(tmp_path / "site.docx").chunks() if "Pump" in chunk.text
    )
    assert "Item R3C1=Pump | Place R3C2=hall | yard | Load R3C3=44" in chunk.text.split("\n")


def test_merged_cells_keep_their_address(tmp_path):
    f = tmp_path / "site.html"
    f.write_text(
        "<h1>Site</h1><table><tr><th>Item</th><th colspan=2>EUR</th></tr><tr><td rowspan=2>Pump</td>"
        "<td>1 | 2</td><td>-3</td></tr><tr><td>4</td><td>R1C1=5</td></tr></table>"
    )
    (packet,) = [p for p in ingest(f).chunks if p["kind"] == "table"]
    # Each row shows the cell that reaches into it, and a pipe inside of a value is no separator.
    rows = ["| Item | EUR | EUR |", "| --- | --- | --- |", r"| Pump | 1 \| 2 | -3 |", "| Pump | 4 | R1C1=5 |"]
    assert packet["text"] == "\n".join(["Site", *rows])
    assert packet["index_text"] == "Site\nItem  EUR  EUR\nPump  1 | 2\nPump  R1C1=5"
    cells = {
        (c["row"], c["column"]): (c["text"], c["rowspan"], c["colspan"]) for c in packet["data"]["cells"]
    }
    assert packet["data"]["rows"] == [1, 3] and len(cells) == 7
    assert cells[1, 2] == ("EUR", 1, 2) and cells[2, 1] == ("Pump", 2, 1) and cells[2, 2][0] == "1 | 2"


def test_slide_tables_drop_the_pipes_that_part_their_cells_alone(tmp_path):
    pptx = pytest.importorskip("pptx")
    book = pptx.Presentation()
    slide = book.slides.add_slide(book.slide_layouts[6])

    def add(rows):
        shape = slide.shapes.add_table(len(rows), len(rows[0]), 0, 0, 4000000, 2000000)
        for i, row in enumerate(rows):
            for j, value in enumerate(row):
                shape.table.cell(i, j).text = value

    add([["Item", "EUR"], ["Pump", "-5"], [r"\\host\a", ""]])
    add([["Rule", "Match"], ["x", "a | b"]])
    f = tmp_path / "deck.pptx"
    book.save(f)
    plain, piped = [p for p in ingest(f).chunks if p["kind"] == "table"]
    assert "| Pump | -5 |" in plain["text"] and r"| x | a \| b |" in piped["text"]
    assert plain["index_text"].splitlines()[-3:] == ["Item  EUR", "Pump", r"\\host\a"]
    assert piped["index_text"].splitlines()[-2:] == ["Rule  Match", "x  a | b"]


def test_passages_carry_the_view_and_graph_chunks_keep_their_default(tmp_path):
    f = tmp_path / "plan.md"
    f.write_text(PLAN)
    _, table, prose = doctwill.load(f).passages()
    assert "| Pump | -5.2 |" in table["text"] and "cat a | grep **b**" in prose["index_text"]
    assert table["index_text"] == "Plan 2024\nItem  EUR\nPump\nA | B"
    for passage in (table, prose):
        assert doctwill.embedding_layers(passage)[0]["text"] == passage["index_text"]
    chunk = doctwill.read_layout(f).chunks(graph_aided=True)[0]
    # A graph chunk keeps the documented default, where both texts are equal.
    assert chunk.index_text == chunk.text
    assert chunk.layers[0]["text"] == chunk.text


TABLE = "| a | b |\n| --- | --- |\n| 1 | **2** |\n| 3 | 4 |"


@pytest.mark.parametrize(
    "packet",
    [
        # Without a kind nothing shows whether the lines are a table or code.
        {"text": "Costs\n" + TABLE},
        # A fence that never closes leaves the role of every line uncertain.
        {"kind": "text", "text": "Costs\n" + TABLE + "\n```"},
    ],
)
def test_uncertain_text_keeps_every_line_in_every_layer(packet):
    packet = {**packet, "evidence": [{"id": "g1"}]}
    lines = set(packet["text"].splitlines())
    layers = doctwill.embedding_layers(packet)
    assert layers[0]["text"] == packet["text"] and len(layers) >= 2
    assert all(set(layer["text"].splitlines()) <= lines for layer in layers)


def test_layout_chunks_do_not_know_that_a_line_is_code(tmp_path):
    f = tmp_path / "code.md"
    f.write_text("# Doc\n\n```\n| a | b |\n| --- | --- |\n| **c** | d |\n```\n\nAfter **bold**.\n")
    chunks = doctwill.read_layout(f).chunks()
    assert any(chunk.text.endswith("\n| --- | --- |") for chunk in chunks)
    for chunk in chunks:
        lines = set(chunk.text.splitlines())
        assert chunk.layers[0]["text"] == chunk.text
        assert all(set(layer["text"].splitlines()) <= lines for layer in chunk.layers)
    # An ingestion packet does know, and keeps code as it is.
    code = [p for p in ingest(f).chunks if p["kind"] == "code"]
    assert code and all(p["index_text"] == p["text"] for p in code)


def test_packets_without_context_stay_as_they_were(tmp_path):
    f = tmp_path / "plan.md"
    f.write_text(PLAN)
    doc = doctwill.read_agent(f)
    assert isinstance(doc, AgentDocument)
    assert all("index_text" not in p for p in doc.chunks())


def test_a_link_is_indexed_by_its_label_and_by_its_target_only_without_one():
    text = (
        "14. [Axelrod, C.H. The Role of Fiber.](https://doi.org/10.1097/MPG.266) Nutrients 2018, "
        "10[, 1650. [CrossRef]](https://doi.org/10.3390/nu10111650)\n"
        "```\n[keep](https://example.org/code)\n```"
    )
    packet = ChunkPacket({"kind": "normal", "text": text, "evidence": [{"id": "g1"}]})
    ((index, same),) = IngestedDocument("a", "ok", chunks=[packet]).records()
    assert index.startswith("14. Axelrod, C.H. The Role of Fiber. Nutrients 2018, 10[, 1650. [CrossRef]]\n")
    assert "doi.org" not in index
    # An icon's link, or a picture without words, has no label: its target is the only word there is.
    bare = ChunkPacket(
        {
            "kind": "normal",
            "text": "Reports: [](https://example.org/annual-report-2024.pdf) [ ](mailto:desk@example.org) "
            "![](https://example.org/plan.png)",
            "evidence": [{"id": "g1"}],
        }
    )
    ((kept, _),) = IngestedDocument("a", "ok", chunks=[bare]).records()
    report, desk, plan = "example.org/annual-report-2024.pdf", "desk@example.org", "example.org/plan.png"
    assert kept == f"Reports: https://{report} mailto:{desk} https://{plan}"
    # Fenced code keeps every character, and so does the evidence.
    assert index.endswith("```\n[keep](https://example.org/code)\n```") and same["text"] == text
    row = ChunkPacket(
        {"kind": "table", "text": "| [Site](https://a.example/b) | north |", "evidence": [{"id": "g1"}]}
    )
    ((cells, _),) = IngestedDocument("a", "ok", chunks=[row]).records()
    assert cells == "Site  north"
    # A link inside the document keeps its target, and a picture is named by its text, in any language.
    other = ChunkPacket(
        {
            "kind": "normal",
            "text": "See [the intro](#intro), ![plan](https://example.org/plan.png) and [年報](https://example.org/a.pdf).",
            "evidence": [{"id": "g1"}],
        }
    )
    ((said, _),) = IngestedDocument("a", "ok", chunks=[other]).records()
    assert said == "See [the intro](#intro), plan and 年報."


@pytest.mark.parametrize(
    ("text", "said"),
    [
        # Pages of one site name each other without the name of the site.
        (
            "See [the intro](/docs/intro), [next](../next.html), [all](?page=all).",
            "See the intro, next, all.",
        ),
        ("![Plan](//cdn.example.org/plan.png) or [call](tel:+15550100)", "Plan or call"),
        ("[Seal](https://example.org/wiki/Seal_(part)) of steel", "Seal of steel"),
        # A title says more than the label, or the same.
        (
            'The [Act](/acts/69 "Resource Management Act 1991") in the [News](https://example.org/n "news")',
            'The Act "Resource Management Act 1991" in the News',
        ),
        ('[![Logo](/logo.png) Home](/ "Our first page")', 'Logo Home "Our first page"'),
        ('[a [b] c](/x "More")', '[a [b] c] "More"'),
        # Nothing else parts the entries of a menu.
        ("[Blog](/blog)[News](https://example.org/news)![Logo](/logo.png)", "Blog News Logo"),
        ("the [Wittgenstei](/w)n family", "the Wittgenstein family"),
        # Brackets of a text are no link.
        ("handlers[i](event), [sic](see below), [1](a) and [the intro](#intro)", None),
    ],
)
def test_no_address_of_a_link_is_a_word_of_the_passage(text, said):
    packet = ChunkPacket({"kind": "normal", "text": text, "evidence": [{"id": "g1"}]})
    ((index, same),) = IngestedDocument("a", "ok", chunks=[packet]).records()
    assert index == (said or text) and same["text"] == text


@pytest.mark.parametrize("size", [200, 1024])
def test_the_units_of_a_page_hold_no_addresses(tmp_path, size):
    page = tmp_path / "page.html"
    entry = "<li><a href='/reports/{0}/index.html' title='Report {0} (new)'>Seal {0}</a> of steel</li>"
    heading = "<h2><a href='/seals/list.html?sort=name'>All seals</a></h2>"
    page.write_text(heading + "<ul>" + "".join(entry.format(n) for n in range(200)) + "</ul>")
    (item,) = doctwill.ingest([page], chunk_size=size)
    units = [unit["text"] for chunk in item.chunks for unit in chunk.units]
    layers = [layer["text"] for chunk in item.chunks for layer in chunk.layers]
    assert not any(".html" in text or "](" in text for text in units + layers)
    assert all(f'Seal {n} "Report {n} (new)" of steel' in "\n".join(units) for n in range(200))
    assert len(units) > 5 and all("All seals" in text.split("\n")[0] for text in units)
    # The passage itself keeps them.
    assert "(/reports/7/index.html" in "\n".join(chunk["text"] for chunk in item.chunks)
