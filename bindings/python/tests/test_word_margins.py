"""The headers and footers of a Word document: what some page shows is read once, at its section.

Every file is built here. Word shows the default header and footer of a section on its pages, the
first-page ones on its first page when the section has `w:titlePg`, and the even-page ones when
the settings have `w:evenAndOddHeaders`. A section without a part of some type shows the part of
the section before it. A part that no section shows is not read, and what Word hides stays out.
A header is read where the first section that shows it begins, a footer where that section ends,
as a footer stands below the text of its pages.
"""

import base64
import struct
import time
import zipfile
import zlib
from pathlib import Path

import doctwill
import pytest

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
NS = (
    f'xmlns:w="{W}" '
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
    'xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" '
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" '
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" '
    'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" '
    'xmlns:v="urn:schemas-microsoft-com:vml" mc:Ignorable="wps"'
)
REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
TYPE = "application/vnd.openxmlformats-officedocument.wordprocessingml."


def p(text="", style=None, runs=None):
    props = f'<w:pPr><w:pStyle w:val="{style}"/></w:pPr>' if style else ""
    content = runs if runs is not None else f'<w:r><w:t xml:space="preserve">{text}</w:t></w:r>'
    return f"<w:p>{props}{content}</w:p>"


def sect(*refs, title=False, last=False):
    """Section properties; each ref is (kind, type, part), kind header or footer."""
    xml = "<w:sectPr>"
    xml += "".join(f'<w:{k}Reference w:type="{t}" r:id="{part}"/>' for k, t, part in refs)
    xml += "<w:titlePg/>" if title else ""
    xml += "</w:sectPr>"
    return xml if last else f"<w:p><w:pPr>{xml}</w:pPr></w:p>"


def docx(path, body, parts=(), even=False, media=None, part_rels=None, settings="settings.xml"):
    """`parts` maps a part name such as h1 to (kind, XML of its paragraphs). Each part is
    word/<name>.xml and has the relationship id <name>, used or not. `settings` names the
    settings part in word/."""
    parts = dict(parts)
    types = [
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>',
        '<Default Extension="png" ContentType="image/png"/>',
        f'<Override PartName="/word/document.xml" ContentType="{TYPE}document.main+xml"/>',
        f'<Override PartName="/word/{settings}" ContentType="{TYPE}settings+xml"/>',
        f'<Override PartName="/word/styles.xml" ContentType="{TYPE}styles+xml"/>',
    ]
    rels = [
        f'<Relationship Id="settings" Type="{REL}settings" Target="{settings}"/>',
        f'<Relationship Id="styles" Type="{REL}styles" Target="styles.xml"/>',
    ]
    for name, (kind, _) in parts.items():
        types.append(f'<Override PartName="/word/{name}.xml" ContentType="{TYPE}{kind}+xml"/>')
        rels.append(f'<Relationship Id="{name}" Type="{REL}{kind}" Target="{name}.xml"/>')
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as package:
        package.writestr(
            "[Content_Types].xml",
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            + "".join(types)
            + "</Types>",
        )
        package.writestr(
            "_rels/.rels",
            f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            f'<Relationship Id="r1" Type="{REL}officeDocument" Target="word/document.xml"/></Relationships>',
        )
        package.writestr(
            "word/_rels/document.xml.rels",
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            + "".join(rels)
            + "</Relationships>",
        )
        package.writestr("word/document.xml", f"<w:document {NS}><w:body>{body}</w:body></w:document>")
        package.writestr(
            f"word/{settings}",
            f"<w:settings {NS}>{'<w:evenAndOddHeaders/>' if even else ''}</w:settings>",
        )
        package.writestr(
            "word/styles.xml",
            f'<w:styles {NS}><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/>'
            '<w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>'
            '<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/>'
            '<w:rPr><w:sz w:val="56"/></w:rPr></w:style></w:styles>',
        )
        for name, (kind, xml) in parts.items():
            root = {"header": "w:hdr", "footer": "w:ftr"}.get(kind, f"w:{kind}")
            package.writestr(f"word/{name}.xml", f"<{root} {NS}>{xml}</{root}>")
        for name, rels_xml in (part_rels or {}).items():
            package.writestr(
                f"word/_rels/{name}.xml.rels",
                '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                + rels_xml
                + "</Relationships>",
            )
        for name, data in (media or {}).items():
            package.writestr(f"word/media/{name}", data)
    return path


