"""The reference of the text a person sees (seen.py), on made-up files whose content is known. Written before any
reader was scored against it (CONDITIONS.md, 16 December 2026)."""

import argparse
import csv
import hashlib
import importlib.util
import json
import os
import re
import subprocess
import sys
import zipfile
import zlib
from collections import Counter
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent


def load():
    spec = importlib.util.spec_from_file_location("claims_seen", HERE / "seen.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules["claims_seen"] = module
    spec.loader.exec_module(module)
    return module


seen = load()

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
MC = "http://schemas.openxmlformats.org/markup-compatibility/2006"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
P = "http://schemas.openxmlformats.org/presentationml/2006/main"
C = "http://schemas.openxmlformats.org/drawingml/2006/chart"
S = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
XDR = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
PKG = "http://schemas.openxmlformats.org/package/2006/relationships"
DSP = "http://schemas.microsoft.com/office/drawing/2008/diagram"
DGM = "http://schemas.openxmlformats.org/drawingml/2006/diagram"


def relationships(*items):
    """A relationships part from (id, type, target); a type without a scheme is one of the officeDocument types."""
    body = "".join(
        f'<Relationship Id="{i}" Type="{kind if ":" in kind else R + "/" + kind}" Target="{target}"/>'
        for i, kind, target in items
    )
    return f'<Relationships xmlns="{PKG}">{body}</Relationships>'


def package(path, parts):
    with zipfile.ZipFile(path, "w") as z:
        for name, body in parts.items():
            z.writestr(name, body)
    return path


def build(path, fmt, tmp_path):
    scratch = tmp_path / "scratch"
    scratch.mkdir(exist_ok=True)
    name, kind, status, kinds, left = seen.build((path, fmt, scratch))
    assert (name, kind, status) == (path.name, fmt, "ok")
    assert set(kinds) <= set(seen.KINDS[fmt]) and set(left) <= set(seen.LEFT_OUT)
    return kinds, left


def words(kinds, kind):
    return kinds.get(kind, "").split()


# DOCX


def wp(text, props=""):
    return f"<w:p>{props}<w:r><w:t xml:space='preserve'>{text}</w:t></w:r></w:p>"


def chart(title, categories=()):
    points = "".join(f'<c:pt idx="{i}"><c:v>{c}</c:v></c:pt>' for i, c in enumerate(categories))
    return (
        f'<c:chartSpace xmlns:c="{C}" xmlns:a="{A}"><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r>'
        f"<a:t>{title}</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:barDir val='col'/>"
        f"<c:ser><c:idx val='0'/><c:order val='0'/><c:cat><c:strRef><c:f>Data!$A$1</c:f><c:strCache>"
        f"<c:ptCount val='{len(categories)}'/>{points}</c:strCache></c:strRef></c:cat><c:val><c:numRef>"
        "<c:f>Data!$B$1</c:f><c:numCache><c:ptCount val='1'/><c:pt idx='0'><c:v>1</c:v></c:pt></c:numCache>"
        "</c:numRef></c:val></c:ser><c:axId val='1'/><c:axId val='2'/></c:barChart></c:plotArea></c:chart>"
        "</c:chartSpace>"
    )


def test_docx_shows_its_body_headers_notes_charts_and_diagrams_once_and_nothing_hidden(tmp_path):
    body = "".join(
        [
            (
                "<w:p><w:r><w:t>Alpha beta</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>secretone</w:t></w:r>"
                "<w:r><w:rPr><w:vanish w:val='0'/></w:rPr><w:t xml:space='preserve'> shownzero</w:t></w:r></w:p>"
            ),
            wp("secrettwo", "<w:pPr><w:pStyle w:val='Secret'/></w:pPr>"),
            (
                "<w:p><w:moveFrom w:id='1' w:author='a'><w:r><w:t>movedaway</w:t></w:r></w:moveFrom>"
                "<w:moveTo w:id='2' w:author='a'><w:r><w:t>movedhere</w:t></w:r></w:moveTo>"
                "<w:del w:id='3' w:author='a'><w:r><w:delText>deleted</w:delText></w:r></w:del></w:p>"
            ),
            (
                "<w:p><w:r><w:t>line</w:t><w:br/><w:t>end</w:t><w:tab/><w:t>e</w:t><w:noBreakHyphen/><w:t>mail</w:t>"
                "</w:r></w:p>"
            ),
            "<w:p><w:r><w:rPr><w:color w:val='FFFFFF'/></w:rPr><w:t>ghostword</w:t></w:r></w:p>",
            "<w:p><w:r><mc:AlternateContent><mc:Choice Requires='wps'><w:drawing><w:txbxContent>"
            + wp("choicebox")
            + "</w:txbxContent></w:drawing></mc:Choice><mc:Fallback><w:pict><w:txbxContent>"
            + wp("fallbackbox")
            + "</w:txbxContent></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>",
            wp("Item one", "<w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='1'/></w:numPr></w:pPr>"),
            wp("Item two", "<w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='1'/></w:numPr></w:pPr>"),
            "<w:p><w:r><w:t>Cited</w:t></w:r><w:r><w:footnoteReference w:id='1'/></w:r></w:p>",
            (
                "<w:sectPr><w:headerReference w:type='default' r:id='rIdH'/>"
                "<w:footerReference w:type='default' r:id='rIdF'/></w:sectPr>"
            ),
        ]
    )
    ns = f'xmlns:w="{W}" xmlns:r="{R}" xmlns:mc="{MC}"'
    parts = {
        "word/document.xml": f"<w:document {ns}><w:body>{body}</w:body></w:document>",
        "word/_rels/document.xml.rels": relationships(
            ("rIdH", "header", "header1.xml"),
            ("rIdH2", "header", "header1.xml"),
            ("rIdF", "footer", "footer1.xml"),
            ("rIdN", "footnotes", "footnotes.xml"),
            ("rIdC", "comments", "comments.xml"),
            ("rIdCh", "chart", "charts/chart1.xml"),
            ("rIdS", "styles", "styles.xml"),
            ("rIdNu", "numbering", "numbering.xml"),
            ("rIdD", "diagramData", "diagrams/data1.xml"),
            (
                "rIdDD",
                "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing",
                "diagrams/drawing1.xml",
            ),
        ),
        "word/styles.xml": f"<w:styles {ns}><w:style w:type='paragraph' w:default='1' w:styleId='Normal'/>"
        "<w:style w:type='paragraph' w:styleId='Secret'><w:basedOn w:val='Normal'/><w:rPr><w:vanish/></w:rPr>"
        "</w:style></w:styles>",
        "word/numbering.xml": f"<w:numbering {ns}><w:abstractNum w:abstractNumId='0'><w:lvl w:ilvl='0'>"
        "<w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/></w:lvl></w:abstractNum>"
        "<w:num w:numId='1'><w:abstractNumId w:val='0'/></w:num></w:numbering>",
        "word/header1.xml": f"<w:hdr {ns}>{wp('Header words')}</w:hdr>",
        "word/footer1.xml": f"<w:ftr {ns}>{wp('Footer words')}</w:ftr>",
        "word/footnotes.xml": f"<w:footnotes {ns}><w:footnote w:type='separator' w:id='-1'><w:p><w:r>"
        f"<w:separator/></w:r></w:p></w:footnote><w:footnote w:id='1'>{wp('Footnote words')}</w:footnote>"
        f"<w:footnote w:id='2'>{wp('Uncited note')}</w:footnote></w:footnotes>",
        "word/comments.xml": f"<w:comments {ns}><w:comment w:id='0'>{wp('Comment words')}</w:comment></w:comments>",
        "word/charts/chart1.xml": chart("Chart title", ["Cat A"]),
        "word/diagrams/drawing1.xml": f'<dsp:drawing xmlns:dsp="{DSP}" xmlns:a="{A}"><dsp:spTree><dsp:sp>'
        "<dsp:txBody><a:p><a:r><a:t>Art words</a:t></a:r></a:p></dsp:txBody></dsp:sp></dsp:spTree></dsp:drawing>",
        "word/diagrams/data1.xml": f'<dgm:dataModel xmlns:dgm="{DGM}" xmlns:a="{A}"><dgm:ptLst><dgm:pt><dgm:t>'
        "<a:p><a:r><a:t>Data words</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst></dgm:dataModel>",
    }
    kinds, left = build(package(tmp_path / "made.docx", parts), "docx", tmp_path)
    assert words(kinds, "body") == [
        *("Alpha", "beta", "shownzero", "movedhere", "line", "end", "e-mail", "choicebox"),
        *("Item", "one", "Item", "two", "Cited"),
    ]
    assert words(kinds, "headers") == ["Footer", "words", "Header", "words"]  # each part once
    assert words(kinds, "notes") == ["Footnote", "words"]  # only the cited note
    assert words(kinds, "charts") == ["Chart", "title", "Cat", "A"]
    assert words(kinds, "smartart") == ["Art", "words"]  # the drawing that is shown, not its data
    assert words(kinds, "comments") == ["Comment", "words"]
    assert words(kinds, "white") == ["ghostword"]
    assert words(kinds, "labels") == ["1.", "2."]
    assert left == {}


# PPTX


def shape(number, paragraphs, hidden=False, x=0, placeholder=""):
    flag = " hidden='1'" if hidden else ""
    ph = f"<p:ph type='{placeholder}'/>" if placeholder else ""
    return (
        f"<p:sp><p:nvSpPr><p:cNvPr id='{number}' name='s{number}'{flag}/><p:cNvSpPr/><p:nvPr>{ph}</p:nvPr>"
        f"</p:nvSpPr><p:spPr><a:xfrm><a:off x='{x}' y='0'/><a:ext cx='1000' cy='1000'/></a:xfrm></p:spPr>"
        f"<p:txBody><a:bodyPr/>{paragraphs}</p:txBody></p:sp>"
    )


def para(text):
    return f"<a:p><a:r><a:t>{text}</a:t></a:r></a:p>"


def test_pptx_shows_the_slides_shown_their_layout_master_charts_and_diagrams_and_parts_lines(tmp_path):
    ns = f'xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}" xmlns:mc="{MC}"'
    numbered = "".join(
        f"<a:p><a:pPr><a:buAutoNum type='arabicPeriod'/></a:pPr><a:r><a:t>{t}</a:t></a:r></a:p>"
        for t in ("First point", "Second point")
    )
    tree = "".join(
        [
            shape(1, para("Title words")),
            shape(2, para("Hidden shape"), hidden=True),
            shape(3, para("Off slide"), x=10_000_000),
            shape(4, "<a:p><a:r><a:t>Top</a:t></a:r><a:br/><a:r><a:t>Bottom</a:t></a:r></a:p>"),
            "<mc:AlternateContent><mc:Choice Requires='p14'>"
            + shape(5, para("Choice words"))
            + "</mc:Choice><mc:Fallback>"
            + shape(6, para("Fallback words"))
            + "</mc:Fallback></mc:AlternateContent>",
            shape(7, numbered),
        ]
    )

    def slide(content, tag="p:sld", attrs=""):
        return f"<{tag} {ns}{attrs}><p:cSld><p:spTree>{content}</p:spTree></p:cSld></{tag}>"

    parts = {
        "ppt/presentation.xml": f"<p:presentation {ns}><p:sldIdLst><p:sldId id='256' r:id='rId2'/>"
        "<p:sldId id='257' r:id='rId3'/></p:sldIdLst><p:sldSz cx='9144000' cy='6858000'/></p:presentation>",
        "ppt/_rels/presentation.xml.rels": relationships(
            ("rId2", "slide", "slides/slide1.xml"), ("rId3", "slide", "slides/slide2.xml")
        ),
        "ppt/slides/slide1.xml": slide(tree),
        "ppt/slides/_rels/slide1.xml.rels": relationships(
            ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
            ("rId2", "chart", "../charts/chart1.xml"),
            ("rId3", "notesSlide", "../notesSlides/notesSlide1.xml"),
            (
                "rId4",
                "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing",
                "../diagrams/drawing1.xml",
            ),
            ("rId5", "comments", "../comments/comment1.xml"),
        ),
        "ppt/slides/slide2.xml": slide(shape(1, para("Hidden slide")), attrs=" show='0'"),
        "ppt/slides/_rels/slide2.xml.rels": relationships(
            ("rId1", "slideLayout", "../slideLayouts/slideLayout2.xml")
        ),
        "ppt/slideLayouts/slideLayout1.xml": slide(
            shape(1, para("Layout prompt"), placeholder="title") + shape(2, para("Layout words")),
            "p:sldLayout",
        ),
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels": relationships(
            ("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")
        ),
        "ppt/slideLayouts/slideLayout2.xml": slide(shape(1, para("Unused layout")), "p:sldLayout"),
        "ppt/slideMasters/slideMaster1.xml": slide(
            shape(1, para("Master title"), placeholder="title") + shape(2, para("Master words")),
            "p:sldMaster",
        ),
        "ppt/charts/chart1.xml": chart("Chart words"),
        "ppt/notesSlides/notesSlide1.xml": slide(
            shape(1, "", placeholder="sldImg") + shape(2, para("Note words"), placeholder="body"), "p:notes"
        ),
        "ppt/diagrams/drawing1.xml": f'<dsp:drawing xmlns:dsp="{DSP}" xmlns:a="{A}"><dsp:spTree><dsp:sp>'
        "<dsp:txBody><a:p><a:r><a:t>Art words</a:t></a:r></a:p></dsp:txBody></dsp:sp></dsp:spTree></dsp:drawing>",
        "ppt/comments/comment1.xml": f'<p:cmLst xmlns:p="{P}"><p:cm authorId="0"><p:text>Comment words</p:text>'
        "</p:cm></p:cmLst>",
    }
    kinds, left = build(package(tmp_path / "made.pptx", parts), "pptx", tmp_path)
    assert words(kinds, "slides") == [
        *("Title", "words", "Top", "Bottom", "Choice", "words", "First", "point", "Second", "point"),
    ]
    assert kinds["slides"].split("\n")[1:3] == ["Top", "Bottom"]  # the line break parts the two words
    assert words(kinds, "master") == [
        "Layout",
        "words",
        "Master",
        "words",
    ]  # placeholders and unused layouts not
    assert words(kinds, "charts") == ["Chart", "words"]
    assert words(kinds, "smartart") == ["Art", "words"]
    assert words(kinds, "notes") == ["Note", "words"]
    assert words(kinds, "comments") == ["Comment", "words"]
    assert words(kinds, "labels") == ["1", "2"]
    assert left == {}


