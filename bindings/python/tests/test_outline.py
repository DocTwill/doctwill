"""Source scope, sibling boundaries and evidence preservation for graph-aided projection."""

import copy
import json

import doctwill
import pytest


def test_graph_projection_retains_primary_text_and_citations():
    g = doctwill.DocumentGraph("manual.pdf", "manual")
    root = g.add("normal", "Chapter 3 Maintenance", {"page": 3})
    section = g.add("normal", "3.1 Seal tolerances", {"page": 4})
    evidence = g.add("normal", "Clearance 0.02 mm ±0.01", {"page": 5})
    sibling = g.add("normal", "3.2 Electrical", {"page": 6})
    g.add("normal", "Rating 240 V", {"page": 7})
    snapshot = copy.deepcopy(g.to_dict())
    old = g.chunks(100)
    packets = g.chunks(100, graph_aided=True)
    assert g.to_dict() == snapshot
    assert len(old) == len(packets)
    for before, after in zip(old, packets, strict=True):
        assert type(before) is doctwill.LayoutChunk
        assert isinstance(after, doctwill.GraphChunk)
        assert before.text == after.text == after.index_text
        assert before.sources == after.sources and after.block_ids == before.block_ids
    assert packets[2].block_ids == [evidence]
    assert packets[2].section_path == (root, section)
    assert packets[2].sources == [{"page": 5}]
    assert packets[-1].section_path == (root, sibling)
    assert g.outline()[0]["last_page"] == 7 and g.outline()[1]["last_page"] == 5
    assert g.outline()[1]["last_block"] == 2
    augmented = g.chunks(100, index_titles=True)
    assert "Seal tolerances" in augmented[2].index_text
    assert "Seal tolerances" not in augmented[-1].index_text
    for c in g.chunks(31, index_titles=True, measure=lambda s: len(s.encode())):
        assert c.index_text.endswith(c.text)
        assert len(c.index_text.encode()) <= 31


def test_sibling_conflicts_do_not_supply_an_unshared_heading():
    graph = doctwill.DocumentGraph("spec.pdf", "d")
    first = graph.add("text", "Chapter 1 Installation", {"page": 1})
    graph.add("text", "Use a torque wrench.", {"page": 2})
    second = graph.add("text", "Chapter 2 Inspection", {"page": 2})
    graph.add("text", "Recheck alignment.", {"page": 3})
    chunks = graph.chunks(150, index_titles=True)
    assert chunks[1].section_path == ()
    assert chunks[-1].section_path == (second,)
    assert "Installation" not in chunks[-1].index_text
    assert [q["id"] for q in graph.outline()] == [first, second]


def test_native_anchors_and_areas_do_not_leak():
    g = doctwill.DocumentGraph("spec.pptx", "deck")
    h = g.add("heading", "Key dates", {"slide": 1})
    g.add("normal", "Stage A", {"slide": 1}, h)
    g.add("normal", "Stage B", {"slide": 2})
    c = g.chunks(256, graph_aided=True)
    assert c[0].section_path == (h,)
    assert c[-1].section_path == ()
    assert all(r["source"].get("slide") == 2 for r in c[-1].context_nodes)


def test_unstructured_source_falls_back_without_fake_section(tmp_path):
    f = tmp_path / "events.jsonl"
    f.write_text('{"stock":"00091","cost":50}\n{"stock":"00099","cost":30}\n')
    g = doctwill.read_layout(f)
    assert g.outline()[0]["signal"] == "source"
    records = list(doctwill.iter_contextual_records(g, graph_aided=True))
    assert len(records) == 2
    # No section is made up: a record is indexed by its own keys and values.
    assert [r.chunk.index_text for r in records] == ["stock: 00091\ncost: 50", "stock: 00099\ncost: 30"]
    assert records[1].chunk.context_nodes[0]["source"]["first"] == 2
    with pytest.raises(ValueError):
        list(doctwill.iter_contextual_records(iter([]), graph_aided=True))


