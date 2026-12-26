"""Visible text must reach a passage, hidden text must reach neither evidence nor its index."""

import html
import io
import json
import re
import struct
import zipfile
from collections import Counter

import doctwill
import pytest
from test_charts import embedded_rows_hidden, word_charts
from test_hidden_pictures import compound_file, padded, ppt_group, ppt_shape, ppt_slide
from test_office_text import (
    DRAWING,
    OFFICE,
    SLIDES,
    deck,
    group,
    package,
    paragraph,
    picture,
    reference,
    run,
    shape,
    table,
    word,
)
from test_opendocument import PARTS, SPACES, p, row
from test_opendocument import table as odf_table
from test_word_margins import docx, sect

# Count repetitions too. An absent number in one place must not be rescued
# by the same value elsewhere. Ignore only presentation markup.
_TAG = re.compile(r"</?(?:table|tr|td|th|br|sup)\b[^>]*>")
_WORD = re.compile(r"\d+|[^\W\d_]+")


# A passage shows the description of a picture without the sign around it.
_SIGN = re.compile(r"<!-- picture(?:: (.*?))? -->")


def words(s):
    # Ignore the language marker of every rendered record. A word
    # inside a record, even "json" itself, must still be counted.
    s = _SIGN.sub(lambda sign: sign[1] or "", re.sub(r"(?m)^`{3,}json\n", "", s))
    return Counter(_WORD.findall(html.unescape(_TAG.sub(" ", s))))


def check(path, visible, hidden=(), *, size=4096):
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path, chunk_size=size)
    assert item.status in ("ok", "partial"), item.warnings
    assert not any("Layout unavailable" in w for w in item.warnings)
    text = "\n".join(p["text"] for p in item.chunks)
    for marker in visible:
        assert marker in doc.content and marker in text, (marker, doc.content, text)
    missing = words(doc.content) - words(text)
    assert not missing, (missing, doc.content, text)
    views = json.dumps([list(item.records()), list(item.layered_records())], ensure_ascii=False)
    # Each record names the hash of its file, which can hold any four digits: these files carry the time.
    views = views.replace(doc.metadata["sha256"], "")
    for marker in hidden:
        assert marker not in doc.content and marker not in views, marker
    return item


def diagram():
    """Two point labels. A style change is not a word break, a:br is."""
    ns = "http://schemas.openxmlformats.org/drawingml/2006/diagram"
    frame = (
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="9" name="Flow"/>'
        "<p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm/>"
        f'<a:graphic><a:graphicData uri="{ns}"><dgm:relIds xmlns:dgm="{ns}" r:dm="data"/>'
        "</a:graphicData></a:graphic></p:graphicFrame>"
    )
    body = (
        '<dgm:pt modelId="1"><dgm:t><a:p><a:r><a:t>Vor</a:t></a:r><a:r><a:t>lauf</a:t></a:r>'
        "<a:br><a:rPr/></a:br><a:r><a:t>Pumpe</a:t></a:r></a:p></dgm:t></dgm:pt>"
        '<dgm:pt modelId="2"><dgm:t><a:p><a:r><a:t>入口</a:t></a:r><a:br/>'
        "<a:r><a:t>7501</a:t></a:r></a:p></dgm:t></dgm:pt>"
    )
    space = f'xmlns:p="{SLIDES}" xmlns:a="{DRAWING}" xmlns:r="{OFFICE}"'
    main = "ppt/presentation.xml"
    slide = "ppt/slides/slide1.xml"
    data = "ppt/diagrams/data1.xml"
    model = (
        f'<dgm:dataModel xmlns:dgm="{ns}" xmlns:a="{DRAWING}"><dgm:ptLst>{body}</dgm:ptLst></dgm:dataModel>'
    )
    parts = {
        main: f'<p:presentation {space}><p:sldIdLst><p:sldId id="256" r:id="s"/></p:sldIdLst></p:presentation>',
        slide: f"<p:sld {space}><p:cSld><p:spTree>{shape('Kühlung', kind='title')}{frame}</p:spTree></p:cSld></p:sld>",
        data: model,
        "ppt/diagrams/data2.xml": model.replace("Pumpe", "Orphan"),
    }
    links = {
        main: [("s", "slide", "slides/slide1.xml")],
        slide: [("data", "diagramData", "../diagrams/data1.xml")],
    }
    return package(main, "presentationml.presentation", parts, links)


