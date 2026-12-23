"""A picture that the file hides is never read, extracted or sent, and it is counted.

Every file is built here. A picture that shows is printed on white paper and a picture that the
file hides on yellow paper; the stand-in recognizer tells them apart by the paper, so each test
sees which pictures were sent. Nothing leaves this process.

What each format can hide a picture with, and what it cannot:

- XLSX and XLSM: the picture (`cNvPr hidden`), its group, an anchor that moves and sizes with
  cells whose rows or columns are all hidden, a hidden or very hidden sheet. They have no layers
  and no style that hides a drawing.
- ODS: a frame or group with `draw:display="none"`, a layer with `draw:display="none"`, a hidden
  row or column, a hidden sheet (its table style). OpenDocument has no graphic style that hides a
  frame: it defines `draw:display` for layers only, and LibreOffice writes it on shapes too.
- DOCX: a hidden run (`w:vanish` on the run, its character style or its paragraph style),
  `wp:docPr hidden` and `pic:cNvPr hidden`, a VML shape with `visibility:hidden`, a run in a
  deleted or moved-away change (not hidden, but no longer content, so not counted). A hidden
  paragraph mark hides the mark only. DOCX has no layers.
- PPTX: a picture or group with `cNvPr hidden`, a hidden slide. PPTX has no layers.
- PPT: a picture shape or group whose flag `fHidden` is set (with the bit that says it is set),
  a hidden slide. PPT has no layers.
- XLS: as PPT for shapes and groups; a hidden sheet; an anchor that moves and sizes with cells
  over rows that are all hidden or columns that are all hidden, where a shape in a group lies as
  its outermost group lies; a workbook that hides all its objects (`HideObj`). XLS has no layers.
- ODT and ODP: as ODS for frames, groups and layers; ODT also hides text, and the pictures in it,
  by style and by section, and ODP hides pages.
- RTF: hidden text (`\\v`) and deleted text of tracked changes.
- HTML: what the HTML reader takes for hidden in text: the `hidden` attribute, `display:none` and
  `visibility:hidden` written on the element or on one that holds it, unless a control or a role
  on the page shows it. Style sheets are not applied.
  `aria-hidden="true"` hides nothing from the eye; only the copy for the eye of a formula beside its
  MathML is not read, as the formula is read from the MathML.
- PDF: optional content that is off when the file opens: marked content, a picture, or a form
  that holds pictures.
"""

import base64
import io
import struct
import zipfile
import zlib

import doctwill
import pytest

YELLOW = (255, 236, 110)


def paper(text, color="white", size=(420, 160)):
    image = pytest.importorskip("PIL.Image")
    draw = pytest.importorskip("PIL.ImageDraw")
    font = pytest.importorskip("PIL.ImageFont")
    page = image.new("RGB", size, color)
    draw.Draw(page).text((20, 50), text, fill="black", font=font.load_default(size=32))
    out = io.BytesIO()
    page.save(out, format="PNG")
    return out.getvalue()


def shown(n=1):
    return paper(f"SHOWN {n}")


def hidden(n=1):
    return paper(f"HIDDEN {n}", YELLOW)


def kind(png):
    image = pytest.importorskip("PIL.Image")
    blue = image.open(io.BytesIO(png)).convert("RGB").getpixel((2, 2))[2]
    return "HIDDEN" if blue < 200 else "SHOWN"


class Reader:
    """Answers with what the paper of the picture says, in the order the pictures come."""

    provider = "stand-in"
    model = "paper"
    markdown = False

    def __init__(self):
        self.seen = []

    def recognize(self, png, neighbors):
        self.seen.append(kind(png))
        return {"text": f"{self.seen[-1]} PICTURE {len(self.seen)}", "confidence": 95.0}


def read(name, data, **options):
    reader = Reader()
    doc = doctwill.load_bytes(name, data, ocr=reader, **options)
    if not options:
        # A caller who asks for the pictures gets the same ones, and no hidden one either.
        given = doctwill.load_bytes(name, data, extract_images=True).images
        sent = {"img-" + one["sha256"][:12] for one in readings(doc) if one["status"] == "read"}
        assert {image["id"] for image in given if "skip" not in image} == sent
    return doc, reader


def counted(doc):
    return doc.metadata.get("hidden_content") or {}


def extracted(name, data):
    doc = doctwill.load_bytes(name, data, extract_images=True)
    return [kind(base64.b64decode(image["data"])) for image in doc.images], doc


def readings(doc):
    return doc.to_dict().get("readings") or []


def archive(files):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as out:
        for name, body in files.items():
            out.writestr(name, body)
    return data.getvalue()


RELATIONSHIP = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def relationships(links):
    body = "".join(
        f'<Relationship Id="{i}" Type="{RELATIONSHIP}/{kind}" Target="{target}"/>'
        for i, kind, target in links
    )
    return f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{body}</Relationships>'


def content_types(overrides):
    parts = "".join(f'<Override PartName="{p}" ContentType="{t}"/>' for p, t in overrides)
    return (
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        f'<Default Extension="png" ContentType="image/png"/>{parts}</Types>'
    )


# XLSX and XLSM

SHEET_TYPES = {
    "xlsx": "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
    "xlsm": "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
}
XDR = (
    'xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" '
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    f'xmlns:r="{RELATIONSHIP}"'
)


def sheet_picture(n, hide=False):
    flag = ' hidden="1"' if hide else ""
    return (
        f'<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="{n + 1}" name="Picture {n}"{flag}/><xdr:cNvPicPr/>'
        f'</xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId{n}"/><a:stretch><a:fillRect/></a:stretch>'
        '</xdr:blipFill><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="3000000" cy="1100000"/>'
        '</a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic>'
    )


def marker(tag, row, col, row_off=0, col_off=0):
    return (
        f"<xdr:{tag}><xdr:col>{col}</xdr:col><xdr:colOff>{col_off}</xdr:colOff>"
        f"<xdr:row>{row}</xdr:row><xdr:rowOff>{row_off}</xdr:rowOff></xdr:{tag}>"
    )


def one_cell(row, col, body):
    return (
        f'<xdr:oneCellAnchor>{marker("from", row, col)}<xdr:ext cx="3000000" cy="1100000"/>'
        f"{body}<xdr:clientData/></xdr:oneCellAnchor>"
    )


def two_cell(start, end, body, edit=None, end_offsets=(90000, 90000)):
    edit = f' editAs="{edit}"' if edit else ""
    return (
        f"<xdr:twoCellAnchor{edit}>{marker('from', *start)}{marker('to', *end, *end_offsets)}"
        f"{body}<xdr:clientData/></xdr:twoCellAnchor>"
    )


def absolute(body):
    return (
        '<xdr:absoluteAnchor><xdr:pos x="0" y="0"/><xdr:ext cx="3000000" cy="1100000"/>'
        f"{body}<xdr:clientData/></xdr:absoluteAnchor>"
    )


def group(*pictures, hide=True):
    flag = ' hidden="1"' if hide else ""
    return (
        f'<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="900" name="Group"{flag}/><xdr:cNvGrpSpPr/>'
        f"</xdr:nvGrpSpPr><xdr:grpSpPr/>{''.join(pictures)}</xdr:grpSp>"
    )


