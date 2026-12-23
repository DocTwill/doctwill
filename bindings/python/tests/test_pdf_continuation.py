"""Generated PDF continuations, first-row provenance, and unrelated neighbor controls."""

from collections import Counter
from types import SimpleNamespace
from xml.etree import ElementTree

import doctwill
import pytest
from doctwill import structure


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
    # Each part shows the names first, and only they are a header.
    root = ElementTree.fromstring(doctwill.convert(path, to="xml").encode())
    for table in list(root.iter("table"))[:3]:
        rows = [([cell.text for cell in row], row.get("header")) for row in table]
        assert rows[0] == (HEADER, "true") and len(rows) == 7
        assert not any(header for _, header in rows[1:])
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
        chunks = graph.chunks(144, graph_aided=True)
        for n in range(6):
            (hit,) = [c for c in chunks if f"LN1R{n}" in c.text]
            assert hit.sources[0]["page"] == 2 and hit.sources[0]["header_page"] == 1
            assert "Rate" in hit.text and "LN0" not in hit.text
            assert len(hit.text) <= 144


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


def test_a_later_part_of_a_table_names_the_columns_of_the_part_that_it_continues(tmp_path):
    # The context of a later part carries the line that names the columns of the first part, also two pages on,
    # so that the search units of its rows can repeat it. A table with a header of its own takes nothing.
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
    names = {}
    # Small passages, so that no two parts share one.
    for doc in doctwill.ingest(path, chunk_size=192):
        for _, packet in doc.records():
            for ref in packet.get("context_nodes") or ():
                if ref.get("signal") == "continues":
                    names[next(f"LN{i}" for i in range(4) if f"LN{i}R0" in packet["text"])] = ref.get("names")
    assert names == {"LN1": "| Line | Quantity | Rate |", "LN2": "| Line | Quantity | Rate |"}


def test_only_the_names_of_an_earlier_page_have_the_line_of_a_header_below_them(tmp_path):
    # Markdown has no table without a header, so in the text of a file the first row of a later part has that line
    # below it. In a passage the names of the first part stand above, and it would stand between two rows.
    path = tmp_path / "machines.pdf"
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792))
    from reportlab.lib import colors
    from reportlab.platypus import Table, TableStyle

    for page in range(3):
        rows = [["ROWAN", "COPIER", f"M{page}{n} and N{page}{n}"] for n in range(30)]
        names = [["Maker", "Machine", "Model"]] if page == 0 else []
        table = Table(names + rows, colWidths=[120, 80, 120], rowHeights=20)
        table.setStyle(TableStyle([("GRID", (0, 0), (-1, -1), 0.8, colors.black)]))
        table.wrap(465, 675)
        table.drawOn(canvas, 52, 720 - 20 * len(names + rows))
        canvas.showPage()
    canvas.save()
    assert "\n\n| ROWAN | COPIER | M10 and N10 |\n| --- | --- | --- |\n" in doctwill.load(path).content
    (doc,) = doctwill.ingest(path)
    shown = [
        text for packet in doc.chunks for text in (packet["text"], *(u["excerpt"] for u in packet.units))
    ]
    for page in (1, 2):
        first, second = (f"| ROWAN | COPIER | M{page}{n} and N{page}{n} |" for n in (0, 1))
        texts = [text for text in shown if first in text]
        assert texts
        for text in texts:
            assert f"| Maker | Machine | Model |\n| --- | --- | --- |\n{first}\n{second}" in text


def test_a_table_over_many_pages_reads_each_of_its_parts_once():
    # A Swedish ledger that goes on over 2,000 pages: every later part names the columns of the first page, and
    # finding them reads each part once, not once for every part after it. A second table without names over three
    # pages, and a link that turns back on itself, take no names and end.
    reads = Counter()

    class Part:
        kind = "table"

        def __init__(self, key, page, text):
            self.id, self.source, self.body, self.attributes = key, {"page": page}, text, {}

        @property
        def text(self):
            reads[self.id] += 1
            return self.body

    rows = "\n".join(f"| R{n} | {n} | {2 * n} |" for n in range(5))
    parts = [Part("t0", 1, "| Rad | Antal | Pris |\n| --- | --- | --- |\n" + rows)]
    parts += [Part(f"t{n}", n + 1, rows) for n in range(1, 2000)]
    parts += [Part(f"u{n}", 2001 + n, rows) for n in range(3)] + [
        Part("v0", 3000, rows),
        Part("v1", 3001, rows),
    ]
    relations = [{"type": "continues", "source": f"t{n}", "target": f"t{n - 1}"} for n in range(1, 2000)]
    relations += [{"type": "continues", "source": f"u{n}", "target": f"u{n - 1}"} for n in (1, 2)]
    relations += [{"type": "continues", "source": a, "target": b} for a, b in (("v0", "v1"), ("v1", "v0"))]
    links = structure._link_index(SimpleNamespace(relations=relations), {p.id: p for p in parts})
    assert {links[f"t{n}"][0]["names"] for n in range(1, 2000)} == {"| Rad | Antal | Pris |"}
    assert all("names" not in links[k][0] for k in ("u1", "u2", "v0", "v1"))
    assert max(reads.values()) == 1