# HTML


def test_html_parts_words_at_blocks_and_leaves_out_what_is_hidden(tmp_path):
    page = tmp_path / "made.html"
    page.write_text(
        "<html><head><title>Tab title</title><style>p {color: red}</style></head><body>"
        "<div>first</div><div>second</div><p>para<br>broken</p>"
        "<span hidden>hiddenattr</span><div style='display: none'>nodisplay</div>"
        "<span style='visibility:hidden'>invisible</span>"
        "<table><tr><td>cellone</td><td>celltwo</td></tr></table>"
        "<select><option>Chosen</option><option>Other</option></select>"
        "<input type='submit' value='Send'><template>tmpl</template><noscript>noscr</noscript>"
        "<script>var x = 1;</script>in<b>line</b></body></html>",
        encoding="utf-8",
    )
    kinds, left = build(page, "html", tmp_path)
    assert words(kinds, "body") == [
        *("first", "second", "para", "broken", "cellone", "celltwo", "Chosen", "Send", "inline"),
    ]
    assert words(kinds, "title") == ["Tab", "title"]
    assert words(kinds, "options") == ["Other"]
    assert left == {}


# XLSX and XLSM

STRINGS = [
    "Alpha",
    "Hidden col text",
    "Far",
    "Hidden row text",
    "Merged",
    "Covered",
    "Masked",
    "Ghost",
    "Last words",
    "Secret",
    "Offset",
    "Cell words",
]


def sst(i):
    return f't="s"><v>{STRINGS.index(i)}</v>'


CELLS = [
    (
        f'<row r="1"><c r="A1" {sst("Alpha")}</c><c r="B1" s="1"><v>1234.5</v></c><c r="D1" {sst("Hidden col text")}</c>'
        f'<c r="F1" {sst("Far")}</c></row>'
    ),
    '<row r="2"><c r="A2" s="3"><v>45291</v></c><c r="B2" t="b"><v>1</v></c><c r="C2" t="e"><v>#N/A</v></c></row>',
    '<row r="3"><c r="C3" s="2"><v>0.25</v></c></row>',
    f'<row r="4" hidden="1"><c r="A4" {sst("Hidden row text")}</c></row>',
    f'<row r="5"><c r="A5" {sst("Merged")}</c><c r="B5" {sst("Covered")}</c></row>',
    '<row r="6"><c r="A6"><v>123456789012345</v></c><c r="B6"><v>0.1234567890123</v></c></row>',
    '<row r="7"><c r="A7"><f>1+1</f></c><c r="B7"><f>2+3</f><v>5</v></c></row>',
    f'<row r="8"><c r="A8" s="4" {sst("Masked")}</c><c r="B8" s="4"><v>42</v></c></row>',
    '<row r="9"><c r="A9"><v>3.14159</v></c><c r="B9" s="7"><v>12345</v></c></row>',
    '<row r="10"><c r="A10" s="5"><v>45291.5</v></c><c r="B10" s="8"><v>45291</v></c></row>',
    '<row r="11"><c r="A11" s="6"><v>45291</v></c><c r="B11" t="str"><f>"x"&amp;"y"</f><v>xy</v></c></row>',
    '<row r="12"><c r="A12" t="inlineStr"><is><t>Inline words</t></is></c></row>',
    '<row r="13"><c r="A13" s="3"><f>TODAY()</f><v>45000</v></c></row>',
    '<row r="14"><c r="A14" t="e"><f>_xlfn.SEQUENCE(2)</f><v>#SPILL!</v></c></row>',
    '<row r="15"><c r="A15"><f>SQRT(-1)</f></c></row>',
    '<row r="16"><c r="A16" s="9"><v>123</v></c></row>',
    '<row r="17"><c r="A17" s="3"><v>10</v></c></row>',
    f'<row r="18"><c r="A18" s="10" {sst("Ghost")}</c></row>',
    f'<row r="19"><c r="A19" {sst("Last words")}</c></row>',
]
STYLES = (
    f'<styleSheet xmlns="{S}"><numFmts count="5"><numFmt numFmtId="164" formatCode="#,##0.00"/>'
    '<numFmt numFmtId="165" formatCode=";;;"/><numFmt numFmtId="166" formatCode="[$-F800]dddd, mmmm dd, yyyy"/>'
    '<numFmt numFmtId="167" formatCode="0.0E+00"/><numFmt numFmtId="168" formatCode="[DBNum1]0"/></numFmts>'
    '<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><color rgb="FFFFFFFF"/><sz val="11"/>'
    '<name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill>'
    '<patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders>'
    '<cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="11"><xf numFmtId="0"/>'
    '<xf numFmtId="164" applyNumberFormat="1"/><xf numFmtId="9" applyNumberFormat="1"/>'
    '<xf numFmtId="14" applyNumberFormat="1"/><xf numFmtId="165" applyNumberFormat="1"/>'
    '<xf numFmtId="22" applyNumberFormat="1"/><xf numFmtId="166" applyNumberFormat="1"/>'
    '<xf numFmtId="167" applyNumberFormat="1"/><xf numFmtId="15" applyNumberFormat="1"/>'
    '<xf numFmtId="168" applyNumberFormat="1"/><xf numFmtId="0" fontId="1" applyFont="1"/></cellXfs></styleSheet>'
)
TYPES = {
    "rels": "application/vnd.openxmlformats-package.relationships+xml",
    "xml": "application/xml",
    "vml": "application/vnd.openxmlformats-officedocument.vmlDrawing",
    "bin": "application/vnd.ms-office.vbaProject",
}
OVERRIDES = {
    "/xl/styles.xml": "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml",
    "/xl/sharedStrings.xml": "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml",
    "/xl/drawings/drawing1.xml": "application/vnd.openxmlformats-officedocument.drawing+xml",
    "/xl/charts/chart1.xml": "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
    "/xl/comments1.xml": "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
    "/xl/activeX/activeX1.xml": "application/vnd.ms-office.activeX+xml",
}


def workbook_file(path, sheets, extra=None, macro=False):
    """A workbook of sheets (name, state, sheet XML) with the shared strings and styles above."""
    main = (
        "application/vnd.ms-excel.sheet.macroEnabled.main+xml"
        if macro
        else ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml")
    )
    sheet_type = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"
    extra = extra or {}
    overrides = {"/xl/workbook.xml": main}
    overrides |= {f"/xl/worksheets/sheet{i}.xml": sheet_type for i in range(1, len(sheets) + 1)}
    overrides |= {k: v for k, v in OVERRIDES.items() if k.lstrip("/") in extra or k in ("/xl/styles.xml",)}
    overrides["/xl/sharedStrings.xml"] = OVERRIDES["/xl/sharedStrings.xml"]
    types = "".join(f'<Default Extension="{k}" ContentType="{v}"/>' for k, v in TYPES.items())
    types += "".join(f'<Override PartName="{k}" ContentType="{v}"/>' for k, v in overrides.items())
    listed = ""
    for i, (name, state, _) in enumerate(sheets, 1):
        hidden = f' state="{state}"' if state else ""
        listed += f'<sheet name="{name}" sheetId="{i}"{hidden} r:id="rId{i}"/>'

    links = [(f"rId{i}", "worksheet", f"worksheets/sheet{i}.xml") for i in range(1, len(sheets) + 1)]
    links += [("rId10", "styles", "styles.xml"), ("rId11", "sharedStrings", "sharedStrings.xml")]
    if macro:
        links.append(
            ("rId12", "http://schemas.microsoft.com/office/2006/relationships/vbaProject", "vbaProject.bin")
        )
    parts = {
        "[Content_Types].xml": f'<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">{types}'
        "</Types>",
        "_rels/.rels": relationships(("rId1", "officeDocument", "xl/workbook.xml")),
        "xl/workbook.xml": f'<workbook xmlns="{S}" xmlns:r="{R}"><sheets>{listed}</sheets></workbook>',
        "xl/_rels/workbook.xml.rels": relationships(*links),
        "xl/styles.xml": STYLES,
        "xl/sharedStrings.xml": f'<sst xmlns="{S}">'
        + "".join(f"<si><t>{s}</t></si>" for s in STRINGS)
        + "</sst>",
        **{f"xl/worksheets/sheet{i}.xml": body for i, (_, _, body) in enumerate(sheets, 1)},
        **extra,
    }
    if macro:
        parts["xl/vbaProject.bin"] = b"not a real project"
    return package(path, parts)


def sheet(rows, tail=""):
    return f'<worksheet xmlns="{S}" xmlns:r="{R}">{rows}{tail}</worksheet>'


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_a_workbook_shows_its_cells_as_libreoffice_shows_them_and_counts_what_it_leaves_out(tmp_path, fmt):
    shown = sheet(
        '<cols><col min="4" max="4" hidden="1" width="9"/></cols><sheetData>'
        + "".join(CELLS)
        + "</sheetData>",
        '<mergeCells count="1"><mergeCell ref="A5:B5"/></mergeCells>',
    )
    gone = sheet(f'<sheetData><row r="1"><c r="A1" {sst("Secret")}</c></row></sheetData>')
    third = sheet(f'<sheetData><row r="3"><c r="C3" {sst("Offset")}</c></row></sheetData>')
    path = workbook_file(
        tmp_path / f"made.{fmt}",
        [("Shown", "", shown), ("Gone", "hidden", gone), ("Third", "", third)],
        macro=fmt == "xlsm",
    )
    kinds, left = build(path, fmt, tmp_path)
    assert [row.split("\t") for row in kinds["cells"].split("\n")] == [
        ["Alpha", "1,234.50", "Far"],  # the hidden column left out
        ["12/31/2023", "TRUE", "#N/A"],
        ["25%"],  # the hidden row left out
        ["Merged"],  # the covered cell of a merged range left out
        ["2", "5"],  # a formula without a stored result as LibreOffice calculates it
        ["3.14159", "1.2E+04"],  # the text and the number of the format ;;; show nothing
        ["12/31/2023 12:00", "31-Dec-23"],
        ["Sunday, December 31, 2023", "xy"],
        ["Inline words"],
        ["Last words"],
        ["Offset"],  # the third sheet; the hidden one left out
    ]
    assert left == {
        "general_long": 2,
        "volatile": 1,
        "newer_error": 1,
        "libreoffice_error": 1,
        "native_numerals": 1,
        "early_date": 1,
    }
    assert words(kinds, "white") == ["Ghost"]
    # the cells left out are neutral: what LibreOffice shows and the value stored, so a reader that writes either is
    # neither rewarded nor charged
    stored = sorted(line.split("\t")[1] for line in kinds["left"].split("\n"))
    assert stored == sorted(["123456789012345", "0.1234567890123", "45000", "#SPILL!", "", "123", "10"])
    assert "Err:502" in kinds["left"]
    assert set(kinds) == {"cells", "white", "left"}


def test_a_cell_or_a_row_without_an_address_follows_the_one_before_it(tmp_path):
    rows = (
        '<cols><col min="3" max="3" width="9" hidden="1"/></cols><sheetData>'
        f'<row r="1"><c r="A1" {sst("Alpha")}</c><c r="B1" s="1"><v>1234.5</v></c>'
        f'<c r="C1" {sst("Hidden col text")}</c><c r="D1" {sst("Far")}</c></row>'
        f'<row r="2" hidden="1"><c r="A2" {sst("Hidden row text")}</c></row>'
        f'<row r="3"><c r="A3"/><c r="B3" {sst("Offset")}</c></row>'
        f'<row r="7"><c r="A7" {sst("Cell words")}</c><c r="B7"><v>5</v></c></row>'
        f'<row r="8"><c r="A8" {sst("Last words")}</c></row></sheetData>'
    )
    # The address is optional: some programs write none for the cells, some none for the rows that follow each other.
    cells = re.sub(r'<c r="[A-Z]+[0-9]+"', "<c", rows)
    both = re.sub(r'<row r="[1238]"', "<row", cells)
    assert len({rows, cells, both}) == 3
    for i, body in enumerate((rows, cells, both)):
        kinds, left = build(
            workbook_file(tmp_path / f"{i}.xlsx", [("Data", "", sheet(body))]), "xlsx", tmp_path
        )
        assert kinds["cells"].split("\n") == ["Alpha\t1,234.50\tFar", "Offset", "Cell words\t5", "Last words"]
        assert left == {}


def three_languages(path):
    """A workbook of an English, a Russian and a Chinese sheet name, each sheet with one text of its own."""
    return workbook_file(
        path,
        [
            (name, "", sheet(f'<sheetData><row r="1"><c r="A1" {sst(text)}</c></row></sheetData>'))
            for name, text in (
                ("Data", "Alpha"),
                ("\u041b\u0438\u0441\u04422", "Far"),
                ("\u5de5\u4f5c\u88683", "Offset"),
            )
        ],
    )


def test_a_workbook_keeps_the_sheets_whose_names_are_not_ascii(tmp_path):
    kinds, left = build(three_languages(tmp_path / "three.xlsx"), "xlsx", tmp_path)
    assert kinds["cells"].split("\n") == ["Alpha", "Far", "Offset"] and left == {}