def test_agent_envelope_has_distinct_scope_and_evidence(tmp_path):
    f = tmp_path / "rules.md"
    f.write_text("# 汽車\n\n## 輪胎\n\n胎壓範圍 220–250 kPa\n")
    doc = doctwill.read_agent(f)
    assert "outline" not in doc.to_dict()["layout"]
    layout = doc.to_dict(graph_aided=True)["layout"]
    linked = list(doc.chunks(graph_aided=True, max_size=2048, max_text_size=160))
    assert linked and len(layout["outline"]) == 2
    c = linked[-1]
    assert "220–250" in c["text"] and c["text"] == f"## {c['index_text']}"
    ids = {n["id"] for n in layout["nodes"]}
    assert all(n["id"] in ids for n in c["context_nodes"])
    assert c["context_nodes"][-1]["title"] == "輪胎"
    assert all("context_nodes" not in q for q in doc.chunks())
    assert len(json.dumps(c, ensure_ascii=False, separators=(",", ":"))) <= 2048


def test_workbook_graph_links_match_formula_sources(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    f = tmp_path / "sheets.xlsx"
    with xlsxwriter.Workbook(f) as book:
        for key in ("Inputs", "Totals"):
            ws = book.add_worksheet(key)
            ws.write_row(0, 0, ["Part", "Qty"])
            ws.write_row(1, 0, ["A01", 13])
            ws.write_row(2, 0, ["B02", 18])
            if key == "Totals":
                ws.write_formula("B2", "=Inputs!B2", None, 13)
    doc = doctwill.read_agent(f, include_workflows=True, sheet_mode="physical")
    packets = list(doc.chunks(graph_aided=True, category="data"))
    hit = next(p for p in packets if p["data"]["sheet"] == "Totals" and "A01" in p["text"])
    refs = [r for r in hit["context_nodes"] if r["signal"] == "depends_on"]
    assert [r["title"] for r in refs] == ["Inputs!B2"]
    assert "B02" not in hit["text"]
    assert all(len(json.dumps(p, ensure_ascii=False, separators=(",", ":"))) <= 4096 for p in packets)


def test_inferred_sections_cannot_share_a_context_window():
    graph = doctwill.DocumentGraph("manual.txt", "manual")
    alpha = graph.add("normal", "Chapter 1 Billing", {"page": 1})
    graph.add("normal", "A customer receives an invoice.", {"page": 1})
    beta = graph.add("normal", "Chapter 2 Settlement", {"page": 1})
    graph.add("normal", "The bank confirms settlement.", {"page": 1})
    result = list(
        doctwill.iter_contextual_records(graph, graph_aided=True, chunk_size=32, context_size=200, window=3)
    )
    assert [r.chunk.section_path for r in result] == [(), (alpha,), (), (beta,)]
    assert "bank" not in result[1].document and "customer" not in result[3].document


def test_bad_source_graph_cannot_loop_in_parent_traversal():
    graph = doctwill.DocumentGraph("bad.xls", "cycle")
    root = graph.add("sheet", "Budget", {"sheet": "Budget"})
    child = graph.add("grid", "Monthly", {"sheet": "Budget"}, root)
    graph.blocks[0].parent = child
    graph.add("normal", "Revenue", {"sheet": "Budget"}, child)
    with pytest.raises(ValueError, match="parent"):
        graph.outline()
    with pytest.raises(ValueError, match="Cycle"):
        graph.chunks(graph_aided=True)


def test_citation_heavy_prose_preserves_the_matching_source_on_every_split(tmp_path):
    import dataclasses

    path = tmp_path / "file.txt"
    path.write_text("hello")
    loaded = doctwill.read_agent(path)
    graph = dataclasses.replace(loaded.graph, blocks=[], relations=[])
    for i in range(40):
        graph.add("normal", f"item {i}", {"page": 2, "bbox_pt": [0, i, 100, i + 1]})
    doc = type(loaded)(loaded.document, graph)
    assert len(graph.chunks(400)) == 1
    packets = list(doc.chunks(graph_aided=True, max_text_size=400, max_size=1200))
    assert len(packets) > 1
    assert "\n".join(p["text"] for p in packets) == graph.chunks(400)[0].text
    for packet in packets:
        assert len(json.dumps(packet, ensure_ascii=False, separators=(",", ":"))) <= 1200
        assert packet["text"].splitlines() == [f"item {e['bbox_pt'][1]}" for e in packet["evidence"]]
        assert packet["context_nodes"][0]["id"] == packet["evidence"][0]["id"]


def test_prose_headings_and_numeric_line_items_have_separate_roles(tmp_path):
    f = tmp_path / "warehouse.txt"
    f.write_text(
        "Chapter 3 Incoming goods\nPart 726\nStock 80\nPrice 5\n\nSection 4 Inspection\nPass quality control.\n"
    )
    graph = doctwill.read_layout(f)
    assert all(c["title"] != "Part 726" for c in graph.outline())
    cited = [c for c in graph.chunks(graph_aided=True) if "Stock 80" in c.text]
    assert cited and "Incoming goods" in cited[0].text and "Part 726" in cited[0].text
    assert any("Inspection" in node["title"] for node in graph.outline())


def test_json_array_is_citable_by_record_and_rendered_as_one_document(tmp_path):
    f = tmp_path / "orders.json"
    data = [{"key": "A05", "cost": 19.5, "related": [1, 4]}, {"key": "B02", "cost": 40}, {}]
    f.write_text(json.dumps(data))
    doc = doctwill.read_agent(f)
    assert doc.document.content == "```json\n" + json.dumps(data, indent=2) + "\n```"
    assert [r["value"] for r in doc.to_dict()["data"]["records"]] == data
    packets = list(doc.chunks(graph_aided=True))
    assert [p["evidence"][0]["element"] for p in packets] == [1, 2, 3]
    assert [p["data"] for p in packets] == data
    assert "B02" not in packets[0]["text"]
    short = doctwill.load(f, max_blocks=2)
    assert "B02" in short.content and "Left out the records from record 3 on" in short.warnings[0]


def test_a_running_header_read_as_a_heading_leaves_the_index_text_but_not_the_text():
    said = ["Pumps move water.", "Valves hold pressure.", "Pipes carry flow.", "Tanks store fuel."]
    graph = doctwill.DocumentGraph("paper.pdf", "d")
    for page, text in enumerate(said, 1):
        head = graph.add("heading", f"Journal of Things | (2025) 15:964 {page + 6}", {"page": page})
        graph.add("text", text, {"page": page}, head)
    chunks = graph.chunks(500, graph_aided=True)
    assert chunks[0].text == "Journal of Things | (2025) 15:964 7\nPumps move water."
    assert [c.index_text for c in chunks] == said
    # Numbered headings on a few pages are headings, not furniture.
    book = doctwill.DocumentGraph("book.pdf", "d")
    for number, page in ((1, 1), (2, 5), (3, 9)):
        head = book.add("heading", f"Chapter {number}", {"page": page})
        book.add("text", said[number], {"page": page}, head)
    assert [c.index_text for c in book.chunks(500, graph_aided=True)][1] == "Chapter 2\nPipes carry flow."
    # A heading on two pages is a heading; the running header of every page is not.
    report = doctwill.DocumentGraph("report.pdf", "d")
    for page in range(1, 9):
        parent = report.add("heading", f"Annual Report 2024 | {page}", {"page": page})
        if page in (2, 3):
            parent = report.add("heading", "Table 1. Cont.", {"page": page}, parent)
        report.add("text", said[page % 4], {"page": page}, parent)
    views = [c.index_text for c in report.chunks(500, graph_aided=True)]
    assert views[:3] == [said[1], f"Table 1. Cont.\n{said[2]}", f"Table 1. Cont.\n{said[3]}"]
    # A page that holds only its running header and a number keeps the header: a number alone names nothing.
    budget = doctwill.DocumentGraph("budget.pdf", "d")
    for page, own in ((1, "Revenue rose by a tenth."), (2, "4"), (3, "Costs fell."), (4, "Staff grew.")):
        head = budget.add("heading", "Ministry of Works", {"page": page})
        budget.add("text", own, {"page": page}, head)
    views = [c.index_text for c in budget.chunks(40, measure=lambda s: len(s.split()), graph_aided=True)]
    assert "Ministry of Works\n4" in views and "Revenue rose by a tenth." in views
    # In another script, with the page number inside the header, the same holds.
    said = ["水庫蓄水量上升。", "用電量下降。", "雨量偏少。"]
    annual = doctwill.DocumentGraph("annual.pdf", "d")
    for page, text in enumerate(said, 3):
        head = annual.add("heading", f"經濟部 113年 統計年報 第{page}頁", {"page": page})
        annual.add("text", text, {"page": page}, head)
    assert [c.index_text for c in annual.chunks(500, graph_aided=True)] == said
    # A header that alternates between left and right pages, each with its page number.
    sides = doctwill.DocumentGraph("sides.pdf", "d")
    for page in range(2, 9):
        words = f"{page} Journal" if page % 2 == 0 else f"Smith et al. {page}"
        head = sides.add("heading", words, {"page": page})
        sides.add("text", said[page % 3], {"page": page}, head)
    assert [c.index_text for c in sides.chunks(500, graph_aided=True)] == [said[p % 3] for p in range(2, 9)]
    # A footer read as a heading heads the top of the next page. With or without its number, it is furniture.
    for words in ("Company confidential", "Page {}"):
        memo = doctwill.DocumentGraph("memo.pdf", "d")
        parent = memo.add("heading", "Budget memo", {"page": 1})
        for page in range(1, 6):
            memo.add("text", said[page % 3], {"page": page}, parent)
            parent = memo.add("heading", words.format(page), {"page": page})
        views = [c.index_text for c in memo.chunks(500, graph_aided=True)]
        assert views[:5] == [f"Budget memo\n{said[1]}", said[2], said[0], said[1], said[2]]
    # A number sign of the text is not a number: "1#2" and "#3#" are different shapes.
    signs = doctwill.DocumentGraph("signs.pdf", "d")
    for page, text in ((1, "1#2"), (2, "#3#"), (3, "5#6"), (4, "#7#")):
        signs.add("text", text, {"page": page})
    assert "\n".join(c.text for c in signs.chunks(500, graph_aided=True)) == "1#2\n#3#\n5#6\n#7#"


def test_headings_that_repeat_on_pages_stay_in_the_index_text():
    # A cookbook with one recipe a page: "Ingredients" and "Method" stand inside each page.
    recipes = [
        ("Bean stew", "beans, onion", "Simmer the beans."),
        ("Pea soup", "peas, mint", "Blend the peas."),
        ("Lentil curry", "lentils, cumin", "Fry the cumin."),
        ("Rice salad", "rice, lemon", "Cool the rice."),
        ("Corn bread", "corn meal, milk", "Bake for an hour."),
        ("Fig jam", "figs, sugar", "Boil the figs."),
    ]
    for numbered in (False, True):
        book = doctwill.DocumentGraph("cookbook.pdf", "d")
        for page, (name, food, method) in enumerate(recipes, 1):
            recipe = book.add("heading", f"Recipe {page}" if numbered else name, {"page": page})
            part = book.add("heading", "Ingredients", {"page": page}, recipe)
            book.add("text", food, {"page": page}, part)
            part = book.add("heading", "Method", {"page": page}, recipe)
            book.add("text", method, {"page": page}, part)
        views = [c.index_text for c in book.chunks(500, graph_aided=True)]
        name = "Recipe 2" if numbered else "Pea soup"
        assert views[2:4] == [f"{name} › Ingredients\npeas, mint", f"{name} › Method\nBlend the peas."]
    # A report on four regions of four pages each: "Key figures" and "Outlook" come every fourth page,
    # and "Outlook" ends the first page of each region.
    report = doctwill.DocumentGraph("report.pdf", "d")
    for k, region in enumerate(("North", "South", "East", "West")):
        first = 4 * k + 1
        head = report.add("heading", f"Region {region}", {"page": first})
        part = report.add("heading", "Key figures", {"page": first}, head)
        report.add("text", f"Sales in the {region.lower()} rose by {k + 2} per cent.", {"page": first}, part)
        part = report.add("heading", "Outlook", {"page": first}, head)
        for page in range(first + 1, first + 4):
            report.add("text", f"The {region.lower()} expects growth on page {page}.", {"page": page}, part)
    views = [c.index_text for c in report.chunks(500, graph_aided=True)]
    assert views[4:6] == [
        "Region South › Key figures\nSales in the south rose by 3 per cent.",
        "Region South › Outlook\nThe south expects growth on page 6.",
    ]
    # Exercise 1 to Exercise 5 on pages 1 to 5, alone or with a task below: a number that grows by one on
    # every page may count parts that each fill a page, so each keeps its heading.
    for task in (False, True):
        exercises = doctwill.DocumentGraph("workbook.pdf", "d")
        for page in range(1, 6):
            head = exercises.add("heading", f"Exercise {page}", {"page": page})
            if task:
                exercises.add("text", f"Add {page} and {page + 1}.", {"page": page}, head)
        views = [c.index_text for c in exercises.chunks(500, graph_aided=True)]
        below = [f"\nAdd {n} and {n + 1}." if task else "" for n in range(1, 6)]
        assert views == [f"Exercise {n}{below[n - 1]}" for n in range(1, 6)]