def text_of(doc, block):
    return doc.content.encode()[block["start"] : block["end"]].decode()


def sources(doc):
    return [(text_of(doc, b), b["source"]["type"], b["source"].get("section")) for b in doc.blocks]


def field(instruction, result):
    """A complex field with its stored result."""
    return (
        '<w:r><w:fldChar w:fldCharType="begin"/></w:r>'
        f'<w:r><w:instrText xml:space="preserve"> {instruction} </w:instrText></w:r>'
        '<w:r><w:fldChar w:fldCharType="separate"/></w:r>'
        f"<w:r><w:t>{result}</w:t></w:r>"
        '<w:r><w:fldChar w:fldCharType="end"/></w:r>'
    )


def run(text):
    return f'<w:r><w:t xml:space="preserve">{text}</w:t></w:r>'


def png(width=64, height=64):
    rows = b"".join(b"\x00" + b"\xff\xff\xff" * width for _ in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )


def drawing(rid, number, hidden=False):
    flag = ' hidden="1"' if hidden else ""
    return (
        '<w:r><w:drawing><wp:inline><wp:extent cx="600000" cy="600000"/>'
        f'<wp:docPr id="{number}" name="Picture {number}"{flag}/>'
        '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">'
        f'<pic:pic><pic:nvPicPr><pic:cNvPr id="{number}" name="p{number}.png"/><pic:cNvPicPr/></pic:nvPicPr>'
        f'<pic:blipFill><a:blip r:embed="{rid}"/></pic:blipFill>'
        '<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="600000" cy="600000"/></a:xfrm>'
        '<a:prstGeom prst="rect"/></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>'
    )


def test_each_header_is_read_where_its_section_begins_and_each_footer_where_it_ends(tmp_path):
    body = (
        p("Opening of the report.")
        + sect(("header", "default", "h1"), ("footer", "default", "f1"))
        + p("Annex text.")
        + sect(("header", "default", "h2"))
        + p("Closing text.")
        + sect(last=True)
    )
    parts = {
        "h1": ("header", p("Unclassified / Non classifié")),
        "f1": ("footer", p("Document 4412-B revision 3")),
        "h2": ("header", p("Annex B: field survey")),
    }
    doc = doctwill.load(docx(tmp_path / "report.docx", body, parts))
    assert sources(doc) == [
        ("Unclassified / Non classifié", "header", 1),
        ("Opening of the report.", "element", None),
        ("Document 4412-B revision 3", "footer", 1),
        ("Annex B: field survey", "header", 2),
        ("Annex text.", "element", None),
        ("Closing text.", "element", None),
    ]
    # The third section shows the parts it inherits; they are not read again.
    assert doc.content.count("Document 4412-B") == 1 and not doc.warnings


def test_sections_that_show_the_same_words_read_them_once(tmp_path):
    body = "".join(p(f"Body {n}.") + sect(("header", "default", f"h{n}")) for n in range(1, 4))
    body += p("Last body.") + sect(("header", "default", "h4"), last=True)
    parts = {f"h{n}": ("header", p("Ministry of Works")) for n in range(1, 5)}
    doc = doctwill.load(docx(tmp_path / "same.docx", body, parts))
    assert doc.content.count("Ministry of Works") == 1
    assert doc.content.startswith("Ministry of Works\n\nBody 1.")


def test_sections_with_footers_of_their_own_read_each_where_the_section_ends(tmp_path):
    body = (
        p("Survey of the north bank.")
        + sect(("footer", "default", "f1"))
        + p("Survey of the south bank.")
        + sect(("footer", "default", "f2"), last=True)
    )
    parts = {
        "f1": ("footer", p("Prepared by the river office")),
        "f2": ("footer", p("Annex prepared by the harbour office")),
    }
    doc = doctwill.load(docx(tmp_path / "banks.docx", body, parts))
    assert sources(doc) == [
        ("Survey of the north bank.", "element", None),
        ("Prepared by the river office", "footer", 1),
        ("Survey of the south bank.", "element", None),
        ("Annex prepared by the harbour office", "footer", 2),
    ]


