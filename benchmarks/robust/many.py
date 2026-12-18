"""many.py : one big part, many places that name it, in every format.

Something small named very often must not be read again each time. Each kind holds one part that is big unpacked (20 MB
of markup that says nothing, which compresses to some KB) or costly to read (a picture of 4 million pixels, a drawing
block of 2,000 lines), named from 100 and from 1,000 places; no file is over 1 MB on disk.

    many.py make OUT [--counts 100,1000]
    many.py check ENV OUT [--jobs 24] [--limit 60]

check reads each file three times, each in a child of its own with --limit seconds of processor time and 8 GiB:
load (Loader().load), ingest (doctwill.ingest) and ocr (a Loader with tesseract and extract_images). It prints, per kind,
the size on disk, then for each call the seconds and the characters of the result at each count, and "GROWS" when the
time at the larger count is five times or more that at the smaller one while the result is not.
"""

import argparse
import io
import json
import resource
import struct
import subprocess
import sys
import zipfile
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

BIG = 20 << 20
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
C = "http://schemas.openxmlformats.org/drawingml/2006/chart"
MC = 'xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:x="urn:x-pad" mc:Ignorable="x"'


def pad(unit=b"<x:q/>", size=None):
    """Markup that says nothing, in a namespace that the root marks ignorable; BIG bytes unless told."""
    return b"<x:p>" + unit * ((BIG if size is None else size) // len(unit)) + b"</x:p>"


def zipped(parts, first=None):
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        if first:
            z.writestr(zipfile.ZipInfo(first[0]), first[1], compress_type=zipfile.ZIP_STORED)
        for name, data in parts.items():
            z.writestr(name, data.encode() if isinstance(data, str) else data)
    return b.getvalue()


def rels(items):
    body = "".join(
        f'<Relationship Id="{i}" Type="{t if "://" in t else R + "/" + t}" Target="{x}"/>'
        for i, t, x in items
    )
    return (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{body}</Relationships>'
    )


TYPES = [  # part name pattern, content type
    ("xl/workbook.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"),
    ("xl/worksheets/", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"),
    ("xl/drawings/drawing", "application/vnd.openxmlformats-officedocument.drawing+xml"),
    ("/charts/", "application/vnd.openxmlformats-officedocument.drawingml.chart+xml"),
    ("xl/comments", "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml"),
    ("xl/tables/", "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"),
    ("xl/externalLinks/", "application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"),
    ("word/document.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"),
    ("word/header", "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"),
    (
        "ppt/presentation.xml",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
    ),
    ("ppt/slides/", "application/vnd.openxmlformats-officedocument.presentationml.slide+xml"),
    ("ppt/slideLayouts/", "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"),
    ("ppt/slideMasters/", "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"),
    ("ppt/notesSlides/", "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml"),
]


def ooxml(parts, main):
    over = []
    for name in parts:
        if name.endswith(".xml") and "_rels" not in name:
            t = next(
                (t for p, t in TYPES if p in name and not (p.endswith("/") and name.endswith("rels"))), None
            )
            if t:
                over.append(f'<Override PartName="/{name}" ContentType="{t}"/>')
    parts["[Content_Types].xml"] = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>'
        '<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>'
        '<Default Extension="htm" ContentType="text/html"/>'
        '<Default Extension="xlsx" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"/>'
        + "".join(over)
        + "</Types>"
    )
    parts["_rels/.rels"] = rels([("rId1", "officeDocument", main)])
    return zipped(parts)


def picture(w=2000, h=2000):
    """A grey PNG of stripes: 4 million pixels in some KB."""
    row = b"\0" + bytes(255 if (x // 50) % 2 else 40 for x in range(w))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 0, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(row * h, 9))
        + chunk(b"IEND", b"")
    )


def chart(text="shared chart"):
    return (
        f'<c:chartSpace xmlns:c="{C}" xmlns:a="{A}" xmlns:r="{R}" {MC}>'.encode()
        + pad()
        + f"<c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></c:rich></c:tx>"
        '</c:title><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:idx val="0"/><c:order val="0"/>'
        '<c:val><c:numRef><c:f>S1!A1</c:f><c:numCache><c:ptCount val="1"/><c:pt idx="0"><c:v>1</c:v></c:pt>'
        "</c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>".encode()
    )


# Spreadsheets
S = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
XDR = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"


def anchor(inner, row=1):
    at = lambda c, r: (
        f"<xdr:col>{c}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{r}</xdr:row><xdr:rowOff>0</xdr:rowOff>"
    )
    return (
        f"<xdr:twoCellAnchor><xdr:from>{at(1, row)}</xdr:from><xdr:to>{at(4, row + 3)}</xdr:to>{inner}"
        "<xdr:clientData/></xdr:twoCellAnchor>"
    )


def frame(rid, k=2):
    return (
        f'<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="{k}" name="c{k}"/><xdr:cNvGraphicFramePr/>'
        '</xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic>'
        f'<a:graphicData uri="{C}"><c:chart xmlns:c="{C}" r:id="{rid}"/></a:graphicData></a:graphic></xdr:graphicFrame>'
    )


def wsdr(body, padded=False):
    return (
        f'<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{A}" xmlns:r="{R}" {MC}>'.encode()
        + (pad() if padded else b"")
        + body.encode()
        + b"</xdr:wsDr>"
    )


TEXTSHAPE = (
    '<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name="t"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr/>'
    "<xdr:txBody><a:bodyPr/><a:p><a:r><a:t>{}</a:t></a:r></a:p></xdr:txBody></xdr:sp>"
)


def xlsx(n, extra=lambda i: "", srels=lambda i: [], parts=None, wb_extra="", wb_rels=()):
    p = {
        "xl/workbook.xml": f'<workbook xmlns="{S}" xmlns:r="{R}"><sheets>'
        + "".join(f'<sheet name="S{i}" sheetId="{i}" r:id="rId{i}"/>' for i in range(1, n + 1))
        + f"</sheets>{wb_extra}</workbook>",
        "xl/_rels/workbook.xml.rels": rels(
            [(f"rId{i}", "worksheet", f"worksheets/sheet{i}.xml") for i in range(1, n + 1)] + list(wb_rels)
        ),
    }
    for i in range(1, n + 1):
        p[f"xl/worksheets/sheet{i}.xml"] = (
            f'<worksheet xmlns="{S}" xmlns:r="{R}"><sheetData><row r="1"><c r="A1" '
            f't="inlineStr"><is><t>sheet {i}</t></is></c></row></sheetData>{extra(i)}</worksheet>'
        )
        if srels(i):
            p[f"xl/worksheets/_rels/sheet{i}.xml.rels"] = rels(srels(i))
    p.update(parts or {})
    return ooxml(p, "xl/workbook.xml")


def xlsx_sheets_drawing(n):
    return xlsx(
        n,
        lambda i: '<drawing r:id="rId1"/>',
        lambda i: [("rId1", "drawing", "../drawings/drawing1.xml")],
        {"xl/drawings/drawing1.xml": wsdr(anchor(TEXTSHAPE.format("shared drawing")), padded=True)},
    )


def xlsx_sheets_chart(n):
    """Every sheet names one small drawing that holds the chart: a drawing for each sheet passes 1 MB at 1,000."""
    parts = {
        "xl/charts/chart1.xml": chart(),
        "xl/drawings/drawing1.xml": wsdr(anchor(frame("rId1"))),
        "xl/drawings/_rels/drawing1.xml.rels": rels([("rId1", "chart", "../charts/chart1.xml")]),
    }
    return xlsx(
        n,
        lambda i: '<drawing r:id="rId1"/>',
        lambda i: [("rId1", "drawing", "../drawings/drawing1.xml")],
        parts,
    )


def xlsx_sheets_comments(n):
    big = (
        f'<comments xmlns="{S}" {MC}>'.encode()
        + pad()
        + b'<authors><author>a</author></authors><commentList><comment ref="B2" authorId="0"><text><t>shared comment'
        b"</t></text></comment></commentList></comments>"
    )
    return xlsx(
        n, lambda i: "", lambda i: [("rId1", "comments", "../comments1.xml")], {"xl/comments1.xml": big}
    )


def xlsx_sheets_vml(n):
    big = (
        b'<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" '
        b'xmlns:x="urn:schemas-microsoft-com:office:excel">'
        + b"<o:q/>"
        * (BIG // 6)
        + b'<v:shape id="s1" type="#_x0000_t202"><v:textbox><div>shared vml</div></v:textbox>'
        b'<x:ClientData ObjectType="Note"><x:Row>1</x:Row><x:Column>1</x:Column></x:ClientData></v:shape></xml>'
    )
    return xlsx(
        n,
        lambda i: '<legacyDrawing r:id="rId1"/>',
        lambda i: [("rId1", "vmlDrawing", "../drawings/vml1.vml")],
        {"xl/drawings/vml1.vml": big},
    )


def xlsx_sheets_table(n):
    big = (
        f'<table xmlns="{S}" {MC} id="1" name="T1" displayName="T1" ref="A1:A2">'.encode()
        + pad()
        + b'<tableColumns count="1"><tableColumn id="1" name="shared table"/></tableColumns></table>'
    )
    return xlsx(
        n,
        lambda i: '<tableParts count="1"><tablePart r:id="rId1"/></tableParts>',
        lambda i: [("rId1", "table", "../tables/table1.xml")],
        {"xl/tables/table1.xml": big},
    )


def xlsx_external_links(n):
    big = (
        f'<externalLink xmlns="{S}" xmlns:r="{R}" {MC}>'.encode()
        + pad()
        + b'<externalBook r:id="rId1"><sheetNames><sheetName val="shared link"/></sheetNames></externalBook>'
        b"</externalLink>"
    )
    refs = "".join(f'<externalReference r:id="rIdE{i}"/>' for i in range(n))
    return xlsx(
        1,
        parts={
            "xl/externalLinks/externalLink1.xml": big,
            "xl/externalLinks/_rels/externalLink1.xml.rels": rels(
                [("rId1", "externalLinkPath", "file:///shared.xlsx")]
            ),
        },
        wb_extra=f"<externalReferences>{refs}</externalReferences>",
        wb_rels=[(f"rIdE{i}", "externalLink", "externalLinks/externalLink1.xml") for i in range(n)],
    )


def xlsx_anchors_chart(n):
    body = "".join(anchor(frame("rId1", k + 2), row=k * 4) for k in range(n))
    return xlsx(
        1,
        lambda i: '<drawing r:id="rId1"/>',
        lambda i: [("rId1", "drawing", "../drawings/drawing1.xml")],
        {
            "xl/drawings/drawing1.xml": wsdr(body),
            "xl/drawings/_rels/drawing1.xml.rels": rels([("rId1", "chart", "../charts/chart1.xml")]),
            "xl/charts/chart1.xml": chart(),
        },
    )


# Word
W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
WP = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
PIC = "http://schemas.openxmlformats.org/drawingml/2006/picture"


def docx(body, items, parts):
    p = {
        "word/document.xml": f'<w:document xmlns:w="{W}" xmlns:r="{R}" xmlns:wp="{WP}" xmlns:a="{A}" xmlns:pic="{PIC}" '
        f'xmlns:c="{C}"><w:body>{body}</w:body></w:document>',
        "word/_rels/document.xml.rels": rels(items),
    }
    p.update(parts)
    return ooxml(p, "word/document.xml")


def inline(k, data):
    return (
        f'<w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><wp:docPr id="{k}" name="d{k}"/>'
        f"<a:graphic>{data}</a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )


def docx_drawings_chart(n):
    body = "".join(
        inline(k + 1, f'<a:graphicData uri="{C}"><c:chart r:id="rIdC"/></a:graphicData>') for k in range(n)
    )
    return docx(body, [("rIdC", "chart", "charts/chart1.xml")], {"word/charts/chart1.xml": chart()})


def docx_drawings_picture(n):
    pic = (
        f'<a:graphicData uri="{PIC}"><pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="p"/><pic:cNvPicPr/></pic:nvPicPr>'
        '<pic:blipFill><a:blip r:embed="rIdP"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData>'
    )
    body = "".join(inline(k + 1, pic) for k in range(n))
    return docx(body, [("rIdP", "image", "media/p.png")], {"word/media/p.png": picture()})


def docx_drawings_object(n):
    inner = xlsx(
        1,
        lambda i: "",
        lambda i: [("rId1", "comments", "../comments1.xml")],
        {
            "xl/comments1.xml": f'<comments xmlns="{S}" {MC}>'.encode()
            + pad()
            + b"<authors><author>a</author>"
            b'</authors><commentList><comment ref="B2" authorId="0"><text><t>shared object</t></text></comment>'
            b"</commentList></comments>"
        },
    )
    obj = (
        '<w:p><w:r><w:object><o:OLEObject xmlns:o="urn:schemas-microsoft-com:office:office" Type="Embed" '
        'ProgID="Excel.Sheet.12" ShapeID="s{}" DrawAspect="Content" ObjectID="o{}" r:id="rIdO"/></w:object></w:r></w:p>'
    )
    body = "".join(obj.format(k, k) for k in range(n))
    return docx(body, [("rIdO", "package", "embeddings/book.xlsx")], {"word/embeddings/book.xlsx": inner})


def docx_sections_header(n):
    ref = '<w:headerReference w:type="default" r:id="rIdH"/>'
    body = "".join(
        f"<w:p><w:pPr><w:sectPr>{ref}</w:sectPr></w:pPr><w:r><w:t>section {k}</w:t></w:r></w:p>"
        for k in range(n)
    )
    hdr = (
        f'<w:hdr xmlns:w="{W}" {MC}>'.encode()
        + pad()
        + b"<w:p><w:r><w:t>shared header</w:t></w:r></w:p></w:hdr>"
    )
    return docx(
        body + f"<w:sectPr>{ref}</w:sectPr>", [("rIdH", "header", "header1.xml")], {"word/header1.xml": hdr}
    )


def docx_altchunk(n):
    html = b"<html><body>" + b"<i></i>" * (BIG // 7) + b"<p>shared chunk</p></body></html>"
    return docx(
        '<w:altChunk r:id="rIdA"/>' * n + "<w:p/>",
        [("rIdA", "aFChunk", "afchunk.htm")],
        {"word/afchunk.htm": html},
    )


# Presentations
P = "http://schemas.openxmlformats.org/presentationml/2006/main"


def tree(inner=""):
    return (
        '<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
        f"{inner}</p:spTree></p:cSld>"
    )


def ptext(t, k=2):
    return (
        f'<p:sp><p:nvSpPr><p:cNvPr id="{k}" name="t{k}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody>'
        f"<a:bodyPr/><a:p><a:r><a:t>{t}</a:t></a:r></a:p></p:txBody></p:sp>"
    )


def pframe(rid, k):
    return (
        f'<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{k}" name="c{k}"/><p:cNvGraphicFramePr/><p:nvPr/>'
        '</p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></p:xfrm><a:graphic>'
        f'<a:graphicData uri="{C}"><c:chart xmlns:c="{C}" r:id="{rid}"/></a:graphicData></a:graphic></p:graphicFrame>'
    )


def pptx(
    n,
    slide=lambda i: tree(ptext(f"slide {i}")),
    srels=lambda i: [],
    parts=None,
    big_layout=False,
    big_master=False,
):
    ns = f'xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}" {MC}'
    p = {
        "ppt/presentation.xml": f'<p:presentation {ns}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rIdM"/>'
        "</p:sldMasterIdLst><p:sldIdLst>"
        + "".join(f'<p:sldId id="{256 + i}" r:id="rIdS{i}"/>' for i in range(1, n + 1))
        + '</p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>',
        "ppt/_rels/presentation.xml.rels": rels(
            [("rIdM", "slideMaster", "slideMasters/slideMaster1.xml")]
            + [(f"rIdS{i}", "slide", f"slides/slide{i}.xml") for i in range(1, n + 1)]
        ),
        "ppt/slideMasters/slideMaster1.xml": f"<p:sldMaster {ns}>".encode()
        + (pad() if big_master else b"")
        + (
            tree(ptext("shared master")) + '<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rIdL"/>'
            "</p:sldLayoutIdLst></p:sldMaster>"
        ).encode(),
        "ppt/slideMasters/_rels/slideMaster1.xml.rels": rels(
            [("rIdL", "slideLayout", "../slideLayouts/slideLayout1.xml")]
        ),
        "ppt/slideLayouts/slideLayout1.xml": f"<p:sldLayout {ns}>".encode()
        + (pad() if big_layout else b"")
        + (tree(ptext("shared layout")) + "</p:sldLayout>").encode(),
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels": rels(
            [("rIdM", "slideMaster", "../slideMasters/slideMaster1.xml")]
        ),
    }
    for i in range(1, n + 1):
        p[f"ppt/slides/slide{i}.xml"] = f"<p:sld {ns}>{slide(i)}</p:sld>"
        p[f"ppt/slides/_rels/slide{i}.xml.rels"] = rels(
            [("rIdL", "slideLayout", "../slideLayouts/slideLayout1.xml")] + srels(i)
        )
    p.update(parts or {})
    return ooxml(p, "ppt/presentation.xml")


def pptx_slides_layout(n):
    return pptx(n, big_layout=True)


def pptx_slides_master(n):
    return pptx(n, big_master=True)


def pptx_slides_notes(n):
    notes = (
        f'<p:notes xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}" {MC}>'.encode()
        + pad()
        + (tree(ptext("shared notes")) + "</p:notes>").encode()
    )
    return pptx(
        n,
        srels=lambda i: [("rIdN", "notesSlide", "../notesSlides/notesSlide1.xml")],
        parts={"ppt/notesSlides/notesSlide1.xml": notes},
    )


def pptx_slides_chart(n):
    return pptx(
        n,
        slide=lambda i: tree(ptext(f"slide {i}") + pframe("rIdC", 3)),
        srels=lambda i: [("rIdC", "chart", "../charts/chart1.xml")],
        parts={"ppt/charts/chart1.xml": chart()},
    )


def pptx_frames_chart(n):
    return pptx(
        1,
        slide=lambda i: tree("".join(pframe("rIdC", k + 2) for k in range(n))),
        srels=lambda i: [("rIdC", "chart", "../charts/chart1.xml")],
        parts={"ppt/charts/chart1.xml": chart()},
    )


# OpenDocument
ODF_NS = (
    'xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
    'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" '
    'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" '
    'xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" '
    'xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" '
    'xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:x="urn:x-pad" office:version="1.3"'
)
MIME = {
    "odt": "application/vnd.oasis.opendocument.text",
    "ods": "application/vnd.oasis.opendocument.spreadsheet",
    "odp": "application/vnd.oasis.opendocument.presentation",
}


def odf(ext, body, files):
    entries = "".join(
        f'<manifest:file-entry manifest:full-path="{p}" manifest:media-type="{t}"/>'
        for p, t in [("/", MIME[ext]), ("content.xml", "text/xml")] + [(k, v[0]) for k, v in files.items()]
    )
    parts = {
        "content.xml": f"<office:document-content {ODF_NS}><office:body>{body}</office:body></office:document-content>",
        "META-INF/manifest.xml": '<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"'
        f' manifest:version="1.3">{entries}</manifest:manifest>',
    }
    parts.update({k: v[1] for k, v in files.items() if v[1] is not None})
    return zipped(parts, first=("mimetype", MIME[ext]))


def odf_object():
    inner = (
        f"<office:document-content {ODF_NS}><office:body><office:text>".encode()
        + pad()
        + b"<text:p>shared object</text:p></office:text></office:body></office:document-content>"
    )
    return {"Object1/": (MIME["odt"], None), "Object1/content.xml": ("text/xml", inner)}


def odf_frames(n, inner):
    return "".join(
        f'<draw:frame draw:name="f{k}" svg:width="2cm" svg:height="2cm" text:anchor-type="as-char">{inner}'
        "</draw:frame>"
        for k in range(n)
    )


OBJ = '<draw:object xlink:href="./Object1" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/>'
IMG = (
    '<draw:image xlink:href="Pictures/p.png" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/>'
)


def odt_objects(n):
    return odf("odt", f"<office:text><text:p>{odf_frames(n, OBJ)}</text:p></office:text>", odf_object())


def odt_images(n):
    return odf(
        "odt",
        f"<office:text><text:p>{odf_frames(n, IMG)}</text:p></office:text>",
        {"Pictures/p.png": ("image/png", picture())},
    )


def ods_objects(n):
    return odf(
        "ods",
        '<office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell>'
        f"{odf_frames(n, OBJ)}<text:p>cell</text:p></table:table-cell></table:table-row></table:table>"
        "</office:spreadsheet>",
        odf_object(),
    )


def odp_objects(n):
    pages = "".join(f'<draw:page draw:name="p{k}">{odf_frames(1, OBJ)}</draw:page>' for k in range(n))
    return odf("odp", f"<office:presentation>{pages}</office:presentation>", odf_object())


# EPUB
def epub(docs, spine, extra=()):
    items = "".join(f'<item id="{i}" href="{h}" media-type="{t}"/>' for i, h, t in list(docs) + list(extra))
    refs = "".join(f'<itemref idref="{i}"/>' for i in spine)
    opf = (
        '<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" '
        'unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">many'
        "</dc:identifier><dc:title>many</dc:title><dc:language>en</dc:language></metadata>"
        f"<manifest>{items}</manifest><spine>{refs}</spine></package>"
    )
    return {
        "META-INF/container.xml": '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:'
        'opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" '
        'media-type="application/oebps-package+xml"/></rootfiles></container>',
        "OEBPS/content.opf": opf,
    }


def xhtml(body, head=""):
    return (
        (
            f'<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>c</title>{head}'
            f"</head><body>"
        ).encode()
        + body
        + b"</body></html>"
    )


def epub_spine(n):
    parts = epub([("c", "c.xhtml", "application/xhtml+xml")], ["c"] * n)
    parts["OEBPS/c.xhtml"] = xhtml(b"<i></i>" * (BIG // 7) + b"<p>shared chapter</p>")
    return zipped(parts, first=("mimetype", "application/epub+zip"))


def epub_css(n):
    docs = [(f"c{k}", f"c{k}.xhtml", "application/xhtml+xml") for k in range(n)]
    parts = epub(docs, [d[0] for d in docs], [("s", "s.css", "text/css")])
    for k in range(n):
        parts[f"OEBPS/c{k}.xhtml"] = xhtml(
            f"<p>chapter {k}</p>".encode(), '<link rel="stylesheet" href="s.css"/>'
        )
    parts["OEBPS/s.css"] = b"a{}" * (BIG // 3) + b"p{color:red}"
    return zipped(parts, first=("mimetype", "application/epub+zip"))


# PDF
def pdf(objs):
    out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
    at = {}
    for k in sorted(objs):
        at[k] = len(out)
        out += b"%d 0 obj\n" % k + objs[k] + b"\nendobj\n"
    x, size = len(out), max(objs) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for k in range(1, size):
        out += b"%010d 00000 n \n" % at[k] if k in at else b"0000000000 65535 f \n"
    return bytes(out + b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (size, x))


def stream(data, extra=b""):
    z = zlib.compress(data, 9)
    return b"<<" + extra + b"/Length %d/Filter/FlateDecode>>\nstream\n" % len(z) + z + b"\nendstream"


OPS = b"q Q\n" * (BIG // 4)
FONT = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"


def pages(n, content, resources, extra):
    """Catalog 1, pages 2, font 3; pages from 100 on; extra objects from 4 on."""
    objs = {1: b"<</Type/Catalog/Pages 2 0 R>>", 3: FONT}
    kids = b" ".join(b"%d 0 R" % (100 + k) for k in range(n))
    objs[2] = b"<</Type/Pages/Count %d/Kids[%s]>>" % (n, kids)
    for k in range(n):
        objs[100 + k] = b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R/Resources %s>>" % (
            content,
            resources,
        )
    objs.update(extra)
    return pdf(objs)


def pdf_pages_form(n):
    form = stream(
        OPS + b"BT /F1 12 Tf 72 700 Td (shared form) Tj ET",
        b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>",
    )
    return pages(n, 4, b"<</XObject<</Fm 5 0 R>>>>", {4: stream(b"q /Fm Do Q"), 5: form})


def pdf_pages_content(n):
    return pages(
        n, 4, b"<</Font<</F1 3 0 R>>>>", {4: stream(OPS + b"BT /F1 12 Tf 72 700 Td (shared content) Tj ET")}
    )


def pdf_pages_icc(n):
    icc = stream(b"\0" * BIG, b"/N 3")
    return pages(
        n,
        4,
        b"<</Font<</F1 3 0 R>>/ColorSpace<</CS0[/ICCBased 5 0 R]>>>>",
        {4: stream(b"/CS0 cs 0.5 0.5 0.5 sc BT /F1 12 Tf 72 700 Td (shared profile) Tj ET"), 5: icc},
    )


def pdf_pages_picture(n):
    w = h = 2000
    raw = bytes(255 if (x // 50) % 2 else 40 for x in range(w)) * h
    img = stream(
        raw,
        b"/Type/XObject/Subtype/Image/Width %d/Height %d/ColorSpace/DeviceGray/BitsPerComponent 8" % (w, h),
    )
    return pages(n, 4, b"<</XObject<</Im 5 0 R>>>>", {4: stream(b"q 612 0 0 792 0 0 cm /Im Do Q"), 5: img})


def pdf_nested_forms(n):
    """Form 10 draws form 11 ten times, 11 draws 12 ten times, ...: the last is drawn n times."""
    depth = len(str(n)) - 1
    res = lambda k: (
        b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>/XObject<</N %d 0 R>>>>"
        % k
    )
    extra = {4: stream(b"q /N Do Q")}
    for d in range(depth):
        extra[10 + d] = stream(b"q /N Do Q\n" * 10, res(11 + d))
    extra[10 + depth] = stream(
        OPS + b"BT /F1 12 Tf 72 700 Td (shared leaf) Tj ET",
        b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>",
    )
    return pages(1, 4, b"<</XObject<</N 10 0 R>>>>", extra)


# DXF, which is not compressed: costly to read instead of big
def dxf(blocks, entities):
    return (
        "0\nSECTION\n2\nBLOCKS\n"
        + blocks
        + "0\nENDSEC\n0\nSECTION\n2\nENTITIES\n"
        + entities
        + "0\nENDSEC\n0\nEOF\n"
    ).encode()


def block(name, body):
    return f"0\nBLOCK\n8\n0\n2\n{name}\n70\n2\n10\n0\n20\n0\n30\n0\n3\n{name}\n{body}0\nENDBLK\n8\n0\n"


LINES = "".join(f"0\nLINE\n8\n0\n10\n{k}\n20\n0\n30\n0\n11\n{k}\n21\n1\n31\n0\n" for k in range(2000))


def insert(name, x=0, tag=None, value=None):
    s = "0\nINSERT\n8\n0\n" + ("66\n1\n" if tag else "") + f"2\n{name}\n10\n{x}\n20\n0\n30\n0\n"
    if tag:
        s += f"0\nATTRIB\n8\n0\n10\n{x}\n20\n0\n30\n0\n40\n1\n1\n{value}\n2\n{tag}\n70\n0\n0\nSEQEND\n8\n0\n"
    return s


def dxf_nested_attrib(n):
    depth = len(str(n)) - 1
    leaf = block(
        f"B{depth}",
        "0\nATTDEF\n8\n0\n10\n0\n20\n0\n30\n0\n40\n1\n1\nv\n3\nprompt\n2\nT\n70\n0\n"
        + "0\nTEXT\n8\n0\n10\n0\n20\n0\n30\n0\n40\n1\n1\nshared leaf\n"
        + LINES,
    )
    inner = "".join(
        block(f"B{d}", "".join(insert(f"B{d + 1}", k, "T", f"a{d}{k}") for k in range(10)))
        for d in range(depth)
    )
    return dxf(inner + leaf, insert("B0", 0, "T", "top"))


def dxf_dimensions_block(n):
    dim = "".join(
        f"0\nDIMENSION\n8\n0\n2\nBIGD\n10\n{k}\n20\n0\n30\n0\n11\n{k}\n21\n1\n31\n0\n70\n0\n1\n\n"
        f"13\n{k}\n23\n0\n33\n0\n14\n{k + 1}\n24\n0\n34\n0\n"
        for k in range(n)
    )
    return dxf(block("BIGD", "0\nTEXT\n8\n0\n10\n0\n20\n0\n30\n0\n40\n1\n1\nshared dimension\n" + LINES), dim)


def dxf_inserts_block(n):
    return dxf(
        block("BIG", "0\nTEXT\n8\n0\n10\n0\n20\n0\n30\n0\n40\n1\n1\nshared block\n" + LINES),
        "".join(insert("BIG", k) for k in range(n)),
    )


# Added after the first round: pictures in cells, footers, diagrams, more pictures, fonts, leaders.
RD = "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata"


def xlsx_cells_picture(n):
    """A picture in n cells (rich values): every cell names value metadata 1, which names the one picture."""
    cells = "".join(
        f'<row r="{i}"><c r="A{i}" t="e" vm="1"><v>#VALUE!</v></c></row>' for i in range(2, n + 2)
    )
    sheet = (
        f'<worksheet xmlns="{S}" xmlns:r="{R}"><sheetData><row r="1"><c r="B1" t="inlineStr"><is><t>pictures</t></is>'
        f"</c></row>{cells}</sheetData></worksheet>"
    )
    meta = (
        f'<metadata xmlns="{S}" xmlns:xlrd="{RD}"><metadataTypes count="1"><metadataType name="XLRICHVALUE" '
        'minSupportedVersion="120000" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" '
        'clearFormats="1" clearComments="1" assign="1" coerce="1"/></metadataTypes><futureMetadata name="XLRICHVALUE" '
        'count="1"><bk><extLst><ext uri="{3e2802c4-a4d2-4d8b-9148-e3be6c30e623}"><xlrd:rvb i="0"/></ext></extLst></bk>'
        '</futureMetadata><valueMetadata count="1"><bk><rc t="1" v="0"/></bk></valueMetadata></metadata>'
    )
    parts = {
        "xl/worksheets/sheet1.xml": sheet,
        "xl/metadata.xml": meta,
        "xl/richData/rdrichvalue.xml": f'<rvData xmlns="{RD}" count="1"><rv s="0"><v>0</v><v>5</v></rv></rvData>',
        "xl/richData/rdrichvaluestructure.xml": f'<rvStructures xmlns="{RD}" count="1"><s t="_localImage">'
        '<k n="_rvRel:LocalImageIdentifier" t="i"/><k n="CalcOrigin" t="i"/></s></rvStructures>',
        "xl/richData/richValueRel.xml": '<richValueRels xmlns="http://schemas.microsoft.com/office/spreadsheetml/2022/'
        f'richvaluerel" xmlns:r="{R}"><rel r:id="rId1"/></richValueRels>',
        "xl/richData/_rels/richValueRel.xml.rels": rels([("rId1", "image", "../media/image1.png")]),
        "xl/media/image1.png": picture(),
    }
    return xlsx(
        1,
        parts=parts,
        wb_rels=[
            ("rIdM", "sheetMetadata", "metadata.xml"),
            (
                "rIdV",
                "http://schemas.microsoft.com/office/2017/06/relationships/rdRichValue",
                "richData/rdrichvalue.xml",
            ),
            (
                "rIdS",
                "http://schemas.microsoft.com/office/2017/06/relationships/rdRichValueStructure",
                "richData/rdrichvaluestructure.xml",
            ),
            (
                "rIdR",
                "http://schemas.microsoft.com/office/2022/10/relationships/richValueRel",
                "richData/richValueRel.xml",
            ),
        ],
    )


def docx_sections_footer(n):
    ref = '<w:footerReference w:type="default" r:id="rIdF"/>'
    body = "".join(
        f"<w:p><w:pPr><w:sectPr>{ref}</w:sectPr></w:pPr><w:r><w:t>section {k}</w:t></w:r></w:p>"
        for k in range(n)
    )
    ftr = (
        f'<w:ftr xmlns:w="{W}" {MC}>'.encode()
        + pad()
        + b"<w:p><w:r><w:t>shared footer</w:t></w:r></w:p></w:ftr>"
    )
    return docx(
        body + f"<w:sectPr>{ref}</w:sectPr>", [("rIdF", "footer", "footer1.xml")], {"word/footer1.xml": ftr}
    )


DGM = "http://schemas.openxmlformats.org/drawingml/2006/diagram"


def diagram_parts(prefix):
    data = (
        f'<dgm:dataModel xmlns:dgm="{DGM}" xmlns:a="{A}" {MC}>'.encode()
        + pad()
        + b'<dgm:ptLst><dgm:pt modelId="0" type="doc"><dgm:prSet/><dgm:spPr/><dgm:t><a:bodyPr/><a:p><a:r>'
        b'<a:t>shared diagram</a:t></a:r></a:p></dgm:t></dgm:pt><dgm:pt modelId="1"><dgm:prSet/><dgm:spPr/><dgm:t>'
        b"<a:bodyPr/><a:p><a:r><a:t>diagram node</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst><dgm:cxnLst>"
        b'<dgm:cxn modelId="2" srcId="0" destId="1" srcOrd="0" destOrd="0"/></dgm:cxnLst><dgm:bg/><dgm:whole/>'
        b"</dgm:dataModel>"
    )
    return {
        f"{prefix}diagrams/data1.xml": data,
        f"{prefix}diagrams/layout1.xml": f'<dgm:layoutDef xmlns:dgm="{DGM}"><dgm:layoutNode/></dgm:layoutDef>',
        f"{prefix}diagrams/quickStyle1.xml": f'<dgm:styleDef xmlns:dgm="{DGM}"/>',
        f"{prefix}diagrams/colors1.xml": f'<dgm:colorsDef xmlns:dgm="{DGM}"/>',
    }


DGM_RELS = [
    ("rIdD", "diagramData", "diagrams/data1.xml"),
    ("rIdL", "diagramLayout", "diagrams/layout1.xml"),
    ("rIdQ", "diagramQuickStyle", "diagrams/quickStyle1.xml"),
    ("rIdC", "diagramColors", "diagrams/colors1.xml"),
]
DGM_REF = f'<a:graphicData uri="{DGM}"><dgm:relIds xmlns:dgm="{DGM}" r:dm="rIdD" r:lo="rIdL" r:qs="rIdQ" r:cs="rIdC"/></a:graphicData>'


def docx_drawings_diagram(n):
    return docx("".join(inline(k + 1, DGM_REF) for k in range(n)), DGM_RELS, diagram_parts("word/"))


def pptx_slides_diagram(n):
    fr = (
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="3" name="d"/><p:cNvGraphicFramePr/><p:nvPr/>'
        '</p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></p:xfrm><a:graphic>'
        f"{DGM_REF}</a:graphic></p:graphicFrame>"
    )
    return pptx(
        n,
        slide=lambda i: tree(ptext(f"slide {i}") + fr),
        srels=lambda i: [(k, t, "../" + x) for k, t, x in DGM_RELS],
        parts=diagram_parts("ppt/"),
    )


def ods_images(n):
    return odf(
        "ods",
        '<office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell>'
        f"{odf_frames(n, IMG)}<text:p>cell</text:p></table:table-cell></table:table-row></table:table>"
        "</office:spreadsheet>",
        {"Pictures/p.png": ("image/png", picture())},
    )


def odp_images(n):
    pages = "".join(f'<draw:page draw:name="p{k}">{odf_frames(1, IMG)}</draw:page>' for k in range(n))
    return odf(
        "odp",
        f"<office:presentation>{pages}</office:presentation>",
        {"Pictures/p.png": ("image/png", picture())},
    )


def pdf_pages_cmap(n):
    """One font whose ToUnicode map is 20 MB, shared by every page."""
    cmap = (
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Many def 1 begincodespacerange "
        b"<00> <FF> endcodespacerange\n"
        + b"1 beginbfchar <61> <0061> endbfchar\n" * (BIG // 35)
        + b"endcmap CMapName currentdict /CMap defineresource pop end end"
    )
    font = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/ToUnicode 5 0 R>>"
    return pages(
        n,
        4,
        b"<</Font<</F1 3 0 R/F2 6 0 R>>>>",
        {
            4: stream(b"BT /F2 12 Tf 72 720 Td (aaaa) Tj ET BT /F1 12 Tf 72 700 Td (shared font) Tj ET"),
            5: stream(cmap),
            6: font,
        },
    )


def pdf_pages_type3(n):
    """One Type3 font whose one glyph is drawn by 20 MB of content, shared by every page."""
    font = (
        b"<</Type/Font/Subtype/Type3/FontBBox[0 0 1000 1000]/FontMatrix[0.001 0 0 0.001 0 0]/CharProcs<</a 5 0 R>>"
        b"/Encoding<</Type/Encoding/Differences[97/a]>>/FirstChar 97/LastChar 97/Widths[1000]/Resources<<>>>>"
    )
    return pages(
        n,
        4,
        b"<</Font<</F1 3 0 R/T3 6 0 R>>>>",
        {
            4: stream(b"BT /T3 12 Tf 72 720 Td (a) Tj ET BT /F1 12 Tf 72 700 Td (shared font) Tj ET"),
            5: stream(b"1000 0 0 0 1000 1000 d1\n" + OPS + b"0 0 1000 1000 re f"),
            6: font,
        },
    )


def dxf_leaders(n, annotation_block, body):
    """R2000 entities: one INSERT (handle A1) of a block that n LEADER entities name as their annotation."""
    ins = f"0\nINSERT\n5\nA1\n8\n0\n2\n{annotation_block}\n10\n0\n20\n0\n30\n0\n"
    lead = "".join(
        f"0\nLEADER\n5\n{k + 0x100:X}\n100\nAcDbEntity\n8\n0\n100\nAcDbLeader\n3\nSTANDARD\n71\n1\n"
        f"72\n0\n73\n2\n76\n2\n10\n{k}\n20\n0\n30\n0\n10\n{k}\n20\n5\n30\n0\n340\nA1\n"
        for k in range(n)
    )
    return dxf(block(annotation_block, body), ins + lead)


def dxf_leaders_block(n):
    return dxf_leaders(
        n, "BIGL", "0\nTEXT\n8\n0\n10\n0\n20\n0\n30\n0\n40\n1\n1\nshared leader block\n" + LINES
    )


def dxf_leaders_hatch(n):
    pts = "".join(f"10\n{k % 100}\n20\n{k // 100}\n" for k in range(20000))
    hatch = (
        "0\nHATCH\n8\n0\n10\n0\n20\n0\n30\n0\n210\n0\n220\n0\n230\n1\n2\nSOLID\n70\n1\n71\n0\n91\n1\n"
        f"92\n2\n72\n0\n73\n1\n93\n20000\n{pts}97\n0\n75\n0\n76\n1\n98\n0\n"
    )
    return dxf_leaders(n, "BIGH", "0\nTEXT\n8\n0\n10\n0\n20\n0\n30\n0\n40\n1\n1\nshared hatch\n" + hatch)


def as_xlsm(make):
    """The same workbook as a macro-enabled one: only the content type of the workbook part differs."""

    def f(n):
        src = zipfile.ZipFile(io.BytesIO(make(n)))
        parts = {i.filename: src.read(i.filename) for i in src.infolist()}
        parts["[Content_Types].xml"] = parts["[Content_Types].xml"].replace(
            b"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
            b"application/vnd.ms-excel.sheet.macroEnabled.main+xml",
        )
        return zipped(parts)

    return f


xlsm_sheets_drawing, xlsm_sheets_chart, xlsm_sheets_comments, xlsm_anchors_chart, xlsm_cells_picture = map(
    as_xlsm,
    (xlsx_sheets_drawing, xlsx_sheets_chart, xlsx_sheets_comments, xlsx_anchors_chart, xlsx_cells_picture),
)
KINDS = {
    name: f
    for name, f in sorted(globals().items())
    if callable(f)
    and "_" in name
    and name.split("_")[0] in ("xlsx", "xlsm", "docx", "pptx", "odt", "ods", "odp", "epub", "pdf", "dxf")
}


def make(out, counts, only=None):
    out.mkdir(parents=True, exist_ok=True)
    for name, f in KINDS.items():
        if only and name not in only:
            continue
        for n in counts:
            data = f(n)
            ext = name.split("_")[0]
            (out / f"{name}-{n}.{ext}").write_bytes(data)
            print(f"{name}-{n}.{ext}", len(data), "bytes" + ("  OVER 1 MB" if len(data) > 1 << 20 else ""))


CHILD = r"""
import json, resource, sys
mode, path = sys.argv[1], sys.argv[2]
out = {}
try:
    import doctwill
    if mode == "ingest":
        docs = list(doctwill.ingest(path))
        out.update(chars=sum(len(getattr(c, "text", "") or "") for d in docs for c in d.chunks),
                   said=[str(w)[:110] for d in docs for w in d.warnings][:2], status=[str(d.status) for d in docs][:1])
    else:
        loader = doctwill.Loader(ocr="tesseract", extract_images=True) if mode == "ocr" else doctwill.Loader()
        d = loader.load(path)
        out.update(chars=len(d.content), said=[str(w)[:110] for w in d.warnings][:2])
    out["state"] = "ok"
except Exception as e:
    out.update(state=type(e).__name__, said=[str(e)[:110]])
me, kids = resource.getrusage(resource.RUSAGE_SELF), resource.getrusage(resource.RUSAGE_CHILDREN)
out.update(seconds=round(me.ru_utime + me.ru_stime + kids.ru_utime + kids.ru_stime, 1), mib=me.ru_maxrss // 1024)
print(json.dumps(out))
"""


def run(python, mode, path, limit):
    def limits():
        resource.setrlimit(resource.RLIMIT_CPU, (limit, limit + 1))
        resource.setrlimit(resource.RLIMIT_AS, (8 << 30, 8 << 30))
        resource.setrlimit(resource.RLIMIT_CORE, (0, 0))

    try:
        p = subprocess.run(
            [python, "-I", "-c", CHILD, mode, str(path)],
            capture_output=True,
            timeout=limit * 10,
            preexec_fn=limits,
            check=False,
        )
    except subprocess.TimeoutExpired:
        return {"state": f"over {limit * 10} s of wall time", "seconds": limit}
    if p.returncode:
        state = f"over {limit} s" if p.returncode in (-24, -9) else f"ended by signal {-p.returncode}"
        return {"state": state, "seconds": limit}
    got = json.loads(p.stdout)
    if got["seconds"] > limit:
        got["state"] = f"over {limit} s with its recognizer"
    return got


def check(env, out, jobs, limit):
    python = str(Path(env) / "bin" / "python")
    files = sorted(out.glob("*-*.*"))
    work = [(f, m) for f in files for m in ("load", "ingest", "ocr")]
    with ThreadPoolExecutor(jobs) as pool:
        got = dict(zip(work, pool.map(lambda fm: run(python, fm[1], fm[0], limit), work)))
    with open(out / "results.jsonl", "w") as f:
        f.writelines(json.dumps({"file": p.name, "mode": m, **r}) + "\n" for (p, m), r in got.items())
    kinds = sorted({p.name.rsplit("-", 1)[0] for p in files})
    print(f"limit {limit} s of processor time a call; seconds (characters of the result) at each count\n")
    flagged = []
    for k in kinds:
        mine = sorted(
            (p for p in files if p.name.rsplit("-", 1)[0] == k), key=lambda p: int(p.stem.rsplit("-", 1)[1])
        )
        line = [f"{k:24}", " / ".join(f"{p.stat().st_size // 1024} KB" for p in mine)]
        for m in ("load", "ingest", "ocr"):
            rs = [got[(p, m)] for p in mine]
            cell = " -> ".join(
                f"{r['seconds']} s ({r.get('chars', '-')})"
                if r["state"] == "ok"
                else f"{r['seconds']} s {r['state']}"
                for r in rs
            )
            grows = (
                len(rs) == 2
                and rs[1]["seconds"] >= 5 * max(rs[0]["seconds"], 0.4)
                and rs[1].get("chars", 0) < 5 * max(rs[0].get("chars", 0), 1)
            )
            over = any(r["seconds"] >= limit or r["state"].startswith("over") for r in rs)
            if grows or over:
                flagged.append((k, m, "OVER" if over else "GROWS"))
            line.append(f"{m}: {cell}" + (" OVER" if over else " GROWS" if grows else ""))
        print(" | ".join(line))
    print("\nflagged:", flagged or "none")
    for (p, m), r in sorted(got.items()):
        if r["state"] != "ok" and not r["state"].startswith("over"):
            print(f"  {p.name} {m}: {r['state']} {r.get('said', [''])[:1]}")


def main():
    a = argparse.ArgumentParser()
    a.add_argument("what", choices=["make", "check"])
    a.add_argument("rest", nargs="+")
    a.add_argument("--counts", default="100,1000")
    a.add_argument("--jobs", type=int, default=24)
    a.add_argument("--limit", type=int, default=60)
    a.add_argument("--only", default="", help="make: these kinds alone, separated by commas")
    a.add_argument(
        "--big",
        type=int,
        default=0,
        help="make: bytes of the big XML parts (default 20 MB); a part over the "
        "reader's limit of one XML part is skipped at once, and so says nothing of reading it again",
    )
    o = a.parse_args()
    if o.what == "make":
        global BIG
        BIG = o.big or BIG
        make(Path(o.rest[0]), [int(c) for c in o.counts.split(",")], set(filter(None, o.only.split(","))))
    else:
        check(o.rest[0], Path(o.rest[1]), o.jobs, o.limit)


if __name__ == "__main__":
    sys.exit(main())
