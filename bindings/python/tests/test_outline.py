"""Source scope, external hints and evidence preservation for graph-aided projection."""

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


def test_constrained_proposals_and_sibling_conflicts():
    g = doctwill.DocumentGraph("spec.pdf", "d")
    h = g.add("normal", "**Installation**", {"page": 1})
    body = g.add("normal", "Use a torque wrench.", {"page": 2})
    other = g.add("normal", "**Inspection**", {"page": 2})
    g.add("normal", "Recheck alignment.", {"page": 3})
    headings = [{"id": other, "level": 1}, {"id": h, "level": 1}]
    assert [r["id"] for r in g.outline_candidates()] == [h, other]
    chunks = g.chunks(150, headings=headings, index_titles=True)
    assert chunks[1].section_path == ()  # one chunk straddles the two topics
    assert chunks[-1].section_path == (other,)
    assert "Installation" not in chunks[-1].index_text
    assert [q["id"] for q in g.outline(headings=headings)] == [h, other]
    for bad in [
        [{"id": body, "level": 2}],
        [{"id": "other:b1", "level": 1}],
        [{"id": h, "level": True}],
        [{"id": h, "level": 7}],
        headings + headings,
        [{"id": h, "level": 1, "title": "invented"}],
    ]:
        with pytest.raises(ValueError):
            g.chunks(150, headings=bad)


def test_native_anchors_survive_abstention_and_areas_do_not_leak():
    g = doctwill.DocumentGraph("spec.pptx", "deck")
    h = g.add("heading", "Key dates", {"slide": 1})
    g.add("normal", "Stage A", {"slide": 1}, h)
    g.add("normal", "Stage B", {"slide": 2})
    c = g.chunks(256, headings=[])
    assert c[0].section_path == (h,)
    assert c[-1].section_path == ()
    assert all(r["source"].get("slide") == 2 for r in c[-1].context_nodes)
    assert g.outline_candidates() == []


def test_unstructured_source_falls_back_without_fake_section(tmp_path):
    f = tmp_path / "events.jsonl"
    f.write_text('{"stock":"00091","cost":50}\n{"stock":"00099","cost":30}\n')
    g = doctwill.read_layout(f)
    assert g.outline()[0]["signal"] == "source"
    records = list(doctwill.iter_contextual_records(g, graph_aided=True))
    assert len(records) == 2
    assert all(r.chunk.index_text == r.chunk.text for r in records)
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
    assert "220–250" in c["text"] and c["text"] == c["index_text"]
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
    assert all(c["title"] != "Part 726" for c in graph.outline_candidates())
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
    with pytest.raises(doctwill.LimitError):
        doctwill.load(f, max_blocks=2)
