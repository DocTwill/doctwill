"""Test document invariants, not the downloadable benchmark corpus."""

import json
import zipfile

import doctwill
import pytest


def test_financial_table_groups_and_sections(tmp_path):
    path = tmp_path / "annual.XHTML"
    path.write_text(
        """
    <h1>Balance sheet</h1>Amounts before adjustments
    <table><caption>Cost (USD)</caption><thead>
    <tr><th rowspan=2>Depot<th colspan=2>2023<th colspan=2>2024
    <tr><th>Net<th>Tax<th>Net<th>Tax</thead>
    <tbody><tr><td rowspan=0>東區<td>522<td>32<td>(17)<td>0.17%
    <tr><td>854<td>92<td>(13)<td>0.42%</tbody>
    <tbody><tr><td>South<td>201<td>5<td>542<td>0.05%</tbody></table>
    <p>Audited.</p>""",
        encoding="utf8",
    )
    d = doctwill.load(path, include_table_cells=True)
    (table,) = d.tables
    assert (table["rows"], table["columns"]) == (5, 5)
    assert any(c["text"] == "東區" and c["rowspan"] == 2 for c in table["cells"])
    assert d.content.index("adjustments") < d.content.index("0.42%") < d.content.index("Audited")
    assert any("2024 / Tax" in c["text"] and "0.42%" in c["text"] for c in d.passages(230))
    g = doctwill.read_layout(path)
    for measure, budget in [(len, 120), (lambda s: len(s.encode()), 155)]:
        cs = g.chunks(budget, measure=measure)
        assert all(measure(c.text) <= budget and c.sources for c in cs)
        (part,) = [c for c in cs if "0.42%" in c.text]
        assert all(t in part.text for t in ("USD", "2024 / Tax", "東區"))
        assert part.rows[0] <= 4 <= part.rows[1]
        # The label of two rows stands beside the second one, too.
        (row,) = [line for line in part.text.splitlines() if "0.42%" in line]
        assert row.startswith("| 東區 |")
        assert any(r["type"] == "caption" for r in g.relations)


def test_nested_tables_and_presentation_wrappers(tmp_path):
    p = tmp_path / "notice.htm"
    p.write_text("""<table role="presentation"><tr><td>Memo
    <table><tr><td>quoted &amp; billed<table><tr><td colspan=2>SKU|14</td></tr>
    <tr><td>A<br>B</td><td>4 &lt; 5</td></tr><tr><td>C</td><td>6</td></tr></table></td><td hidden>skip</td>
    <td>paid</td></tr></table>
    </td></tr></table>""")
    d = doctwill.load(p, include_table_cells=True)
    assert len(d.tables) == 2
    assert d.tables[1]["parent_cell"] == {"table_index": 0, "row": 1, "column": 1}
    assert d.content.count("SKU|14") == 1 and "skip" not in d.content
    assert d.tables[1]["cells"][1]["text"] == "A\nB"
    assert ">4 < 5</t" in d.content and "| quoted & billed | paid |" in d.content
    assert any(r["type"] == "inside" for r in doctwill.read_layout(p).relations)


def test_limits_and_xml_entities():
    with pytest.raises(doctwill.LimitError):
        doctwill.load_bytes(
            "grid.html", b'<table><tr><td colspan="3000">Stock</td><td>4</td></tr></table>', max_cells=120
        )
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("unsafe.xml", b'<!DOCTYPE data [<!ENTITY other "ignored">]><data>&other;</data>')
    body = "Cash: £12".encode("utf-16")
    assert "£12" in doctwill.load_bytes("cash.htm", body).content
    assert (
        "Cash"
        in doctwill.load_bytes(
            "mail.eml",
            b"Subject: Team\r\nContent-Type: text/html\r\n\r\n<table><tr><td>Cash</td></tr></table>",
        ).content
    )


