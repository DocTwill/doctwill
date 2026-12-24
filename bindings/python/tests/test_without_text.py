"""A file without text is either read from where its text is, or explained."""

import io
import zipfile

import doctwill
import pytest

WORD = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'


def word(path, body):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as package:
        package.writestr(
            "[Content_Types].xml",
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-'
            'officedocument.wordprocessingml.document.main+xml"/></Types>',
        )
        package.writestr(
            "_rels/.rels",
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/'
            'officeDocument" Target="word/document.xml"/></Relationships>',
        )
        package.writestr("word/document.xml", f"<w:document {WORD}><w:body>{body}</w:body></w:document>")
    return path


def picture():
    image = pytest.importorskip("PIL.Image")
    data = io.BytesIO()
    image.new("RGB", (60, 40), "white").save(data, "PNG")
    data.seek(0)
    return data


def outcome(path):
    (result,) = doctwill.ingest(path)
    return result.status


@pytest.mark.parametrize("levels", (5, 33, 40, 3000))
def test_deeply_nested_tables_keep_every_paragraph_in_order(tmp_path, levels):
    paragraph = "<w:p><w:r><w:t>level {}.</w:t></w:r></w:p>"
    cells = "".join(f"<w:tc><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>" for text in "ABC")
    opened = "".join(
        f'<w:tbl><w:tblPr><w:tblW w:w="0"/></w:tblPr><w:tr>{cells}</w:tr><w:tr>{cells}<w:tc>{paragraph.format(n)}'
        for n in range(levels)
    )
    body = opened + "<w:p/></w:tc></w:tr></w:tbl>" * levels + paragraph.format("after")
    doc = doctwill.load(word(tmp_path / "nested.docx", body))
    at = [doc.content.index(f"level {n}.") for n in [*range(levels), "after"]]
    assert at == sorted(at) and doc.content.count("level ") == levels + 1
    assert len(doc.tables) == min(levels, 33)
    assert [t["parent_cell"]["table_index"] for t in doc.tables[1:]] == list(range(len(doc.tables) - 1))
    assert len(doc.warnings) == (levels > 33)
    if levels > 33:
        assert doc.warnings[0].startswith(f"Tables nested more than 32 levels deep: {levels - 33}.")


def test_damage_in_another_part_is_reported(tmp_path):
    path = word(tmp_path / "damaged.docx", "<w:p><w:r><w:t>Pump list</w:t></w:r></w:p>")
    data = path.read_bytes()
    with zipfile.ZipFile(path) as package:
        checksum = package.getinfo("_rels/.rels").CRC.to_bytes(4, "little")
    assert data.count(checksum) == 2
    path.write_bytes(data.replace(checksum, bytes(b ^ 1 for b in checksum)))
    doc = doctwill.load(path)
    assert doc.content == "Pump list"
    assert len(doc.warnings) == 1 and "_rels/.rels" in doc.warnings[0] and "CRC-32" in doc.warnings[0]


def test_headers_and_footers_are_read_once_with_or_without_a_body(tmp_path):
    docx = pytest.importorskip("docx")
    document = docx.Document()
    for section in (document.sections[0], document.add_section()):
        section.header.is_linked_to_previous = section.footer.is_linked_to_previous = False
        section.header.paragraphs[0].text = "Alder Surveying Ltd"
        section.footer.paragraphs[0].text = "Registered in York"
    document.save(tmp_path / "letterhead.docx")
    doc = doctwill.load(tmp_path / "letterhead.docx")
    assert doc.content == "Alder Surveying Ltd\n\nRegistered in York"
    assert doc.warnings == ["The body of the document has no text, only its headers and footers."]
    # With text in the body the header stands where its section begins and the footer where it
    # ends. python-docx gave both sections above the properties of the last section, and the new
    # paragraph stands in that section too.
    document.add_paragraph("Dear client")
    document.save(tmp_path / "letter.docx")
    doc = doctwill.load(tmp_path / "letter.docx")
    assert doc.content == "Alder Surveying Ltd\n\nDear client\n\nRegistered in York" and not doc.warnings