def workbook(fmt, shown_anchors, pictures, hidden_sheet=None, rows="", cols=""):
    """A workbook whose first sheet draws `shown_anchors`; a second, hidden sheet draws its own."""
    sheets = [("Shown", shown_anchors, rows, cols, "")]
    if hidden_sheet is not None:
        sheets.append(("Secret", hidden_sheet, "", "", ' state="hidden"'))
    files = {
        "_rels/.rels": relationships([("rId1", "officeDocument", "xl/workbook.xml")]),
        "xl/workbook.xml": (
            '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            f'xmlns:r="{RELATIONSHIP}"><sheets>'
            + "".join(
                f'<sheet name="{name}" sheetId="{i}" r:id="rId{i}"{state}/>'
                for i, (name, _a, _r, _c, state) in enumerate(sheets, 1)
            )
            + "</sheets></workbook>"
        ),
        "xl/_rels/workbook.xml.rels": relationships(
            [(f"rId{i}", "worksheet", f"worksheets/sheet{i}.xml") for i in range(1, len(sheets) + 1)]
        ),
    }
    overrides = [("/xl/workbook.xml", SHEET_TYPES[fmt])]
    links = [(f"rId{n}", "image", f"../media/image{n}.png") for n in pictures]
    for i, (name, anchors, sheet_rows, sheet_cols, _state) in enumerate(sheets, 1):
        files[f"xl/worksheets/sheet{i}.xml"] = (
            '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            f'xmlns:r="{RELATIONSHIP}">{sheet_cols}<sheetData>'
            f'<row r="1"><c r="A1" t="inlineStr"><is><t>{name} sheet</t></is></c></row>{sheet_rows}'
            '</sheetData><drawing r:id="rId1"/></worksheet>'
        )
        files[f"xl/worksheets/_rels/sheet{i}.xml.rels"] = relationships(
            [("rId1", "drawing", f"../drawings/drawing{i}.xml")]
        )
        files[f"xl/drawings/drawing{i}.xml"] = f"<xdr:wsDr {XDR}>{''.join(anchors)}</xdr:wsDr>"
        files[f"xl/drawings/_rels/drawing{i}.xml.rels"] = relationships(links)
        overrides.append(
            (
                f"/xl/worksheets/sheet{i}.xml",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
            )
        )
    for n, png in pictures.items():
        files[f"xl/media/image{n}.png"] = png
    return archive({"[Content_Types].xml": content_types(overrides), **files})


HIDDEN_ROWS = '<row r="5" hidden="1"/><row r="6" hidden="1"/><row r="10" hidden="1"/>'
HIDDEN_COLUMNS = '<cols><col min="4" max="5" width="9" hidden="1" customWidth="1"/></cols>'


def anchored(fmt):
    """Rows 5, 6 and 10 and columns D and E are hidden; rows and columns count from 0 here."""
    anchors = [
        one_cell(1, 1, sheet_picture(1)),
        one_cell(1, 6, sheet_picture(11, hide=True)),
        two_cell((2, 6), (3, 8), group(sheet_picture(12), sheet_picture(13))),
        # Moves and sizes with its cells, all of its rows hidden: hidden.
        two_cell((4, 1), (5, 2), sheet_picture(14)),
        two_cell((11, 3), (12, 4), sheet_picture(15), edit="twoCell"),
        # Ends at the top of row 7, so it has no height in it: rows 5 and 6 are all it covers.
        two_cell((4, 7), (6, 8), sheet_picture(16), end_offsets=(0, 90000)),
        # Moves but keeps its size, or neither: stays where the rows are hidden.
        two_cell((4, 10), (5, 11), sheet_picture(2), edit="oneCell"),
        two_cell((4, 13), (5, 14), sheet_picture(3), edit="absolute"),
        one_cell(9, 1, sheet_picture(4)),
        # One of its rows shows.
        two_cell((5, 16), (6, 17), sheet_picture(5)),
        absolute(sheet_picture(6)),
    ]
    pictures = {n: shown(n) for n in range(1, 7)} | {n: hidden(n) for n in range(11, 17)}
    pictures[17] = hidden(17)
    return workbook(
        fmt,
        anchors,
        pictures,
        hidden_sheet=[one_cell(1, 1, sheet_picture(17))],
        rows=HIDDEN_ROWS,
        cols=HIDDEN_COLUMNS,
    )


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_a_sheet_reads_only_the_pictures_that_show(fmt):
    data = anchored(fmt)
    doc, reader = read(f"book.{fmt}", data)
    assert reader.seen == ["SHOWN"] * 6
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 6
    # The picture, its group, and three anchors over hidden rows or columns; the hidden sheet
    # stands for its own picture.
    assert counted(doc) == {"pictures": 5, "sheets": 1}
    images, plain = extracted(f"book.{fmt}", data)
    assert images == ["SHOWN"] * 6
    assert counted(plain) == {"pictures": 5, "sheets": 1}


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_a_sheet_reads_a_picture_where_it_shows_and_not_where_it_is_hidden(fmt):
    anchors = [one_cell(1, 1, sheet_picture(1, hide=True)), one_cell(7, 1, sheet_picture(1))]
    doc, reader = read(f"book.{fmt}", workbook(fmt, anchors, {1: shown(1)}))
    assert reader.seen == ["SHOWN"]
    (reading,) = readings(doc)
    assert reading["status"] == "read" and reading["source"]["row"] == 8


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_a_sheet_hides_a_picture_that_moves_with_rows_or_columns_without_a_size(fmt):
    # Excel hides a row without a height and a column without a width, flag or not; a picture that
    # moves and sizes with them has no size either. One that keeps its size stays.
    rows = '<row r="3" ht="0" customHeight="1"/><row r="4" ht="0" customHeight="1"/>'
    cols = '<cols><col min="6" max="6" width="0" customWidth="1"/></cols>'
    anchors = [
        two_cell((2, 1), (3, 2), sheet_picture(11)),
        two_cell((6, 5), (8, 5), sheet_picture(12)),
        two_cell((2, 3), (3, 4), sheet_picture(1), edit="oneCell"),
    ]
    data = workbook(fmt, anchors, {1: shown(1), 11: hidden(11), 12: hidden(12)}, rows=rows, cols=cols)
    doc, reader = read(f"book.{fmt}", data)
    assert reader.seen == ["SHOWN"]
    assert counted(doc) == {"pictures": 2}
    images, _ = extracted(f"book.{fmt}", data)
    assert images == ["SHOWN"]


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_a_picture_among_alternatives_keeps_its_place_and_its_rows(fmt):
    # Excel can write a whole anchor twice, for new and for old versions.
    def alternatives(anchor):
        return (
            '<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">'
            f'<mc:Choice Requires="a14">{anchor}</mc:Choice><mc:Fallback/></mc:AlternateContent>'
        )

    anchors = [
        alternatives(two_cell((4, 1), (5, 2), sheet_picture(11))),
        alternatives(one_cell(7, 1, sheet_picture(1))),
    ]
    data = workbook(fmt, anchors, {1: shown(1), 11: hidden(11)}, rows=HIDDEN_ROWS)
    doc, reader = read(f"book.{fmt}", data)
    assert reader.seen == ["SHOWN"] and counted(doc) == {"pictures": 1}
    (reading,) = readings(doc)
    assert reading["source"]["row"] == 8


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_a_sheet_that_does_not_say_what_it_hides_reads_only_pictures_that_keep_their_size(fmt):
    # A hidden column that the file does not place: no cell can be told to show, and no picture that
    # moves and sizes with cells. Pictures that keep their size show whatever is hidden.
    cols = '<cols><col min="0" max="0" width="9" hidden="1" customWidth="1"/></cols>'
    anchors = [
        two_cell((1, 1), (2, 2), sheet_picture(11)),
        two_cell((1, 4), (2, 5), sheet_picture(1), edit="oneCell"),
        one_cell(5, 1, sheet_picture(2)),
    ]
    data = workbook(fmt, anchors, {1: shown(1), 2: shown(2), 11: hidden(11)}, cols=cols)
    doc, reader = read(f"book.{fmt}", data)
    assert reader.seen == ["SHOWN", "SHOWN"]
    assert counted(doc).get("pictures") == 1


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_a_sheet_reads_no_picture_nested_too_deep_to_tell_whether_it_shows(fmt):
    # The reader looks at 64 levels of groups around a drawing, as it does for every drawing of a
    # worksheet; one nested deeper counts as hidden, once.
    deep = sheet_picture(11)
    for _ in range(70):
        deep = group(deep, hide=False)
    anchors = [one_cell(1, 1, deep), one_cell(5, 1, sheet_picture(1))]
    data = workbook(fmt, anchors, {1: shown(1), 11: hidden(11)})
    doc, reader = read(f"book.{fmt}", data)
    assert reader.seen == ["SHOWN"]
    assert counted(doc).get("pictures") == 1
    images, _ = extracted(f"book.{fmt}", data)
    assert images == ["SHOWN"]