def test_slide_diagram_labels_stay_with_their_slide(tmp_path):
    path = tmp_path / "stages.pptx"
    path.write_bytes(diagram())
    item = check(path, ["Kühlung", "Vorlauf", "Pumpe", "入口", "7501"], ["Orphan", "VorlaufPumpe"])
    hit = next(p for p in item.chunks if "Pumpe" in p["text"])
    assert "Kühlung" in hit["text"] and all(e["slide"] == 1 for e in hit["evidence"])
    assert hit["text"].count("Pumpe") == 1


def test_slide_descriptions_lists_and_fixed_text(tmp_path):
    path = tmp_path / "plan.pptx"
    entry = '<a:p><a:pPr><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>{}</a:t></a:r></a:p>'.format
    path.write_bytes(
        deck(
            shape("工事", kind="title")
            + shape("", paragraphs=entry("開く") + entry("閉じる"))
            + group(picture("地下機械室 8671"))
            + picture("地下機械室 8671")
            + picture(r"C:\Users\Concealed\fig.png")
            + group(shape("HiddenBox"), hidden=True),
            shape("Résumé"),
            master=shape("Confidentiel", (0, 0, 180, 12)),
        )
    )
    item = check(
        path,
        ["工事", "1. 開く", "2. 閉じる", "地下機械室 8671", "Confidentiel", "Résumé"],
        ["HiddenBox", "Concealed"],
    )
    assert sum(p["text"].count("地下機械室") for p in item.chunks) == 1
    fixed = next(p for p in item.chunks if "Confidentiel" in p["text"])
    assert any(e.get("type") == "document" and "slide" not in e for e in fixed["evidence"])


def slide_chart():
    from pptx import Presentation
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE

    deck = Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    slide.notes_slide.notes_text_frame.text = "SpeakerOnly"
    data = CategoryChartData()
    data.categories = ["North", "Secret", "South"]
    data.add_series("Sales", (10, 30, 20))
    frame = slide.shapes.add_group_shape().shapes.add_chart(
        XL_CHART_TYPE.COLUMN_CLUSTERED, 0, 0, 5123456, 3000000, data
    )
    frame.chart.has_title = True
    frame.chart.chart_title.text_frame.text = "Preise"
    out = io.BytesIO()
    deck.save(out)
    return out.getvalue()


def add_private_cell(data):
    """An unplotted, visible worksheet cell is still outside its host document."""
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as source, zipfile.ZipFile(out, "w") as target:
        for item in source.infolist():
            part = source.read(item)
            if item.filename.endswith(".xlsx"):
                part = add_private_cell(part)
            elif item.filename == "xl/worksheets/sheet1.xml":
                part = part.replace(
                    b"</sheetData>",
                    b'<row r="8"><c r="A8" t="inlineStr"><is><t>Unplotted</t></is></c></row></sheetData>',
                )
            elif item.filename.startswith("ppt/charts/chart"):
                # A cache can hold more digits than Office shows.
                part = part.replace(b"<c:v>10</c:v>", b"<c:v>10.250000000000001</c:v>")
            target.writestr(item, part)
    return out.getvalue()


@pytest.mark.parametrize("ext", ["pptx", "docx"])
@pytest.mark.parametrize("draw", [False, True])
def test_chart_uses_only_the_points_the_host_displays(tmp_path, ext, draw):
    path = tmp_path / f"costs.{ext}"
    source = slide_chart() if ext == "pptx" else word_charts(1)[0]
    path.write_bytes(add_private_cell(embedded_rows_hidden(source, [3], plot_hidden=draw)))
    shown = ["North", "Sales", "South", "Column chart"]
    if ext == "pptx":
        shown += ["Preise", "| 10.25 |"]
    hidden = ["Unplotted"] if ext == "pptx" else ["SpeakerOnly", "Unplotted"]
    (shown if draw else hidden).append("Secret")
    item = check(path, shown, hidden)
    if ext == "pptx":
        # The speaker note of the slide is in its passages, not in its text.
        assert "SpeakerOnly" not in doctwill.load(path).content
        assert "SpeakerOnly" in "\n".join(p["text"] for p in item.chunks)
        (chart,) = [p for p in item.chunks if p["kind"] == "chart"]
        assert chart["evidence"][0]["groups"] and chart["evidence"][0]["slide"] == 1
        assert ("Secret" in repr(doctwill.read_layout(path).to_dict())) == draw


