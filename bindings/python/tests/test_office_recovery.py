"""Source-derived geometry and level-aware cache checks on generated Office documents."""

import hashlib
import io
import zipfile
from xml.etree import ElementTree as ET

import doctwill
import pytest


def patch(data, part, modify):
    output = io.BytesIO()
    with (
        zipfile.ZipFile(io.BytesIO(data)) as src,
        zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED) as target,
    ):
        for name in src.namelist():
            content = src.read(name)
            target.writestr(name, modify(content) if name == part else content)
    return output.getvalue()


def test_docx_omitted_column_precedes_real_cells(tmp_path):
    docx = pytest.importorskip("docx")
    from docx.oxml import OxmlElement
    from docx.oxml.ns import qn

    doc = docx.Document()
    table = doc.add_table(rows=3, cols=4)
    for index, value in enumerate(("ID", "Company", "Territory", "Price")):
        table.cell(0, index).text = value
    table.cell(1, 1).merge(table.cell(1, 2)).text = "North facility"
    table.cell(1, 3).text = "-74"
    table.cell(2, 0).text = "G-1"
    table.cell(2, 1).text = "South"
    for row, side, count in [(1, "Before", 1), (2, "After", 2)]:
        tr = table.rows[row]._tr
        gap = OxmlElement("w:grid" + side)
        gap.set(qn("w:val"), str(count))
        tr.get_or_add_trPr().append(gap)
        for _ in range(count):
            tr.remove(tr.tc_lst[0 if side == "Before" else -1])
    f = tmp_path / "regional.docx"
    doc.save(f)
    result = doctwill.load(f, include_table_cells=True)
    t = result.tables[0]
    assert t["columns"] == 4
    cells = {(v["row"], v["column"]): v for v in t["cells"]}
    assert cells[2, 2]["text"] == "North facility" and cells[2, 2]["colspan"] == 2
    assert cells[2, 4]["text"] == "-74" and (2, 1) not in cells
    assert cells[3, 2]["text"] == "South"
    assert result.metadata["sha256"] == hashlib.sha256(f.read_bytes()).hexdigest()
    assert "North facility" in result.content and "-74" in result.content
    with pytest.raises(doctwill.LimitError):
        doctwill.load(f, max_cells=2)


def test_docx_list_presentation_is_not_a_sign(tmp_path):
    docx = pytest.importorskip("docx")
    doc = docx.Document()
    table = doc.add_table(rows=1, cols=2)
    table.cell(0, 1).text = "Change"
    cell = table.cell(0, 0)
    for value in ("-17", "12"):
        p = cell.add_paragraph(value)
        numbering = p._p.get_or_add_pPr().get_or_add_numPr()
        numbering.get_or_add_ilvl().val = 0
        numbering.get_or_add_numId().val = 1
    path = tmp_path / "values.docx"
    doc.save(path)
    raw = doctwill.load(path, include_table_cells=True)
    assert raw.tables[0]["cells"][0]["text"].split() == ["-17", "12"]
    assert "-17" in raw.content and "12" in raw.content


def test_incomplete_dimension_and_visible_alias_preserve_source():
    xlsxwriter = pytest.importorskip("xlsxwriter")
    f = io.BytesIO()
    with xlsxwriter.Workbook(f) as wb:
        ws = wb.add_worksheet("Open")
        ws.write("B2", "R-120")
        ws.write("D2", 320)
        ws.write("B3", "hidden row")
        ws.set_row(2, None, None, {"hidden": True})
        hidden = wb.add_worksheet("Hidden")
        hidden.write("A1", "hidden sheet")
        hidden.hide()
    source = f.getvalue()
    content = patch(
        source, "xl/workbook.xml", lambda x: x.replace(b'name="Open"', b'name="Open" state="show"')
    )
    content = patch(content, "xl/worksheets/sheet1.xml", lambda x: x.replace(b'ref="B2:D3"', b'ref="2:3"'))
    doc = doctwill.load_bytes("metadata.xlsx", content)
    assert doc.metadata["worksheet_metadata_repaired"] and doc.warnings
    assert "320" in doc.content and "R-120" in doc.content
    assert "hidden sheet" not in doc.content and "hidden row" not in doc.content
    assert doc.metadata["sha256"] == hashlib.sha256(content).hexdigest()
    broken = patch(content, "xl/workbook.xml", lambda x: x.replace(b'state="show"', b'state="private"'))
    doc = doctwill.load_bytes("unknown.xlsx", broken)
    # Nothing says that the sheet shows, so it counts as hidden. The file is read all the same.
    assert "320" not in doc.content and "R-120" not in doc.content
    assert doc.metadata["incomplete"] and any("whether it shows" in warning for warning in doc.warnings)
    assert not doctwill.load_bytes("original.xlsx", source).metadata.get("worksheet_metadata_repaired")