@pytest.mark.skipif(not sys.platform.startswith("linux"), reason="LOCPATH is of the GNU C library")
def test_the_run_stops_where_the_locale_of_libreoffice_is_not_installed(tmp_path):
    # As on the machine of the public files' first references. LibreOffice then named two of the three sheets "?" and
    # wrote no file for them, and the workbook had a reference of the English sheet's words alone.
    (tmp_path / "none").mkdir()
    (tmp_path / "scratch").mkdir()
    path = three_languages(tmp_path / "three.xlsx")
    code = (
        "import runpy, sys\nfrom pathlib import Path\nbuild = runpy.run_path(sys.argv[1])['build']\n"
        "print(build((Path(sys.argv[2]), 'xlsx', Path(sys.argv[3])))[2:4])"
    )
    command = [sys.executable, "-c", code, str(HERE / "seen.py"), str(path), str(tmp_path / "scratch")]
    env = {**os.environ, "LOCPATH": str(tmp_path / "none")}  # no locale is found there
    run = subprocess.run(command, check=False, capture_output=True, text=True, env=env)
    assert (run.returncode, run.stdout) == (1, "")
    assert "The locale en_US.UTF-8 is not installed." in run.stderr


def test_a_workbook_with_a_visible_sheet_that_libreoffice_does_not_write_has_no_reference(tmp_path):
    (tmp_path / "scratch").mkdir()
    one, two = (
        sheet(f'<sheetData><row r="1"><c r="A1" {sst(text)}</c></row></sheetData>')
        for text in ("Alpha", "Far")
    )
    # LibreOffice leaves out a sheet whose name has a sign that Excel forbids. An empty sheet has a file.
    empty = sheet("<sheetData/>")
    for state, want in (("", "MissingSheet"), ("hidden", "ok")):
        path = workbook_file(
            tmp_path / f"sheets{state}.xlsx", [("Data", "", one), ("a/b", state, two), ("None", "", empty)]
        )
        name, fmt, status, kinds, _ = seen.build((path, "xlsx", tmp_path / "scratch"))
        assert (name, fmt, status) == (path.name, "xlsx", want)
        assert kinds == ({"cells": "Alpha"} if want == "ok" else {})


def test_a_workbook_gives_shapes_charts_controls_comments_and_print_headers_as_kinds_of_their_own(tmp_path):
    anchor = (
        "<xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row>"
        "<xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff>"
        "<xdr:row>3</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>{}<xdr:clientData/></xdr:twoCellAnchor>"
    )

    def box(number, text, hidden=False):
        flag = ' hidden="1"' if hidden else ""
        return anchor.format(
            f'<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="{number}" name="Box {number}"{flag}/><xdr:cNvSpPr txBox="1"/>'
            '</xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></a:xfrm>'
            '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/>'
            f"<a:p><a:r><a:t>{text}</a:t></a:r></a:p></xdr:txBody></xdr:sp>"
        )

    frame = anchor.format(
        '<xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="4" name="Chart"/><xdr:cNvGraphicFramePr/>'
        '</xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic>'
        '<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="rId1"/>'
        "</a:graphicData></a:graphic></xdr:graphicFrame>"
    )
    vml = (
        '<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" '
        'xmlns:x="urn:schemas-microsoft-com:office:excel"><v:shape id="_x0000_s1025" type="#_x0000_t201" '
        'style="position:absolute"><v:textbox><div style="text-align:center"><font face="Calibri">Run report'
        '</font></div></v:textbox><x:ClientData ObjectType="Button"><x:Anchor>1, 0, 1, 0, 2, 0, 2, 0</x:Anchor>'
        '</x:ClientData></v:shape><v:shape id="_x0000_s1026" type="#_x0000_t202" '
        'style="position:absolute;visibility:hidden"><v:textbox><div>Note box</div></v:textbox>'
        '<x:ClientData ObjectType="Note"><x:Row>0</x:Row><x:Column>0</x:Column></x:ClientData></v:shape></xml>'
    )
    data = sheet(
        f'<sheetData><row r="1"><c r="A1" {sst("Cell words")}</c><c r="B1"><v>1</v></c></row></sheetData>',
        '<headerFooter><oddHeader>&amp;CPrint header</oddHeader></headerFooter><drawing r:id="rId1"/>'
        '<legacyDrawing r:id="rId2"/>',
    )
    extra = {
        "xl/worksheets/_rels/sheet1.xml.rels": relationships(
            ("rId1", "drawing", "../drawings/drawing1.xml"),
            ("rId2", "vmlDrawing", "../drawings/vmlDrawing1.vml"),
            ("rId3", "comments", "../comments1.xml"),
            ("rId4", "control", "../activeX/activeX1.xml"),
        ),
        "xl/drawings/drawing1.xml": f'<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{A}" xmlns:r="{R}" xmlns:c="{C}">'
        + box(2, "Shape words")
        + box(3, "Hidden box", hidden=True)
        + frame
        + "</xdr:wsDr>",
        "xl/drawings/_rels/drawing1.xml.rels": relationships(("rId1", "chart", "../charts/chart1.xml")),
        "xl/charts/chart1.xml": chart("Chart words", ["Cat A"]),
        "xl/drawings/vmlDrawing1.vml": vml,
        "xl/comments1.xml": f'<comments xmlns="{S}"><authors><author>Someone</author></authors><commentList>'
        '<comment ref="A1" authorId="0"><text><r><t>Comment words</t></r></text></comment></commentList>'
        "</comments>",
        "xl/activeX/activeX1.xml": '<ax:ocx xmlns:ax="http://schemas.microsoft.com/office/2006/activeX" '
        'ax:classid="{D7053240-CE69-11CD-A777-00DD01143C57}" ax:persistence="persistPropertyBag"/>',
    }
    kinds, left = build(workbook_file(tmp_path / "parts.xlsx", [("Data", "", data)], extra), "xlsx", tmp_path)
    assert kinds["cells"].split("\t") == ["Cell words", "1"]
    assert words(kinds, "shapes") == ["Shape", "words"]  # the hidden box left out
    assert words(kinds, "charts") == ["Chart", "words", "Cat", "A"]
    assert words(kinds, "controls") == ["Run", "report"]  # the note's box is a comment, not a control
    assert words(kinds, "comments") == ["Comment", "words"]  # not the author's name
    assert words(kinds, "print") == ["Print", "header"]
    assert left == {"activex": 1}


def test_words_are_counted_by_the_tokenizer_of_the_rescored_rule():
    assert seen.words("Alpha beta, 1,234.50 [link](https://example.org) 中文") == [
        *("alpha", "beta", "1234", "50", "link", "中", "文"),
    ]


def test_the_kinds_have_the_roles_of_the_conditions():
    assert {k for k, role in seen.KINDS["xlsx"].items() if role == seen.MAIN} == {"cells"}
    assert {k for k, role in seen.KINDS["xlsx"].items() if role == seen.OWN} == {
        "shapes",
        "charts",
        "controls",
    }
    assert {k for k, role in seen.KINDS["docx"].items() if role == seen.MAIN} == {
        "body",
        "headers",
        "notes",
        "charts",
        "smartart",
    }
    assert {k for k, role in seen.KINDS["pptx"].items() if role == seen.MAIN} == {
        "slides",
        "master",
        "charts",
        "smartart",
    }
    neutral = {  # shown only on request, or not settled by the file: neither rewarded nor charged
        "docx": {"comments", "white", "labels", "values", "alt", "inside"},
        "pptx": {"notes", "comments", "labels", "values", "alt", "inside"},
        "xlsx": {"comments", "print", "white", "left", "values", "alt", "inside"},
        "xlsm": {"comments", "print", "white", "left", "values", "alt", "inside"},
        "html": {"title", "options", "alt"},
        "pdf": {"inside"},  # what stands in the file but not on its pages (rule 24 of CONDITIONS-040.md)
    }
    for fmt in seen.FORMATS:
        assert {k for k, role in seen.KINDS[fmt].items() if role == seen.NEUTRAL} == neutral[fmt]
    assert seen.KINDS["xlsm"] == seen.KINDS["xlsx"]
    # unseen words leave the text; so do later copies of running heads, which are neutral then (CONDITIONS-040.md)
    # and a reader may join the halves of the words that the end of a line divides
    roles = {"text": seen.MAIN, "unseen": seen.UNSEEN, "copies": seen.EXEMPT, "divided": seen.HALVES}
    assert seen.KINDS["pdf"] == {**roles, "inside": seen.NEUTRAL}
    exempt = {(fmt, k) for fmt in seen.FORMATS for k, role in seen.KINDS[fmt].items() if role == seen.EXEMPT}
    assert exempt == {("pdf", "copies"), ("pptx", "covered")}


# Faults of the rule found after the first scores (16 December 2026), each tested here before its repair


CX = "http://schemas.microsoft.com/office/drawing/2014/chartex"
CHART_EX = "http://schemas.microsoft.com/office/2014/relationships/chartEx"
WP = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"


def series_chart(title, series, categories, multi=None, numbers=None):
    """A bar chart whose series share their categories: [(name, values)]; `multi` gives multi-level categories as
    [[(index, label)] per level], `numbers` categories that are numbers."""
    if multi is not None:
        levels = "".join(
            "<c:lvl>" + "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in level) + "</c:lvl>"
            for level in multi
        )
        cat = f"<c:cat><c:multiLvlStrRef><c:f>D!$A$2</c:f><c:multiLvlStrCache>{levels}</c:multiLvlStrCache>"
        cat += "</c:multiLvlStrRef></c:cat>"
    elif numbers is not None:
        points = "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in enumerate(numbers))
        cat = f"<c:cat><c:numRef><c:f>D!$A$2</c:f><c:numCache><c:formatCode>General</c:formatCode>{points}"
        cat += "</c:numCache></c:numRef></c:cat>"
    else:
        points = "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in enumerate(categories))
        cat = f"<c:cat><c:strRef><c:f>D!$A$2</c:f><c:strCache>{points}</c:strCache></c:strRef></c:cat>"
    body = ""
    for n, (name, values) in enumerate(series):
        points = "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in enumerate(values))
        body += (
            f"<c:ser><c:idx val='{n}'/><c:order val='{n}'/><c:tx><c:strRef><c:f>D!$B$1</c:f><c:strCache>"
            f'<c:pt idx="0"><c:v>{name}</c:v></c:pt></c:strCache></c:strRef></c:tx>{cat}<c:val><c:numRef>'
            f"<c:f>D!$B$2</c:f><c:numCache><c:formatCode>General</c:formatCode>{points}</c:numCache></c:numRef>"
            "</c:val></c:ser>"
        )
    return (
        f'<c:chartSpace xmlns:c="{C}" xmlns:a="{A}"><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r>'
        f"<a:t>{title}</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:barDir val='col'/>"
        f"{body}<c:axId val='1'/><c:axId val='2'/></c:barChart></c:plotArea><c:legend><c:legendPos val='r'/>"
        "</c:legend></c:chart></c:chartSpace>"
    )


def map_chart():
    return (
        f'<cx:chartSpace xmlns:cx="{CX}" xmlns:a="{A}"><cx:chartData><cx:data id="0"><cx:strDim type="cat">'
        '<cx:f>S!$A$2:$A$3</cx:f><cx:lvl ptCount="2"><cx:pt idx="0">Region A</cx:pt><cx:pt idx="1">Region B</cx:pt>'
        '</cx:lvl></cx:strDim><cx:numDim type="colorVal"><cx:f>S!$B$2:$B$3</cx:f><cx:lvl ptCount="2" '
        'formatCode="General"><cx:pt idx="0">11</cx:pt><cx:pt idx="1">22</cx:pt></cx:lvl></cx:numDim></cx:data>'
        "</cx:chartData><cx:chart><cx:title><cx:tx><cx:txData><cx:v>Map title</cx:v></cx:txData></cx:tx>"
        '</cx:title><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="regionMap"><cx:tx><cx:txData>'
        "<cx:f>S!$B$1</cx:f><cx:v>Population</cx:v></cx:txData></cx:tx><cx:dataId val='0'/></cx:series>"
        "</cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>"
    )


def headed(tmp_path, name, body, links, parts, even=False):
    ns = f'xmlns:w="{W}" xmlns:r="{R}"'
    every = {
        "word/document.xml": f"<w:document {ns}><w:body>{body}</w:body></w:document>",
        "word/_rels/document.xml.rels": relationships(*links, ("rSet", "settings", "settings.xml")),
        "word/settings.xml": f"<w:settings {ns}>{'<w:evenAndOddHeaders/>' if even else ''}</w:settings>",
        **{
            f"word/{part}": f"<w:{part[:3] if part.startswith('header') else 'ftr'} {ns}>{xml}</w:"
            f"{part[:3] if part.startswith('header') else 'ftr'}>"
            for part, xml in parts.items()
        },
    }
    return build(package(tmp_path / name, every), "docx", tmp_path)


def test_docx_counts_the_headers_and_footers_that_its_sections_show_each_text_once(tmp_path):
    page = (
        "<w:p><w:r><w:t xml:space='preserve'>Page </w:t></w:r><w:fldSimple w:instr=' PAGE '><w:r><w:t>{}</w:t>"
        "</w:r></w:fldSimple><w:r><w:t xml:space='preserve'> of </w:t></w:r><w:r><w:fldChar w:fldCharType='begin'/>"
        "</w:r><w:r><w:instrText xml:space='preserve'> NUMPAGES </w:instrText></w:r><w:r>"
        "<w:fldChar w:fldCharType='separate'/></w:r><w:r><w:t>9</w:t></w:r><w:r><w:fldChar w:fldCharType='end'/>"
        "</w:r></w:p>"
    )
    body = (
        "<w:p><w:pPr><w:sectPr><w:headerReference w:type='default' r:id='rDef'/>"
        "<w:headerReference w:type='first' r:id='rFirst'/><w:headerReference w:type='even' r:id='rEven'/>"
        "<w:footerReference w:type='default' r:id='rFoot1'/><w:titlePg/></w:sectPr></w:pPr>"
        "<w:r><w:t>One</w:t></w:r></w:p>"
        + wp("Two")
        + "<w:sectPr><w:headerReference w:type='first' r:id='rFirst2'/>"
        "<w:footerReference w:type='default' r:id='rFoot2'/></w:sectPr>"
    )
    links = [
        ("rDef", "header", "header1.xml"),
        ("rFirst", "header", "header2.xml"),
        ("rEven", "header", "header3.xml"),
        ("rFirst2", "header", "header4.xml"),
        ("rOrphan", "header", "header5.xml"),
        ("rFoot1", "footer", "footer1.xml"),
        ("rFoot2", "footer", "footer2.xml"),
    ]
    parts = {
        "header1.xml": wp("Default header"),
        "header2.xml": wp("First header"),
        "header3.xml": wp("Even header"),  # even pages differ only where the settings say so
        "header4.xml": wp("Second first"),  # the second section has no title page
        "header5.xml": wp("Orphan header"),  # no section uses it
        "footer1.xml": wp("Same footer") + page.format("5"),
        "footer2.xml": wp("Same footer") + page.format("7"),  # the same footer, on later pages
    }
    kinds, _ = headed(tmp_path, "sections.docx", body, links, parts)
    assert words(kinds, "body") == ["One", "Two"]
    assert words(kinds, "headers") == ["Same", "footer", "Page", "of", "Default", "header", "First", "header"]
    assert words(kinds, "labels") == ["5", "9"]  # the page numbers that the program makes on each page
    kinds, _left = headed(tmp_path, "even.docx", body, links, parts, even=True)
    assert "Even" in words(kinds, "headers") and "Second" not in words(kinds, "headers")


