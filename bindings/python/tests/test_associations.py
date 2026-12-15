"""Independent worksheet labels and guard cases for the deterministic projection."""

import inspect
import json

import doctwill
import pytest

xlsxwriter = pytest.importorskip("xlsxwriter")


def test_graph_has_no_remote_selector():
    g = doctwill.DocumentGraph("book", "local")
    assert not hasattr(g, "outline_candidates")
    for f in (
        g.outline,
        g.chunks,
        doctwill.AgentDocument.to_dict,
        doctwill.AgentDocument.chunks,
        doctwill.iter_contextual_records,
    ):
        assert "headings" not in inspect.signature(f).parameters
    with pytest.raises(TypeError):
        doctwill.Loader(judge=object())


def test_declared_lookup_preserves_composite_key_and_refuses_ambiguous_rows(tmp_path):
    path = tmp_path / "cross.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sales = book.add_worksheet("Sales")
        refs = book.add_worksheet("Price list")
        sales.write_row(0, 0, ["Site", "SKU", "Quantity"])
        refs.write_row(0, 0, ["Plant", "Part", "Price", "Internal"])
        for i, (site, sku) in enumerate(
            [
                ("US", "008"),
                ("CA", "008"),
                ("US", "011"),
                ("US", "012"),
                ("CA", "013"),
                ("CA", 13),
                ("US", None),
            ],
            1,
        ):
            sales.write_row(i, 0, [site, sku, 10 + i])
        for i, (site, sku, v) in enumerate(
            [
                ("CA", "008", 18),
                ("US", "008", 81),
                ("US", "011", 17),
                ("US", "011", 19),
                ("CA", "013", 20),
                ("US", "012", 55),
            ],
            1,
        ):
            refs.write_row(i, 0, [site, sku, v, "private"])
        refs.set_row(6, None, None, {"hidden": True})
    doc = doctwill.read_agent(path)
    g = doc.graph
    opts = {"keys": {"Site": "Plant", "SKU": "Part"}, "fields": ["Price"]}
    stats = g.link_records("Sales", "Price list", **opts)
    assert stats == {"linked": 3, "missing": 2, "ambiguous": 1, "invalid": 1}
    n = len(g.relations)
    assert g.link_records("Sales", "Price list", **opts) == stats and len(g.relations) == n
    packets = [p for p in doc.chunks(graph_aided=True, category="data") if p["data"]["sheet"] == "Sales"]
    links = [[r for r in p["context_nodes"] if r["signal"] == "lookup"] for p in packets]
    assert [[v["value"] for v in part] for part in links] == [["81"], ["18"], [], [], ["20"], [], []]
    assert links[0][0]["source"] == {"sheet": "Price list", "cell": "C3"}
    assert links[0][0]["key_cells"] == ["A2", "B2"]
    assert links[0][0]["target_keys"] == ["A3", "B3"]
    assert "private" not in json.dumps(packets)
    assert {n["id"] for n in doc.to_dict(graph_aided=True)["layout"]["nodes"]} >= {
        n["id"] for r in links for n in r
    }
    with pytest.raises(ValueError):
        g.link_records("Sales", "Price list", keys={"Unknown": "Part"}, fields=["Price"])


def test_structured_worksheet_references_and_hidden_inputs(tmp_path):
    f = tmp_path / "lines.xlsx"
    with xlsxwriter.Workbook(f) as book:
        s = book.add_worksheet("Line items")
        s.add_table(
            "A1:D4",
            {
                "name": "Parts",
                "columns": [{"header": k} for k in ("SKU", "Qty", "Cost", "Extended")],
                "data": [["X", 3, 12, None], ["Y", 6, 21, None], ["Z", 2, 31, None]],
            },
        )
        s.write_formula("D2", "=[@Qty]*Parts[[#This Row],[Cost]]", None, 36)
        s.write_formula("D3", "=Parts[@Cost]*[@Qty]", None, 126)
        summary = book.add_worksheet("Summary")
        summary.write_row(0, 0, ["Name", "Value"])
        for i, formula in enumerate(
            (
                "=SUM(Parts[Cost])",
                "='Line items'!$D$2",
                "=INDIRECT(A2)",
                "=SUM(Parts[NoSuchColumn])",
                "='[outside.xlsx]Line items'!B2",
            ),
            1,
        ):
            summary.write(i, 0, f"Line {i}")
            summary.write_formula(i, 1, formula, None, 12)
        s.set_row(3, None, None, {"hidden": True})
    graph = doctwill.read_layout(f)
    check = {(e["cell"], e["range"]) for e in graph.relations if e["type"] == "depends_on"}
    assert check == {("D2", "B2"), ("D2", "C2"), ("D3", "B3"), ("D3", "C3"), ("B3", "$D$2")}
    got = {
        r["source"]["cell"]: (r["value"], r["field"], r["value_source"])
        for c in graph.chunks(400, graph_aided=True, pack_rows=False)
        for r in c.context_nodes
        if r["signal"] == "depends_on"
    }
    assert got["C2"] == ("12", "Cost", "literal") and got["D2"] == ("36", "Extended", "cached")