def test_a_comment_on_a_header_or_footer_stands_after_it(tmp_path):
    mark = '<w:r><w:commentReference w:id="{}"/></w:r>'.format
    remark = '<w:comment w:id="{}" w:author="Ada">{}</w:comment>'.format
    body = (
        p("Survey of the north bank.")
        + sect(("header", "default", "h1"), ("footer", "default", "f1"))
        + p("Survey of the south bank.")
        + sect(last=True)
    )
    parts = {
        "h1": ("header", p(runs=run("River office") + mark(1)) + p("Leeds")),
        "f1": ("footer", p(runs=run("Draft") + mark(2))),
        "comments": ("comments", remark(1, p("Which one?")) + remark(2, p("Until May."))),
    }
    doc = doctwill.load(docx(tmp_path / "remarks.docx", body, parts))
    assert sources(doc) == [
        ("River office", "header", 1),
        ("**Comment (Ada):** Which one?", "header", 1),
        ("Leeds", "header", 1),
        ("Survey of the north bank.", "element", None),
        ("Draft", "footer", 1),
        ("**Comment (Ada):** Until May.", "footer", 1),
        ("Survey of the south bank.", "element", None),
    ]


def test_a_footer_stands_after_the_body_and_before_the_notes_that_end_the_document(tmp_path):
    # One section with a footer and no header. On the page a footnote stands above the footer; the
    # endnotes end the document.
    note = (
        '<w:{0} w:id="1"><w:p><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr>'
        '<w:{0}Ref/></w:r><w:r><w:t xml:space="preserve"> {1}</w:t></w:r></w:p></w:{0}>'
    ).format
    mark = '<w:r><w:{}Reference w:id="1"/></w:r>'.format
    text = run("Flow rose by a third.") + mark("footnote") + mark("endnote")
    body = p(runs=text) + sect(("footer", "default", "f1"), last=True)
    parts = {
        "f1": ("footer", p("Hydrology unit, Leeds")),
        "footnotes": ("footnotes", note("footnote", "Counted in May 2024.")),
        "endnotes": ("endnotes", note("endnote", "The river board.")),
    }
    doc = doctwill.load(docx(tmp_path / "noted.docx", body, parts))
    text = doc.content
    assert text.count("Hydrology unit, Leeds") == 1
    assert (
        text.index("Flow rose by a third.")
        < text.index("Counted in May")
        < text.index("Hydrology unit, Leeds")
        < text.index("The river board.")
    )


def test_first_page_and_even_page_footers_stand_beside_the_default_one(tmp_path):
    parts = {
        "first": ("footer", p("Cover page footer")),
        "even": ("footer", p("Even page footer")),
        "plain": ("footer", p("Running footer")),
    }
    refs = (("footer", "even", "even"), ("footer", "default", "plain"), ("footer", "first", "first"))
    body = p("Body text.") + sect(*refs, title=True, last=True)
    doc = doctwill.load(docx(tmp_path / "footers.docx", body, parts, even=True))
    assert doc.content == "Body text.\n\nCover page footer\n\nRunning footer\n\nEven page footer"


def test_a_footer_with_the_words_of_a_header_is_read_once_at_the_header(tmp_path):
    parts = {
        "h1": ("header", p("City of Ashford planning")),
        "f1": ("footer", p("City of  Ashford planning")),
    }
    body = p("Body text.") + sect(("header", "default", "h1"), ("footer", "default", "f1"), last=True)
    doc = doctwill.load(docx(tmp_path / "twice.docx", body, parts))
    assert sources(doc) == [("City of Ashford planning", "header", 1), ("Body text.", "element", None)]
    # The near miss: other words in the footer are read where the section ends.
    parts["f1"] = ("footer", p("City of Ashford planning, annex"))
    doc = doctwill.load(docx(tmp_path / "other.docx", body, parts))
    assert doc.content == "City of Ashford planning\n\nBody text.\n\nCity of Ashford planning, annex"