# OpenDocument

ODF = " ".join(
    f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{v}:1.0"'
    for k, v in {
        "draw": "drawing",
        "svg": "svg-compatible",
        "fo": "xsl-fo-compatible",
        **{k: k for k in ("office", "presentation", "style", "table", "text")},
    }.items()
)
ODF += ' xmlns:xlink="http://www.w3.org/1999/xlink"'
BODIES = {"ods": "spreadsheet", "odt": "text", "odp": "presentation"}
LAYERS = (
    '<office:master-styles><draw:layer-set><draw:layer draw:name="layout"/>'
    '<draw:layer draw:name="secret" draw:display="none"/></draw:layer-set></office:master-styles>'
)
HIDING = (
    '<style:style style:name="Quiet" style:family="paragraph"><style:text-properties text:display="none"/>'
    '</style:style><style:style style:name="Hush" style:family="text"><style:text-properties '
    'text:display="none"/></style:style><style:style style:name="Gone" style:family="table">'
    '<style:table-properties table:display="false"/></style:style>'
)


def opendocument(fmt, body, pictures):
    files = {
        "mimetype": f"application/vnd.oasis.opendocument.{BODIES[fmt]}",
        "content.xml": (
            f"<office:document-content {ODF}><office:automatic-styles>{HIDING}</office:automatic-styles>"
            f"<office:body><office:{BODIES[fmt]}>{body}</office:{BODIES[fmt]}></office:body>"
            "</office:document-content>"
        ),
        "styles.xml": f"<office:document-styles {ODF}>{LAYERS}</office:document-styles>",
    }
    for n, png in pictures.items():
        files[f"Pictures/{n}.png"] = png
    return archive(files)


def frame(n, extra=""):
    return f'<draw:frame{extra}><draw:image xlink:href="Pictures/{n}.png"/></draw:frame>'


GONE = ' draw:display="none"'
SECRET = ' draw:layer="secret"'


def ods():
    cell = "<table:table-cell><text:p>{}</text:p>{}</table:table-cell>"
    shapes = (
        f"<table:shapes>{frame(1)}{frame(11, GONE)}"
        f"<draw:g{GONE}>{frame(12)}{frame(13)}</draw:g>{frame(14, SECRET)}</table:shapes>"
    )
    rows = (
        f"<table:table-row>{cell.format('a', frame(2))}{cell.format('b', frame(15, GONE))}</table:table-row>"
        f'<table:table-row table:visibility="collapse">{cell.format("c", frame(16))}</table:table-row>'
        f"<table:table-row>{cell.format('d', '')}{cell.format('e', '')}{cell.format('f', frame(17))}</table:table-row>"
    )
    columns = '<table:table-column/><table:table-column/><table:table-column table:visibility="collapse"/>'
    body = (
        f'<table:table table:name="Shown">{shapes}{columns}{rows}</table:table>'
        f'<table:table table:name="Secret" table:style-name="Gone"><table:shapes>{frame(18)}</table:shapes>'
        f"<table:table-row>{cell.format('g', '')}</table:table-row></table:table>"
    )
    pictures = {1: shown(1), 2: shown(2)} | {n: hidden(n) for n in range(11, 19)}
    return opendocument("ods", body, pictures)


def test_a_spreadsheet_of_opendocument_reads_only_the_pictures_that_show():
    doc, reader = read("book.ods", ods())
    assert reader.seen == ["SHOWN", "SHOWN"]
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 2
    # Two frames, a group and a layer; the hidden row, column and sheet stand for their pictures.
    assert counted(doc) == {"pictures": 4, "rows": 1, "columns": 1, "sheets": 1}
    # OpenDocument gives out no pictures without OCR; the count is the same.
    plain = doctwill.load_bytes("book.ods", ods())
    assert counted(plain) == {"pictures": 4, "rows": 1, "columns": 1, "sheets": 1}


def odt():
    body = (
        f"<text:p>Shown {frame(1)}</text:p>"
        f"<text:p>Frame {frame(11, GONE)}</text:p>"
        f"<text:p>Group <draw:g{GONE}>{frame(12)}{frame(13)}</draw:g></text:p>"
        f"<text:p>Layer {frame(14, SECRET)}</text:p>"
        f'<text:p text:style-name="Quiet">Quiet {frame(15)}</text:p>'
        f'<text:p>Span <text:span text:style-name="Hush">hushed {frame(16)}</text:span></text:p>'
        f'<text:section text:name="Gone" text:display="none"><text:p>Section {frame(17)}</text:p></text:section>'
    )
    return opendocument("odt", body, {1: shown(1)} | {n: hidden(n) for n in range(11, 18)})


def test_a_text_of_opendocument_reads_only_the_pictures_that_show():
    doc, reader = read("file.odt", odt())
    assert reader.seen == ["SHOWN"]
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 1
    # A frame, a group, a layer, and the pictures in hidden text; the hidden paragraph, the span
    # and the section count as text, and the section stands for its picture.
    assert counted(doc) == {"pictures": 5, "text": 3}
    assert counted(doctwill.load_bytes("file.odt", odt())) == {"pictures": 5, "text": 3}


