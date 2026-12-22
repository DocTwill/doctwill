"""Office parts are free to choose a prefix for each namespace, independently of one another."""

import io
import zipfile
from xml.etree import ElementTree as ET

import doctwill
import pytest
from doctwill._deck import Presentation
from test_hidden_pictures import one_cell
from test_office_text import (
    OFFICE,
    WORD,
    deck,
    level,
    listed,
    numbering,
    paragraph,
    reference,
    run,
    shape,
    table,
    word,
)
from test_passage_parity import check, diagram, slide_chart
from test_sheet_shapes import book, box
from test_word_margins import docx, field, p, sect
from test_word_margins import run as margin_run


def aliases(package, strict=False, part=None):
    """Round-trip XML through an editor that chooses ns0, ns1 etc."""
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(package)) as src, zipfile.ZipFile(out, "w") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name.endswith((".xml", ".rels")) and (part is None or part == name):
                if strict:
                    for kind in (
                        "wordprocessingml",
                        "officeDocument",
                        "presentationml",
                        "drawingml",
                        "spreadsheetml",
                    ):
                        data = data.replace(
                            f"http://schemas.openxmlformats.org/{kind}/2006/".encode(),
                            f"http://purl.oclc.org/ooxml/{kind}/".encode(),
                        )
                data = ET.tostring(ET.fromstring(data), encoding="utf-8")
            dst.writestr(name, data)
    return out.getvalue()


@pytest.mark.parametrize("strict", [False, True])
def test_word_links_merged_cells_list_styles_and_notes(strict):
    text = (
        paragraph('<w:hyperlink r:id="manual">' + run("Instructions") + "</w:hyperlink>")
        + listed("Install")
        + paragraph(run("Keep w:val and q:id", '<w:b w:val="0"/>') + reference("footnote", 5))
        + table(
            ['<w:tcPr><w:vMerge w:val="restart"/></w:tcPr>' + paragraph("Group A"), paragraph("10")],
            ["<w:tcPr><w:vMerge/></w:tcPr>" + paragraph(""), paragraph("20")],
            ['<w:tcPr><w:vMerge w:val="restart"/></w:tcPr>' + paragraph("Group B"), paragraph("30")],
        )
        + paragraph(run("HIDDEN", "<w:vanish/>"))
    )
    source = word(
        text,
        links=[("manual", "https://example.org/guide")],
        numbering=numbering(level(0, "%1.", start=7)),
        footnotes='<w:footnote w:id="5">' + paragraph("For indoor use") + "</w:footnote>",
    )
    expected = doctwill.load_bytes("a.docx", source).content
    for phrase in ("example.org/guide", "7. Install", "Group B", "For indoor use", "w:val and q:id"):
        assert phrase in expected
    assert "HIDDEN" not in expected
    assert doctwill.load_bytes("a.docx", aliases(source, strict)).content == expected


@pytest.mark.parametrize("part", [None, "word/document.xml", "word/styles.xml", "word/top.xml"])
def test_the_prefix_of_one_part_says_nothing_about_another(tmp_path, part):
    source = docx(
        tmp_path / "sample.docx",
        p("Body", "Heading1")
        + sect(("header", "default", "top"), ("footer", "default", "bottom"), last=True),
        {"top": ("header", p("Morning", "Title")), "bottom": ("footer", p("Evening"))},
    )
    original = doctwill.load(source)
    assert "Morning" in original.content and "Evening" in original.content
    new = doctwill.load_bytes("b.docx", aliases(source.read_bytes(), part=part))
    assert new.content == original.content
    assert new.blocks == original.blocks


@pytest.mark.parametrize("instruction", ["&#x50;&#65;GE", "<![CDATA[PAGE]]>", "P<![CDATA[A]]>&#71;E"])
def test_page_fields_use_the_decoded_name(tmp_path, instruction):
    line = p(
        runs=margin_run("Revision 2025 ") + field(instruction, "83") + field("PAGE<![CDATA[REF]]> a", "67")
    )
    path = docx(
        tmp_path / "fields.docx",
        p("Title") + sect(("footer", "default", "end"), last=True),
        {"end": ("footer", line)},
    )
    text = doctwill.load(path).content
    assert "Revision 2025" in text and "83" not in text and "67" in text


def test_rebinding_is_local_and_does_not_change_literal_text():
    link = '<w:hyperlink xmlns:r="urn:other" r:id="unused" xmlns:q="{}" q:id="manual">{}</w:hyperlink>'
    body = paragraph(link.format(OFFICE, run("q:id"))) + paragraph(
        '<w:hyperlink r:id="manual">' + run("Next") + "</w:hyperlink>"
    )
    links = [("manual", "https://example.org/right"), ("unused", "https://example.org/wrong")]
    source = word(body + f'<other:p xmlns:other="{WORD}">{run("Embedded")}</other:p>', links=links)
    text = doctwill.load_bytes("a.docx", source).content
    assert "q:id" in text and "Embedded" in text
    assert text.count("example.org/right") == 2 and "example.org/wrong" not in text


