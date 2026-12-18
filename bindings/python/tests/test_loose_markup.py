"""Markup that XML allows, or that can be read only one way, does not cost a slide or a document."""

import io
import re
import zipfile

import doctwill
from pptx import Presentation
from pptx.util import Inches
from test_office_text import paragraph, word


def edited(data, change):
    """The package with `change(name, text)` applied to each slide and to Word's main part."""
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as source, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as copy:
        for item in source.infolist():
            body = source.read(item)
            if re.fullmatch(r"ppt/slides/slide\d+\.xml|word/document\.xml", item.filename):
                body = change(item.filename, body.decode()).encode()
            copy.writestr(item, body)
    return out.getvalue()


def deck(*texts):
    shows = Presentation()
    for text in texts:
        slide = shows.slides.add_slide(shows.slide_layouts[6])
        slide.shapes.add_textbox(Inches(1), Inches(1), Inches(6), Inches(1)).text_frame.text = text
    out = io.BytesIO()
    shows.save(out)
    return out.getvalue()


def spaced(name, text):
    """The end tag of the root with white space before its `>`, as one program writes it."""
    root = "p:sld" if name.startswith("ppt/") else "w:document"
    assert text.rstrip().endswith(f"</{root}>")
    return text.rstrip()[: -len(f"</{root}>")] + f"</{root} \r\n>\r\r "


def test_a_root_end_tag_with_white_space_keeps_every_slide_and_the_document():
    shows = doctwill.load_bytes("spaced.pptx", edited(deck("Opening words", "Closing words"), spaced))
    assert "Opening words" in shows.content and "Closing words" in shows.content
    assert shows.warnings == []
    body = word(paragraph("First paragraph") + paragraph("Last paragraph"))
    document = doctwill.load_bytes("spaced.docx", edited(body, spaced))
    assert "First paragraph" in document.content and "Last paragraph" in document.content
    assert document.warnings == []


def test_a_part_cut_short_is_still_told_when_its_last_end_tag_holds_white_space():
    def cut(name, text):
        return text[: text.index("</w:body>")].replace("</w:p>", "</w:p >")

    body = word(paragraph("First paragraph") + paragraph("Last paragraph"))
    document = doctwill.load_bytes("cut.docx", edited(body, cut))
    assert "First paragraph" in document.content
    assert any("not read" in warning or "cut" in warning for warning in document.warnings)


def test_an_ampersand_that_begins_no_reference_reads_as_itself():
    body = word(paragraph("Research & Development at AT&T") + paragraph("Fish &amp; Chips &#65;&#x42;"))
    document = doctwill.load_bytes("loose.docx", body)
    assert "Research & Development at AT&T" in document.content
    assert "Fish & Chips AB" in document.content
    assert document.warnings == []

    def bare(name, text):
        return text.replace("&amp;", "&")

    shows = doctwill.load_bytes("loose.pptx", edited(deck("Questions & Answers", "Other slide"), bare))
    assert "Questions & Answers" in shows.content and "Other slide" in shows.content
    assert shows.warnings == []