def test_docx_headers_that_differ_only_in_spacing_are_the_same_text(tmp_path):
    body = (
        "<w:p><w:pPr><w:sectPr><w:footerReference w:type='default' r:id='rF1'/></w:sectPr></w:pPr>"
        "<w:r><w:t>One</w:t></w:r></w:p>"
        + wp("Two")
        + "<w:sectPr><w:footerReference w:type='default' r:id='rF2'/>"
        "</w:sectPr>"
    )
    links = [("rF1", "footer", "footer1.xml"), ("rF2", "footer", "footer2.xml")]
    spaced = "<w:p><w:r><w:t xml:space='preserve'>Annual report  </w:t></w:r><w:r><w:tab/></w:r></w:p>"
    parts = {"footer1.xml": wp("Annual report"), "footer2.xml": spaced}
    kinds, _ = headed(tmp_path, "spacing.docx", body, links, parts)
    assert words(kinds, "headers") == ["Annual", "report"]


def test_docx_white_text_is_white_only_without_a_darker_shade_and_still_parts_words(tmp_path):
    grey = "<w:rPr><w:color w:val='A6A6A6' w:themeColor='background1' w:themeShade='A6'/></w:rPr>"
    white = "<w:rPr><w:color w:val='FFFFFF'/></w:rPr>"
    tint = "<w:rPr><w:color w:val='FFFFFF' w:themeColor='background1' w:themeTint='99'/></w:rPr>"
    body = (
        f"<w:p><w:r><w:t>requirements</w:t></w:r><w:r>{grey}<w:t xml:space='preserve'> </w:t></w:r>"
        f"<w:r><w:t>and</w:t></w:r><w:r>{grey}<w:t xml:space='preserve'> </w:t></w:r><w:r><w:t>more</w:t></w:r>"
        f"</w:p><w:p><w:r><w:t>left</w:t></w:r><w:r>{white}<w:t>ghost</w:t></w:r><w:r><w:t>right</w:t></w:r></w:p>"
        f"<w:p><w:r>{grey}<w:t>Greyword</w:t></w:r><w:r>{tint}<w:t xml:space='preserve'> tinted</w:t></w:r></w:p>"
    )
    kinds, _left = headed(tmp_path, "white.docx", body, [], {})
    assert words(kinds, "body") == ["requirements", "and", "more", "left", "right", "Greyword"]
    assert words(kinds, "white") == ["ghost", "tinted"]


def test_a_chart_shows_each_category_and_series_once_and_its_numbers_are_neutral(tmp_path):
    ns = f'xmlns:w="{W}" xmlns:r="{R}" xmlns:wp="{WP}" xmlns:a="{A}"'
    picture = (
        "<w:p><w:r><w:drawing><wp:inline><wp:docPr id='1' name='Picture 1' descr='Alt words' title='Alt title'/>"
        "</wp:inline></w:drawing></w:r></w:p>"
    )
    parts = {
        "word/document.xml": f"<w:document {ns}><w:body>{wp('Body')}{picture}<w:sectPr/></w:body></w:document>",
        "word/_rels/document.xml.rels": relationships(
            ("rC", "chart", "charts/chart1.xml"),
            ("rM", "chart", "charts/chart2.xml"),
            ("rN", "chart", "charts/chart3.xml"),
            ("rX", CHART_EX, "charts/chartEx1.xml"),
        ),
        "word/charts/chart1.xml": series_chart(
            "Sales", [("North", ["10", "20", "30"]), ("South", ["40", "50", "60"])], ["Q1", "Q2", "Q3"]
        ),
        "word/charts/chart2.xml": series_chart(
            "Cities",
            [("Visits", ["1", "2", "3"])],
            [],
            multi=[[(0, "SF"), (1, "LA"), (2, "NY")], [(0, "CA"), (2, "NY")]],
        ),
        "word/charts/chart3.xml": series_chart("Years", [("Rate", ["7", "8"])], [], numbers=["2019", "2020"]),
        "word/charts/chartEx1.xml": map_chart(),
    }
    kinds, _left = build(package(tmp_path / "charts.docx", parts), "docx", tmp_path)
    assert words(kinds, "charts") == [
        *("Sales", "North", "Q1", "Q2", "Q3", "South"),  # the categories once, not once for each series
        *("Cities", "Visits", "SF", "LA", "NY", "CA", "NY"),  # every level of multi-level categories
        *("Years", "Rate"),
        *("Map", "title", "Population", "Region", "A", "Region", "B"),  # a chart of the newer kind (chartEx)
    ]
    assert words(kinds, "values") == [
        *("10", "20", "30", "40", "50", "60", "1", "2", "3", "2019", "2020", "7", "8", "11", "22"),
    ]
    assert sorted(words(kinds, "alt")) == sorted(["Alt", "words", "Alt", "title"])  # shown on request


def test_pptx_leaves_out_layout_shapes_off_the_slide_and_keeps_alt_text_neutral(tmp_path):
    ns = f'xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}"'

    def slide(content, tag="p:sld"):
        return f"<{tag} {ns}><p:cSld><p:spTree>{content}</p:spTree></p:cSld></{tag}>"

    described = shape(1, para("Slide words")).replace("name='s1'", "name='s1' descr='Described shape'")
    parts = {
        "ppt/presentation.xml": f"<p:presentation {ns}><p:sldIdLst><p:sldId id='256' r:id='rId2'/></p:sldIdLst>"
        "<p:sldSz cx='9144000' cy='6858000'/></p:presentation>",
        "ppt/_rels/presentation.xml.rels": relationships(("rId2", "slide", "slides/slide1.xml")),
        "ppt/slides/slide1.xml": slide(described),
        "ppt/slides/_rels/slide1.xml.rels": relationships(
            ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
            ("rId2", CHART_EX, "../charts/chartEx1.xml"),
        ),
        "ppt/slideLayouts/slideLayout1.xml": slide(
            shape(1, para("Layout words")) + shape(2, para("Designer note"), x=10_000_000), "p:sldLayout"
        ),
        "ppt/charts/chartEx1.xml": map_chart(),
    }
    kinds, _left = build(package(tmp_path / "made.pptx", parts), "pptx", tmp_path)
    assert words(kinds, "slides") == ["Slide", "words"]
    assert words(kinds, "master") == [
        "Layout",
        "words",
    ]  # the shape that lies wholly off the slide is not shown
    assert words(kinds, "charts") == ["Map", "title", "Population", "Region", "A", "Region", "B"]
    assert words(kinds, "values") == ["11", "22"]
    assert words(kinds, "alt") == ["Described", "shape"]


def test_html_alt_text_and_titles_of_elements_are_neutral(tmp_path):
    page = tmp_path / "alt.html"
    page.write_text(
        "<html><body><p>Seen <abbr title='Tip words'>abbr</abbr></p><img src='x.png' alt='Image words'></body></html>",
        encoding="utf-8",
    )
    kinds, _left = build(page, "html", tmp_path)
    assert words(kinds, "body") == ["Seen", "abbr"]
    assert sorted(words(kinds, "alt")) == sorted(["Tip", "words", "Image", "words"])


def labelled_chart():
    """Four series: labels of the series in a percent format; the group's labels in a thousands format; labels
    deleted; labels off but for one point."""

    def ser(n, name, values, code, labels=""):
        points = "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in enumerate(values))
        return (
            f"<c:ser><c:idx val='{n}'/><c:order val='{n}'/><c:tx><c:v>{name}</c:v></c:tx>{labels}<c:cat><c:strRef>"
            "<c:f>D!$A$2</c:f><c:strCache><c:pt idx='0'><c:v>East</c:v></c:pt><c:pt idx='1'><c:v>West</c:v>"
            f"</c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>D!$B$2</c:f><c:numCache><c:formatCode>"
            f"{code}</c:formatCode>{points}</c:numCache></c:numRef></c:val></c:ser>"
        )

    percent = "<c:dLbls><c:numFmt formatCode='0.0%' sourceLinked='0'/><c:showVal val='1'/></c:dLbls>"
    deleted = "<c:dLbls><c:delete val='1'/></c:dLbls>"
    one = "<c:dLbls><c:dLbl><c:idx val='1'/><c:showVal val='1'/></c:dLbl><c:showVal val='0'/></c:dLbls>"
    body = (
        ser(0, "Share", ["0.25", "0.5"], "General", percent)
        + ser(1, "Sales", ["1234.5", "7"], "#,##0")
        + ser(2, "Hidden", ["11", "12"], "General", deleted)
        + ser(3, "Single", ["30", "40.5"], "General", one)
    )
    return (
        f'<c:chartSpace xmlns:c="{C}" xmlns:a="{A}"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/>'
        f"{body}<c:dLbls><c:showVal val='1'/></c:dLbls><c:axId val='1'/><c:axId val='2'/></c:barChart>"
        "</c:plotArea><c:legend><c:legendPos val='r'/></c:legend></c:chart></c:chartSpace>"
    )


def test_numbers_that_a_chart_prints_as_data_labels_are_shown_through_their_format(tmp_path):
    labelled_map = map_chart().replace(
        "<cx:dataId val='0'/>",
        "<cx:dataId val='0'/><cx:dataLabels><cx:visibility seriesName='0' categoryName='0' value='1'/>"
        "</cx:dataLabels>",
    )
    parts = {
        "word/document.xml": f'<w:document xmlns:w="{W}"><w:body>{wp("Body")}<w:sectPr/></w:body></w:document>',
        "word/_rels/document.xml.rels": relationships(
            ("rC", "chart", "charts/chart1.xml"), ("rX", CHART_EX, "charts/chartEx1.xml")
        ),
        "word/charts/chart1.xml": labelled_chart(),
        "word/charts/chartEx1.xml": labelled_map,
    }
    kinds, _ = build(package(tmp_path / "labels.docx", parts), "docx", tmp_path)
    charts = words(kinds, "charts")
    assert charts[:10] == [
        "Share",
        "East",
        "West",
        "25.0%",
        "50.0%",
        "Sales",
        "1,235",
        "7",
        "Hidden",
        "Single",
    ]
    assert charts[10:] == ["40.5", "Map", "title", "Population", "Region", "A", "Region", "B", "11", "22"]
    assert words(kinds, "values") == ["11", "12", "30"]  # labels deleted, or off for that point


def test_the_labels_of_a_chart_have_no_reading_order_among_themselves():
    kinds = {"slides": "Alpha beta gamma", "charts": "Sales by region\nNorth\nSouth\nQ1\nQ2\nQ3"}
    tokens = {k: seen.words(v) for k, v in kinds.items()}
    lines = {"charts": [seen.words(line) for line in kinds["charts"].split("\n")]}
    table = seen.words(
        "Alpha beta gamma\n\nSales by region\n\n| | North | South |\n| Q1 | 10 | 40 |\n| Q2 | 20 | 50 |"
    )
    row = seen.measure(tokens, "pptx", table, lines)
    assert (row["order_expected"], row["order_matched"]) == (2, 2)  # within the title only
    assert (row["expected"], row["matched"]) == (14, 12)  # "Q1" is two words, "q" and "1"; Q3 is not written


# The measures, on made-up text: what is kept, what is charged and what is neither


def test_a_reader_is_charged_for_what_nobody_sees_and_for_writing_twice_but_not_for_neutral_text():
    kinds = {
        "cells": "Alpha beta gamma delta\t2023",
        "charts": "Chart words",
        "comments": "Note text",
        "left": "123456789012345\t123456789012345",
    }
    tokens = {k: seen.words(v) for k, v in kinds.items()}
    reader = seen.words("Alpha beta gamma delta 2023 Chart words Note text 123456789012345 Alpha extra")
    row = seen.measure(tokens, "xlsx", reader)
    # every main word kept, in order; the chart's words are its own kind and count as shown
    assert (row["expected"], row["matched"], row["recall"]) == (5, 5, 1.0)
    assert (row["order_expected"], row["order_matched"], row["order_recall"]) == (3, 3, 1.0)
    assert (row["number_expected"], row["number_matched"]) == (1, 1)
    assert (row["charts_expected"], row["charts_matched"]) == (2, 2)
    # the comment and the cell left out are neither rewarded nor charged; the second Alpha and "extra" are charged
    assert (row["excused"], row["reported"], row["shown_matched"]) == (3, 9, 7)
    assert row["precision"] == round(7 / 9, 8)
    twice = seen.measure(tokens, "xlsx", seen.words("Alpha beta gamma delta 2023 " * 2))
    assert (twice["recall"], twice["precision"]) == (1.0, 0.5)
    some = seen.measure(tokens, "xlsx", seen.words("beta alpha"))
    assert (some["recall"], some["precision"], some["order_recall"]) == (0.4, 1.0, 0.0)
    nothing = seen.measure(tokens, "xlsx", [])
    assert (nothing["recall"], nothing["precision"]) == (0.0, 0)