def test_parts_that_differ_only_in_their_stored_page_number_or_layout_are_read_once(tmp_path):
    # Word stores each part with the number of the page it laid out last.
    body = "".join(p(f"Body {n}.") + sect(("footer", "default", f"f{n}")) for n in (1, 2))
    body += p("Last body.") + sect(("footer", "default", "f3"), last=True)
    parts = {
        "f1": ("footer", p(runs=run("Annual Report 2025, ") + field("PAGE", 3))),
        "f2": ("footer", p(runs=run("Annual Report 2025, ") + field("PAGE", 17))),
        # The same words, laid out in two runs and with another paragraph style.
        "f3": ("footer", p(runs=run("Annual ") + run("Report 2025, ") + field("PAGE", 31), style="Footer")),
    }
    doc = doctwill.load(docx(tmp_path / "stored.docx", body, parts))
    assert doc.content.count("Annual Report 2025") == 1
    assert doc.content.startswith("Body 1.\n\nAnnual Report 2025,\n\nBody 2.")
    for number in ("3", "17", "31"):
        assert number not in doc.content.split()


def test_parts_with_other_words_are_each_read(tmp_path):
    # The near miss: the same layout with other words is another footer.
    body = p("Body 1.") + sect(("footer", "default", "f1")) + p("Body 2.")
    body += sect(("footer", "default", "f2"), last=True)
    parts = {
        "f1": ("footer", p(runs=run("Annual Report 2025, ") + field("PAGE", 3))),
        "f2": ("footer", p(runs=run("Annual Report 2026, ") + field("PAGE", 3))),
    }
    doc = doctwill.load(docx(tmp_path / "other.docx", body, parts))
    assert doc.content == "Body 1.\n\nAnnual Report 2025,\n\nBody 2.\n\nAnnual Report 2026,"


def test_a_part_that_no_page_shows_is_not_read(tmp_path):
    parts = {
        "first": ("header", p("Cover page header")),
        "even": ("header", p("Even page header")),
        "plain": ("header", p("Running header")),
        "spare": ("header", p("Unused draft header")),
    }
    refs = (("header", "first", "first"), ("header", "even", "even"), ("header", "default", "plain"))
    body = p("Body text.") + sect(*refs, last=True)
    doc = doctwill.load(docx(tmp_path / "plain.docx", body, parts))
    assert doc.content == "Running header\n\nBody text."
    # A title page shows the first-page header there; the settings turn on even pages.
    titled = p("Body text.") + sect(*refs, title=True, last=True)
    doc = doctwill.load(docx(tmp_path / "titled.docx", titled, parts, even=True))
    assert doc.content == "Cover page header\n\nRunning header\n\nEven page header\n\nBody text."


def test_the_settings_are_found_by_their_relationship(tmp_path):
    parts = {"h1": ("header", p("Running header")), "h2": ("header", p("Even page header"))}
    body = p("Body text.") + sect(("header", "default", "h1"), ("header", "even", "h2"), last=True)
    doc = doctwill.load(docx(tmp_path / "named.docx", body, parts, even=True, settings="options.xml"))
    assert doc.content == "Running header\n\nEven page header\n\nBody text."


def test_a_first_page_header_shows_where_a_later_section_has_a_title_page(tmp_path):
    body = (
        p("Part one.")
        + sect(("header", "first", "first"), ("header", "default", "plain"))
        + p("Part two.")
        + sect(title=True, last=True)
    )
    parts = {"first": ("header", p("Chapter opening header")), "plain": ("header", p("Running header"))}
    doc = doctwill.load(docx(tmp_path / "later.docx", body, parts))
    assert doc.content.count("Chapter opening header") == 1 and doc.content.count("Running header") == 1