def test_repeated_category_indices_and_sparse_axis_keep_their_level(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    f = io.BytesIO()
    with xlsxwriter.Workbook(f) as wb:
        sheet = wb.add_worksheet("Readings")
        sheet.write_row(0, 0, ["Site", "Reading"])
        for i, v in enumerate((1.125, 2.25, 18.75, 3.75), 1):
            sheet.write_row(i, 0, [f"City {i}", v])
        chart = wb.add_chart({"type": "line"})
        chart.add_series({"categories": "=Readings!$A$2:$A$5", "values": "=Readings!$B$2:$B$5"})
        chart.set_title({"name": "Flow"})
        sheet.insert_chart("E2", chart)

    def levels(raw):
        root = ET.fromstring(raw)
        cat = root.find(".//{*}cat")
        ns = cat.tag[:-3]
        cat.clear()
        ref = ET.SubElement(cat, ns + "multiLvlStrRef")
        ET.SubElement(ref, ns + "f").text = "Readings!$A$2:$A$5"
        cache = ET.SubElement(ref, ns + "multiLvlStrCache")
        for level in [[(0, "001"), (2, "Kyoto")], [(0, "East"), (1, "South"), (2, "West")], [(0, "Asia")]]:
            group = ET.SubElement(cache, ns + "lvl")
            for i, label in level:
                pt = ET.SubElement(group, ns + "pt", idx=str(i))
                ET.SubElement(pt, ns + "v").text = label
        root.find(".//{*}val/{*}numRef/{*}numCache/{*}pt/{*}v").text = "1.1250000000000001"
        return ET.tostring(root)

    path = tmp_path / "chart.xlsx"
    path.write_bytes(patch(f.getvalue(), "xl/charts/chart1.xml", levels))
    with doctwill.read_workbook(path) as book:
        chart = book.sheets[0].charts[0]
        series = chart.series[0]
        assert series.category_levels == (
            ((0, "001"), (2, "Kyoto")),
            ((0, "East"), (1, "South"), (2, "West")),
            ((0, "Asia"),),
        )
        assert series.categories[1] is None and series.categories[2] == "Kyoto"
        assert series.value_literals[0] == "1.1250000000000001"
        assert series.values[-1] == 3.75
        rendered = doctwill.render_for_model(book)
        assert "Asia › East › 001" in rendered and "West › Kyoto" in rendered and "3.75" in rendered
    with zipfile.ZipFile(path) as z:
        start = ET.fromstring(z.read("xl/drawings/drawing1.xml")).find(".//{*}twoCellAnchor")
        from openpyxl.utils import get_column_letter

        target = start.find("{*}to")
        expected = get_column_letter(int(target.findtext("{*}col")) + 1) + str(
            int(target.findtext("{*}row")) + 1
        )
    graph = doctwill.read_layout(path)
    node = next(b for b in graph.blocks if b.kind == "chart")
    assert node.source == {"sheet": "Readings", "cell": "E2", "to_cell": expected}
    assert node.attributes["cached_counts"] == [{"category_levels": [2, 3, 1], "values": 4}]
    assert {e["range"] for e in graph.relations if e["type"] == "plots"} == {"$A$2:$A$5", "$B$2:$B$5"}


@pytest.mark.parametrize("supported", [False, True])
def test_alternate_content_uses_one_available_picture_only(tmp_path, supported):
    import copy

    xlsxwriter = pytest.importorskip("xlsxwriter")
    from PIL import Image

    image = io.BytesIO()
    Image.new("RGB", (100, 48), (28, 80, 124)).save(image, "PNG")
    source = io.BytesIO()
    with xlsxwriter.Workbook(source) as b:
        sheet = b.add_worksheet("Sheet")
        sheet.insert_image("D12", "picture.png", {"image_data": image, "description": "Outer casing"})

    def alternate(raw):
        root = ET.fromstring(raw)
        anchor = root.find("{*}twoCellAnchor")
        picture = anchor.find("{*}pic")
        anchor.remove(picture)
        ns = "{http://schemas.openxmlformats.org/markup-compatibility/2006}"
        alt = ET.SubElement(anchor, ns + "AlternateContent")
        choice = ET.SubElement(alt, ns + "Choice", Requires="custom")
        if supported:
            choice.append(copy.deepcopy(picture))
        else:
            ET.SubElement(choice, "{urn:test}contentPart")
        ET.SubElement(alt, ns + "Fallback").append(picture)
        ET.register_namespace("r", "http://schemas.openxmlformats.org/officeDocument/2006/relationships")
        return ET.tostring(root)

    f = tmp_path / "alternate.xlsx"
    f.write_bytes(patch(source.getvalue(), "xl/drawings/drawing1.xml", alternate))
    with doctwill.read_workbook(f) as book:
        (item,) = book.sheets[0].images
        assert item.is_fallback is not supported
        assert item.description == "Outer casing"
        assert item.read() == image.getvalue()
    g = doctwill.read_layout(f)
    (node,) = [b for b in g.blocks if b.kind == "image"]
    assert node.attributes["is_fallback"] is not supported
    assert node.source["cell"] == item.from_cell == "D12"
    assert node.source["to_cell"] == item.to_cell