def odp():
    body = (
        f'<draw:page draw:name="One">{frame(1)}{frame(11, GONE)}'
        f"<draw:g{GONE}>{frame(12)}{frame(13)}</draw:g>{frame(14, SECRET)}</draw:page>"
        f'<draw:page draw:name="Two" presentation:visibility="hidden">{frame(15)}</draw:page>'
    )
    return opendocument("odp", body, {1: shown(1)} | {n: hidden(n) for n in range(11, 16)})


def test_a_presentation_of_opendocument_reads_only_the_pictures_that_show():
    doc, reader = read("deck.odp", odp())
    assert reader.seen == ["SHOWN"]
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 1
    assert counted(doc) == {"pictures": 3, "slides": 1}
    assert counted(doctwill.load_bytes("deck.odp", odp())) == {"pictures": 3, "slides": 1}


# DOCX

W = (
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
    f'xmlns:r="{RELATIONSHIP}" '
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" '
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" '
    'xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"'
)
WORD_STYLES = (
    f"<w:styles {W}>"
    '<w:style w:type="paragraph" w:styleId="Secret"><w:name w:val="Secret"/><w:rPr><w:vanish/></w:rPr></w:style>'
    '<w:style w:type="paragraph" w:styleId="SecretNote"><w:name w:val="Secret note"/>'
    '<w:basedOn w:val="Secret"/></w:style>'
    '<w:style w:type="character" w:styleId="Quiet"><w:name w:val="Quiet"/><w:rPr><w:vanish/></w:rPr></w:style>'
    "</w:styles>"
)


def drawing(n, alt, hide=False, float_=False, picture_hidden=False):
    flag = ' hidden="1"' if hide else ""
    own = ' hidden="1"' if picture_hidden else ""
    graphic = (
        '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">'
        f'<pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="Picture {n}"{own}/><pic:cNvPicPr/></pic:nvPicPr>'
        f'<pic:blipFill><a:blip r:embed="rId{n}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>'
        '<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="4000000" cy="1524000"/></a:xfrm>'
        '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>'
    )
    described = f'<wp:docPr id="{n}" name="Picture {n}" descr="{alt}"{flag}/>'
    if float_:
        return (
            '<w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" '
            'relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">'
            '<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset>'
            '</wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset>'
            f'</wp:positionV><wp:extent cx="4000000" cy="1524000"/><wp:wrapNone/>{described}{graphic}'
            "</wp:anchor></w:drawing>"
        )
    return f'<w:drawing><wp:inline><wp:extent cx="4000000" cy="1524000"/>{described}{graphic}</wp:inline></w:drawing>'


def vml(n, alt, hide=False):
    style = "width:300pt;height:115pt" + (";visibility:hidden" if hide else "")
    return (
        f'<w:pict><v:shape id="s{n}" type="#_x0000_t75" style="{style}" alt="{alt}">'
        f'<v:imagedata r:id="rId{n}" o:title=""/></v:shape></w:pict>'
    )


def word(paragraphs, pictures):
    body = "".join(paragraphs)
    links = [("rId99", "styles", "styles.xml")] + [(f"rId{n}", "image", f"media/{n}.png") for n in pictures]
    files = {
        "[Content_Types].xml": content_types(
            [
                (
                    "/word/document.xml",
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
                ),
                (
                    "/word/styles.xml",
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml",
                ),
            ]
        ),
        "_rels/.rels": relationships([("rId1", "officeDocument", "word/document.xml")]),
        "word/document.xml": f"<w:document {W}><w:body>{body}</w:body></w:document>",
        "word/_rels/document.xml.rels": relationships(links),
        "word/styles.xml": WORD_STYLES,
    }
    files.update({f"word/media/{n}.png": png for n, png in pictures.items()})
    return archive(files)


def run(inner, props=""):
    return f"<w:r>{f'<w:rPr>{props}</w:rPr>' if props else ''}{inner}</w:r>"


def para(*runs, props=""):
    return f"<w:p>{f'<w:pPr>{props}</w:pPr>' if props else ''}{''.join(runs)}</w:p>"


CHANGE = 'w:id="{}" w:author="Editor" w:date="2026-01-01T00:00:00Z"'


def document():
    paragraphs = [
        para(run("<w:t>Before</w:t>")),
        para(run(drawing(1, "Chart one"))),
        para(run(drawing(11, "Secret one"), "<w:vanish/>")),
        para(run(drawing(12, "Secret two")), props='<w:pStyle w:val="Secret"/>'),
        para(run(drawing(13, "Secret three")), props='<w:pStyle w:val="SecretNote"/>'),
        para(run(drawing(14, "Secret four"), '<w:rStyle w:val="Quiet"/>')),
        # A run of a hidden paragraph style that shows itself again.
        para(run(drawing(2, "Chart two"), '<w:vanish w:val="0"/>'), props='<w:pStyle w:val="Secret"/>'),
        # Only the paragraph mark is hidden; its picture shows.
        para(run(drawing(3, "Chart three")), props="<w:rPr><w:vanish/></w:rPr>"),
        para(run(drawing(15, "Secret five", hide=True))),
        para(run(drawing(16, "Secret six", hide=True, float_=True))),
        para(run(drawing(17, "Secret seven", picture_hidden=True))),
        para(run(vml(18, "Secret eight", hide=True))),
        para(run(vml(4, "Chart four"))),
        para(f"<w:del {CHANGE.format(1)}>{run(drawing(19, 'Secret nine'))}</w:del>"),
        para(f"<w:moveFrom {CHANGE.format(2)}>{run(drawing(20, 'Secret ten'))}</w:moveFrom>"),
        para(run("<w:t>After</w:t>")),
    ]
    return word(paragraphs, {n: shown(n) for n in range(1, 5)} | {n: hidden(n) for n in range(11, 21)})


def test_a_word_file_reads_only_the_pictures_that_show():
    data = document()
    doc, reader = read("file.docx", data)
    assert reader.seen == ["SHOWN"] * 4
    assert "HIDDEN" not in doc.content and "Secret" not in doc.content
    assert len(readings(doc)) == 4
    # Deleted and moved-away pictures are no longer content, and are not counted as hidden.
    assert counted(doc) == {"pictures": 8}
    images, _ = extracted("file.docx", data)
    assert images == ["SHOWN"] * 4
    plain = doctwill.load_bytes("file.docx", data)
    assert "Secret" not in plain.content and counted(plain) == {"pictures": 8}