def test_namespaced_cals_math_and_claim_scope(tmp_path):
    p = tmp_path / "filing.xml"
    p.write_text("""<!DOCTYPE filing SYSTEM "offline.dtd" [ ]>
    <filing xmlns:m="urn:math"><claims><claim num="007"><claim-text>
    C<sub>2</sub>H<sub>4</sub> at <m:msup><m:mi>x</m:mi><m:mn>2</m:mn></m:msup>
    </claim-text></claim><claim num="008"><claim-text>Second arrangement</claim-text></claim></claims>
    <table><title>Dimensions</title><tgroup cols="3">
    <colspec colname="L"/><colspec colname="M"/><colspec colname="R"/>
    <spanspec spanname="wide" namest="M" nameend="R"/>
    <tbody><row><entry morerows="1">Line</entry><entry spanname="wide">Limits</entry></row>
    <row><entry>0.006</entry><entry>0.009</entry></row></tbody></tgroup></table></filing>""")
    doc = doctwill.load(p)
    assert "C<sub>2</sub>H<sub>4</sub>" in doc.content and "x^{2}" in doc.content
    assert len(doc.tables[0]["merges"]) == 2
    chunks = doctwill.read_layout(p).chunks(150)
    (selected,) = [c for c in chunks if "arrangement" in c.text]
    assert "008" in selected.text and "007" not in selected.text