def test_word_documents_without_text_are_explained(tmp_path):
    docx = pytest.importorskip("docx")
    document = docx.Document()
    document.core_properties.comments = ""
    document.save(tmp_path / "blank.docx")
    assert doctwill.load(tmp_path / "blank.docx").warnings == ["The file has no text."]
    assert outcome(tmp_path / "blank.docx") == "empty"
    document.core_properties.title = "Site plan"
    document.save(tmp_path / "titled.docx")
    doc = doctwill.load(tmp_path / "titled.docx")
    assert not doc.content and doc.metadata["properties"]["title"] == "Site plan"
    assert doc.warnings == ["The file has no text. Only its document properties describe it."]
    document.add_paragraph().add_run().add_picture(picture())
    document.save(tmp_path / "picture.docx")
    assert outcome(tmp_path / "picture.docx") == "needs_ocr"
    # An empty grid around a picture is still no text.
    document.add_table(1, 1).cell(0, 0).paragraphs[0].add_run().add_picture(picture())
    document.save(tmp_path / "grid.docx")
    for name in ("picture.docx", "grid.docx"):
        assert doctwill.load(tmp_path / name).warnings == [
            "No text in the document: only pictures. OCR may be required."
        ]


def test_slides_without_text_say_what_they_show(tmp_path):
    pptx = pytest.importorskip("pptx")
    deck = pptx.Presentation()
    slides = [deck.slides.add_slide(deck.slide_layouts[6]) for _ in range(6)]
    for slide in slides[:3]:
        shape = slide.shapes.add_picture(picture(), 0, 0)
        shape._element.nvPicPr.cNvPr.set("descr", "")
    slides[3].notes_slide.notes_text_frame.text = "Pause here"
    slides[5]._element.set("show", "0")
    deck.save(tmp_path / "deck.pptx")
    doc = doctwill.load(tmp_path / "deck.pptx")
    assert not doc.content and doc.warnings == [
        "No text in slides 1-3: only pictures. OCR may be required.",
        "No text in slide 4: only speaker notes, which are not included.",
        "No text or picture in slide 5.",
        "1 hidden slide was not read.",
    ]
    assert "Pause here" not in str(doc.to_dict())
    # The passages give the speaker notes, so the deck has text there; its pictures may still need OCR.
    (item,) = doctwill.ingest(tmp_path / "deck.pptx")
    assert item.status == "partial" and [p["text"] for p in item.chunks] == ["Notes\nPause here"]
    assert item.warnings == [
        "No text in slides 1-3: only pictures. OCR may be required.",
        "No text or picture in slide 5.",
        "1 hidden slide was not read.",
    ]


NAMES = (
    'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'
)


def placed_picture(rid, hidden=False, placeholder=False):
    """A picture shape as PowerPoint writes it."""
    flag = ' hidden="1"' if hidden else ""
    ph = '<p:ph type="pic" idx="20"/>' if placeholder else ""
    return (
        f'<p:pic {NAMES}><p:nvPicPr><p:cNvPr id="90" name="Logo"{flag}/><p:cNvPicPr/><p:nvPr>{ph}</p:nvPr>'
        f'</p:nvPicPr><p:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>'
        '<p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></a:xfrm>'
        '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>'
    )


def test_slides_that_show_a_background_or_layout_picture_say_so(tmp_path):
    pptx = pytest.importorskip("pptx")
    from pptx.oxml import parse_xml

    deck = pptx.Presentation()
    layouts = deck.slide_layouts
    # A picture placed on a layout shows behind the slides made from it; a hidden one or a
    # placeholder, which only prompts for content, shows nothing.
    for layout, kwargs in (
        (layouts[5], {}),
        (layouts[7], {"hidden": True}),
        (layouts[8], {"placeholder": True}),
    ):
        _, rid = layout.part.get_or_add_image_part(picture())
        layout.shapes._spTree.append(parse_xml(placed_picture(rid, **kwargs)))
    plan = [layouts[6], layouts[5], layouts[5], layouts[6], layouts[7], layouts[8]]
    slides = [deck.slides.add_slide(layout) for layout in plan]
    for slide in slides:
        for shape in list(slide.placeholders):
            shape._element.getparent().remove(shape._element)
    _, rid = slides[0].part.get_or_add_image_part(picture())
    background = (
        f'<p:bg {NAMES}><p:bgPr><a:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch>'
        "</a:blipFill><a:effectLst/></p:bgPr></p:bg>"
    )
    slides[0]._element.cSld.insert(0, parse_xml(background))
    slides[2]._element.set("showMasterSp", "0")
    slides[3].background.fill.solid()
    deck.save(tmp_path / "backdrops.pptx")
    doc = doctwill.load(tmp_path / "backdrops.pptx")
    assert not doc.content and doc.warnings == [
        "No text in slides 1-2: only pictures. OCR may be required.",
        "No text or picture in slides 3-6.",
    ]


