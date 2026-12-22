"""Parts that ask for far more memory than the file holds: left out with a warning, or refused."""

import io
import zipfile

import doctwill
import pytest

NS = "http://schemas.openxmlformats.org"
REL = f"{NS}/officeDocument/2006/relationships"
CT = "application/vnd.openxmlformats-officedocument"
WORD = f'xmlns:w="{NS}/wordprocessingml/2006/main"'
# 8 MB of empty elements, which deflate packs about a thousand times.
FLOOD = "<x/>" * 2_000_000


def pack(parts, method=zipfile.ZIP_DEFLATED):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w", method) as archive:
        for name, text in parts.items():
            archive.writestr(name, text)
    return data.getvalue()


def rels(*items):
    links = "".join(f'<Relationship Id="{i}" Type="{REL}/{kind}" Target="{to}"/>' for i, kind, to in items)
    return f'<Relationships xmlns="{NS}/package/2006/relationships">{links}</Relationships>'


def types(*overrides):
    parts = "".join(f'<Override PartName="/{name}" ContentType="{CT}.{kind}"/>' for name, kind in overrides)
    return (
        f'<Types xmlns="{NS}/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        f'<Default Extension="xml" ContentType="application/xml"/>{parts}</Types>'
    )


def workbook(chart="", index=""):
    """A sheet with a chart of its values; `chart` and `index` go into the chart and the workbook part."""
    cells = "".join(f'<row r="{r}"><c r="A{r}"><v>{v}</v></c></row>' for r, v in ((1, 41), (2, 42)))
    return pack(
        {
            "[Content_Types].xml": types(
                ("xl/workbook.xml", "spreadsheetml.sheet.main+xml"),
                ("xl/worksheets/sheet1.xml", "spreadsheetml.worksheet+xml"),
                ("xl/drawings/drawing1.xml", "drawing+xml"),
                ("xl/charts/chart1.xml", "drawingml.chart+xml"),
            ),
            "_rels/.rels": rels(("rId1", "officeDocument", "xl/workbook.xml")),
            "xl/workbook.xml": f'<workbook xmlns="{NS}/spreadsheetml/2006/main" xmlns:r="{REL}">{index}'
            '<sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>',
            "xl/_rels/workbook.xml.rels": rels(("rId1", "worksheet", "worksheets/sheet1.xml")),
            "xl/worksheets/sheet1.xml": f'<worksheet xmlns="{NS}/spreadsheetml/2006/main" xmlns:r="{REL}">'
            f'<sheetData>{cells}</sheetData><drawing r:id="rId1"/></worksheet>',
            "xl/worksheets/_rels/sheet1.xml.rels": rels(("rId1", "drawing", "../drawings/drawing1.xml")),
            "xl/drawings/drawing1.xml": f'<xdr:wsDr xmlns:xdr="{NS}/drawingml/2006/spreadsheetDrawing" '
            f'xmlns:a="{NS}/drawingml/2006/main"><xdr:twoCellAnchor><xdr:from><xdr:col>2</xdr:col>'
            "<xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to>"
            "<xdr:col>8</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>10</xdr:row><xdr:rowOff>0</xdr:rowOff>"
            '</xdr:to><xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 1"/>'
            "<xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm/><a:graphic><a:graphicData "
            f'uri="{NS}/drawingml/2006/chart"><c:chart xmlns:c="{NS}/drawingml/2006/chart" '
            f'xmlns:r="{REL}" r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame>'
            "<xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>",
            "xl/drawings/_rels/drawing1.xml.rels": rels(("rId1", "chart", "../charts/chart1.xml")),
            "xl/charts/chart1.xml": f'<c:chartSpace xmlns:c="{NS}/drawingml/2006/chart">{chart}<c:chart>'
            "<c:plotArea><c:barChart><c:ser><c:val><c:numRef><c:f>Data!$A$1:$A$2</c:f><c:numCache>"
            '<c:ptCount val="2"/><c:pt idx="0"><c:v>41</c:v></c:pt><c:pt idx="1"><c:v>42</c:v></c:pt>'
            "</c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>",
        }
    )


def test_a_chart_part_beyond_the_bounds_is_left_out_with_a_warning():
    plain = doctwill.load_bytes("plain.xlsx", workbook())
    assert "| 41 |" in plain.content.replace("41.0", "41")

    doc = doctwill.load_bytes("flood.xlsx", workbook(chart=FLOOD))
    assert "41" in doc.content and "42" in doc.content
    assert any("xl/charts/chart1.xml skipped: exceeded xml_part_bytes" in w for w in doc.warnings), (
        doc.warnings
    )