def test_trigrams_do_not_cross_from_one_kind_to_the_next():
    tokens = {"body": seen.words("one two three"), "headers": seen.words("four five six")}
    row = seen.measure(tokens, "docx", seen.words("one two three four five six"))
    assert (row["order_expected"], row["order_matched"]) == (2, 2)


def test_the_summary_takes_means_over_files_and_keeps_failures_in():
    rows = [
        {
            "engine": "a",
            "format": "xlsx",
            **seen.measure({"cells": ["x", "y", "z"]}, "xlsx", ["x", "y", "z"]),
        },
        {"engine": "a", "format": "xlsx", **seen.measure({"cells": ["x", "y"], "charts": ["c"]}, "xlsx", [])},
    ]
    (row,) = seen.summary(rows)
    assert (row["files"], row["recall"], row["precision"]) == (2, 0.5, 0.5)
    assert (row["charts_files"], row["charts_recall"]) == (1, 0.0)


# The last repair, after the blind check (decided on 17 December 2026): what the rule says and the reference
# missed, in both versions. Each test fails on the rule as it stood at b1cea95.


def plain_series(n, name, values, categories=(), labels="", numbers=None, number_code="General"):
    """A series: its name, its text categories or categories that are numbers in a format, and its values."""
    if numbers is not None:
        points = "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in enumerate(numbers))
        cat = (
            f"<c:cat><c:numRef><c:f>D!$A$2</c:f><c:numCache><c:formatCode>{number_code}</c:formatCode>"
            f"<c:ptCount val='{len(numbers)}'/>{points}</c:numCache></c:numRef></c:cat>"
        )
    elif categories:
        points = "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in enumerate(categories))
        cat = (
            f"<c:cat><c:strRef><c:f>D!$A$2</c:f><c:strCache><c:ptCount val='{len(categories)}'/>{points}"
            "</c:strCache></c:strRef></c:cat>"
        )
    else:
        cat = ""
    tx = (
        f"<c:tx><c:strRef><c:f>D!$B$1</c:f><c:strCache><c:pt idx='0'><c:v>{name}</c:v></c:pt></c:strCache>"
        "</c:strRef></c:tx>"
    )
    points = "".join(f'<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>' for i, v in enumerate(values))
    return (
        f"<c:ser><c:idx val='{n}'/><c:order val='{n}'/>{tx}{labels}{cat}<c:val><c:numRef><c:f>D!$B$2</c:f>"
        f"<c:numCache><c:formatCode>General</c:formatCode><c:ptCount val='{len(values)}'/>{points}</c:numCache>"
        "</c:numRef></c:val></c:ser>"
    )


def bars(*series, vary="0"):
    return (
        f"<c:barChart><c:barDir val='col'/><c:varyColors val='{vary}'/>{''.join(series)}<c:axId val='1'/>"
        + ("<c:axId val='2'/></c:barChart>")
    )


LEGEND = "<c:legend><c:legendPos val='r'/></c:legend>"


def plain_chart(body, legend="", title=None, axes=""):
    """A chart; title None: none, "": the title that the program writes itself, else its text."""
    if title is None:
        head = "<c:autoTitleDeleted val='0'/>"
    elif title == "":
        head = "<c:title><c:overlay val='0'/></c:title><c:autoTitleDeleted val='0'/>"
    else:
        head = (
            f"<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{title}</a:t></a:r></a:p></c:rich></c:tx></c:title>"
            "<c:autoTitleDeleted val='0'/>"
        )
    return (
        f'<c:chartSpace xmlns:c="{C}" xmlns:a="{A}"><c:chart>{head}<c:plotArea>{body}{axes}</c:plotArea>{legend}'
        "</c:chart></c:chartSpace>"
    )


def chart_kinds(tmp_path, name, xml):
    """The kinds of a document whose only chart is this one."""
    parts = {
        "word/document.xml": f'<w:document xmlns:w="{W}"><w:body>{wp("Body")}<w:sectPr/></w:body></w:document>',
        "word/_rels/document.xml.rels": relationships(("rC", "chart", "charts/chart1.xml")),
        "word/charts/chart1.xml": xml,
    }
    kinds, _ = build(package(tmp_path / f"{name}.docx", parts), "docx", tmp_path)
    return words(kinds, "charts"), words(kinds, "values")


def test_a_chart_names_only_the_series_that_it_draws_where_it_draws_their_names(tmp_path):
    pair = (
        plain_series(0, "Alpha", ["1", "2"], ["Q1", "Q2"]),
        plain_series(1, "Beta", ["3", "4"], ["Q1", "Q2"]),
    )
    # no legend: the names show only when pointing at a bar, so they are neutral
    charts, values = chart_kinds(tmp_path, "nolegend", plain_chart(bars(*pair), title="No legend"))
    assert charts == ["No", "legend", "Q1", "Q2"]
    assert values == ["Alpha", "1", "2", "Beta", "3", "4"]
    # a legend names its series, but not one whose entry is deleted
    legend = (
        "<c:legend><c:legendPos val='r'/><c:legendEntry><c:idx val='1'/><c:delete val='1'/></c:legendEntry>"
    )
    charts, values = chart_kinds(tmp_path, "legend", plain_chart(bars(*pair), legend + "</c:legend>"))
    assert charts == ["Alpha", "Q1", "Q2"]
    assert values == ["1", "2", "Beta", "3", "4"]
    # a pie draws its first series only: the others are nowhere, not even on request; its legend names its
    # categories, and the title that the program writes itself ("Chart Title" for several series) is neutral
    pie = (
        "<c:pie3DChart><c:varyColors val='1'/>"
        + plain_series(0, "eee", ["1", "1", "1"], ["bbb", "ccc", "ddd"])
        + plain_series(1, "fff", ["2", "2", "2"], ["bbb", "ccc", "ddd"])
        + plain_series(2, "ggg", ["3", "3", "4"], ["bbb", "ccc", "ddd"])
        + "</c:pie3DChart>"
    )
    charts, values = chart_kinds(tmp_path, "pie", plain_chart(pie, LEGEND, title=""))
    assert charts == ["bbb", "ccc", "ddd"]
    assert values == ["Chart", "Title", "eee", "1", "1", "1"]
    # a chart of one series writes its name as its own title
    charts, values = chart_kinds(
        tmp_path, "solo", plain_chart(bars(plain_series(0, "Solo", ["5"], ["S1"])), title="")
    )
    assert (charts, values) == (["Solo", "S1"], ["5"])
    # data labels that show the series name; a title taken from a cell
    named = "<c:dLbls><c:showVal val='0'/><c:showSerName val='1'/></c:dLbls>"
    cell_title = plain_chart(bars(plain_series(0, "Named", ["6"], ["N1"], labels=named))).replace(
        "<c:autoTitleDeleted",
        "<c:title><c:tx><c:strRef><c:f>D!$A$1</c:f><c:strCache><c:pt idx='0'><c:v>Cell title</c:v></c:pt>"
        "</c:strCache></c:strRef></c:tx></c:title><c:autoTitleDeleted",
    )
    charts, values = chart_kinds(tmp_path, "named", cell_title)
    assert (charts, values) == (["Cell", "title", "Named", "N1"], ["6"])
    # the label of a point that the series does not have is drawn nowhere
    labels = "".join(
        f"<c:dLbl><c:idx val='{i}'/><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></c:rich>"
        "</c:tx></c:dLbl>"
        for i, text in ((0, "First label"), (2, "Ghost label"))
    )
    ghost = plain_series(0, "Labelled", ["7", "8"], ["L1", "L2"], labels=f"<c:dLbls>{labels}</c:dLbls>")
    charts, values = chart_kinds(tmp_path, "ghost", plain_chart(bars(ghost), LEGEND))
    assert (charts, values) == (["First", "label", "Labelled", "L1", "L2"], ["7", "8"])
    # series without categories: the program numbers the categories itself, 1, 2, ..., which are neutral
    plain = bars(plain_series(0, "soap", ["1", "4"]), plain_series(1, "shampoo", ["2", "3"]))
    charts, values = chart_kinds(tmp_path, "uncategorized", plain_chart(plain, LEGEND))
    assert charts == ["soap", "shampoo"]
    assert sorted(values) == sorted(["1", "2", "1", "4", "2", "3"])


def test_a_chart_gives_its_neutral_numbers_as_shown_and_the_labels_of_a_date_axis_as_dates(tmp_path):
    # a value stored in a long form is neutral as a cell without a format shows it, to 15 digits; the long form not
    long = plain_series(0, "Rate", ["4.4000000000000004", "12"], ["C1", "C2"])
    assert chart_kinds(tmp_path, "long", plain_chart(bars(long), LEGEND)) == (
        ["Rate", "C1", "C2"],
        ["4.4", "12"],
    )
    # a date axis draws a label at each major unit from its minimum to its maximum, through its number format; the
    # other dates are neutral as dates, and the serial numbers nobody sees
    months = ["41091", "41122", "41153", "41183", "41214", "41244", "41275"]  # 1 July 2012 to 1 January 2013
    line = (
        "<c:lineChart><c:grouping val='standard'/><c:varyColors val='0'/>"
        + plain_series(0, "Index", [str(i) for i in range(1, 8)], numbers=months, number_code="m/d/yyyy")
        + "<c:axId val='1'/><c:axId val='2'/></c:lineChart>"
    )
    axes = (
        "<c:dateAx><c:axId val='1'/><c:scaling><c:orientation val='minMax'/><c:max val='41275'/>"
        "<c:min val='41153'/></c:scaling><c:delete val='0'/><c:axPos val='b'/>"
        "<c:numFmt formatCode='mmm\\-yy' sourceLinked='0'/><c:tickLblPos val='nextTo'/><c:crossAx val='2'/>"
        "<c:auto val='1'/><c:lblOffset val='100'/><c:baseTimeUnit val='months'/><c:majorUnit val='3'/>"
        "<c:majorTimeUnit val='months'/></c:dateAx><c:valAx><c:axId val='2'/><c:scaling>"
        "<c:orientation val='minMax'/></c:scaling><c:delete val='0'/><c:axPos val='l'/><c:crossAx val='1'/>"
        "</c:valAx>"
    )
    charts, values = chart_kinds(tmp_path, "dates", plain_chart(line, LEGEND, axes=axes))
    assert charts == ["Index", "Sep-12", "Dec-12"]
    assert values == ["Jul-12", "Aug-12", "Oct-12", "Nov-12", "Jan-13", "1", "2", "3", "4", "5", "6", "7"]
    # categories in a date format on a text axis are each drawn, as dates
    days = plain_series(0, "Days", ["5", "6"], numbers=["45291", "45292"], number_code="m/d/yyyy")
    text_axis = (
        "<c:catAx><c:axId val='1'/><c:scaling><c:orientation val='minMax'/></c:scaling><c:delete val='0'/>"
        "<c:axPos val='b'/><c:numFmt formatCode='General' sourceLinked='1'/><c:tickLblPos val='nextTo'/>"
        "<c:crossAx val='2'/></c:catAx><c:valAx><c:axId val='2'/><c:scaling><c:orientation val='minMax'/>"
        "</c:scaling><c:delete val='0'/><c:axPos val='l'/><c:crossAx val='1'/></c:valAx>"
    )
    charts, values = chart_kinds(tmp_path, "days", plain_chart(bars(days), LEGEND, axes=text_axis))
    assert (charts, values) == (["Days", "12/31/2023", "1/1/2024"], ["5", "6"])


def test_a_date_is_shown_through_its_format_code_or_not_at_all():
    assert seen.shown_date("45291", "dddd, mmmm d, yyyy") == "Sunday, December 31, 2023"
    assert seen.shown_date("45291.5", "h:mm AM/PM") == "12:00 PM"
    assert seen.shown_date("45291.75", "hh:mm:ss") == "18:00:00"
    assert seen.shown_date("45291", "[$-409]mmm\\-yy") == "Dec-23"
    assert seen.shown_date("45291", 'd" of "mmmm') == "31 of December"
    assert seen.shown_date("0", "yyyy", date1904=True) == "1904"
    assert seen.shown_date("45291", "[$-407]mmmm") is None  # month names of another language
    assert seen.shown_date("1.5", "[h]:mm") is None  # elapsed time
    assert seen.general("4.4000000000000004") == "4.4"
    assert seen.general("70.523399999999995") == "70.5234"
    assert seen.general("-1234567.125") == "-1234567.125"
    assert seen.general("12") == "12"