def test_text_boxes_content_controls_and_fallbacks_are_read_once(tmp_path):
    box = (
        '<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor><wp:extent cx="1" cy="1"/>'
        '<wp:docPr id="7" name="Box"/><a:graphic><a:graphicData '
        'uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:txbx>'
        f"<w:txbxContent>{p('Protected B when completed')}</w:txbxContent></wps:txbx></wps:wsp>"
        "</a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:rect>"
        f"<v:textbox><w:txbxContent>{p('Protected B when completed')}</w:txbxContent></v:textbox>"
        "</v:rect></w:pict></mc:Fallback></mc:AlternateContent></w:r>"
    )
    control = (
        '<w:sdt><w:sdtPr><w:alias w:val="Number"/></w:sdtPr><w:sdtContent>'
        f"{p('Form 2087-E')}</w:sdtContent></w:sdt>"
    )
    parts = {"h1": ("header", p(runs=box) + control)}
    body = p("Body text.") + sect(("header", "default", "h1"), last=True)
    doc = doctwill.load(docx(tmp_path / "boxes.docx", body, parts))
    assert doc.content.count("Protected B when completed") == 1
    assert doc.content.count("Form 2087-E") == 1
    assert {s for _, s, _ in sources(doc)} == {"header", "element"}


@pytest.mark.parametrize(
    ("runs", "kept"),
    [
        # A line that only numbers its page says nothing without its numbers.
        (run("Page ") + field("PAGE", 3) + run(" of ") + field("NUMPAGES", 10), None),
        (
            run("Page ")
            + field("PAGE", 3)
            + run(" of ")
            + '<w:fldSimple w:instr=" NUMPAGES ">'
            + run("10")
            + "</w:fldSimple>",
            None,
        ),
        (run("- ") + field("PAGE", 3) + run(" -"), None),
        (field("PAGE \\* MERGEFORMAT", 12), None),
        (run("Página ") + field("PAGE", 3) + run(" de ") + field("NUMPAGES", 10), None),
        # A line with other words keeps them, without the number of the one page
        # that the file stored; the number of pages is the same on each page.
        (run("2024-25 Report on Plans, ") + field("PAGE", 3), "2024-25 Report on Plans,"),
        (run("Confidential ") + field("PAGE", 3), "Confidential"),
        (run("Kapitel ") + field("PAGE", 3), "Kapitel"),
        # The spaces on both sides of the number stay as the file has them.
        (
            run("Plan 2025, page ") + field("PAGE", 3) + run(" of ") + field("NUMPAGES", 10),
            "Plan 2025, page  of 10",
        ),
        # Typed numbers are not page numbers, and a reference to a page is not one either.
        (run("Page 3 of 10"), "Page 3 of 10"),
        (run("See page ") + field("PAGEREF _Ref1", 7), "See page 7"),
    ],
)
def test_a_line_that_only_numbers_its_page_stays_out(tmp_path, runs, kept):
    parts = {"f1": ("footer", p(runs=runs) + p("Ottawa office"))}
    body = p("Body text.") + sect(("footer", "default", "f1"), last=True)
    doc = doctwill.load(docx(tmp_path / "numbers.docx", body, parts))
    expected = [kept] if kept else []
    assert doc.content == "\n\n".join(["Body text.", *expected, "Ottawa office"])


def test_what_word_hides_in_a_header_stays_out_and_is_counted(tmp_path):
    hidden_run = '<w:r><w:rPr><w:vanish/></w:rPr><w:t xml:space="preserve">Draft for review </w:t></w:r>'
    header = p(runs=hidden_run + run("Board paper 7")) + p(
        runs=drawing("pic1", 1) + drawing("pic2", 2, hidden=True)
    )
    parts = {"h1": ("header", header)}
    links = (
        f'<Relationship Id="pic1" Type="{REL}image" Target="media/shown.png"/>'
        f'<Relationship Id="pic2" Type="{REL}image" Target="media/hidden.png"/>'
    )
    body = p("Body text.") + sect(("header", "default", "h1"), last=True)
    path = docx(
        tmp_path / "hidden.docx",
        body,
        parts,
        media={"shown.png": png(64, 64), "hidden.png": png(65, 65)},
        part_rels={"h1": links},
    )
    doc = doctwill.load(path, extract_images=True)
    assert "Board paper 7" in doc.content and "Draft" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1, "pictures": 1}
    assert [(i["width"], i["source"]["type"]) for i in doc.images] == [(64, "header")]