def test_word_captions_nested_tables_notes_and_comments(tmp_path):
    path = tmp_path / "receipts.docx"
    body = paragraph(
        run("送料")
        + reference("footnote", 1)
        + reference("endnote", 2)
        + '<w:r><w:commentReference w:id="3"/></w:r>'
        + run("Vanished", "<w:vanish/>")
    )
    body += paragraph("Table 87. Montants") + table(
        [paragraph("Service"), paragraph("Prix")],
        [paragraph("Verre") + table([paragraph("Transport"), paragraph("7592")]), paragraph("5904")],
    )
    path.write_bytes(
        word(
            body,
            footnotes='<w:footnote w:id="1">' + paragraph("Fussnote") + "</w:footnote>",
            endnotes='<w:endnote w:id="2">' + paragraph("Endvermerk") + "</w:endnote>",
            comments='<w:comment w:id="3" w:author="Reviewer">' + paragraph("Corrigendum") + "</w:comment>",
        )
    )
    check(
        path,
        [
            "送料",
            "Montants",
            "Service",
            "Prix",
            "Verre",
            "Transport",
            "7592",
            "5904",
            "Fussnote",
            "Endvermerk",
            "Corrigendum",
        ],
        ["Vanished"],
    )


def test_word_header_footer_and_text_box(tmp_path):
    box = (
        "<w:r><w:pict><v:rect><v:textbox><w:txbxContent>"
        + paragraph("Boîte")
        + "</w:txbxContent></v:textbox></v:rect></w:pict></w:r>"
    )
    parts = {"h": ("header", paragraph("Entête") + paragraph(box)), "f": ("footer", paragraph("Signatur"))}
    body = paragraph("Wohnung 8345") + sect(("header", "default", "h"), ("footer", "default", "f"), last=True)
    path = docx(tmp_path / "notes.docx", body, parts)
    check(path, ["Entête", "Boîte", "Wohnung", "8345", "Signatur"])


@pytest.mark.parametrize("ext", ["xlsm", "xlsx"])
def test_cells_chart_controls_and_shapes(tmp_path, ext):
    import xlsxwriter
    from test_macro_passages import project

    path = tmp_path / f"valves.{ext}"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Proben")
        sheet.write_row(0, 0, ["Gerät", "Druck"])
        sheet.write_row(1, 0, ["Ventil", 2197])
        sheet.write_row(2, 0, ["Secret", 7698])
        sheet.write_row(3, 0, ["Leitung", 3216])
        sheet.write_comment("A3", "PrivateNote")
        sheet.write_comment("A2", "Inspection")
        sheet.set_row(2, None, None, {"hidden": True})
        sheet.write_formula("B5", "=B2+B4", None, 5413)
        sheet.insert_textbox("E1", "Termine")
        sheet.insert_button("D10", {"macro": "Pruefen", "caption": "Messen"})
        chart = book.add_chart({"type": "line"})
        chart.add_series(
            {"categories": "=Proben!$A$2:$A$4", "values": "=Proben!$B$2:$B$4", "name": "Messung"}
        )
        chart.set_title({"name": "Durchfluss"})
        sheet.insert_chart("F8", chart)
        hidden = book.add_worksheet("Unavailable")
        hidden.write("A1", "Suppressed")
        hidden.very_hidden()
        if ext == "xlsm":
            book.add_vba_project(
                io.BytesIO(project('Sub Pruefen()\r\nMsgBox "Warten"\r\nEnd Sub')), is_stream=True
            )
    item = check(
        path,
        ["Proben", "Ventil", "Druck", "2197", "3216", "5413", "Durchfluss", "Messung", "Termine", "Messen"],
        ["Secret", "7698", "PrivateNote", "Unavailable", "Suppressed"],
    )
    if ext == "xlsm":
        assert any("Pruefen" in p["text"] and "Warten" in p["text"] for p in item.chunks)


def test_legacy_sheet(tmp_path):
    import xlwt

    path = tmp_path / "table.xls"
    book = xlwt.Workbook()
    sheet = book.add_sheet("測試")
    sheet.write_merge(0, 0, 0, 1, "Metals")
    for i, row_ in enumerate([("Teil", "Preis"), ("管", 1375), ("Gehäuse", 3277), ("Secret", 6627)], 1):
        for j, value in enumerate(row_):
            sheet.write(i, j, value)
    sheet.row(4).hidden = True
    book.save(str(path))
    check(path, ["Metals", "Teil", "Preis", "管", "1375", "Gehäuse", "3277"], ["Secret", "6627"])