def pdf(path, pages, info="", catalog="", picture=(1, "x")):
    """Write one page for each content stream. The picture is square, grey, `side` pixels wide."""
    side, pixels = picture
    kids = " ".join(f"{3 + 2 * n} 0 R" for n in range(len(pages)))
    image = (
        f"<</Type/XObject/Subtype/Image/Width {side}/Height {side}/ColorSpace/DeviceGray"
        f"/BitsPerComponent 8/Length {len(pixels)}>>"
    )
    last = 3 + 2 * len(pages)
    objects = [f"<</Type/Catalog/Pages 2 0 R{catalog}>>", f"<</Type/Pages/Kids[{kids}]/Count {len(pages)}>>"]
    for n, content in enumerate(pages):
        objects.append(
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents {4 + 2 * n} 0 R"
            f"/Resources<</XObject<</I {last} 0 R>>/Font<</F {last + 1} 0 R>>>>>>"
        )
        objects.append(f"<</Length {len(content)}>>stream\n{content}\nendstream")
    objects += [image + f"stream\n{pixels}\nendstream", "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"]
    objects.append(f"<<{info}>>")
    data, table = "%PDF-1.7\n", ""
    for n, text in enumerate(objects, 1):
        table += f"{len(data):010} 00000 n \n"
        data += f"{n} 0 obj\n{text}\nendobj\n"
    size = len(objects) + 1
    end = f"xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Size {size}/Root 1 0 R/Info {size - 1} 0 R>>"
    path.write_bytes(f"{data}{end}\nstartxref\n{len(data)}\n%%EOF\n".encode("latin-1"))
    return path


SCAN = "q 200 0 0 200 0 0 cm /I Do Q"
TEXT = "BT /F 12 Tf 20 100 Td (Pump list) Tj ET"


def test_scanned_pages_need_ocr_and_blank_pages_do_not(tmp_path):
    scan = pdf(
        tmp_path / "scan.pdf",
        [SCAN] * 3 + ["", "10 10 m 90 90 l S"],
        "/Title(Evacuation map)/CreationDate(D:20200825104328+08'00')",
    )
    doc = doctwill.load(scan)
    assert not doc.content and doc.metadata["page_routes"] == ["unread"] * 3 + ["blank", "unread"]
    assert doc.warnings == [
        "Blank page 4.",
        "No text layer on pages 1-3: only pictures. OCR may be required.",
        "No text layer on page 5: only drawn shapes. OCR may be required.",
    ]
    assert doc.metadata["properties"] == {
        "title": "Evacuation map",
        "created": "2020-08-25T10:43:28+08:00",
    }
    assert outcome(scan) == "needs_ocr"
    blank = pdf(tmp_path / "blank.pdf", ["", "q 1 0 0 1 5 5 cm Q"])
    assert doctwill.load(blank).warnings == ["Blank pages 1-2."] and outcome(blank) == "empty"
    # An intentionally blank page does not make a complete read partial.
    read = pdf(tmp_path / "read.pdf", [TEXT, ""])
    doc = doctwill.load(read)
    assert doc.content == "Pump list" and doc.metadata["page_routes"] == ["native", "blank"]
    assert not doc.warnings and outcome(read) == "ok"