@pytest.mark.parametrize("strict", [False, True])
def test_slide_and_diagram_references_share_their_order_and_text(tmp_path, strict):
    data = diagram()
    expected = doctwill.load_bytes("a.pptx", data).content
    path = tmp_path / "b.pptx"
    path.write_bytes(aliases(data, strict))
    assert len(list(Presentation(str(path)).slides)) == 1
    assert doctwill.load(path).content == expected
    check(path, ["Kühlung", "Vorlauf", "Pumpe", "入口", "7501"], ["Orphan"])


@pytest.mark.parametrize("strict", [False, True])
def test_sheet_and_drawing_references(tmp_path, strict):
    data = book([one_cell(0, 0, box("Shaft")), one_cell(2, 2, box("HIDDEN", hide="1"))])
    path = tmp_path / "b.xlsx"
    path.write_bytes(aliases(data, strict))
    expected = doctwill.load_bytes("a.xlsx", data).content
    assert "Shaft" in expected and "HIDDEN" not in expected
    assert doctwill.load(path).content == expected
    check(path, ["Shaft", "Pump"], ["HIDDEN"])


@pytest.mark.parametrize("strict", [False, True])
def test_chart_title_series_and_notes_survive_a_round_trip(tmp_path, strict):
    data = slide_chart()
    expected = doctwill.load_bytes("a.pptx", data).content
    assert "Preise" in expected and "Sales" in expected and "SpeakerOnly" not in expected
    path = tmp_path / "b.pptx"
    path.write_bytes(aliases(data, strict))
    assert doctwill.load(path).content == expected
    [item] = doctwill.ingest(path)
    assert any("Notes\nSpeakerOnly" in packet["text"] for packet in item.chunks)


def test_order_uses_the_relationship_not_the_number_in_the_part_name():
    data = deck(shape("First"), shape("Second"))
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as src, zipfile.ZipFile(out, "w") as dst:
        for name in src.namelist():
            content = src.read(name)
            if name == "ppt/presentation.xml":
                content = (
                    content.replace(b'"s1"', b'"tmp"').replace(b'"s2"', b'"s1"').replace(b'"tmp"', b'"s2"')
                )
            dst.writestr(name, content)
    doc = doctwill.load_bytes("b.pptx", aliases(out.getvalue(), part="ppt/presentation.xml"))
    assert doc.content.index("Second") < doc.content.index("First")


@pytest.mark.parametrize("folder", ["slideLayouts", "slideMasters"])
def test_a_link_in_fixed_text_of_a_layout_or_master(folder):
    address = "https://example.org/documentation"
    line = '<a:p><a:r><a:rPr><a:hlinkClick r:id="manual"/></a:rPr><a:t>Guide</a:t></a:r></a:p>'
    source = deck(shape("Title"), master=shape("", paragraphs=line))
    out = io.BytesIO()
    location = "ppt/" + folder + "/" + folder[:-1] + "1.xml"
    rels = location.replace(folder + "/", folder + "/_rels/") + ".rels"
    relation = (
        f'<Relationship Id="manual" Type="{OFFICE}/hyperlink" Target="{address}" TargetMode="External"/>'
    )
    with zipfile.ZipFile(io.BytesIO(source)) as src, zipfile.ZipFile(out, "w") as dst:
        for name in [*src.namelist(), *([] if rels in src.namelist() else [rels])]:
            if name == rels:
                contents = (
                    src.read(name)
                    if name in src.namelist()
                    else b'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>'
                )
                contents = contents.replace(b"</Relationships>", relation.encode() + b"</Relationships>")
            elif folder == "slideLayouts" and name == location:
                contents = src.read(name).replace(
                    b"</p:spTree>", shape("", paragraphs=line).encode() + b"</p:spTree>"
                )
            else:
                contents = src.read(name)
            dst.writestr(name, contents)
    expected = doctwill.load_bytes("a.pptx", out.getvalue()).content
    assert address in expected
    assert doctwill.load_bytes("b.pptx", aliases(out.getvalue(), part=location)).content == expected


