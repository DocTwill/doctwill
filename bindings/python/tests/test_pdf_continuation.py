"""Generated PDF continuations, first-row provenance, and unrelated neighbor controls."""

import doctwill
import pytest


def report(path, pages):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    from reportlab.lib import colors
    from reportlab.platypus import Table, TableStyle

    for i, (caption, header, widths) in enumerate(pages):
        if caption:
            canvas.drawString(52, 742, caption)
        if widths:
            values = [[f"LN{i}R{n}", str(n + 3), str(6 * n)] for n in range(6)]
            table = Table(([header] if header else []) + values, colWidths=widths, rowHeights=23)
            table.setStyle(TableStyle([("GRID", (0, 0), (-1, -1), 0.8, colors.black)]))
            table.wrap(465, 675)
            table.drawOn(canvas, 52, 490)
        canvas.showPage()
    canvas.save()


HEADER = ["Line", "Quantity", "Rate"]
WIDTHS = [120, 80, 85]


def test_pdf_continuation_preserves_physical_coordinates_and_all_rows(tmp_path):
    path = tmp_path / "ledger.pdf"
    report(
        path,
        [
            ("Table 21 Inventory", HEADER, WIDTHS),
            ("Table 21 (cont.)", None, WIDTHS),
            (None, None, WIDTHS),
            ("Section 8 Shipping", HEADER, WIDTHS),
        ],
    )
    doc = doctwill.load(path, include_table_cells=True)
    links = doc.metadata["table_continuations"]
    assert [(m["page"], m["header_page"]) for m in links] == [(2, 1), (3, 1)]
    for i in (1, 2):
        t = doc.tables[i]
        assert t["source"]["page"] == i + 1
        assert t["rows"] == 6 and t["headers"] == HEADER
        assert [(v["row"], v["text"]) for v in t["cells"] if v["column"] == 1] == [
            (n + 1, f"LN{i}R{n}") for n in range(6)
        ]
    for graph in [doctwill.read_layout(path), doctwill.read_agent(path).graph]:
        nodes = {b.id: b for b in graph.blocks}
        assert [
            (nodes[r["source"]].source["page"], nodes[r["target"]].source["page"])
            for r in graph.relations
            if r["type"] == "continues"
        ] == [(2, 1), (3, 2)]
        chunks = graph.chunks(130, graph_aided=True)
        for n in range(6):
            (hit,) = [c for c in chunks if f"LN1R{n}" in c.text]
            assert hit.sources[0]["page"] == 2 and hit.sources[0]["header_page"] == 1
            assert "Rate" in hit.text and "LN0" not in hit.text
            assert len(hit.text) <= 130


@pytest.mark.parametrize(
    "other",
    [
        [("Chapter 2 New report", None, WIDTHS)],
        [("Table 4 (continued)", None, WIDTHS)],
        [(None, None, None), ("Table 3 (continued)", None, WIDTHS)],
        [(None, None, [120, 92, 73])],
    ],
)
def test_no_header_leak_on_number_scope_page_or_geometry_change(tmp_path, other):
    path = tmp_path / "separate.pdf"
    report(path, [("Table 3 Costs", HEADER, WIDTHS), *other])
    doc = doctwill.load(path)
    assert not doc.metadata.get("table_continuations")
    assert doc.tables[-1]["headers"] != HEADER
    assert not any(r["type"] == "continues" for r in doctwill.read_layout(path).relations)


def test_explicit_continuation_with_resized_columns_never_transfers_values(tmp_path):
    path = tmp_path / "resized.pdf"
    report(path, [("Table 3 Costs", HEADER, WIDTHS), ("Table 3 (continued)", None, [120, 92, 73])])
    doc = doctwill.load(path)
    assert not doc.metadata.get("table_continuations")
    assert doc.tables[-1]["headers"] != HEADER
    assert any(
        e["type"] == "continues" and e["signal"] == "numbered_caption"
        for e in doctwill.read_layout(path).relations
    )


def test_numbered_fragment_keeps_its_original_content_and_coordinates():
    from doctwill._pdf_tables import connect
    from doctwill.layout import DocumentGraph

    graph = DocumentGraph("example.pdf", "digest")
    parts = []
    for page, caption in [(1, "Table S4 Fees"), (2, "Table S4 (continued)")]:
        graph.add("caption", caption, {"page": page})
        parts.append(graph.add("normal", "Location", {"page": page, "bbox_pt": [19, 22, 30, 40]}))
        graph.add("normal", "Price", {"page": page})
        graph.add("normal", "Toronto 10.45", {"page": page})
    graph.add("caption", "Table S4 (continued)", {"page": 3})
    original = [(b.text, dict(b.source)) for b in graph.blocks]
    connect(graph, ())
    assert [(e["source"], e["target"]) for e in graph.relations] == [(parts[1], parts[0])]
    assert [(b.text, b.source) for b in graph.blocks] == original
    assert [b.id for b in graph.blocks if b.kind == "table"] == parts
    for b in graph.blocks:
        if b.id in parts:
            assert b.attributes == {"table_fragment": True, "original_kind": "normal"}


@pytest.mark.parametrize("heading", [None, "Chapter 15 Freight"])
def test_repeated_column_starts_need_uninterrupted_flow(tmp_path, heading):
    path = tmp_path / "borderless.pdf"
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    for page, y in [(1, 160), (2, 704)]:
        if page == 2 and heading:
            canvas.drawString(42, 746, heading)
        for n in range(6):
            for x, value in [(42, f"Site-{page}-{n}"), (182, str(12 + n)), (295, str(90 + n))]:
                canvas.drawString(x, y - 18 * n, value)
        canvas.showPage()
    canvas.save()
    graph = doctwill.read_layout(path)
    signals = [e["signal"] for e in graph.relations if e["type"] == "continues"]
    assert signals == ([] if heading else ["aligned_columns"])