@pytest.mark.parametrize("ext", ["ppt", "pps"])
def test_binary_slide_shapes(tmp_path, ext):
    path = tmp_path / f"deck.{ext}"
    first = ppt_slide("Gear", ppt_group(ppt_shape(text="Torque 4567")))
    hidden = ppt_slide("Secret", hide=True)
    last = ppt_slide("Inlet 7812")
    path.write_bytes(compound_file({"PowerPoint Document": padded(first + hidden + last)}))
    check(path, ["Gear", "Torque", "4567", "Inlet", "7812"], ["Secret"])


@pytest.mark.parametrize("ext", ["ods", "odp", "odt"])
def test_open_document_visible_blocks_and_embedded_parts(tmp_path, ext):
    path = tmp_path / f"data.{ext}"
    aside = "<office:annotation>" + p("Anmerkung") + "</office:annotation>"
    object_ = '<draw:frame><draw:object xlink:href="./Object1"/></draw:frame>'
    note = "<text:note><text:note-body>" + p("Footnote") + "</text:note-body></text:note>"
    box = "<draw:frame><draw:text-box>" + p("Briefing") + "</draw:text-box></draw:frame>"
    text = p("Protokoll" + aside)
    grid = odf_table(row("Quelle", "Betrag"), row("銅", "1938"))
    visible = ["Quelle", "Betrag", "銅", "1938"]
    hidden = ["PrivateChart", "Unplotted", "SpeakerOnly"]
    if ext == "odt":
        body = (
            '<text:h text:outline-level="2">Abschnitt</text:h>'
            + text
            + p("Post" + note + box + object_)
            + p("Table 61. Werte")
            + grid
        )
        visible += ["Abschnitt", "Anmerkung", "Footnote", "Briefing", "Protokoll", "Werte"]
    elif ext == "odp":
        body = (
            "<draw:page>"
            + text
            + box
            + object_
            + "<draw:frame>"
            + grid
            + "</draw:frame><presentation:notes>"
            + p("SpeakerOnly")
            + "</presentation:notes></draw:page>"
        )
        visible += ["Protokoll", "Briefing"]
        hidden += ["Anmerkung"]
    else:
        body = grid.replace("<text:p>銅</text:p>", p("銅") + aside + object_)
    main = PARTS[ext]
    ns = SPACES + ' xmlns:xlink="http://www.w3.org/1999/xlink"'
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("mimetype", "application/vnd.oasis.opendocument." + main)
        archive.writestr(
            "content.xml",
            f"<office:document-content {ns}><office:body><office:{main}>{body}</office:{main}></office:body></office:document-content>",
        )
        # A chart subdocument and its private copy of a sheet are not the host body.
        archive.writestr(
            "Object1/content.xml",
            f'<office:document-content {ns} xmlns:chart="urn:oasis:names:tc:opendocument:xmlns:chart:1.0">'
            "<office:body><office:chart><chart:chart><chart:title>"
            + p("PrivateChart")
            + "</chart:title>"
            + odf_table(row("Unplotted"))
            + "</chart:chart></office:chart></office:body></office:document-content>",
        )
    check(path, visible, hidden)


@pytest.mark.parametrize("ext", ["html", "xhtml", "eml"])
def test_web_and_mail_headers_captions_and_nested_tables(tmp_path, ext):
    body = """<html xmlns="http://www.w3.org/1999/xhtml"><body><h1>Catalog</h1>
    <p>Invoice 6719</p><ol><li>Freight</li><li>Taxes</li></ol>
    <p hidden="hidden">Concealed</p><my-field style="display:none">Redacted</my-field>
    <p><span style="visibility: hidden !important">Internal</span>Public</p>
    <pre><span hidden="hidden">PrivateCode</span>print("Check")</pre>
    <table><caption>Price bands</caption>
    <tr><th>Material</th><th>Qty</th></tr>
    <tr><td>Outer<table><tr><td>Inner</td><td>7138</td></tr></table></td>
    <td>928</td></tr></table><pre>print("Sample")</pre></body></html>"""
    visible = [
        "Catalog",
        "Invoice",
        "6719",
        "Freight",
        "Taxes",
        "Price bands",
        "Material",
        "Qty",
        "Outer",
        "Inner",
        "7138",
        "928",
        "Sample",
    ]
    hidden = ["Concealed", "Redacted", "Internal", "PrivateCode"]
    visible += ["Public", "Check"]
    path = tmp_path / f"bill.{ext}"
    if ext == "eml":
        from email.message import EmailMessage

        msg = EmailMessage()
        msg["Subject"] = "Shipment"
        msg.set_content(body, subtype="html")
        msg.add_attachment(
            b"Unplotted", maintype="application", subtype="octet-stream", filename="Packing.bin"
        )
        path.write_bytes(msg.as_bytes())
        visible += ["Shipment", "Packing.bin"]
        hidden += ["Unplotted"]
    else:
        path.write_text(body, encoding="utf-8")
    check(path, visible, hidden)