def test_pptx_slide_numbers_are_page_numbers_and_layout_shapes_that_the_slide_covers_are_not_seen(tmp_path):
    ns = f'xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}"'

    def placed(number, text, x, y, cx, cy, wrap="square", fill=""):
        body = f"<p:txBody><a:bodyPr wrap='{wrap}'/>{para(text)}</p:txBody>" if text else ""
        return (
            f"<p:sp><p:nvSpPr><p:cNvPr id='{number}' name='s{number}'/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>"
            f"<a:xfrm><a:off x='{x}' y='{y}'/><a:ext cx='{cx}' cy='{cy}'/></a:xfrm><a:prstGeom prst='rect'>"
            f"<a:avLst/></a:prstGeom>{fill}</p:spPr>{body}</p:sp>"
        )

    def slide(content, tag="p:sld"):
        return f"<{tag} {ns}><p:cSld><p:spTree>{content}</p:spTree></p:cSld></{tag}>"

    solid = "<a:solidFill><a:srgbClr val='FFFFFF'/></a:solidFill>"
    faint = "<a:solidFill><a:srgbClr val='FFFFFF'><a:alpha val='50000'/></a:srgbClr></a:solidFill>"
    photo = (
        "<p:pic><p:nvPicPr><p:cNvPr id='20' name='Photo'/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill>"
        "<a:blip r:embed='rImg'/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm>"
        "<a:off x='4572000' y='3000000'/><a:ext cx='4572000' cy='3858000'/></a:xfrm><a:prstGeom prst='rect'>"
        "<a:avLst/></a:prstGeom></p:spPr></p:pic>"
    )
    numbered = (
        "<p:sp><p:nvSpPr><p:cNvPr id='2' name='Slide Number'/><p:cNvSpPr/><p:nvPr><p:ph type='sldNum'/></p:nvPr>"
        "</p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:t>Page </a:t></a:r>"
        "<a:fld id='{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}' type='slidenum'><a:t>7</a:t></a:fld></a:p>"
        "</p:txBody></p:sp>"
    )
    covers = (
        placed(10, "", 0, 0, 9144000, 2000000, fill=solid)  # the top band, the whole width
        + placed(11, "", 0, 2000000, 3000000, 1000000, fill=solid)  # a narrow block below it
        + placed(12, "", 0, 3000000, 4572000, 3858000, fill=faint)  # half transparent
        + photo  # a JPEG picture
    )
    layout = (
        placed(1, "Draft mark", 4000000, 100000, 127000, 130000, wrap="none")
        + placed(2, "Narrow mark", 1000000, 2200000, 500000, 200000, wrap="none")  # its text may run out
        + placed(3, "Boxed mark", 1000000, 2600000, 500000, 200000)
        + placed(4, "Faint mark", 100000, 4000000, 1000000, 300000)
        + placed(5, "Photo mark", 5000000, 4000000, 1000000, 300000)
        + placed(6, "Logo mark", 8000000, 2200000, 500000, 200000)
    )
    parts = {
        "ppt/presentation.xml": f"<p:presentation {ns}><p:sldIdLst><p:sldId id='256' r:id='rId2'/></p:sldIdLst>"
        "<p:sldSz cx='9144000' cy='6858000'/></p:presentation>",
        "ppt/_rels/presentation.xml.rels": relationships(("rId2", "slide", "slides/slide1.xml")),
        "ppt/slides/slide1.xml": slide(shape(1, para("Slide words")) + numbered + covers),
        "ppt/slides/_rels/slide1.xml.rels": relationships(
            ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
            ("rImg", "image", "../media/image1.jpeg"),
        ),
        "ppt/media/image1.jpeg": "not a real picture",
        "ppt/slideLayouts/slideLayout1.xml": slide(layout, "p:sldLayout"),
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels": relationships(
            ("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")
        ),
        "ppt/slideMasters/slideMaster1.xml": slide(
            placed(1, "Master mark", 4000000, 500000, 1000000, 200000)
            + placed(2, "Open mark", 8000000, 2600000, 500000, 200000),
            "p:sldMaster",
        ),
    }
    kinds, _ = build(package(tmp_path / "covered.pptx", parts), "pptx", tmp_path)
    assert words(kinds, "slides") == ["Slide", "words", "Page"]
    assert words(kinds, "labels") == ["7"]  # the slide number is a page number: neutral
    assert words(kinds, "master") == ["Narrow", "mark", "Faint", "mark", "Logo", "mark", "Open", "mark"]


def png(alpha):
    """A picture of 2 by 2 pixels, the last with the given opacity (255: no clear pixel)."""
    import io

    from PIL import Image

    out = io.BytesIO()
    picture = Image.new("RGBA", (2, 2), (200, 200, 200, 255))
    picture.putpixel((1, 1), (200, 200, 200, alpha))
    picture.save(out, "PNG")
    return out.getvalue()


def test_text_wholly_under_a_later_shape_of_the_slide_is_neutral(tmp_path):
    """Rule 17 of CONDITIONS-040.md. A slide of 1,000 by 1,000: every box of text stands alone in a field of its own."""
    ns = f'xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}" xmlns:c="{C}"'
    solid = "<a:solidFill><a:srgbClr val='FFFFFF'/></a:solidFill>"

    def box(x, y, cx, cy, turn=0):
        turned = f" rot='{turn}'" if turn else ""
        return f"<a:xfrm{turned}><a:off x='{x}' y='{y}'/><a:ext cx='{cx}' cy='{cy}'/></a:xfrm>"

    def text(words, *at, wrap="square", turn=0):
        return (
            f"<p:sp><p:nvSpPr><p:cNvPr id='1' name='t'/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{box(*at, turn=turn)}"
            f"</p:spPr><p:txBody><a:bodyPr wrap='{wrap}'/>{para(words)}</p:txBody></p:sp>"
        )

    def block(*at, fill=solid):
        return (
            f"<p:sp><p:nvSpPr><p:cNvPr id='2' name='b'/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{box(*at)}"
            f"<a:prstGeom prst='rect'><a:avLst/></a:prstGeom>{fill}</p:spPr></p:sp>"
        )

    def picture(link, *at, change=""):
        return (
            f"<p:pic><p:nvPicPr><p:cNvPr id='3' name='p'/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip "
            f"r:embed='{link}'>{change}</a:blip></p:blipFill><p:spPr>{box(*at)}<a:prstGeom prst='rect'><a:avLst/>"
            "</a:prstGeom></p:spPr></p:pic>"
        )

    def frame(link, *at):
        place = box(*at).replace("a:xfrm", "p:xfrm")
        return (
            f"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id='4' name='c'/><p:cNvGraphicFramePr/><p:nvPr/>"
            f"</p:nvGraphicFramePr>{place}<a:graphic><a:graphicData uri='{C}'><c:chart r:id='{link}'/>"
            "</a:graphicData></a:graphic></p:graphicFrame>"
        )

    def group(content, at, child):
        inside = (
            f"<a:chOff x='{child[0]}' y='{child[1]}'/><a:chExt cx='{child[2]}' cy='{child[3]}'/></a:xfrm>"
        )
        return (
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id='5' name='g'/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr>"
            f"{box(*at).replace('</a:xfrm>', inside)}</p:grpSpPr>{content}</p:grpSp>"
        )

    clear = "<a:clrChange><a:clrFrom><a:srgbClr val='FFFFFF'/></a:clrFrom></a:clrChange>"
    content = (
        picture("rJpeg", 0, 0, 1000, 1000)  # a picture below everything hides nothing
        + text("under block", 10, 10, 80, 80)
        + text("half under", 110, 10, 80, 80)
        + text("under png", 210, 10, 80, 80)
        + text("clear png", 310, 10, 80, 80)
        + text("clear colour", 410, 10, 80, 80)
        + text("long line", 510, 10, 80, 80, wrap="none")  # runs out of its box
        + text("on top", 610, 210, 80, 80)
        + text("turned text", 710, 45, 80, 10, turn=5400000)  # upright on the slide: from 10 to 90
        + frame("rHidden", 10, 510, 80, 80)
        + frame("rShown", 110, 510, 80, 80)
        + group(
            text("grouped words", 0, 0, 8, 8) + text("beside slide", 200, 0, 8, 8),
            (10, 210, 1000, 80),
            (0, 0, 100, 8),
        )
        + block(0, 0, 100, 100)
        + block(100, 0, 50, 100)
        + picture("rFull", 200, 0, 100, 100)
        + picture("rClear", 300, 0, 100, 100)
        + picture("rJpeg", 400, 0, 100, 100, change=clear)
        + block(500, 0, 100, 100)
        + block(600, 200, 5, 5)
        + block(700, 30, 100, 40)  # as wide as the turned text before its turn, but not as high as after it
        + block(0, 500, 100, 100)
        + block(0, 200, 100, 100)
    )
    parts = {
        "ppt/presentation.xml": f"<p:presentation {ns}><p:sldIdLst><p:sldId id='256' r:id='rId2'/></p:sldIdLst>"
        "<p:sldSz cx='1000' cy='1000'/></p:presentation>",
        "ppt/_rels/presentation.xml.rels": relationships(("rId2", "slide", "slides/slide1.xml")),
        "ppt/slides/slide1.xml": f"<p:sld {ns}><p:cSld><p:spTree>{content}</p:spTree></p:cSld></p:sld>",
        "ppt/slides/_rels/slide1.xml.rels": relationships(
            ("rJpeg", "image", "../media/image1.jpeg"),
            ("rFull", "image", "../media/image2.png"),
            ("rClear", "image", "../media/image3.png"),
            ("rHidden", "chart", "../charts/chart1.xml"),
            ("rShown", "chart", "../charts/chart2.xml"),
        ),
        "ppt/media/image1.jpeg": "not a real picture",
        "ppt/media/image2.png": png(255),
        "ppt/media/image3.png": png(0),
        "ppt/charts/chart1.xml": chart("Hidden title"),
        "ppt/charts/chart2.xml": chart("Shown title"),
    }
    path = package(tmp_path / "covered.pptx", parts)
    kinds, _ = build(path, "pptx", tmp_path)
    assert kinds["covered"].split("\n") == [
        "under block",
        "under png",
        "grouped words",
        "beside slide",
        "Hidden title",
    ]
    # the main kinds are as before
    assert "under block" in kinds["slides"] and "Hidden title" in kinds["charts"]
    assert seen.added(path, "pptx", {}, tmp_path) == {"covered": kinds["covered"]}
    # a reader that writes these words and one that leaves them out are counted alike
    tokens = {k: seen.words(t) for k, t in kinds.items()}
    whole = [t for k in ("slides", "charts") for t in tokens[k]]
    short = list((Counter(whole) - Counter(tokens["covered"])).elements())
    for printed in (whole, short):
        row = seen.measure(tokens, "pptx", printed)
        assert (row["recall"], row["precision"], row["expected"]) == (1.0, 1.0, len(short))
    assert seen.measure(tokens, "pptx", whole)["excused"] == len(whole) - len(short)
    assert (
        seen.measure(tokens, "pptx", [*whole, "block"])["precision"] < 1
    )  # once more than the slide holds it
    old = seen.measure(tokens, "pptx", short, as_032=True)
    assert (old["expected"], old["matched"]) == (len(whole), len(short))


def test_a_number_under_a_conditional_number_format_is_left_out_and_its_forms_are_neutral(tmp_path):
    styles = STYLES.replace(
        "</styleSheet>",
        "<dxfs count='2'><dxf><numFmt numFmtId='169' formatCode='#,##0.0'/></dxf><dxf><fill><patternFill>"
        "<bgColor rgb='FFFFFF00'/></patternFill></fill></dxf></dxfs></styleSheet>",
    )
    x14 = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"
    xm = "http://schemas.microsoft.com/office/excel/2006/main"
    data = sheet(
        f'<sheetData><row r="1"><c r="A1" s="1"><v>70.5234</v></c><c r="B1"><v>12.5</v></c><c r="C1" {sst("Alpha")}'
        '</c><c r="D1"><v>3.25</v></c><c r="E1"><v>2.5</v></c></row></sheetData>',
        '<conditionalFormatting sqref="A1 C1"><cfRule type="expression" dxfId="0" priority="1"><formula>$D$1&gt;0'
        '</formula></cfRule></conditionalFormatting><conditionalFormatting sqref="B1"><cfRule type="cellIs" '
        'dxfId="1" priority="2" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>'
        f'<extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="{x14}"><x14:conditionalFormattings>'
        f'<x14:conditionalFormatting xmlns:xm="{xm}"><x14:cfRule type="expression" priority="3" '
        'id="{00000000-0000-0000-0000-000000000001}"><xm:f>TRUE</xm:f><x14:dxf><numFmt numFmtId="170" '
        'formatCode="0.000"/></x14:dxf></x14:cfRule><xm:sqref>E1</xm:sqref></x14:conditionalFormatting>'
        "</x14:conditionalFormattings></ext></extLst>",
    )
    path = workbook_file(tmp_path / "conditional.xlsx", [("Data", "", data)], {"xl/styles.xml": styles})
    kinds, left = build(path, "xlsx", tmp_path)
    assert kinds["cells"].split("\t") == ["12.5", "Alpha", "3.25"]  # a fill or text: shown as it is
    assert left == {"conditional_format": 2}
    forms = {form for line in kinds["left"].split("\n") for form in line.split("\t")}
    assert {"70.5234", "70.5", "2.5", "2.500"} <= forms  # stored, and through the conditional format


# The generated pages of the study of lost PDF text (its seenpages.py, outside the repository): every page shows the control line
# "Alpha bravo charlie delta" and below it the case line "Echo foxtrot golf hotel", drawn as the case says.
PDF_HEIGHT = 792
CASE_LINE = "Echo foxtrot golf hotel"


def pdf_text(x, y, s, mode=0, gray=None):
    colour = "" if gray is None else f"{gray} g "
    return f"q {colour}BT /F1 12 Tf {mode} Tr {x} {PDF_HEIGHT - y} Td ({s}) Tj ET Q\n"