def test_header_text_is_never_a_heading(tmp_path):
    parts = {
        "h1": ("header", p("Annual Plan 2025", style="Title") + p("Section 4 Finance", style="Heading1"))
    }
    body = (
        p("Section 4 Finance", style="Heading1")
        + p("Spending rose.")
        + sect(("header", "default", "h1"), last=True)
    )
    doc = doctwill.load(docx(tmp_path / "titles.docx", body, parts))
    kinds = [(b["kind"], b["source"]["type"]) for b in doc.blocks]
    assert kinds == [("text", "header"), ("text", "header"), ("heading", "element"), ("text", "element")]


def two_part_plan(tmp_path):
    """A plan with one heading and two sections; the second shows a header of its own."""
    parts = {
        "h1": ("header", p("Unclassified / Non classifié")),
        "f1": ("footer", p("Document 4412-B revision 3")),
        "h2": ("header", p("Annex to the plan")),
    }
    body = (
        p("Water Plan", style="Heading1")
        + "".join(p(f"Paragraph {n} on the pumping stations of the district.") for n in range(20))
        + sect(("header", "default", "h1"), ("footer", "default", "f1"))
        + "".join(p(f"Paragraph {n} on the pumping stations of the district.") for n in range(20, 40))
        + sect(("header", "default", "h2"), last=True)
    )
    return docx(tmp_path / "plan.docx", body, parts)


def test_ingest_keeps_the_header_once_and_out_of_heading_paths(tmp_path):
    (result,) = doctwill.ingest(two_part_plan(tmp_path), chunk_size=120)
    texts = [c["text"] for c in result.chunks]
    assert len(texts) > 3
    for words in ("Unclassified", "Document 4412-B", "Annex to the plan"):
        assert sum(words in t for t in texts) == 1, words
    for chunk in result.chunks:
        assert not any("Unclassified" in c or "4412-B" in c or "Annex" in c for c in chunk["context"])
        if "Paragraph" in chunk["text"]:
            assert chunk["context"] == ["Water Plan"]


def test_a_document_whose_body_has_no_text_says_so(tmp_path):
    parts = {"h1": ("header", p("Alder Surveying Ltd")), "f1": ("footer", p("Registered in York"))}
    body = p() + sect(("header", "default", "h1"), ("footer", "default", "f1"), last=True)
    doc = doctwill.load(docx(tmp_path / "letterhead.docx", body, parts))
    assert doc.content == "Alder Surveying Ltd\n\nRegistered in York"
    assert doc.warnings == ["The body of the document has no text, only its headers and footers."]


def test_a_damaged_header_costs_only_itself(tmp_path):
    parts = {"h1": ("header", "<w:p><w:r><w:t>broken"), "f1": ("footer", p("Registered in York"))}
    body = p("Body text.") + sect(("header", "default", "h1"), ("footer", "default", "f1"), last=True)
    doc = doctwill.load(docx(tmp_path / "damaged.docx", body, parts))
    assert doc.content.endswith("Body text.\n\nRegistered in York")


def test_many_sections_that_share_a_header_read_it_once_in_bounded_time(tmp_path):
    sections = 3000
    body = "".join(
        p(f"Body {n}.") + sect(("header", "default", "h1"), ("footer", "default", "f1"))
        for n in range(sections)
    )
    body += p("End.") + sect(last=True)
    parts = {"h1": ("header", p("Shared running header")), "f1": ("footer", p("Shared running footer"))}
    path = docx(tmp_path / "many.docx", body, parts)
    start = time.perf_counter()
    doc = doctwill.load(path)
    assert time.perf_counter() - start < 30
    assert doc.content.count("Shared running header") == 1 and doc.content.count("Shared running footer") == 1
    assert doc.content.count("Body ") == sections