@pytest.mark.parametrize(
    ("ext", "body", "visible"),
    [
        (
            "csv",
            'Product,Quantity\n"東, 西",8635\nGas,5679\n',
            ["Product", "Quantity", "東", "西", "8635", "Gas", "5679"],
        ),
        (
            "tsv",
            "City\tAmount\nŁódź\t4596\nZürich\t9258\n",
            ["City", "Amount", "Łódź", "4596", "Zürich", "9258"],
        ),
        (
            "json",
            '[{"main":{"wing":"Nord","levels":[1876,2371]}},{"main":null}]',
            ["main", "wing", "Nord", "levels", "1876", "2371"],
        ),
        (
            "jsonl",
            '{"valve":"Niedrig","rpm":3257,"format":"json"}\n{"valve":"Hoch","rpm":4589,"ticks":"```"}\n',
            ["valve", "Niedrig", "3257", "Hoch", "4589", '"json"', '"```"'],
        ),
        (
            "xml",
            '<filing><title>Trade</title><claims><claim num="777"><claim-text>Patent 7241</claim-text></claim></claims><table><title>Tarifs</title><tgroup cols="2"><tbody><row><entry>Spain</entry><entry>2541</entry></row></tbody></tgroup></table></filing>',
            ["Trade", "Patent", "7241", "Tarifs", "Spain", "2541"],
        ),
        (
            "md",
            "# Rainfall\n\n- Hail\n\n> Storm\n\n| City | Total |\n| --- | --- |\n| Dublin | 3802 |\n\n~~~sh\necho Sample\n~~~",
            ["Rainfall", "Hail", "Storm", "City", "Total", "Dublin", "3802", "Sample"],
        ),
        (
            "txt",
            "الطقس اليوم\n\nWind 4198\n\n第六章 実例\n\nالساحل 5612",
            ["الطقس", "Wind", "4198", "実例", "الساحل", "5612"],
        ),
        (
            "rtf",
            r"{\rtf1\ansi \b Title\b0\par Port 8791\par {\i Diesel} 2567}",
            ["Title", "Port", "8791", "Diesel", "2567"],
        ),
    ],
)
def test_data_and_text(tmp_path, ext, body, visible):
    path = tmp_path / f"input.{ext}"
    path.write_text(body, encoding="utf-8")
    check(path, visible)


def test_pdf_headings_and_prose(tmp_path):
    from test_without_text import pdf

    path = pdf(
        tmp_path / "titles.pdf",
        [
            "BT /F 18 Tf 10 180 Td (Turbines) Tj /F 10 Tf 0 -20 Td (Copper 7536) Tj ET",
            "BT /F 18 Tf 10 180 Td (Gearbox) Tj /F 10 Tf 0 -20 Td (Steel 3847) Tj ET",
        ],
    )
    check(path, ["Turbines", "Copper", "7536", "Gearbox", "Steel", "3847"])


