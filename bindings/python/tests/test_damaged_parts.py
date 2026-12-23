"""A part that cannot be read costs what it held, the formatting, and not the text of the file.

Where such a part decides what shows, nothing that may be hidden comes out, and a warning says so.
"""

import io
import struct
import zipfile

import doctwill
import docx
import pytest
from test_metafile_text import GROUPS, emf, font, picture, swapped
from test_metafile_text import run as run_of_text
from test_ocr_objects import SPACES, opendocument
from test_office_text import deck, level, listed, paragraph, run, shape, word
from test_office_text import picture as emf_picture
from test_package_xml import parts
from test_part_bounds import pack
from test_sheet_shapes import book

KINDS = ["bytes", "header", "cut", "noise", "gone"]
OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def damaged(raw, part, kind):
    """The same file with one damaged part: wrong bytes in its data or no header in front of them,
    or a whole package in which the part breaks off, holds noise or is missing."""
    if kind in ("cut", "noise", "gone"):
        files = parts(raw)
        body = files.pop(part)
        if kind != "gone":
            files[part] = body[: len(body) * 2 // 3] if kind == "cut" else b"\x00\x17 no markup \xff" * 9
        return pack(files)
    raw = pack(parts(raw))
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        info = archive.getinfo(part)
    copy = bytearray(raw)
    at = info.header_offset
    if kind == "header":
        copy[at : at + 26] = bytes(26)
    else:
        at += 30 + sum(struct.unpack_from("<HH", raw, at + 26)) + info.compress_size // 2
        copy[at : at + 4] = bytes(byte ^ 255 for byte in copy[at : at + 4])
    return bytes(copy)


def read(name, raw):
    """The text, the text of the passages and the warnings."""
    doc = doctwill.load_bytes(name, raw)
    stream = io.BytesIO(raw)
    stream.name = name
    (item,) = doctwill.ingest([stream])
    return doc, " ".join(chunk["text"] for chunk in item.chunks), " ".join(doc.warnings)


def style(name, look="", kind="paragraph", base=""):
    base = base and f'<w:basedOn w:val="{base}"/>'
    return f'<w:style w:type="{kind}" w:styleId="{name}"><w:name w:val="{name}"/>{base}<w:rPr>{look}</w:rPr></w:style>'


def memo():
    def styled(text, name):
        return paragraph(text, f'<w:pStyle w:val="{name}"/>')

    styles = [
        style("Loud", "<w:b/>"),
        style("Heading1"),
        style("ListParagraph"),
        style("Quiet", "<w:vanish/>"),
    ]
    styles += [style("Child", base="Quiet"), style("Whisper", "<w:vanish/>", "character")]
    body = styled("Report", "Heading1") + paragraph("Plain words") + styled("Loud words", "Loud")
    body += (
        styled("Secret paragraph", "Quiet")
        + styled("Secret child", "Child")
        + styled("An item", "ListParagraph")
    )
    body += paragraph(run("Open words ") + run("Secret run", '<w:rStyle w:val="Whisper"/>')) + listed(
        "Numbered"
    )
    numbering = f'<w:abstractNum w:abstractNumId="1">{level(0, "%1.")}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>'
    return word(body, styles="".join(styles), numbering=numbering, settings="", comments="")


@pytest.mark.parametrize("kind", KINDS)
def test_a_word_file_without_its_styles_keeps_its_text(kind):
    doc, passages, warnings = read("memo.docx", damaged(memo(), "word/styles.xml", kind))
    for text in (doc.content, passages):
        for words in ("Report", "Plain words", "Open words", "An item", "Numbered"):
            assert words in text
        assert "Secret" not in text
        # A style of the author's own can hide its text. Its definition is there up to the cut.
        assert ("Loud words" in text) == (kind in ("header", "cut"))
    assert "# Report" in doc.content
    assert doc.metadata["incomplete"] and "word/styles.xml" in warnings
    if kind != "header":
        assert "Left out text in a style whose definition is lost" in warnings and "Quiet" in warnings
        assert "open the file in Word, save it and read that copy" in warnings


def test_a_byte_order_mark_changes_nothing_in_a_damaged_part(tmp_path):
    mark = b"\xef\xbb\xbf"
    files = parts(damaged(memo(), "word/styles.xml", "cut"))
    plain = pack(files)
    marked = pack({**files, "word/styles.xml": mark + files["word/styles.xml"]})
    said = [(doc.content, *rest) for doc, *rest in (read("memo.docx", raw) for raw in (plain, marked))]
    assert said[0] == said[1] and "Loud words" in said[1][0]

    # The place of a fault that leaves the mark out falls into the middle of this letter.
    links = "xl/worksheets/_rels/sheet1.xml.rels"
    rows = []
    for front in (b"", mark):
        path = tmp_path / "links.xlsx"
        path.write_bytes(pack({**parts(book()), links: front + '<"é">'.encode()}))
        with doctwill.read_workbook(path) as typed:
            rows.append([row.values for table in typed.sheets[0].tables for row in table.iter_rows()])
    assert rows[0] == rows[1] and rows[0]


@pytest.mark.parametrize("kind", KINDS)
def test_a_word_file_without_its_links_shows_nothing_hidden(kind):
    doc, passages, warnings = read("memo.docx", damaged(memo(), "word/_rels/document.xml.rels", kind))
    for text in (doc.content, passages):
        assert "Plain words" in text and "Loud words" in text and "Secret" not in text
    assert doc.metadata["incomplete"] and "word/_rels/document.xml.rels" in warnings


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize("part", ["word/numbering.xml", "word/settings.xml", "word/comments.xml"])
def test_other_parts_of_a_word_file_do_not_cost_its_text(part, kind):
    normal = read("memo.docx", memo())[0].content
    assert "1. Numbered" in normal
    doc, _, _ = read("memo.docx", damaged(memo(), part, kind))
    lost = part == "word/numbering.xml" and kind != "header"
    assert doc.content == (normal.replace("1. Numbered", "- Numbered") if lost else normal)


def test_a_header_that_is_not_there_is_named():
    files = parts(memo())
    files["word/document.xml"] = files["word/document.xml"].replace(
        b"</w:body>", b'<w:sectPr><w:headerReference w:type="default" r:id="top"/></w:sectPr></w:body>'
    )
    links = "word/_rels/document.xml.rels"
    link = f'<Relationship Id="top" Type="{OFFICE}/header" Target="header1.xml"/></Relationships>'
    files[links] = files[links].replace(b"</Relationships>", link.encode())
    doc, _, warnings = read("memo.docx", pack(files))
    assert "Plain words" in doc.content and doc.metadata["incomplete"]
    assert "Left out word/header1.xml: it is missing or cannot be read." in warnings


@pytest.mark.parametrize("fmt", ["docx", "odt"])
def test_a_flood_of_unknown_styles_is_refused(fmt):
    if fmt == "docx":
        body = "".join(paragraph("x", f'<w:pStyle w:val="Own{i}s"/>') for i in range(10_001))
        raw = damaged(word(body, styles=style("Own")), "word/styles.xml", "noise")
    else:
        body = "".join(f'<text:p text:style-name="Own{i}s">x</text:p>' for i in range(10_001))
        raw = opendocument(fmt, body, {"META-INF/manifest.xml": MANIFEST})
    with pytest.raises(doctwill.LimitError, match="styles without a definition"):
        doctwill.load_bytes(f"flood.{fmt}", raw)


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize(
    "part",
    [
        "ppt/slideLayouts/slideLayout1.xml",
        "ppt/slideMasters/slideMaster1.xml",
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        "ppt/slides/_rels/slide1.xml.rels",
    ],
)
def test_a_deck_keeps_its_slides_without_a_layout(part, kind):
    raw = deck(shape("Visible") + shape("Secret", hidden=True), shape("Next"), master=shape("Brand"))
    assert "Brand" in read("deck.pptx", raw)[0].content
    doc, passages, _ = read("deck.pptx", damaged(raw, part, kind))
    for text in (doc.content, passages):
        assert "Visible" in text and "Next" in text and "Secret" not in text
    # An empty layout still leads to its master.
    if part.endswith("slideLayout1.xml") and kind == "bytes":
        assert "Brand" in doc.content and part in str(doc.warnings)


def workbook(formats, cells):
    """A workbook with these number formats, and a row for each cell: its format and its value."""
    rows = '<row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Cost</t></is></c></row>'
    for i, (look, value) in enumerate(cells, 2):
        rows += f'<row r="{i}"><c r="A{i}" t="inlineStr"><is><t>row {i}</t></is></c><c r="B{i}" s="{look}"><v>{value}</v></c></row>'
    files = parts(book(rows=rows))
    codes = "".join(f'<numFmt numFmtId="{i}" formatCode="{code}"/>' for i, code in enumerate(formats, 170))
    looks = "".join(f'<xf numFmtId="{i}"/>' for i in range(170, 170 + len(formats)))
    fonts = "<fonts>" + "<font><b/></font>" * 20 + "</fonts>"
    files["xl/styles.xml"] = (
        '<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
        f'<numFmts>{codes}</numFmts>{fonts}<cellXfs><xf numFmtId="0"/>{looks}</cellXfs></styleSheet>'
    )
    links = "xl/_rels/workbook.xml.rels"
    link = f'<Relationship Id="looks" Type="{OFFICE}/styles" Target="styles.xml"/></Relationships>'
    files[links] = files[links].replace(b"</Relationships>", link.encode())
    return pack(files)


@pytest.mark.parametrize("kind", KINDS)
def test_a_workbook_without_its_formats_shows_no_value_that_one_could_hide(kind):
    raw = workbook([";;;", "yyyy-mm-dd"], [(1, 4711), (2, 45292), (0, 12)])
    doc, passages, warnings = read("costs.xlsx", damaged(raw, "xl/styles.xml", kind))
    for text in (doc.content, passages):
        assert "row 2" in text and "row 3" in text and "12" in text
        assert "4711" not in text and "45292" not in text
        assert ("2024-01-01" in text) == (kind == "header")
    assert doc.metadata["incomplete"] and "xl/styles.xml" in warnings
    assert doc.metadata["hidden_content"] == {"cells": 1 if kind == "header" else 2}
    if kind != "header":
        assert "Left out the values of cells whose number format is lost" in warnings
        assert "open the file in Excel, save it and read that copy" in warnings


def test_formats_that_hide_nothing_give_the_values_as_stored():
    raw = workbook(["yyyy-mm-dd", "0.00"], [(1, 45292), (2, 7), (2, 0)])
    doc, passages, warnings = read("costs.xlsx", damaged(raw, "xl/styles.xml", "cut"))
    for text in (doc.content, passages):
        assert "45292" in text and "7" in text
    assert "Numbers and dates are shown as stored where the number format is lost." in warnings
    assert "left out" not in warnings
    assert "hidden_content" not in doc.metadata


def test_a_format_that_hides_zeros_costs_zeros_only():
    raw = workbook(["0;-0;;@", "0.00"], [(1, 0), (2, 7), (2, -8)])
    doc, _, warnings = read("costs.xlsx", damaged(raw, "xl/styles.xml", "cut"))
    assert (
        "| row 2 |  |" in doc.content and "| row 3 | 7 |" in doc.content and "| row 4 | -8 |" in doc.content
    )
    assert "values that a format of this workbook hides are left out there" in warnings
    assert doc.metadata["hidden_content"] == {"cells": 1}


MANIFEST = (
    '<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0">'
    '<manifest:file-entry manifest:full-path="content.xml"/><manifest:file-entry manifest:full-path="styles.xml"/>'
    "</manifest:manifest>"
)
QUIET = '<style:text-properties text:display="none"/>'
GUARD = '<style:table-cell-properties style:cell-protect="hidden-and-protected"/>'


def open_document(fmt):
    def own(name, family, look=""):
        return f'<style:style style:name="{name}" style:family="{family}">{look}</style:style>'

    styles = own("Loud", "paragraph") + own("Heading_20_1", "paragraph") + own("Fill", "graphic") * 30
    styles += (
        own("Quiet", "paragraph", QUIET) + own("Whisper", "text", QUIET) + own("Guard", "table-cell", GUARD)
    )
    layers = '<draw:layer-set><draw:layer draw:name="layout"/><draw:layer draw:name="back" draw:display="none"/></draw:layer-set>'
    common = (
        f"<office:document-styles {SPACES}><office:styles>{styles}</office:styles>"
        f"<office:master-styles>{layers}</office:master-styles></office:document-styles>"
    )
    if fmt == "odt":
        body = (
            '<text:h text:outline-level="1" text:style-name="Heading_20_1">Visible title</text:h>'
            '<text:p text:style-name="Quiet">Secret paragraph</text:p>'
            '<text:p>Visible <text:span text:style-name="Whisper">Secret span</text:span></text:p>'
            '<text:p text:style-name="Loud">Loud words</text:p>'
        )
    elif fmt == "odp":
        box = "<draw:frame{}><draw:text-box><text:p>{}</text:p></draw:text-box></draw:frame>".format
        body = f'<draw:page draw:name="Map">{box("", "Visible")}{box(LAYER, "Visible too")}{box(BACK, "Secret")}</draw:page>'
    else:
        cell = '<table:table-cell table:style-name="{}"><text:p>{}</text:p></table:table-cell>'.format
        row = f"<table:table-row>{cell('Default', 'Visible')}{cell('Guard', 'Secret')}</table:table-row>"
        body = f'<table:table table:name="Plan" table:protected="true">{row}</table:table>'
    return opendocument(fmt, body, {"styles.xml": common, "META-INF/manifest.xml": MANIFEST})


LAYER, BACK = ' draw:layer="layout"', ' draw:layer="back"'


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize("fmt", ["odt", "ods", "odp"])
def test_an_open_document_without_its_styles_shows_nothing_hidden(fmt, kind):
    raw = open_document(fmt)
    normal = read(f"a.{fmt}", raw)[0]
    assert "Visible" in normal.content and "Secret" not in normal.content and not normal.warnings
    doc, passages, warnings = read(f"a.{fmt}", damaged(raw, "styles.xml", kind))
    for text in (doc.content, passages):
        assert "Visible" in text and "Secret" not in text
    assert doc.metadata["incomplete"] and "styles.xml" in warnings
    if fmt == "odt":
        assert "# Visible title" in doc.content and ("Loud words" in doc.content) == (
            kind in ("header", "cut")
        )
    if kind != "header":
        assert {"odt": "Quiet", "ods": "Guard", "odp": "drawings on a layer"}[fmt] in warnings


@pytest.mark.parametrize("name", ["memo.docx", "deck.pptx", "costs.xlsx", "a.odt"])
def test_the_header_of_any_part_can_be_spared(name):
    raw = {
        "memo.docx": memo,
        "deck.pptx": lambda: deck(shape("Visible"), master=shape("Brand")),
        "costs.xlsx": lambda: workbook(["0.00"], [(1, 7)]),
        "a.odt": lambda: open_document("odt"),
    }[name]()
    normal = doctwill.load_bytes(name, raw)
    # The first header of a file says what it is.
    for part in list(parts(raw))[1:]:
        # The directory tells the size and the checksum of the part.
        assert doctwill.load_bytes(name, damaged(raw, part, "header")).content == normal.content


def test_a_part_without_text_costs_nothing():
    files = parts(memo())
    files["docProps/app.xml"] = "<Properties><Company>Northfield</Company></Properties>" * 20
    raw = pack(files)
    normal = doctwill.load_bytes("memo.docx", raw)
    for kind in ("bytes", "header"):
        doc = doctwill.load_bytes("memo.docx", damaged(raw, "docProps/app.xml", kind))
        assert doc.content == normal.content and "docProps/app.xml" in str(doc.warnings)


@pytest.mark.parametrize("kind", KINDS)
def test_pictures_say_their_text_beside_a_damaged_part(kind):
    """An EMF picture draws its own text. A damaged part costs neither that text nor what a style hides in it."""
    file = docx.Document()
    quiet = file.styles.add_style("Quiet", docx.enum.style.WD_STYLE_TYPE.PARAGRAPH)
    quiet.font.hidden = True
    for width, look in ((5, None), (6, "Quiet")):
        file.add_paragraph(style=look).add_run().add_picture(io.BytesIO(picture(width)))
    out = io.BytesIO()
    file.save(out)
    secret = emf(font(1, 20), run_of_text(10, 20, "Secret drawing"))
    raw = swapped(out.getvalue(), [("emf", GROUPS), ("emf", secret)], "word")
    normal = doctwill.load_bytes("plan.docx", raw)
    assert "Gruppe 1\nIda H" in normal.content and "Secret" not in normal.content

    doc, passages, warnings = read("plan.docx", damaged(raw, "word/styles.xml", kind))
    for text in (doc.content, passages):
        assert "Gruppe 1" in text and "Secret" not in text
    assert "word/styles.xml" in warnings and doc.metadata["incomplete"]
    assert [reading["status"] for reading in doc.to_dict()["readings"]] == ["read"]

    # A damaged picture costs itself.
    raw = swapped(out.getvalue(), [("emf", secret), ("emf", GROUPS)], "word")
    files = parts(raw)
    files["word/document.xml"] = files["word/document.xml"].replace(b'w:val="Quiet"', b'w:val="Normal"')
    doc = doctwill.load_bytes("plan.docx", damaged(pack(files), "word/media/image1.emf", kind))
    assert "Gruppe 1" in doc.content and ("Secret drawing" in doc.content) == (kind == "header")


def test_a_deck_with_a_damaged_layout_keeps_the_text_of_its_pictures():
    drawing = emf(font(1, 20), run_of_text(10, 20, "Drawn words"))
    raw = deck(shape("Visible") + emf_picture(""), master=shape("Brand"))
    files = parts(raw)
    files["ppt/media/image1.emf"] = drawing
    links = "ppt/slides/_rels/slide1.xml.rels"
    files[links] = files[links].replace(b"image1.png", b"image1.emf")
    raw = pack(files)
    assert "Drawn words" in doctwill.load_bytes("deck.pptx", raw).content
    doc, _, warnings = read("deck.pptx", damaged(raw, "ppt/slideLayouts/slideLayout1.xml", "bytes"))
    assert [doc.content.count(words) for words in ("Visible", "Drawn words", "Brand")] == [1, 1, 1]
    assert "lost ppt/slideLayouts/slideLayout1.xml" in warnings