@pytest.mark.parametrize("between", ["", "<!-- <w:pict> -->", "<?note <w:p>?>", "\n&#10;"])
@pytest.mark.parametrize("prefix", ["w", "word"])
def test_a_word_file_hides_the_same_pictures_however_it_is_written(prefix, between):
    with zipfile.ZipFile(io.BytesIO(document())) as source:
        files = {name: source.read(name) for name in source.namelist()}
    body = files["word/document.xml"].decode().replace("</w:p><w:p>", f"</w:p>{between}<w:p>")
    assert body.count("</w:p>") > 8 and (between in body)
    body = body.replace("<w:", f"<{prefix}:").replace("</w:", f"</{prefix}:").replace(" w:", f" {prefix}:")
    files["word/document.xml"] = body.replace("xmlns:w=", f"xmlns:{prefix}=")
    doc, reader = read("file.docx", archive(files))
    assert reader.seen == ["SHOWN"] * 4 and counted(doc) == {"pictures": 8}
    assert "HIDDEN" not in doc.content and "Secret" not in doc.content


def test_a_word_file_reads_a_picture_where_it_shows_and_not_where_it_is_hidden():
    paragraphs = [
        para(run("<w:t>Hidden place</w:t>"), run(drawing(1, "Chart"), "<w:vanish/>")),
        para(run("<w:t>Shown place</w:t>"), run(drawing(1, "Chart"))),
    ]
    doc, reader = read("file.docx", word(paragraphs, {1: shown(1)}))
    assert reader.seen == ["SHOWN"]
    assert doc.content.index("Shown place") < doc.content.index("SHOWN PICTURE 1")


def noted(notes, properties=""):
    """A document whose notes and comments hold pictures, in parts of their own. `properties` are
    those of the runs of its text."""
    kinds = {"footnotes": "footnotes", "endnotes": "endnotes", "comments": "comments"}
    links = [("rId99", "styles", "styles.xml")] + [(f"rId9{i}", k, f"{k}.xml") for i, k in enumerate(kinds)]
    pictures = {n: shown(n) for n in (1, 2, 3)} | {n: hidden(n) for n in (11, 12, 13)}
    main = "application/vnd.openxmlformats-officedocument.wordprocessingml"
    files = {
        "[Content_Types].xml": content_types(
            [("/word/document.xml", f"{main}.document.main+xml"), ("/word/styles.xml", f"{main}.styles+xml")]
            + [(f"/word/{k}.xml", f"{main}.{k}+xml") for k in kinds]
        ),
        "_rels/.rels": relationships([("rId1", "officeDocument", "word/document.xml")]),
        "word/document.xml": (
            f"<w:document {W}><w:body>"
            + para(run("<w:t>Body</w:t>"))
            + para(
                run('<w:footnoteReference w:id="1"/>', properties),
                run('<w:endnoteReference w:id="1"/>', properties),
                '<w:commentRangeStart w:id="0"/>',
                run("<w:t>remark</w:t>", properties),
                '<w:commentRangeEnd w:id="0"/>',
                run('<w:commentReference w:id="0"/>', properties),
            )
            + "</w:body></w:document>"
        ),
        "word/_rels/document.xml.rels": relationships(links),
        "word/styles.xml": WORD_STYLES,
    }
    for k, (shown_n, hidden_n) in zip(kinds, ((1, 11), (2, 12), (3, 13))):
        body = notes(shown_n, hidden_n)
        tag = {"footnotes": "footnote", "endnotes": "endnote", "comments": "comment"}[k]
        attrs = 'w:id="1"' if tag != "comment" else 'w:id="0" w:author="Editor"'
        files[f"word/{k}.xml"] = f"<w:{k} {W}><w:{tag} {attrs}>{body}</w:{tag}></w:{k}>"
        files[f"word/_rels/{k}.xml.rels"] = relationships(
            [(f"rId{n}", "image", f"media/{n}.png") for n in (shown_n, hidden_n)]
        )
    files.update({f"word/media/{n}.png": png for n, png in pictures.items()})
    return archive(files)


def test_a_word_file_describes_no_picture_that_its_notes_hide():
    def notes(shown_n, hidden_n):
        return (
            para(run(drawing(shown_n, f"Chart in note {shown_n}")))
            + para(run(drawing(hidden_n, f"Secret in note {hidden_n}"), "<w:vanish/>"))
            + para(run("<w:t>Note words</w:t>"), run("<w:t>Secret words</w:t>", "<w:vanish/>"))
        )

    data = noted(notes)
    doc, reader = read("notes.docx", data)
    assert "HIDDEN" not in reader.seen
    assert all(f"Chart in note {n}" in doc.content for n in (1, 2, 3))
    assert "Secret" not in doc.content
    assert counted(doc).get("pictures") == 3
    plain = doctwill.load_bytes("notes.docx", data)
    assert "Secret" not in plain.content and counted(plain).get("pictures") == 3


def test_a_word_file_reads_no_picture_of_a_note_that_only_hidden_text_refers_to():
    def notes(_, n):
        return para(run(drawing(n, f"Secret in note {n}")), run("<w:t>Secret words</w:t>"))

    data = noted(notes, "<w:vanish/>")
    doc, reader = read("notes.docx", data)
    images, plain = extracted("notes.docx", data)
    assert doc.content == plain.content == "Body" and reader.seen == images == []
    assert counted(doc) == {"text": 1, "notes": 2, "comments": 1}


# PPTX


@pytest.mark.parametrize(
    "flag, shows", [("-1", False), ("yes", False), ("", False), ("TRUE", False), ("off", True), ("0", True)]
)
def test_a_flag_that_does_not_say_whether_a_picture_shows_hides_it(flag, shows):
    def flagged(markup):
        return markup.replace('hidden="1"', f'hidden="{flag}"')

    picture = {1: shown(1) if shows else hidden(1)}
    paragraphs = [para(run("<w:t>Before</w:t>")), para(run(flagged(drawing(1, "Chart", hide=True))))]
    anchors = [one_cell(1, 1, flagged(sheet_picture(1, hide=True)))]
    files = {"file.docx": word(paragraphs, picture), "book.xlsx": workbook("xlsx", anchors, picture)}
    for name, data in files.items():
        doc, reader = read(name, data)
        assert reader.seen == ["SHOWN"] * shows
        assert counted(doc) == ({} if shows else {"pictures": 1})


def deck():
    pptx = pytest.importorskip("pptx")
    from pptx.util import Emu

    presentation = pptx.Presentation()
    blank = presentation.slide_layouts[6]
    first = presentation.slides.add_slide(blank)
    first.shapes.add_textbox(0, 0, Emu(3000000), Emu(500000)).text_frame.text = "Slide one"
    first.shapes.add_picture(io.BytesIO(shown(1)), 0, Emu(600000))
    alone = first.shapes.add_picture(io.BytesIO(hidden(11)), 0, Emu(2200000))
    alone._element.nvPicPr.cNvPr.set("hidden", "1")
    together = first.shapes.add_group_shape()
    together.shapes.add_picture(io.BytesIO(hidden(12)), Emu(4000000), 0)
    together.shapes.add_picture(io.BytesIO(hidden(13)), Emu(4000000), Emu(1700000))
    together._element.nvGrpSpPr.cNvPr.set("hidden", "1")
    second = presentation.slides.add_slide(blank)
    second.shapes.add_picture(io.BytesIO(hidden(14)), 0, 0)
    second._element.set("show", "0")
    out = io.BytesIO()
    presentation.save(out)
    return out.getvalue()


