"""Small synthetic documents with repeated words, non-ASCII text and no external resources."""

import csv
import io
import zipfile
from xml.sax.saxutils import escape

TEXT = "Café & thé 21"
LINES = [TEXT, "Orchard notes 東京", "Blue Blue 59"]
ROWS = [["Name", "Place", "Amount"], ["Anna", "Québec", "18"], ["Nora", "京都", "23"]]
OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PACKAGE = "http://schemas.openxmlformats.org/package/2006"
OFFICE_TYPE = "application/vnd.openxmlformats-officedocument."


def archive(parts):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for path, data in parts.items():
            method = zipfile.ZIP_STORED if path == "mimetype" else zipfile.ZIP_DEFLATED
            z.writestr(zipfile.ZipInfo(path), data, method)
    return out.getvalue()


def relationship(target, kind):
    return (
        f'<Relationships xmlns="{PACKAGE}/relationships"><Relationship Id="rId1" '
        f'Type="{OFFICE}/{kind}" Target="{target}"/></Relationships>'
    )


def office(parts, types):
    overrides = "".join(
        f'<Override PartName="/{name}" ContentType="{OFFICE_TYPE}{kind}+xml"/>'
        for name, kind in types.items()
    )
    return archive(
        {
            "[Content_Types].xml": f'<Types xmlns="{PACKAGE}/content-types"><Default Extension="rels" '
            'ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            f'<Default Extension="xml" ContentType="application/xml"/>{overrides}</Types>',
            "_rels/.rels": relationship(next(iter(types)), "officeDocument"),
            **parts,
        }
    )


def docx(lines=LINES):
    body = "".join(f"<w:p><w:r><w:t>{escape(t)}</w:t></w:r></w:p>" for t in lines)
    xml = (
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
        f"<w:body>{body}</w:body></w:document>"
    )
    return office({"word/document.xml": xml}, {"word/document.xml": "wordprocessingml.document.main"})


def xlsx():
    uri = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    body = ""
    for r, row in enumerate(ROWS, 1):
        cells = "".join(
            f'<c r="{col}{r}" t="inlineStr"><is><t>{escape(t)}</t></is></c>'
            for col, t in zip("ABC", row, strict=True)
        )
        body += f'<row r="{r}">{cells}</row>'
    return office(
        {
            "xl/workbook.xml": f'<workbook xmlns="{uri}" xmlns:r="{OFFICE}"><sheets>'
            '<sheet name="Notes" sheetId="1" r:id="rId1"/></sheets></workbook>',
            "xl/_rels/workbook.xml.rels": relationship("worksheets/sheet1.xml", "worksheet"),
            "xl/worksheets/sheet1.xml": f'<worksheet xmlns="{uri}"><sheetData>{body}</sheetData></worksheet>',
        },
        {
            "xl/workbook.xml": "spreadsheetml.sheet.main",
            "xl/worksheets/sheet1.xml": "spreadsheetml.worksheet",
        },
    )


def pptx():
    from pptx import Presentation
    from pptx.util import Inches

    deck = Presentation()
    page = deck.slides.add_slide(deck.slide_layouts[6])
    page.shapes.add_textbox(Inches(1), Inches(1), Inches(7), Inches(3)).text = "\n".join(LINES)
    out = io.BytesIO()
    deck.save(out)
    with zipfile.ZipFile(out) as z:
        return archive({name: z.read(name) for name in z.namelist()})


def odf(fmt):
    kind = {"odt": "text", "ods": "spreadsheet", "odp": "presentation"}[fmt]
    mime = "application/vnd.oasis.opendocument." + kind
    ns = "urn:oasis:names:tc:opendocument:xmlns:"
    body = "".join(f"<text:p>{escape(t)}</text:p>" for t in LINES)
    if fmt == "ods":
        cells = "".join(
            f'<table:table-cell office:value-type="string"><text:p>{escape(t)}</text:p></table:table-cell>'
            for t in LINES
        )
        body = f'<table:table table:name="Notes"><table:table-row>{cells}</table:table-row></table:table>'
    if fmt == "odp":
        body = (
            '<draw:page draw:name="Notes" draw:master-page-name="Default"><draw:frame '
            'svg:x="2cm" svg:y="2cm" svg:width="14cm" svg:height="6cm">'
            f"<draw:text-box>{body}</draw:text-box></draw:frame></draw:page>"
        )
    xml = (
        f'<office:document-content xmlns:office="{ns}office:1.0" xmlns:text="{ns}text:1.0" '
        f'xmlns:table="{ns}table:1.0" xmlns:draw="{ns}drawing:1.0" xmlns:svg="{ns}svg-compatible:1.0" '
        f'office:version="1.2"><office:body><office:{kind}>{body}</office:{kind}></office:body>'
        "</office:document-content>"
    )
    manifest = (
        f'<manifest:manifest xmlns:manifest="{ns}manifest:1.0" manifest:version="1.2">'
        f'<manifest:file-entry manifest:full-path="/" manifest:media-type="{mime}"/>'
        '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>'
        "</manifest:manifest>"
    )
    return archive({"mimetype": mime, "META-INF/manifest.xml": manifest, "content.xml": xml})


def csv_data(delimiter=",", quoting=csv.QUOTE_MINIMAL, encoding="utf-8", end="\r\n"):
    out = io.StringIO(newline="")
    csv.writer(out, delimiter=delimiter, quoting=quoting, lineterminator=end).writerows(ROWS)
    return out.getvalue().encode(encoding)


def dxf(order=("HEADER", "TABLES", "BLOCKS", "ENTITIES"), end="\n"):
    items = {
        "HEADER": "9\n$ACADVER\n1\nAC1009\n",
        "TABLES": "",
        "BLOCKS": "",
        "ENTITIES": "0\nTEXT\n8\n0\n10\n20\n20\n50\n40\n12\n1\nOrchard notes 21\n",
    }
    raw = "".join(f"0\nSECTION\n2\n{k}\n{items[k]}0\nENDSEC\n" for k in order)
    return (raw + "0\nEOF\n").replace("\n", end).encode()


def pdf(pages=5):
    kids = " ".join(f"{4 + 2 * i} 0 R" for i in range(pages))
    objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        f"<< /Type /Pages /Count {pages} /Kids [{kids}] >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    for i in range(pages):
        draw = f"BT /F1 12 Tf 72 700 Td (Orchard notes {i + 1}) Tj ET\n"
        objects += [
            (
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
                "/Resources << /Font << /F1 3 0 R >> >> "
                f"/Contents {5 + 2 * i} 0 R >>"
            ),
            f"<< /Length {len(draw)} >>\nstream\n{draw}endstream",
        ]
    raw = "%PDF-1.5\n"
    entries = "0000000000 65535 f \n"
    for i, obj in enumerate(objects, 1):
        entries += f"{len(raw):010d} 00000 n \n"
        raw += f"{i} 0 obj\n{obj}\nendobj\n"
    size = len(objects) + 1
    return (
        raw + f"xref\n0 {size}\n{entries}trailer\n<< /Size {size} /Root 1 0 R >>\n"
        f"startxref\n{len(raw)}\n%%EOF\n"
    ).encode()


def originals():
    yield "docx", docx()
    yield "xlsx", xlsx()
    yield "pptx", pptx()
    for fmt in ("odt", "ods", "odp"):
        yield fmt, odf(fmt)
    yield (
        "xml",
        (f'<book xmlns:a="urn:book" id="7" lang="fr">\n<a:line>{escape(TEXT)}</a:line>\n</book>').encode(),
    )
    yield "csv", csv_data()
    yield "dxf", dxf()
    yield "pdf", pdf()