@pytest.mark.parametrize("uri", [OFFICE, "http://purl.oclc.org/ooxml/officeDocument/relationships"])
def test_relationship_id_is_not_an_extension_with_the_same_local_name(uri):
    from doctwill._native import SheetReader
    from doctwill.workbook.model import WorkbookLimits
    from doctwill.workbook.package import Clock, walk_xml

    xml = (
        f'<worksheet xmlns:rel="{uri}" xmlns:x="urn:vendor/relationships">'
        '<sheetData/><drawing x:id="trap" rel:id="picture"/>'
        '<hyperlink ref="A1" rel:id="manual" x:id="other"/></worksheet>'
    ).encode()
    stream = io.BytesIO(xml)
    _, notes, _ = SheetReader(stream.read, 16384, 1024).batch()
    assert [attrs["r:id"] for name, attrs in notes] == ["picture", "manual"]
    found = []
    walk_xml(io.BytesIO(xml), "part", Clock(WorkbookLimits()), lambda _, a: found.append(a.get("r:id")))
    assert found == [None, None, "picture", "manual"]


def test_word_and_powerpoint_templates_macros_and_slideshows(tmp_path):
    from pathlib import Path

    from test_hidden_pictures import compound_file, padded, ppt_slide

    w_src = word(paragraph(run("WordTemplateBody")))
    p_src = deck(shape("SlideShowBody"))

    def relocate(raw, old_main, new_main, old_ct, new_ct):
        out = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(raw)) as src, zipfile.ZipFile(out, "w") as dst:
            for name in src.namelist():
                data = src.read(name)
                if name == "_rels/.rels":
                    data = data.replace(old_main.encode(), new_main.encode())
                elif name == "[Content_Types].xml":
                    data = data.replace(f"/{old_main}".encode(), f"/{new_main}".encode()).replace(
                        old_ct.encode(), new_ct.encode()
                    )
                elif name == old_main:
                    name = new_main
                elif name == old_main.replace("/", "/_rels/", 1) + ".rels":
                    name = new_main.replace("/", "/_rels/", 1) + ".rels"
                dst.writestr(name, data)
        return out.getvalue()

    w_ct = "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
    p_ct = "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"
    ooxml_cases = [
        (
            "a.docm",
            w_src,
            "word/document.xml",
            "word/doc2.xml",
            w_ct,
            "application/vnd.ms-word.document.macroEnabled.main+xml",
            "WordTemplateBody",
        ),
        (
            "b.dotx",
            w_src,
            "word/document.xml",
            "word/doc2.xml",
            w_ct,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml",
            "WordTemplateBody",
        ),
        (
            "c.dotm",
            w_src,
            "word/document.xml",
            "word/doc2.xml",
            w_ct,
            "application/vnd.ms-word.template.macroEnabledTemplate.main+xml",
            "WordTemplateBody",
        ),
        (
            "d.pptm",
            p_src,
            "ppt/presentation.xml",
            "ppt/pres2.xml",
            p_ct,
            "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml",
            "SlideShowBody",
        ),
        (
            "e.potx",
            p_src,
            "ppt/presentation.xml",
            "ppt/pres2.xml",
            p_ct,
            "application/vnd.openxmlformats-officedocument.presentationml.template.main+xml",
            "SlideShowBody",
        ),
        (
            "f.potm",
            p_src,
            "ppt/presentation.xml",
            "ppt/pres2.xml",
            p_ct,
            "application/vnd.ms-powerpoint.template.macroEnabled.main+xml",
            "SlideShowBody",
        ),
        (
            "g.ppsx",
            p_src,
            "ppt/presentation.xml",
            "ppt/pres2.xml",
            p_ct,
            "application/vnd.openxmlformats-officedocument.presentationml.slideshow.main+xml",
            "SlideShowBody",
        ),
        (
            "h.ppsm",
            p_src,
            "ppt/presentation.xml",
            "ppt/pres2.xml",
            p_ct,
            "application/vnd.ms-powerpoint.slideshow.macroEnabled.main+xml",
            "SlideShowBody",
        ),
    ]
    for fname, raw, old_m, new_m, old_ct, new_ct, expected in ooxml_cases:
        relocated = relocate(raw, old_m, new_m, old_ct, new_ct)
        (tmp_path / fname).write_bytes(relocated)
        doc = doctwill.load(tmp_path / fname)
        assert expected in doc.content and not doc.warnings

    # Legacy PowerPoint template (.pot) discovered in folder batch ingest.
    pot_bytes = compound_file({"PowerPoint Document": padded(ppt_slide("LegacyPotTitle"))})
    (tmp_path / "i.pot").write_bytes(pot_bytes)

    items = doctwill.ingest(tmp_path)
    names = sorted(Path(item.path).name for item in items)
    assert names == ["a.docm", "b.dotx", "c.dotm", "d.pptm", "e.potx", "f.potm", "g.ppsx", "h.ppsm", "i.pot"]
    assert all(item.status == "ok" for item in items)