PDF_CONTROL = pdf_text(72, 100, "Alpha bravo charlie delta")
PICTURE = f"q 200 0 0 20 70 {PDF_HEIGHT - 145} cm /Im1 Do Q\n"
PDF_CASES = (  # (name, content, page entries, what a person sees of the case line)
    ("plain", PDF_CONTROL + pdf_text(72, 140, CASE_LINE), "", "echo foxtrot golf hotel"),
    (
        "painted twice for bold, 0.3 pt apart",
        PDF_CONTROL + pdf_text(72, 140, CASE_LINE) + pdf_text(72.3, 140, CASE_LINE),
        "",
        "echo foxtrot golf hotel",
    ),
    (
        "painted twice, shifted 1.5 pt",
        PDF_CONTROL + pdf_text(72, 140, CASE_LINE) + pdf_text(73.5, 141.5, CASE_LINE),
        "",
        "echo foxtrot golf hotel",
    ),
    (
        "painted twice, the second 40 pt lower",
        PDF_CONTROL + pdf_text(72, 140, CASE_LINE) + pdf_text(72, 180, CASE_LINE),
        "",
        "echo echo foxtrot foxtrot golf golf hotel hotel",
    ),
    ("under a picture painted after it", PDF_CONTROL + pdf_text(72, 140, CASE_LINE) + PICTURE, "", ""),
    ("white text on white", PDF_CONTROL + pdf_text(72, 140, CASE_LINE, gray=1), "", ""),
    ("render mode 3", PDF_CONTROL + pdf_text(72, 140, CASE_LINE, mode=3), "", ""),
    ("outside the crop box", PDF_CONTROL + pdf_text(72, 740, CASE_LINE), "/CropBox [0 72 612 720]", ""),
    (
        "clipped by a clip path",
        PDF_CONTROL + f"q 60 {PDF_HEIGHT - 200} 300 20 re W n " + pdf_text(72, 140, CASE_LINE) + "Q\n",
        "",
        "",
    ),
    (
        "in a form, partly outside its BBox",
        PDF_CONTROL + f"q 1 0 0 1 72 {PDF_HEIGHT - 140} cm /Fm1 Do Q\n",
        "",
        "echo foxtrot",
    ),
    (
        "one word twice side by side",
        PDF_CONTROL + pdf_text(72, 140, "Echo foxtrot foxtrot golf hotel"),
        "",
        "echo foxtrot foxtrot golf hotel",
    ),
    (
        "a line repeated lower on the page",
        PDF_CONTROL + pdf_text(72, 140, CASE_LINE) + pdf_text(72, 400, CASE_LINE),
        "",
        "echo echo foxtrot foxtrot golf golf hotel hotel",
    ),
    (
        "crop box with an offset origin",
        PDF_CONTROL + pdf_text(72, 140, CASE_LINE),
        "/CropBox [40 40 572 752]",
        "echo foxtrot golf hotel",
    ),
    (
        "page turned 90 degrees",
        PDF_CONTROL + pdf_text(72, 140, CASE_LINE),
        "/Rotate 90",
        "echo foxtrot golf hotel",
    ),
    (
        "render mode 3 over a picture painted before it, the text layer of a scan",
        PDF_CONTROL + PICTURE + pdf_text(72, 140, CASE_LINE, mode=3),
        "",
        "echo foxtrot golf hotel",
    ),
)


def pdf_stream(data, extra=""):
    data = data.encode("latin-1") if isinstance(data, str) else data
    return b"<</Length %d%s>>stream\n" % (len(data), extra.encode()) + data + b"\nendstream"


def write_pdf_cases(out):
    """One PDF, one page per case; a 1x1 grey picture and a form whose BBox holds only its first line."""
    objs = {1: b"<</Type/Catalog/Pages 2 0 R>>", 3: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"}
    objs[4] = pdf_stream(
        b"\x80", "/Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8"
    )
    form = f"BT /F1 12 Tf 0 0 Td (Echo foxtrot) Tj ET BT /F1 12 Tf 0 -40 Td ({CASE_LINE}) Tj ET"
    objs[5] = pdf_stream(form, "/Type/XObject/Subtype/Form/BBox[0 -5 120 15]/Resources<</Font<</F1 3 0 R>>>>")
    kids, n = [], 10
    for _name, content, extra, _seen in PDF_CASES:
        objs[n] = pdf_stream(content)
        resources = "<</Font<</F1 3 0 R>>/XObject<</Im1 4 0 R/Fm1 5 0 R>>>>"
        objs[n + 1] = (
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]{extra}/Contents {n} 0 R/Resources{resources}>>".encode()
        )
        kids.append(n + 1)
        n += 2
    objs[2] = f"<</Type/Pages/Kids[{' '.join(f'{k} 0 R' for k in kids)}]/Count {len(kids)}>>".encode()
    body, offsets = b"%PDF-1.7\n", {}
    for k in sorted(objs):
        offsets[k] = len(body)
        body += b"%d 0 obj\n" % k + objs[k] + b"\nendobj\n"
    xref, size = len(body), max(objs) + 1
    body += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for k in range(1, size):
        body += (b"%010d 00000 n \n" % offsets[k]) if k in offsets else b"0000000000 65535 f \n"
    body += b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (size, xref)
    out.write_bytes(body)


def test_pdf_words_that_nobody_sees_leave_the_reference_on_generated_pages(tmp_path):
    import subprocess
    from collections import Counter

    pdf = tmp_path / "cases.pdf"
    write_pdf_cases(pdf)
    pages = seen.pdf_places(pdf, tmp_path)
    reference = subprocess.run(
        ["pdftotext", "-layout", "-enc", "UTF-8", str(pdf), "-"], capture_output=True, text=True, check=True
    ).stdout.split("\f")
    control = Counter(seen.words("Alpha bravo charlie delta"))
    got, expected = {}, {}
    for (name, *_, sees), text, places in zip(PDF_CASES, reference, pages, strict=False):
        gone = Counter(t for p in places if p["reason"] for t in seen.words(p["word"]))
        assert not gone & control, name  # the control line is always seen
        got[name] = " ".join(sorted((Counter(seen.words(text)) - control - gone).elements()))
        expected[name] = sees
    assert got == expected
    reasons = {
        name: sorted({p["reason"] for p in places if p["reason"]})
        for (name, *_), places in zip(PDF_CASES, pages)
    }
    assert reasons["under a picture painted after it"] == ["covered"]
    assert reasons["white text on white"] == ["white"]
    assert reasons["render mode 3"] == ["invisible"]
    assert reasons["outside the crop box"] == ["outside"]
    assert reasons["clipped by a clip path"] == ["clipped"]
    assert reasons["painted twice, shifted 1.5 pt"] == ["second paint"]
    assert reasons["plain"] == reasons["page turned 90 degrees"] == []


def test_a_pdf_reader_is_scored_against_the_seen_words_and_charged_for_words_nobody_sees():
    tokens = {"text": ["a", "b", "c", "d", "a"], "unseen": ["a", "d"]}
    printed = ["a", "a", "b", "c", "d"]
    new = seen.measure(tokens, "pdf", printed)
    assert (new["expected"], new["matched"], new["reported"]) == (3, 3, 5)
    assert (new["precision"], new["unseen_printed"], new["order_recall"]) == (0.6, 2, "")
    old = seen.measure(tokens, "pdf", printed, old=True)
    assert (old["expected"], old["matched"], old["precision"], old["unseen_printed"]) == (5, 5, 1.0, "")
    assert old["order_expected"] == 3


def write_pdf(out, pages, entries=""):
    """A PDF of one content stream a page."""
    objs = {1: b"<</Type/Catalog/Pages 2 0 R>>", 3: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"}
    kids = []
    for i, content in enumerate(pages):
        n = 10 + 2 * i
        objs[n] = pdf_stream(content)
        objs[n + 1] = (
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 {PDF_HEIGHT}]{entries}/Contents {n} 0 R"
            "/Resources<</Font<</F1 3 0 R>>>>>>"
        ).encode()
        kids.append(f"{n + 1} 0 R")
    objs[2] = f"<</Type/Pages/Kids[{' '.join(kids)}]/Count {len(kids)}>>".encode()
    body, offsets = b"%PDF-1.7\n", {}
    for k in sorted(objs):
        offsets[k] = len(body)
        body += b"%d 0 obj\n" % k + objs[k] + b"\nendobj\n"
    xref, size = len(body), max(objs) + 1
    body += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for k in range(1, size):
        body += (b"%010d 00000 n \n" % offsets[k]) if k in offsets else b"0000000000 65535 f \n"
    out.write_bytes(body + b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (size, xref))
    return out


def test_later_copies_of_running_heads_and_feet_are_neutral(tmp_path):
    """Rule 18 of CONDITIONS-040.md, on six pages of 792 points: an eighth of them is 99."""
    subjects = ("Alpha", "Alpha", "Alpha", "Bravo", "Bravo", "Charlie")
    pages = [
        pdf_text(72, 40, "Yearly report 2023")  # the left of the head, the same on every page
        + pdf_text(
            400, 40 + (n == 5) * 2, f"Chapter {subject}"
        )  # its right: on three, on two pages and on one
        + pdf_text(72, 60 + 8 * n, "Drifting line")  # never at one height on three pages
        + pdf_text(72, 200, "Standing label")  # at one height, but in the middle of the page
        + pdf_text(72, 230, f"Text of page number {n + 1} here")
        + (pdf_text(300, 80, "Twice only") if n < 2 else "")
        + pdf_text(72, 740, f"Page {n + 1} of 6")
        + pdf_text(300, 760, str(n + 7))  # the number of the page alone
        + pdf_text(500, 700, str(n * n + 50))  # numbers that do not grow with the pages
        for n, subject in enumerate(subjects)
    ]
    path = write_pdf(tmp_path / "heads.pdf", pages)
    reference = seen.pdf_places(path, tmp_path)
    found = [" ".join(w["word"] for w in page if w["copies"]) for page in reference]
    head, foot = "Yearly report 2023", "Page {} of 6 {}"
    assert found == [
        "",
        f"{head} Chapter Alpha {foot.format(2, 8)}",
        f"{head} Chapter Alpha {foot.format(3, 9)}",
        f"{head} {foot.format(4, 10)}",
        f"{head} {foot.format(5, 11)}",
        f"{head} {foot.format(6, 12)}",
    ]
    text = subprocess.run(
        ["pdftotext", "-layout", str(path), "-"], capture_output=True, text=True, check=True
    ).stdout
    kinds, left = seen.pdf(path, text, tmp_path)
    assert (kinds["unseen"], dict(left)) == ([], {})
    kinds = {k: "\n".join(v) for k, v in kinds.items()}
    # the same from Poppler's words alone, as an addition to a reference made before the rule
    assert seen.words(seen.added(path, "pdf", {"text": text}, tmp_path)["copies"]) == seen.words(
        kinds["copies"]
    )
    # a reader that gives each head once, one that repeats them and one that drops all but the first count alike
    tokens = {k: seen.words(t) for k, t in kinds.items()}
    once = list((Counter(tokens["text"]) - Counter(tokens["copies"])).elements())
    for printed in (once, tokens["text"], [*once, *seen.words(head)]):
        row = seen.measure(tokens, "pdf", printed)
        assert (row["recall"], row["precision"], row["number_matched"]) == (1.0, 1.0, row["number_expected"])
    none = [t for t in once if t not in ("yearly", "report")]
    assert seen.measure(tokens, "pdf", none)["matched"] == len(once) - 2  # the first copy counts as before
    assert (
        seen.measure(tokens, "pdf", [*tokens["text"], "yearly"])["precision"] < 1
    )  # a copy that no page has
    old = seen.measure(tokens, "pdf", once, as_032=True)
    assert (old["expected"], old["matched"], old["unseen_printed"]) == (len(tokens["text"]), len(once), 0)
    # two pages with the same head are too few
    assert not any(
        w["copies"]
        for page in seen.pdf_places(write_pdf(tmp_path / "two.pdf", pages[:2]), tmp_path)
        for w in page
    )


def test_a_later_copy_that_nobody_sees_is_unseen_and_not_neutral(tmp_path):
    pages = [
        pdf_text(72, 40, "Yearly report", mode=3 if n == 2 else 0)
        + pdf_text(72, 300, f"Body of page {n + 1}")
        for n in range(4)
    ]
    path = write_pdf(tmp_path / "hidden.pdf", pages)
    text = subprocess.run(
        ["pdftotext", "-layout", str(path), "-"], capture_output=True, text=True, check=True
    ).stdout
    kinds, left = seen.pdf(path, text, tmp_path)
    assert (" ".join(kinds["unseen"]), dict(left)) == ("yearly report", {"invisible": 2})
    assert " ".join(kinds["copies"]) == "yearly report yearly report"  # pages 2 and 4
    stored = {"text": text, "unseen": "\n".join(kinds["unseen"])}
    assert seen.added(path, "pdf", stored, tmp_path) == {"copies": "\n".join(kinds["copies"])}


def test_a_word_that_the_end_of_a_line_divides_counts_joined_or_in_two(tmp_path):
    """Rule 19 of CONDITIONS-040.md."""
    lines = ("The con-", "gress met in the well-", "known town from 1990-", "2000 and the congress wrote")
    pages = [
        "".join(pdf_text(72, 200 + 14 * i, line) for i, line in enumerate((*lines, "an unfin-"))),
        pdf_text(72, 200, "ished story"),  # over the end of the page
    ]
    path = write_pdf(tmp_path / "divided.pdf", pages)
    text = subprocess.run(
        ["pdftotext", "-layout", str(path), "-"], capture_output=True, text=True, check=True
    ).stdout
    kinds = {k: "\n".join(v) for k, v in seen.pdf(path, text, tmp_path)[0].items()}
    assert kinds["divided"] == "con gress\nwell known\nunfin ished"  # a number is no word that a line divides
    assert seen.added(path, "pdf", {"text": text}, tmp_path) == {"divided": kinds["divided"]}
    tokens = {k: seen.words(t) for k, t in kinds.items()}
    halves = tokens["text"]
    joined = seen.words(
        "The congress met in the wellknown town from 1990-2000 and the congress wrote an unfinished story"
    )
    assert len(halves) == len(joined) + 3
    for printed in (halves, joined):
        row = seen.measure(tokens, "pdf", printed)
        assert (row["recall"], row["precision"], row["reported"]) == (1.0, 1.0, len(halves))
    old = seen.measure(tokens, "pdf", joined, as_032=True)
    assert (old["matched"], old["reported"]) == (len(joined) - 3, len(joined))
    # a word is not two halves where the text lacks none, or where no line divides it
    assert seen.measure(tokens, "pdf", [*halves, "congress"])["precision"] < 1
    other = [t for t in joined if t not in ("from", "1990")] + ["from1990"]
    assert seen.measure(tokens, "pdf", other)["matched"] == len(halves) - 2