def test_fragment_cannot_inherit_a_sibling_formula(tmp_path):
    f = tmp_path / "wide.xlsx"
    with xlsxwriter.Workbook(f) as book:
        w = book.add_worksheet("Data")
        w.write_row("A1", ["ID", "Input", "Calculated fee", "Description", "Final balance"])
        for i in range(2, 5):
            w.write_row(f"A{i}", [f"Part-{i}", i])
            w.write_formula(f"C{i}", f"=B{i}*2", None, i * 2)
            w.write(f"D{i}", "detail " * 45)
            w.write_formula(f"E{i}", f"=C{i}*3", None, i * 6)
    g = doctwill.read_layout(f)
    found = set()
    for c in g.chunks(82, graph_aided=True):
        for r in c.context_nodes:
            if r["signal"] == "depends_on":
                assert r["cell"][0] in c.sources[0]["columns"]
                found.add(r["cell"])
    assert found == {"C2", "E2", "C3", "E3", "C4", "E4"}


def test_shared_formula_follower_uses_its_own_row_and_absolute_column(tmp_path):
    import zipfile
    from xml.etree import ElementTree as ET

    src = tmp_path / "original.xlsx"
    f = tmp_path / "shared.xlsx"
    with xlsxwriter.Workbook(src) as book:
        sheet = book.add_worksheet("Site")
        sheet.write_row(0, 0, ["ID", "Count", "Replica"])
        for i in range(2, 5):
            sheet.write_row(i - 1, 0, [f"Key {i}", i * 8])
            sheet.write_formula(i - 1, 2, f"=$B{i}", None, i * 8)
    with zipfile.ZipFile(src) as org, zipfile.ZipFile(f, "w") as dst:
        for name in org.namelist():
            data = org.read(name)
            if name == "xl/worksheets/sheet1.xml":
                tree = ET.fromstring(data)
                for i, formula in enumerate(tree.iterfind(".//{*}f")):
                    formula.attrib.update(t="shared", si="7")
                    if i == 0:
                        formula.set("ref", "C2:C4")
                    else:
                        formula.text = None
                data = ET.tostring(tree)
            dst.writestr(name, data)
    doc = doctwill.read_agent(f)
    inputs = {
        ref["cell"]: (ref["source"]["cell"], ref["value"])
        for p in doc.chunks(graph_aided=True)
        for ref in p["context_nodes"]
        if ref["signal"] == "depends_on"
    }
    assert inputs == {f"C{i}": (f"B{i}", str(i * 8)) for i in range(2, 5)}


def test_physical_packet_carries_repeated_identity_across_column_splits(tmp_path):
    path = tmp_path / "records.xlsx"
    with xlsxwriter.Workbook(path) as wb:
        s = wb.add_worksheet("Schedule")
        s.write_row("A1", ["ID", "Memo", "Field"])
        s.write_row("A2", ["T-008", "memo " * 55, "Production start"])
    doc = doctwill.read_agent(path, sheet_mode="physical")
    for flag in (False, True):
        packets = list(doc.chunks(max_size=2048, max_text_size=90, graph_aided=flag))
        target = next(p for p in packets if "Production start" in p["text"])
        assert "T-008" in target["text"]
        assert target["data"]["identity"] == {"cell": "A2", "value": "T-008"}
        assert target["evidence"][0]["identity_cell"] == "A2"
        assert [c["cell"] for c in target["data"]["cells"]] == ["C2"]
        assert len(target["text"]) <= 90
        if flag:
            assert "T-008" not in target["index_text"]
            assert "Production start" in target["index_text"]