def test_cross_sheet_names_and_ambiguous_targets(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    p = tmp_path / "warehouse.xlsm"
    with xlsxwriter.Workbook(p) as book:
        for name, v in [
            ("Factory A", 13),
            ("Archive", 998),
            ("Factory B", 21),
            ("Order's log", 81),
            ("Summary", 105),
        ]:
            sheet = book.add_worksheet(name)
            sheet.write_row("A1", ["SKU", "Qty", "Total"])
            sheet.write_row("A2", ["000049", v, 0])
            sheet.write_row("A3", ["000085", 222, 0])
            if name == "Archive":
                sheet.hide()
            if name.startswith("Factory"):
                book.define_name(f"'{name}'!Sales", f"='{name}'!$B$2")
                sheet.write_formula("C2", "=Sales*3", None, v * 3)
            if name == "Summary":
                sheet.write_formula("C2", "='Order''s log'!B2+'Factory B'!B2", None, 102)
                sheet.write_formula("C3", "=INDIRECT(A3)", None, 777)
                sheet.insert_button("E3", {"caption": "Send order", "macro": "SubmitOrder"})
    assert "workflows" not in doctwill.load(p).metadata
    graph = doctwill.read_layout(p, include_workflows=True)
    assert not any(n.source.get("sheet") == "Archive" for n in graph.blocks)
    assert any("SubmitOrder" in w for w in graph.warnings)
    assert any(b.kind == "control" and b.source["sheet"] == "Summary" for b in graph.blocks)
    cs = graph.chunks(256, pack_rows=False)
    for sheet in ["Factory A", "Factory B"]:
        (chunk,) = [c for c in cs if f"{sheet}!C2" in c.text]
        assert f"{sheet}!$B$2" in chunk.text
    (hit,) = [c for c in cs if "Summary!C2" in c.text]
    ctx = graph.context(cs, hit.index, 800, follow_links=2)
    text = "\n\n".join(c.text for c in ctx)
    assert "Qty: 81" in text and "Qty: 21" in text and "Qty: 13" not in text
    assert len(text) <= 800 and "998" not in text
    assert len({c.index for c in ctx}) == len(ctx)
    assert json.dumps(graph.to_dict())
    with zipfile.ZipFile(p, "a") as archive:
        archive.writestr("xl/vbaProject.bin", b"truncated")
    bad = doctwill.load(p, include_workflows=True)
    assert bad.metadata["workflows"]["vba"] == "unreadable" and "000049" in bad.content


def test_dxf_instance_scope_and_visibility(tmp_path):
    path = tmp_path / "engineering.dxf"
    records = [
        (0, "SECTION"),
        (2, "HEADER"),
        (9, "$INSUNITS"),
        (70, 4),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
    ]
    for n, material in enumerate(["Aluminium", "Copper"]):
        records.extend(
            [
                (0, "INSERT"),
                (2, "BRACKET"),
                (8, "Production"),
                (5, str(n + 20)),
                (66, 1),
                (0, "ATTRIB"),
                (2, "Part"),
                (1, f"Rev-{n}"),
                (0, "ATTRIB"),
                (2, "Alloy"),
                (1, material),
                (0, "ATTRIB"),
                (70, 1),
                (2, "Draft"),
                (1, "Discarded"),
                (0, "SEQEND"),
            ]
        )
    records.extend(
        [
            (0, "MTEXT"),
            (410, "Detail"),
            (8, "Quality"),
            (3, "ISO "),
            (1, r"%%c25\P%%p0.1"),
            (0, "ENDSEC"),
            (0, "EOF"),
        ]
    )
    path.write_text("".join(f"{key}\n{value}\n" for key, value in records))
    doc = doctwill.load(path)
    assert doc.metadata["cad_units"] == "mm" and "Discarded" not in doc.content
    assert "ISO ⌀25\n±0.1" in doc.content
    cs = doctwill.read_layout(path).chunks(156)
    # The values of one placement are one text under the block name, which no
    # chunk parts; the other placement at the same spot keeps its own.
    (hit,) = [c for c in cs if "Part = Rev-0" in c.text]
    assert "Block BRACKET\nPart = Rev-0\nAlloy = Aluminium" in hit.text
    (other,) = [c for c in cs if "Part = Rev-1" in c.text]
    assert "Block BRACKET\nPart = Rev-1\nAlloy = Copper" in other.text
    # A packet with evidence from both placements is not called a single one.
    packets = list(doctwill.read_agent(path).chunks())
    mixed = [p for p in packets if len({e.get("insert") for e in p["evidence"]} - {None}) > 1]
    assert mixed and all("scope" not in (p.get("drawing") or {}) for p in mixed)
    with pytest.raises(doctwill.UnsupportedFormatError):
        doctwill.load_bytes("binary.dxf", b"AutoCAD Binary DXF\r\n\x1a\0")


def test_physical_layout_keeps_irregular_coordinates(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    p = tmp_path / "forms.xlsx"
    with xlsxwriter.Workbook(p) as wb:
        ws = wb.add_worksheet("Plant 4")
        ws.write("B2", "Packing slip")
        ws.write("H2", 1750)
        ws.write("B3", "Packing slip (void)")
        ws.set_row(2, None, None, {"hidden": True})
        ws.merge_range("B6:D7", "Lot 0021")
        ws.write("C7", "Stale")
        ws.write("H7", "Released")
        ws.write("G7", "private")
        ws.set_column("G:G", None, None, {"hidden": True})
    g = doctwill.read_layout(p, sheet_mode="physical")
    chunks = g.chunks(128)
    assert any("B2=Packing slip" in c.text and "H2=1750" in c.text for c in chunks)
    all_text = " ".join(c.text for c in chunks)
    assert all(x not in all_text for x in ("private", "Stale", "void"))
    assert "B6=Lot 0021" in all_text and "H7=Released" in all_text
    assert all(c.sources and len(c.text) <= 128 for c in chunks)


def test_orphaned_sheets_are_never_guessed(tmp_path):
    from xml.etree import ElementTree as et

    xlsxwriter = pytest.importorskip("xlsxwriter")
    original = tmp_path / "source.xlsx"
    with xlsxwriter.Workbook(original) as book:
        sheet = book.add_worksheet("Supplier")
        sheet.write("A1", "Visible item")
        book.add_worksheet("Private").hide()
    for bad in ("visible", "hidden"):
        target = tmp_path / f"{bad}.xlsx"
        with zipfile.ZipFile(original) as src, zipfile.ZipFile(target, "w") as dst:
            for filename in src.namelist():
                data = src.read(filename)
                if filename == "xl/workbook.xml":
                    wb = et.fromstring(data)
                    node = wb.findall(".//{*}sheet")[int(bad == "hidden")]
                    key = next(k for k in node.attrib if k.endswith("}id"))
                    data = data.replace(f'r:id="{node.attrib[key]}"'.encode(), b'r:id=""')
                dst.writestr(filename, data)
        if bad == "visible":
            with pytest.raises(doctwill.DocumentError):
                doctwill.load(target)
        else:
            doc = doctwill.load(target)
            assert "Visible item" in doc.content and doc.metadata["incomplete"]
            assert doc.warnings and doc.metadata["sheet_names"] == ["Supplier"]