def test_a_presentation_reads_only_the_pictures_that_show():
    data = deck()
    doc, reader = read("deck.pptx", data)
    assert reader.seen == ["SHOWN"]
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 1
    assert counted(doc) == {"pictures": 2, "slides": 1}
    images, plain = extracted("deck.pptx", data)
    assert images == ["SHOWN"] and counted(plain) == {"pictures": 2, "slides": 1}
    assert counted(doctwill.load_bytes("deck.pptx", data)) == {"pictures": 2, "slides": 1}


# PPT

NOSTREAM, CHAIN_END = 0xFFFFFFFF, 0xFFFFFFFE
FHIDDEN = 0x0002_0002


def compound_file(streams):
    """A compound file (MS-CFB, version 3) that holds these streams, each of 4096 bytes or more. A dictionary is a
    storage with streams of its own."""
    # Each entry: name, what it holds, the entries in it.
    listed = []

    def listing(folder):
        numbers = []
        for name, held in folder.items():
            numbers.append(len(listed))
            listed.append([name, held, []])
            if isinstance(held, dict):
                listed[numbers[-1]][2] = listing(held)
        return numbers

    top = listing(streams)
    blobs = [b"" if isinstance(held, dict) else held for _, held, _ in listed]
    counts = [-(-len(blob) // 512) for blob in blobs]
    fats = 1
    # The directory has four entries in a sector.
    rooms = -(-(len(listed) + 1) // 4)
    while fats * 128 < fats + rooms + sum(counts):
        fats += 1
    fat, starts = [0xFFFFFFFD] * fats + [*range(fats + 1, fats + rooms), CHAIN_END], []
    for count in counts:
        starts.append(len(fat) if count else 0)
        fat += [*range(len(fat) + 1, len(fat) + count), CHAIN_END] if count else []
    fat += [NOSTREAM] * (fats * 128 - len(fat))

    def entry(name, kind, child=NOSTREAM, left=NOSTREAM, start=0, size=0):
        coded = (name + "\0").encode("utf-16-le")
        fields = struct.pack("<HBBIII", len(coded), kind, 1, left, NOSTREAM, child)
        return coded.ljust(64, b"\0") + fields + bytes(36) + struct.pack("<IQ", start, size)

    # The names of a storage form a tree, ordered by length and then by name; each holds the one before on its left.
    left = {}

    def tree(numbers):
        order = sorted(numbers, key=lambda at: (len(listed[at][0]), listed[at][0].upper()))
        left.update({order[k]: order[k - 1] + 1 for k in range(1, len(order))})
        return order[-1] + 1 if order else NOSTREAM

    directory = entry("Root Entry", 5, child=tree(top), start=CHAIN_END)
    inner = [tree(held) for _, _, held in listed]
    for at, (name, held, _) in enumerate(listed):
        kind = 1 if isinstance(held, dict) else 2
        directory += entry(name, kind, inner[at], left.get(at, NOSTREAM), starts[at], len(blobs[at]))
    while len(directory) < 512 * rooms:
        directory += bytes(68) + struct.pack("<III", NOSTREAM, NOSTREAM, NOSTREAM) + bytes(48)
    header = bytes.fromhex("d0cf11e0a1b11ae1") + bytes(16)
    numbers = (0x3E, 3, 0xFFFE, 9, 6, 0, fats, fats, 0, 4096, CHAIN_END, 0, CHAIN_END, 0)
    header += struct.pack("<5H6x9I", *numbers)
    header += struct.pack("<109I", *range(fats), *[NOSTREAM] * (109 - fats))
    sectors = b"".join(blob.ljust(count * 512, b"\0") for blob, count in zip(blobs, counts))
    return header + struct.pack(f"<{len(fat)}I", *fat) + directory + sectors


def ppt_record(kind, body, instance=0, version=0):
    return struct.pack("<HHI", version | instance << 4, kind, len(body)) + body


def ppt_holder(kind, *children):
    return ppt_record(kind, b"".join(children), version=0xF)


def padded(stream):
    """At least 4096 bytes, with a record that no reader knows at the end."""
    return stream + ppt_record(0x7FFF, bytes(max(0, 4088 - len(stream))))


def ppt_shape(pib=0, flags=None, group=False, text=None):
    """A shape: picture `pib` of the Pictures stream, counted from one, its flags, its text."""
    properties = [(0x4104, pib)] if pib else []
    properties += [(0x03BF, flags)] if flags is not None else []
    table = b"".join(struct.pack("<HI", key, value) for key, value in properties)
    parts = [ppt_record(0xF00A, struct.pack("<II", 1024, int(group)), instance=75, version=2)]
    if properties:
        parts.append(ppt_record(0xF00B, table, instance=len(properties), version=3))
    if text:
        words = ppt_record(0x0F9F, struct.pack("<I", 1)) + ppt_record(0x0FA8, text.encode("latin-1"))
        parts.append(ppt_holder(0xF00D, words))
    return ppt_holder(0xF004, *parts)


def ppt_group(*shapes, flags=None):
    return ppt_holder(0xF003, ppt_shape(flags=flags, group=True), *shapes)


def ppt_slide(text, *shapes, hide=False):
    info = ppt_record(0x03F9, bytes(10) + struct.pack("<H", 4 if hide else 0) + bytes(4))
    drawing = ppt_holder(0xF002, ppt_group(ppt_shape(text=text), *shapes))
    return ppt_holder(0x03EE, info, ppt_holder(0x040C, drawing))


def ppt_deck():
    """Three slides, the last one hidden. The deck has no persist directory, so its slides are read
    in the order of the stream."""
    pictures = [shown(1), hidden(1), hidden(2), hidden(3), shown(2), shown(3), shown(4), hidden(4)]
    first = ppt_slide(
        "Slide one",
        ppt_shape(pib=1),
        ppt_shape(pib=2, flags=FHIDDEN),
        # A hidden group, and a group in it, count once.
        ppt_group(ppt_shape(pib=3), ppt_group(ppt_shape(pib=4)), flags=FHIDDEN),
        # Hidden here, and shown on the next slide.
        ppt_shape(pib=6, flags=FHIDDEN),
        # Without the bit that says it is set, or without its value, the flag hides nothing.
        ppt_group(ppt_shape(pib=5), flags=0x0002),
    )
    second = ppt_slide("Slide two", ppt_shape(pib=6), ppt_shape(pib=7, flags=0x0002_0000))
    third = ppt_slide("Slide three", ppt_shape(pib=8), hide=True)
    blips = b"".join(ppt_record(0xF01E, bytes(17) + png, instance=0x6E0) for png in pictures)
    return compound_file({"PowerPoint Document": padded(first + second + third), "Pictures": padded(blips)})


def test_a_binary_deck_reads_only_the_pictures_that_show_and_where_they_show():
    data = ppt_deck()
    doc, reader = read("deck.ppt", data)
    assert reader.seen == ["SHOWN"] * 4
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 4
    assert doc.content.index("Slide two") < doc.content.index("SHOWN PICTURE 3")
    assert "Slide three" not in doc.content
    assert counted(doc) == {"pictures": 3, "slides": 1}
    images, plain = extracted("deck.ppt", data)
    assert images == ["SHOWN"] * 4 and counted(plain) == {"pictures": 3, "slides": 1}
    text = doctwill.load_bytes("deck.ppt", data)
    assert "Slide one" in text.content and "Slide two" in text.content
    assert counted(text) == {"pictures": 3, "slides": 1}


def test_a_picture_of_a_hidden_slide_stays_out_where_the_list_of_the_deck_has_another_order():
    """A shape names its picture by its place in the list of the document, which need not follow the
    order in which the file keeps the pictures."""

    def deck(kept, listed):
        blips = [ppt_record(0xF01E, bytes(17) + png, instance=0x6E0) for png in kept]
        entries = []
        for at in listed:
            fields = (2, 6, bytes(16), 0, len(blips[at]), 1, sum(map(len, blips[:at])), 0)
            entries.append(ppt_record(0xF007, struct.pack("<BB16sH4I", *fields), instance=2, version=2))
        document = ppt_holder(0x03E8, ppt_holder(0x040B, ppt_holder(0xF000, ppt_holder(0xF001, *entries))))
        slides = ppt_slide("Slide one", ppt_shape(pib=1)) + ppt_slide(
            "Slide two", ppt_shape(pib=2), hide=True
        )
        return compound_file(
            {"PowerPoint Document": padded(document + slides), "Pictures": padded(b"".join(blips))}
        )

    # The library puts the first picture that the file keeps on the first slide.
    crossed = deck([hidden(1), shown(1)], [1, 0])
    images, doc = extracted("deck.ppt", crossed)
    assert images == ["SHOWN"] and "Slide one" in doc.content
    assert counted(doc) == {"slides": 1}
    doc, reader = read("deck.ppt", crossed)
    assert "HIDDEN" not in reader.seen and "HIDDEN" not in doc.content
    # A picture that the file keeps twice shows where one of the two shows.
    images, _ = extracted("deck.ppt", deck([shown(1), shown(1)], [0, 1]))
    assert images == ["SHOWN"]


# XLS


def biff(tag, data):
    """A record of a workbook, with the CONTINUE records that hold the rest of a long one."""
    out = struct.pack("<HH", tag, min(len(data), 8224)) + data[:8224]
    for at in range(8224, len(data), 8224):
        out += struct.pack("<HH", 0x003C, len(data[at : at + 8224])) + data[at : at + 8224]
    return out


def xls_member(pib=0, flags=None, anchor=None):
    """A shape of a sheet: picture `pib` of the workbook, its flags, and its anchor on the sheet or,
    in a group, its place in the group."""
    properties = [(0x4104, pib)] if pib else []
    properties += [(0x03BF, flags)] if flags is not None else []
    table = b"".join(struct.pack("<HI", key, value) for key, value in properties)
    place = ppt_record(0xF010, struct.pack("<9H", *anchor)) if anchor else ppt_record(0xF00F, bytes(16))
    return ppt_holder(
        0xF004,
        ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=75, version=2),
        ppt_record(0xF00B, table, instance=len(properties), version=3),
        place,
        ppt_record(0xF011, b""),
    )


def xls_group(*members, flags=0, anchor=None):
    return ppt_holder(0xF003, xls_member(flags=flags, anchor=anchor), *members)


def xls_drawing(*shapes):
    """The drawing of a sheet as Excel writes it: one MSODRAWING record up to each shape, and the
    OBJ that stands for the shape. A group runs on over several of them."""
    everything = ppt_holder(
        0xF004,
        ppt_record(0xF009, bytes(16), version=1),
        ppt_record(0xF00A, struct.pack("<II", 1024, 5), version=2),
    )
    art = ppt_holder(0xF002, ppt_record(0xF008, bytes(8)), ppt_holder(0xF003, everything, *shapes))
    cuts, at = [], 0
    while at + 8 <= len(art):
        head, kind, size = struct.unpack_from("<HHI", art, at)
        at += 8 + (0 if head & 0xF == 0xF else size)
        if kind == 0xF011:
            cuts.append(at)
    out, start = b"", 0
    for number, cut in enumerate(cuts, 1):
        obj = struct.pack("<5H12x2H", 0x15, 18, 8, number, 0x6011, 0, 0)
        out += biff(0x00EC, art[start:cut]) + biff(0x005D, obj)
        start = cut
    return out


def xls_book(sheets, pictures):
    """A workbook of Excel 97 to 2003 with these sheets, each a name and its records, and these
    pictures for their drawings, numbered from one."""

    def bof(kind):
        return biff(0x0809, struct.pack("<4H2I", 0x0600, kind, 0x0DBB, 0x07CC, 0, 6))

    entries = b""
    for png in pictures:
        blip = ppt_record(0xF01E, bytes(17) + png, instance=0x6E0)
        about = struct.pack("<2B16sH3I4B", 6, 6, bytes(16), 0xFF, len(blip), 1, 0, 0, 0, 0, 0)
        entries += ppt_record(0xF007, about + blip, instance=6, version=2)
    store = biff(0x00EB, ppt_holder(0xF000, ppt_holder(0xF001, entries)))
    bodies = [bof(0x0010) + records + biff(0x000A, b"") for _, records in sheets]
    names = [name.encode("latin-1") for name, _ in sheets]
    head = len(bof(0x0005)) + sum(4 + 8 + len(name) for name in names) + len(store) + 4
    bound, place = b"", head
    for name, body in zip(names, bodies):
        bound += biff(0x0085, struct.pack("<I4B", place, 0, 0, len(name), 0) + name)
        place += len(body)
    stream = bof(0x0005) + bound + store + biff(0x000A, b"") + b"".join(bodies)
    assert len(stream) >= 4096
    return compound_file({"Workbook": stream})


def xls_workbook():
    """Two sheets. The first holds a picture, a hidden group with a group in it, and a group whose
    flag lacks the bit that says it is set; the second a group over rows that are all hidden and
    a group that keeps its size."""
    pictures = [shown(1), hidden(1), hidden(2), shown(2), hidden(3), hidden(4), shown(3)]
    stays, moves = (2, 1, 0, 2, 0, 3, 9, 6, 0), (0, 1, 0, 2, 0, 3, 9, 6, 0)
    cell = biff(0x0203, struct.pack("<3Hd", 0, 0, 0, 42.0))
    first = cell + xls_drawing(
        xls_member(pib=1, anchor=stays),
        # A hidden group, and a group in it: one drawing that does not show.
        xls_group(xls_member(pib=2), xls_group(xls_member(pib=3)), flags=FHIDDEN, anchor=stays),
        # Without the bit that says it is set, the flag hides nothing.
        xls_group(xls_member(pib=4), flags=0x0002, anchor=stays),
    )
    rows = b"".join(biff(0x0208, struct.pack("<8H", row, 0, 1, 255, 0, 0, 0x20, 15)) for row in (2, 3, 4, 5))
    second = (
        rows
        + cell
        + xls_drawing(
            # Over the rows 3 to 6, which are all hidden, with its cells: the group counts once.
            xls_group(xls_member(pib=5), xls_member(pib=6), anchor=moves),
            # A shape in a group lies where its group lies.
            xls_group(xls_member(pib=7), anchor=stays),
        )
    )
    return xls_book([("One", first), ("Two", second)], pictures)


def test_a_legacy_workbook_reads_no_picture_that_a_group_or_its_rows_hide():
    data = xls_workbook()
    doc, reader = read("book.xls", data)
    assert reader.seen == ["SHOWN"] * 3
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 3
    assert counted(doc).get("pictures") == 2 and "sheets" not in counted(doc)
    images, plain = extracted("book.xls", data)
    assert images == ["SHOWN"] * 3 and counted(plain).get("pictures") == 2


# RTF


def test_rtf_reads_no_picture_in_hidden_or_deleted_text():
    pict = r"{\*\shppict{\pict\pngblip %s}}"
    rtf = (
        r"{\rtf1\ansi Before\par " + pict % shown(1).hex() + r"\par "
        r"{\v Hidden " + pict % hidden(11).hex() + r"}\par "
        r"{\deleted Deleted " + pict % hidden(12).hex() + r"}\par "
        r"{\v\v0 Shown again " + pict % shown(2).hex() + r"}\par After\par}"
    )
    doc, reader = read("file.rtf", rtf.encode())
    assert reader.seen == ["SHOWN", "SHOWN"]
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 2


# HTML


NONE = ' style="display: none"'
INVISIBLE = ' style="visibility:hidden"'
COPY = ' aria-hidden="true"'


def test_a_page_reads_no_picture_that_it_hides_as_it_hides_text():
    def img(png, extra=""):
        return f'<img{extra} src="data:image/png;base64,{base64.b64encode(png).decode()}" alt="picture">'

    page = (
        "<html><body><p>Intro</p>"
        f"<p>{img(shown(1))}</p>"
        f"<p>{img(hidden(11), ' hidden')}</p>"
        f"<p>{img(hidden(12), NONE)}</p>"
        f"<p>{img(hidden(13), INVISIBLE)}</p>"
        f"<div hidden><p>{img(hidden(14))}</p></div>"
        f'<div style="display:none"><span>{img(hidden(15))}</span></div>'
        # Screen readers skip what aria-hidden marks; the eye sees it.
        f'<div aria-hidden="true">{img(shown(2))}</div>'
        # The copy for the eye of a formula, beside its MathML, is not read: the MathML is.
        f"<p><span><span><math><mi>x</mi></math></span>{img(hidden(16), COPY)}</span></p>"
        f"<p>{img(shown(3))}</p><p>Outro</p></body></html>"
    )
    doc, reader = read("page.html", page.encode())
    assert reader.seen == ["SHOWN", "SHOWN", "SHOWN"]
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 3
    # Each picture once, and the two that hide with what holds them as part of it.
    assert counted(doc) == {"pictures": 5}


# PDF


def stream(entries, data):
    return b"<<" + entries.encode() + b"/Length %d>>stream\n" % len(data) + data + b"\nendstream"


def pdf(objects):
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for n, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += (
            b"%d 0 obj\n" % n + (body if isinstance(body, bytes) else body.encode("latin-1")) + b"\nendobj\n"
        )
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    for offset in offsets:
        out += b"%010d 00000 n \n" % offset
    out += b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, start)
    return bytes(out)


def raster(png, extra=""):
    image = pytest.importorskip("PIL.Image")
    picture = image.open(io.BytesIO(png)).convert("RGB")
    w, h = picture.size
    return stream(
        f"/Type/XObject/Subtype/Image/Width {w}/Height {h}/ColorSpace/DeviceRGB/BitsPerComponent 8"
        f"/Filter/FlateDecode{extra}",
        zlib.compress(picture.tobytes()),
    )


def layered():
    """One page: pictures in a layer that shows, and in a layer that is off when the file opens."""
    content = (
        b"BT /F 12 Tf 72 1500 Td (Layers of a drawing) Tj ET\n"
        b"q 210 0 0 80 72 1300 cm /S Do Q\n"
        b"/OC /On BDC q 210 0 0 80 72 1100 cm /T Do Q EMC\n"
        b"/OC /Off BDC q 210 0 0 80 72 900 cm /H Do Q EMC\n"
        b"/OC /On BDC /OC /Off BDC q 210 0 0 80 72 700 cm /N Do Q EMC EMC\n"
        b"q 210 0 0 80 72 500 cm /K Do Q\n"
        b"q 1 0 0 1 72 300 cm /G Do Q\n"
    )
    objects = [
        "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[5 0 R 6 0 R]/D<</Order[5 0 R 6 0 R]/OFF[6 0 R]>>>>>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        (
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 1200 1600]/Contents 4 0 R/Resources<</Font<</F 7 0 R>>"
            "/XObject<</S 8 0 R/T 9 0 R/H 10 0 R/N 11 0 R/K 12 0 R/G 13 0 R>>/Properties<</On 5 0 R/Off 6 0 R>>>>>>"
        ),
        stream("", content),
        "<</Type/OCG/Name(Shown)>>",
        "<</Type/OCG/Name(Hidden)>>",
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        raster(shown(1)),
        raster(shown(2)),
        raster(hidden(11)),
        raster(hidden(12)),
        raster(hidden(13), "/OC 6 0 R"),
        stream(
            "/Type/XObject/Subtype/Form/BBox[0 0 210 80]/OC 6 0 R/Resources<</XObject<</I 14 0 R>>>>",
            b"q 210 0 0 80 0 0 cm /I Do Q",
        ),
        raster(hidden(14)),
    ]
    return pdf(objects)