def word_binary():
    # [MS-DOC] FibBase and FibRgFcLcb97. The single piece starts after
    # the file information block and spans both UTF-16 paragraphs.
    body = "Göteborg 9193\rLondon 7514\r".encode("utf-16-le")
    header = bytearray(4096)
    struct.pack_into("<HH", header, 0, 0xA5EC, 0x00C1)
    struct.pack_into("<H", header, 0x0A, 4)
    struct.pack_into("<II", header, 0x18, 2048, 2048 + len(body))
    struct.pack_into("<I", header, 0x4C, len(body) // 2)
    pieces = struct.pack("<BIIIHIH", 2, 16, 0, len(body) // 2, 0, 2048, 0)
    struct.pack_into("<II", header, 0x1A2, 0, len(pieces))
    header[2048 : 2048 + len(body)] = body
    return compound_file({"WordDocument": bytes(header), "0Table": pieces.ljust(4096, b"\0")})


def test_word_binary_text(tmp_path):
    path = tmp_path / "sites.doc"
    path.write_bytes(word_binary())
    check(path, ["Göteborg", "9193", "London", "7514"])


def drawing_labels(path):
    from test_cad_lettering import _drawing

    _drawing(path, ["Copper 2978", "Steel 8274"], note=["Torque", "7381"])
    if path.suffix == ".dxfb":
        lines = iter(path.read_text().splitlines())
        data = bytearray(b"AutoCAD Binary DXF\r\n\x1a\0")
        for tag, value in zip(lines, lines, strict=True):
            code = int(tag)
            data.extend(struct.pack("<H", code))
            data.extend(struct.pack("<d", float(value)) if 10 <= code <= 59 else value.encode() + b"\0")
        path.write_bytes(data)


@pytest.mark.parametrize("ext", ["dxf", "dxfb"])
def test_drawing_labels_and_notes(tmp_path, ext):
    path = tmp_path / f"notes.{ext}"
    drawing_labels(path)
    check(path, ["Copper", "2978", "Steel", "8274", "Torque", "7381"])


def test_chart_frames_are_matched_by_relationship_not_order(tmp_path):
    from pptx import Presentation
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE

    deck = Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    for left, series, mark in [(7, "First", 1562), (1, "Later", 2789), (4, "Private", 3647)]:
        data = CategoryChartData()
        data.add_category("Norte").add_sub_category("Mérida")
        data.add_category("Sur").add_sub_category("Granada")
        data.add_series(series, (mark, None))
        frame = slide.shapes.add_chart(XL_CHART_TYPE.BAR_CLUSTERED, left * 914400, 0, 1524000, 1924000, data)
        if series == "Private":
            frame._element.nvGraphicFramePr.cNvPr.set("hidden", "1")
    path = tmp_path / "regions.pptx"
    deck.save(path)
    item = check(path, ["Norte", "Mérida", "Sur", "Granada", "1562", "2789"], ["Private", "3647"])
    charts = {}
    for packet in item.chunks:
        for evidence in packet["evidence"]:
            start, end = evidence["span"]
            charts[packet["text"][start:end]] = evidence["bbox_pt"][0]
    assert len(charts) == 2
    assert next(x for text, x in charts.items() if "First" in text) == 504
    assert next(x for text, x in charts.items() if "Later" in text) == 72


def test_unreadable_geometry_keeps_slide_text_without_cache(tmp_path):
    from test_office_text import replaced

    path = tmp_path / "malformed.pptx"
    data = embedded_rows_hidden(slide_chart(), [3])
    path.write_bytes(replaced(data, "ppt/slides/slide1.xml", lambda x: x.replace('x="0"', 'x="bad"', 1)))
    (item,) = doctwill.ingest(path)
    assert any("Layout unavailable" in w for w in item.warnings)
    assert "Preise" in repr(item.chunks) and "Secret" not in repr(item.chunks)


@pytest.mark.parametrize("ext", ["png", "bmp", "gif", "jpeg", "tiff", "webp", "avif", "heic"])
def test_image_dimensions_are_no_transcription(tmp_path, ext):
    from PIL import Image

    path = tmp_path / f"plain.{ext}"
    if ext == "heic":
        import pillow_heif

        pillow_heif.register_heif_opener()
    Image.new("RGB", (96, 138), "white").save(path)
    (item,) = doctwill.ingest(path)
    assert item.status == "needs_ocr" and not item.chunks
    assert "96" in doctwill.load(path).content and any("OCR" in w for w in item.warnings)


def dwg_records():
    """An AC1003 model, with one layer and plain TEXT records."""
    body = bytearray()
    for y, value in enumerate([b"Flange 5873", b"Valve 1764"]):
        fields = struct.pack("<HHdddH", 0, 0, 1.0, y * 10.0, 0.5, len(value) + 1) + value + b"\0"
        body.extend(struct.pack("<BBH", 7, 0, len(fields) + 4) + fields)
    header = bytearray(100)
    header[:6] = b"AC1003"
    end = len(header) + len(body)
    struct.pack_into("<6I", header, 20, 100, end, end + 37, 0x40000000, end + 37, 0x80000000)
    for i, width in enumerate((37, 37, 130, 33, 33)):
        struct.pack_into("<HHHI", header, 44 + i * 10, width, int(i == 1), 0, end)
    layer = struct.pack("<B32shh", 0, b"DUCT", 7, 0)
    return header + body + layer


def test_dwg_records(tmp_path, monkeypatch):
    monkeypatch.delenv("DOCTWILL_DWG2DXF", raising=False)
    path = tmp_path / "plan.dwg"
    path.write_bytes(dwg_records())
    check(path, ["Flange", "5873", "Valve", "1764"])