def test_a_field_whose_instruction_stands_in_many_pieces_is_read_in_linear_time(tmp_path):
    # 60,000 pieces of an instruction: the name of no field that Word knows.
    pieces = "<w:r><w:instrText>PAGEPAGE</w:instrText></w:r>" * 60_000
    runs = (
        run("Plan 2025, ")
        + '<w:r><w:fldChar w:fldCharType="begin"/></w:r>'
        + pieces
        + '<w:r><w:fldChar w:fldCharType="separate"/></w:r>'
        + run("4")
        + '<w:r><w:fldChar w:fldCharType="end"/></w:r>'
    )
    parts = {"f1": ("footer", p(runs=runs))}
    body = p("Body text.") + sect(("footer", "default", "f1"), last=True)
    path = docx(tmp_path / "pieces.docx", body, parts)
    start = time.perf_counter()
    doc = doctwill.load(path)
    # The unit test of the module checks the size of what is kept of each instruction.
    assert time.perf_counter() - start < 5
    assert doc.content == "Body text.\n\nPlan 2025, 4"


def test_pictures_of_a_header_come_with_their_place(tmp_path):
    parts = {"h1": ("header", p(runs=drawing("pic1", 1)))}
    links = f'<Relationship Id="pic1" Type="{REL}image" Target="media/logo.png"/>'
    body = p("Body text.") + sect(("header", "default", "h1"), last=True)
    path = docx(tmp_path / "logo.docx", body, parts, media={"logo.png": png()}, part_rels={"h1": links})
    doc = doctwill.load(path, extract_images=True)
    (image,) = doc.images
    assert image["source"] == {"type": "header", "section": 1}
    assert base64.b64decode(image["data"])[:8] == b"\x89PNG\r\n\x1a\n"


def test_native_passages_read_each_margin_once_and_keep_the_heading_path(tmp_path):
    doc = doctwill.load(two_part_plan(tmp_path))
    passages = doc.passages(200)
    texts = [c["text"] for c in passages]
    assert len(texts) > 4
    for words in ("Unclassified", "Document 4412-B", "Annex to the plan"):
        assert sum(words in t for t in texts) == 1, words
    # The second header stands where its section begins, in the flow of the body,
    # and the body after it keeps its heading.
    assert texts.index(next(t for t in texts if "Annex" in t)) > 0
    for passage in passages:
        assert not any("Unclassified" in h or "Annex" in h for h in passage["headings"])
        if "Paragraph 3" in passage["text"] or "Paragraph 2" in passage["text"]:
            assert passage["headings"] == ["Water Plan"], passage


class Logo:
    provider = "stand-in"
    model = "logo"
    markdown = False

    def recognize(self, picture, neighbors):
        return {"text": "Alder Surveying", "confidence": 95.0}


def test_the_reading_of_a_header_picture_fits_the_published_schema(tmp_path):
    etree = pytest.importorskip("lxml.etree")
    root = Path(__file__).resolve().parents[3]
    schema = etree.XMLSchema(etree.parse(str(root / "docs" / "convert.xsd")))
    parts = {"h1": ("header", p(runs=drawing("pic1", 1)))}
    links = f'<Relationship Id="pic1" Type="{REL}image" Target="media/logo.png"/>'
    body = p("Body text.") + sect(("header", "default", "h1"), last=True)
    path = docx(tmp_path / "logo.docx", body, parts, media={"logo.png": png()}, part_rels={"h1": links})
    xml = etree.fromstring(doctwill.convert(path, to="xml", ocr=Logo()).encode())
    assert schema.validate(xml), schema.error_log.last_error
    assert xml.find(".//reading/source").attrib == {"type": "header", "section": "1"}


def test_positional_tabs_separate_columns_in_headers_footers_and_body(tmp_path):
    ptab = '<w:r><w:ptab w:relativeTo="margin" w:alignment="center" w:leader="none"/></w:r>'
    footer = p(runs=run("Footer Left") + ptab + run("Footer Middle") + ptab + run("Footer Right"))
    body = p(runs=run("Col A") + ptab + run("Col B")) + sect(("footer", "default", "f1"), last=True)
    doc = doctwill.load(docx(tmp_path / "ptab.docx", body, {"f1": ("footer", footer)}))
    assert doc.content == "Col A\tCol B\n\nFooter Left\tFooter Middle\tFooter Right"