def test_a_pdf_reads_no_picture_in_optional_content_that_is_off():
    data = layered()
    doc, reader = read("layers.pdf", data)
    assert reader.seen == ["SHOWN", "SHOWN"]
    assert "HIDDEN" not in doc.content and len(readings(doc)) == 2
    images, _ = extracted("layers.pdf", data)
    assert images == ["SHOWN", "SHOWN"]


def test_a_pdf_whose_layer_is_never_closed_reads_every_picture():
    # A sequence that is off and never ended is broken content: the reader is
    # not sure what it hides, and reads the page as it did before.
    content = (
        b"BT /F 12 Tf 72 1500 Td (A layer left open) Tj ET\n"
        b"q 210 0 0 80 72 1300 cm /S Do Q\n"
        b"/OC /Off BDC q 210 0 0 80 72 900 cm /H Do Q\n"
    )
    objects = [
        "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[5 0 R]/D<</OFF[5 0 R]>>>>>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        (
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 1200 1600]/Contents 4 0 R/Resources<</Font<</F 6 0 R>>"
            "/XObject<</S 7 0 R/H 8 0 R>>/Properties<</Off 5 0 R>>>>>>"
        ),
        stream("", content),
        "<</Type/OCG/Name(Hidden)>>",
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        raster(shown(1)),
        raster(hidden(11)),
    ]
    _, reader = read("open.pdf", pdf(objects))
    assert reader.seen == ["SHOWN", "HIDDEN"]