def test_references_made_before_rules_17_to_19_get_their_kinds_and_nothing_else_changes(tmp_path):
    """`seen.py add`: what it makes of an older reference is what a new one holds; a file that cannot be read again keeps
    its older reference and is counted."""
    data, old, new = tmp_path / "data", tmp_path / "old", tmp_path / "new"
    files = data / "corpus/files"
    files.mkdir(parents=True)
    (old / "refs").mkdir(parents=True)
    pages = [
        pdf_text(72, 40, "Yearly report")
        + pdf_text(72, 200, f"Page {n} is about con-")
        + pdf_text(72, 214, "gress")
        for n in ("one", "two", "three", "four")
    ]
    write_pdf(files / "a.pdf", pages)
    package(
        files / "b.docx",
        {
            "word/document.xml": f"<w:document xmlns:w='{W}'><w:body>{wp('Yearly report')}</w:body></w:document>"
        },
    )
    text = subprocess.run(
        ["pdftotext", "-layout", str(files / "a.pdf"), "-"], capture_output=True, text=True, check=True
    ).stdout
    fresh = {
        k: "\n".join(v) for k, v in seen.pdf(files / "a.pdf", text, tmp_path)[0].items() if "".join(v).strip()
    }
    assert set(fresh) == {"text", "copies", "divided"}
    records = {
        "a.pdf": ("pdf", {"text": fresh["text"]}),
        "b.docx": ("docx", build(files / "b.docx", "docx", tmp_path)[0]),
        "gone.pdf": ("pdf", {"text": "a file that is no longer there"}),
    }
    rows = [{"file": n, "format": f, "status": "ok"} for n, (f, _) in records.items()]
    seen.write_csv(old / "references.csv", [*rows, {"file": "c.pdf", "format": "pdf", "status": "timeout"}])
    (old / "refs.json").write_text(json.dumps({"rule": "seen.py", "split": "dev"}))
    for name, (fmt, kinds) in records.items():
        body = json.dumps({"format": fmt, "kinds": kinds, "left_out": {}}).encode()
        (old / "refs" / f"{name}.json.z").write_bytes(zlib.compress(body))
    seen.add(argparse.Namespace(out=new, refs=[old], jobs=1), data)
    made = {p.name[:-7]: json.loads(zlib.decompress(p.read_bytes())) for p in (new / "refs").iterdir()}
    assert made["a.pdf"] == {"format": "pdf", "kinds": fresh, "left_out": {}}
    for name in ("b.docx", "gone.pdf"):
        assert made[name] == {"format": records[name][0], "kinds": records[name][1], "left_out": {}}
    with (new / "references.csv").open(newline="") as f:
        table = {r["file"]: r for r in csv.DictReader(f)}
    assert [table["a.pdf"][f"words_{k}"] for k in ("copies", "divided")] == ["6", "8"]
    assert table["c.pdf"]["status"] == "timeout" and "c.pdf" not in made
    record = json.loads((new / "refs.json").read_text())
    assert (record["rule"], record["split"]) == ("seen.py", "dev")
    assert record["added"]["files"] == {"ok": 1, "ValueError": 1}


def test_the_marks_that_0_3_2_did_not_know_are_no_words(tmp_path):
    """Rule 16 of CONDITIONS-040.md."""
    import json
    import zlib

    text = "CO<sub>2</sub> is <!-- picture:\na chart --> here<!--" + "x" * 600 + "--> now"
    assert seen.words(text) == ["co", "2", "is", "here", "now"]
    assert seen.words(text, as_032=True) == [
        "co",
        "sub",
        "2",
        "sub",
        "is",
        "picture",
        "a",
        "chart",
        "here",
        "x" * 600,
        "now",
    ]
    reference = tmp_path / "a.pdf.json.z"
    reference.write_bytes(zlib.compress(json.dumps({"kinds": {"text": "CO2 is here now"}}).encode()))
    body = zlib.compress(text.encode())
    (tmp_path / "a.pdf.z").write_bytes(body)
    job = (
        "a.pdf",
        "pdf",
        str(reference),
        {"doctwill": (tmp_path, hashlib.sha256(text.encode()).hexdigest())},
    )
    (new,), (old,) = seen.score_file((*job, False)), seen.score_file((*job, False, True))
    assert (new["precision"], new["reported"]) == (1.0, 5) and (old["reported"], old["shown_matched"]) == (
        11,
        5,
    )


def test_version_a_is_the_first_rule_with_the_last_repair(tmp_path):
    spec = importlib.util.spec_from_file_location("claims_seen_first", HERE / "seen_first.py")
    first = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(first)
    pair = (
        plain_series(0, "Alpha", ["1", "2"], ["Q1", "Q2"]),
        plain_series(1, "Beta", ["3", "4"], ["Q1", "Q2"]),
    )
    parts = {
        "word/document.xml": f'<w:document xmlns:w="{W}"><w:body>{wp("Body")}<w:sectPr/></w:body></w:document>',
        "word/_rels/document.xml.rels": relationships(("rC", "chart", "charts/chart1.xml")),
        "word/charts/chart1.xml": plain_chart(bars(*pair)),
    }
    with zipfile.ZipFile(package(tmp_path / "first.docx", parts)) as z:
        kinds = first.docx(z)
    # the first rule: the categories once for each series, no numbers; the last repair: no names without a legend
    assert kinds["charts"] == ["Q1", "Q2", "Q1", "Q2"] and set(kinds) <= set(first.KINDS["docx"])
    ns = f'xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}"'
    cover = (
        "<p:sp><p:nvSpPr><p:cNvPr id='9' name='Cover'/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm>"
        "<a:off x='0' y='0'/><a:ext cx='9144000' cy='2000'/></a:xfrm><a:prstGeom prst='rect'><a:avLst/>"
        "</a:prstGeom><a:solidFill><a:srgbClr val='000000'/></a:solidFill></p:spPr></p:sp>"
    )

    def slide(content, tag="p:sld"):
        return f"<{tag} {ns}><p:cSld><p:spTree>{content}</p:spTree></p:cSld></{tag}>"

    deck = {
        "ppt/presentation.xml": f"<p:presentation {ns}><p:sldIdLst><p:sldId id='256' r:id='rId2'/></p:sldIdLst>"
        "<p:sldSz cx='9144000' cy='6858000'/></p:presentation>",
        "ppt/_rels/presentation.xml.rels": relationships(("rId2", "slide", "slides/slide1.xml")),
        "ppt/slides/slide1.xml": slide(shape(1, para("Slide words")) + cover),
        "ppt/slides/_rels/slide1.xml.rels": relationships(
            ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml")
        ),
        "ppt/slideLayouts/slideLayout1.xml": slide(
            shape(1, para("Covered words")) + shape(2, para("Designer note"), x=10_000_000), "p:sldLayout"
        ),
    }
    with zipfile.ZipFile(package(tmp_path / "first.pptx", deck)) as z:
        kinds = first.pptx(z)
    # the first rule: a layout shape wholly off the slide counts; the last repair: the covered one does not
    assert kinds["master"] == ["Designer note"]
    assert kinds["slides"] == ["Slide words"]


def test_the_numbers_of_a_scale_that_the_file_fixes_are_neutral(tmp_path):
    axes = (
        "<c:catAx><c:axId val='1'/><c:scaling><c:orientation val='minMax'/></c:scaling><c:delete val='0'/>"
        "<c:axPos val='b'/><c:crossAx val='2'/></c:catAx><c:valAx><c:axId val='2'/><c:scaling>"
        "<c:orientation val='minMax'/><c:max val='10'/><c:min val='0'/></c:scaling><c:delete val='0'/>"
        "<c:axPos val='l'/><c:numFmt formatCode='0.0' sourceLinked='0'/><c:tickLblPos val='nextTo'/>"
        "<c:crossAx val='1'/><c:majorUnit val='5'/></c:valAx>"
    )
    scaled = plain_chart(bars(plain_series(0, "Rate", ["7"], ["C1"])), LEGEND, axes=axes)
    # the program writes them at the scale; where the program chooses the scale, the file holds no such number
    assert chart_kinds(tmp_path, "scale", scaled) == (["Rate", "C1"], ["0.0", "5.0", "10.0", "7"])
    automatic = scaled.replace("<c:max val='10'/><c:min val='0'/>", "")
    assert chart_kinds(tmp_path, "automatic", automatic) == (["Rate", "C1"], ["7"])


def test_text_drawn_with_an_opacity_of_zero_is_transparent():
    rule = seen.seen_pdf()
    found = [rule.transparent({"opacity": o}) for o in (0, 0.0, 0.01, 0.04, 0.05, 1.0, None)]
    assert found == [True, True, True, True, False, False, False]
    assert rule.transparent({}) is False


def test_html_is_read_in_the_character_set_that_it_declares(tmp_path):
    for declared, text, encoding in (
        ('<meta charset="utf-8">', "Café Müller", "utf-8"),
        ('<meta charset="windows-1252">', "Café Müller", "cp1252"),
        # a page that names Latin-1 is read as windows-1252, as a browser reads it
        (
            '<meta http-equiv="Content-Type" content="text/html; charset=iso-8859-1">',
            "Café “Müller”",
            "cp1252",
        ),
        ('<meta charset="big5">', "中文文件", "big5"),
        ("", "Café Müller", "utf-8"),  # no declaration: UTF-8, as before
        # the WHATWG labels, as a browser reads them: GBK, Shift_JIS (windows-31J), Big5, windows-949
        ('<meta charset="GBK">', "中文文件 €", "gb18030"),
        ('<meta charset="windows-31j">', "日本語の文書 ①", "cp932"),
        ('<meta charset="x-x-big5">', "中文文件", "big5hkscs"),
        ('<meta charset="ks_c_5601-1987">', "한국어 문서 똠", "cp949"),
        ('<meta charset="utf-16">', "Café Müller", "utf-8"),  # a page's own UTF-16 label is read as UTF-8
    ):
        path = tmp_path / "a.html"
        path.write_bytes(f"<html><head>{declared}</head><body><p>{text}</p></body></html>".encode(encoding))
        got = seen.page(path)
        got = got[0] if isinstance(got, tuple) else got
        assert text in " ".join(" ".join(v) for v in got.values()), declared


def test_a_pdf_on_which_nobody_sees_a_word_has_an_empty_reference(tmp_path):
    import json
    import zlib

    roles = seen.KINDS["pdf"]
    main = next(k for k, role in roles.items() if role == seen.MAIN)
    gone = next(k for k, role in roles.items() if role == seen.UNSEEN)
    reference = tmp_path / "a.pdf.json.z"
    reference.write_bytes(
        zlib.compress(json.dumps({"kinds": {main: "alpha beta", gone: "alpha beta"}}).encode())
    )
    rows = seen.score_file(("a.pdf", "pdf", str(reference), {"tika": (tmp_path, None)}))
    assert rows == [] and seen.summary(rows) == []
    # the first version, which keeps the words that nobody sees, still scores the file
    assert len(seen.score_file(("a.pdf", "pdf", str(reference), {"tika": (tmp_path, None)}, True))) == 1


def test_the_tokenizer_loads_beside_modules_of_the_same_names_and_leaves_them_as_they_were(monkeypatch):
    import types

    other = types.ModuleType("score")  # another folder's score.py, imported first in the same pytest process
    monkeypatch.setitem(sys.modules, "score", other)
    monkeypatch.delitem(sys.modules, "claims_evaluate", raising=False)
    path = list(sys.path)
    assert seen.words("Alpha beta, 1,234.50") == ["alpha", "beta", "1234", "50"]
    assert sys.modules["score"] is other and sys.path == path


def test_the_held_out_references_come_in_an_order_whose_every_beginning_is_fair_for_each_format():
    rows = [
        {"file": f"{c}{i}.{fmt}", "format": fmt}
        for fmt, n in (("pdf", 5), ("docx", 3), ("html", 1))
        for c in "ab"
        for i in range(n)
    ]
    order = seen.interleaved(rows, "word", ["pdf", "docx", "html"])
    assert order == seen.interleaved(list(reversed(rows)), "word", ["pdf", "docx", "html"])
    assert sorted(r["file"] for r in order) == sorted(r["file"] for r in rows)
    assert [r["format"] for r in order[:3]] == [
        "pdf",
        "docx",
        "html",
    ]  # the formats in turn, in the order given
    assert [r["format"] for r in order[3:5]] == ["pdf", "docx"] and order[-1]["format"] == "pdf"
    for fmt in ("pdf", "docx"):
        own = [r["file"] for r in order if r["format"] == fmt]
        assert own == sorted(own, key=lambda f: hashlib.sha256(f"word:{f}".encode()).hexdigest())
    assert [r["file"] for r in seen.interleaved(rows, "other", ["pdf"])] != [
        r["file"] for r in order if r["format"] == "pdf"
    ]


def test_the_references_of_the_development_and_the_held_out_files_score_together_as_every_file():
    assert seen.joined_split(["dev", "held", "dev"]) == "all"
    assert seen.joined_split(["dev"]) == "dev" and seen.joined_split(["all", "all"]) == "all"
    for splits in (["held"], ["dev", "all"], ["held", "all"]):
        with pytest.raises(SystemExit, match="other splits"):
            seen.joined_split(splits)


def test_the_record_of_a_score_names_the_files_with_rows_and_a_file_with_an_empty_reference_has_none():
    """The development trial of the final scripts found the record naming every file with a reference, while a file
    whose reference is empty gets no row, so the page refused the folder."""
    jobs = [("a.pdf", "pdf"), ("b.pdf", "pdf"), ("c.docx", "docx")]
    parts = [[{"file": "a.pdf"}], [], [{"file": "c.docx"}, {"file": "c.docx"}]]
    assert seen.scored(jobs, parts) == ["a.pdf", "c.docx"]


def test_what_stands_beside_the_page_counts_neither_way():
    """Rule 24: words of files inside a deck, of links and labels are neutral as often as the file has them, whoever
    writes them; not by the first rule and not by the rules of 0.3.2."""
    deck = {"slides": ["sales", "rose"], "inside": ["budget", "budget"]}
    text = ["sales", "rose", "budget", "budget", "budget"]
    row = seen.measure(deck, "pptx", text)
    assert (row["reported"], row["excused"], row["shown_matched"], row["recall"]) == (3, 2, 2, 1.0)
    for options in ({"old": True}, {"as_032": True}):
        row = seen.measure(deck, "pptx", text, **options)
        assert (row["reported"], row["excused"]) == (5, 0)
    assert all(seen.KINDS[f]["inside"] == seen.NEUTRAL for f in ("docx", "pptx", "xlsx", "xlsm", "pdf"))