def test_embedded_files_are_named(tmp_path):
    # The second node of the tree contains the whole tree again.
    tree = (
        "/Names<</EmbeddedFiles<</Kids["
        "<</Names[(a)<</F(order.xml)>>(b)<</F(b)/UF<FEFF5716>>>]>>"
        "<</Names[(c)(not a file)(d)<</F()>>]/Kids[1 0 R]>>]>>>>"
    )
    doc = doctwill.load(pdf(tmp_path / "invoice.pdf", [TEXT], catalog=tree))
    assert doc.metadata["attachments"] == ["order.xml", "圖"]
    assert doc.content == "Pump list" and not doc.warnings
    assert "attachments" not in doctwill.load(pdf(tmp_path / "plain.pdf", [TEXT])).metadata


def test_pdf_embedded_files_are_counted_apart_from_external_references(tmp_path):
    tree = "/Names<</EmbeddedFiles<</Names[(a)<</F(data.XML)/EF<</F 5 0 R>>>>(b)<</F(link.txt)>>]>>>>"
    path = pdf(tmp_path / "invoice.pdf", [TEXT], catalog=tree)
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    assert doc.metadata["attachments"] == ["data.XML", "link.txt"]
    for result in (doc, item):
        assert result.metadata["embedded_package_count"] == 1
        assert result.metadata["embedded_package_types"] == {"xml": 1}
        assert "Embedded files were not read separately (1 xml)." in result.warnings


def test_a_blank_page_is_never_sent_to_ocr(tmp_path):
    calls = []

    class Reader:
        cache_key = "test"

        def recognize(self, png, neighbors):
            calls.append(png)
            return {"text": "Read by OCR"}

    # A scan with marks a letter could make: a checkerboard of 64 pixels, cells of 8.
    board = "".join("\x00" if (x // 8 + y // 8) % 2 else "\xff" for y in range(64) for x in range(64))
    path = pdf(tmp_path / "mixed.pdf", ["", SCAN], picture=(64, board))
    doc = doctwill.load(path, ocr=Reader())
    assert doc.metadata["page_routes"] == ["blank", "ocr"] and len(calls) == 1
    assert doc.content == "Read by OCR" and not doc.warnings


@pytest.mark.parametrize(
    "name, data, warning",
    (
        ("a.txt", b"", "The file is empty."),
        ("a.md", b" \n\n", "The file has no text."),
        ("a.html", b"<html><body></body></html>", "The file has no text."),
        ("a.csv", b"", "The file is empty."),
    ),
)
def test_other_files_without_text_are_never_silent(name, data, warning):
    assert doctwill.load_bytes(name, data).warnings == [warning]


def test_a_workbook_without_values_is_explained(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "empty.xlsx"
    with xlsxwriter.Workbook(path) as book:
        book.add_worksheet("Plan")
    assert doctwill.load(path).warnings == ["No visible worksheet has a value."]


def test_pages_and_mails_that_only_show_pictures_are_sent_to_ocr(tmp_path):
    (tmp_path / "scan.html").write_text('<html><body><img src="scan-1.png"></body></html>')
    (tmp_path / "scan.rtf").write_bytes(rb"{\rtf1\ansi{\pict\pngblip 89504e470d0a1a0a}}")
    (tmp_path / "plan.html").write_text('<p>Plan</p><img src="scan-1.png">')
    assert outcome(tmp_path / "scan.html") == "needs_ocr"
    assert outcome(tmp_path / "scan.rtf") == "needs_ocr"
    assert outcome(tmp_path / "plan.html") == "ok"
    # The subject and sender of a mail stay text, so its scan leaves it partial.
    (tmp_path / "scan.eml").write_bytes(
        b"From: a@example.com\r\nSubject: Scan\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n"
        b"--b\r\nContent-Type: image/png; name=scan.png\r\nContent-Transfer-Encoding: base64\r\n\r\n"
        b"iVBORw0KGgo=\r\n--b--\r\n"
    )
    (result,) = doctwill.ingest(tmp_path / "scan.eml")
    assert result.status == "partial" and any("OCR" in w for w in result.warnings)