def test_a_workbook_index_beyond_the_bounds_is_refused():
    # Without its index, a hidden sheet could not be told from a shown one.
    with pytest.raises(doctwill.LimitError, match="xml_part_bytes"):
        doctwill.load_bytes("flood.xlsx", workbook(index=FLOOD))


def document(numbering):
    return pack(
        {
            "[Content_Types].xml": types(
                ("word/document.xml", "wordprocessingml.document.main+xml"),
                ("word/numbering.xml", "wordprocessingml.numbering+xml"),
            ),
            "_rels/.rels": rels(("rId1", "officeDocument", "word/document.xml")),
            "word/_rels/document.xml.rels": rels(("rId1", "numbering", "numbering.xml")),
            "word/document.xml": f'<w:document {WORD}><w:body><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/>'
            '<w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>first step</w:t></w:r></w:p></w:body></w:document>',
            "word/numbering.xml": f'<w:numbering {WORD}><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0">'
            '<w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum>'
            f'<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>{numbering}</w:numbering>',
        }
    )


def test_numbering_beyond_the_bounds_is_left_out_and_the_text_reads():
    assert "1. first step" in doctwill.load_bytes("plain.docx", document("")).content

    doc = doctwill.load_bytes("flood.docx", document(FLOOD))
    assert "first step" in doc.content
    assert any("word/numbering.xml skipped: exceeded xml_part_bytes" in w for w in doc.warnings), doc.warnings


def deck(slide_text):
    """Two text boxes, the lower one first, so that their order is written into the slide."""
    shapes = "".join(
        f'<p:sp><p:nvSpPr><p:cNvPr id="{i}" name="Text {i}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>'
        f'<p:spPr><a:xfrm><a:off x="0" y="{y}"/><a:ext cx="100" cy="100"/></a:xfrm></p:spPr>'
        f"<p:txBody><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"
        for i, y, text in ((2, 300, "second"), (3, 0, "first"))
    )
    spaces = f'xmlns:a="{NS}/drawingml/2006/main" xmlns:p="{NS}/presentationml/2006/main" xmlns:r="{REL}"'
    return pack(
        {
            "[Content_Types].xml": types(
                ("ppt/presentation.xml", "presentationml.presentation.main+xml"),
                ("ppt/slides/slide1.xml", "presentationml.slide+xml"),
            ),
            "_rels/.rels": rels(("rId1", "officeDocument", "ppt/presentation.xml")),
            "ppt/presentation.xml": f'<p:presentation {spaces}><p:sldIdLst><p:sldId id="256" r:id="rId1"/>'
            '</p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>',
            "ppt/_rels/presentation.xml.rels": rels(("rId1", "slide", "slides/slide1.xml")),
            "ppt/slides/slide1.xml": f"<p:sld {spaces}><p:cSld><p:spTree><p:nvGrpSpPr>"
            '<p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
            f"{shapes}</p:spTree></p:cSld>{slide_text}</p:sld>",
        }
    )


def test_a_slide_that_the_shared_reader_refuses_is_not_passed_on_in_a_plain_copy():
    # The lower box is listed first, so the slide is written anew in the order of reading.
    assert doctwill.load_bytes("plain.pptx", deck("")).content.split() == ["first", "second"]
    # 72 MiB that deflate packs more than a thousand times: the shared reader
    # refuses such a part, and so must the copy that the new order is written to.
    bomb = deck(f"<!--{'A' * (72 << 20)}-->")
    assert len(bomb) < 1 << 20
    with pytest.raises(doctwill.DocumentError, match="(?i)decompress"):
        doctwill.load_bytes("bomb.pptx", bomb)


OPEN = {
    "odt": ("text", "<text:p>kept</text:p>"),
    "ods": (
        "spreadsheet",
        (
            '<table:table table:name="S"><table:table-row><table:table-cell>'
            "<text:p>kept</text:p></table:table-cell></table:table-row></table:table>"
        ),
    ),
}
OPEN_SPACES = " ".join(
    f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{k}:1.0"' for k in ("office", "table", "text")
)


@pytest.mark.parametrize("fmt", sorted(OPEN))
def test_an_opendocument_body_beyond_the_bounds_is_refused(fmt):
    kind, body = OPEN[fmt]

    def content(flood, method):
        xml = (
            f"<office:document-content {OPEN_SPACES}><office:body><office:{kind}>{body}{flood}"
            f"</office:{kind}></office:body></office:document-content>"
        )
        return pack({"content.xml": xml}, method)

    # A large body that is stored as it is reads like any other.
    plain = doctwill.load_bytes(f"plain.{fmt}", content(FLOOD, zipfile.ZIP_STORED))
    assert "kept" in plain.content
    with pytest.raises(doctwill.LimitError, match="xml_part_bytes"):
        doctwill.load_bytes(f"flood.{fmt}", content(FLOOD, zipfile.ZIP_DEFLATED))
