"""DOCX emphasis combines paragraph and character styles before direct formatting."""

import pytest
from test_office_text import paragraph, read, run, table, word


def style(name, props, parent="", kind="character"):
    base = f'<w:basedOn w:val="{parent}"/>' if parent else ""
    return (
        f'<w:style w:type="{kind}" w:styleId="{name}"><w:name w:val="{name}"/>'
        f"{base}<w:rPr>{props}</w:rPr></w:style>"
    )


PARA = '<w:pStyle w:val="Body"/>'
CHAR = '<w:rStyle w:val="Detail"/>'


@pytest.mark.parametrize(("name", "mark"), [("b", "**"), ("i", "*")])
def test_docx_emphasis_toggles_once_per_style_but_direct_formatting_wins(name, mark):
    flag = f"<w:{name}/>"
    off = f'<w:{name} w:val="0"/>'
    styles = (
        style("Base", flag, kind="paragraph")
        + style("Body", "", "Base", "paragraph")
        + style("Accent", flag)
        + style("Detail", "", "Accent")
    )
    body = paragraph(run("Arrive ") + run("at ", CHAR) + run("the ", CHAR + flag) + run("dock.", off), PARA)
    body += paragraph(run("Then ") + run("return", CHAR))
    doc = read(word(body, styles=styles))
    assert doc.content == f"{mark}Arrive{mark} at {mark}the{mark} dock.\n\nThen {mark}return{mark}"


def test_docx_emphasis_in_a_style_chain_and_bare_runs():
    styles = (
        style("First", "<w:b/><w:i/>", kind="paragraph")
        + style("Body", '<w:b/><w:i w:val="off"/>', "First", "paragraph")
        + style("Accent", "<w:i/>")
        + style("Detail", "<w:i/>", "Accent")
    )
    bare = "<w:r><w:t>Start </w:t></w:r>"
    body = paragraph(bare + run("here", CHAR) + run(" today.", '<w:i w:val="0"/>'), PARA)
    body += paragraph(run("End ", CHAR) + run("there.", '<w:rStyle w:val="Accent"/>'))
    assert read(word(body, styles=styles)).content == "*Start here* today.\n\nEnd *there.*"


def test_docx_emphasis_in_a_link_and_a_cell_leaves_hidden_runs_out():
    styles = style("Body", "<w:b/>", kind="paragraph") + style("Detail", "<w:b/>")
    link = '<w:hyperlink r:id="link">' + run("route", CHAR) + "</w:hyperlink>"
    body = paragraph(run("See ") + link + run(" LEAK", CHAR + "<w:vanish/>"), PARA)
    body += table([paragraph(run("From ") + run("A", CHAR), PARA), paragraph("To B")])
    doc = read(word(body, [("link", "https://example.org/map")], styles=styles))
    assert "**See** [route](https://example.org/map)" in doc.content
    # Table cells show their values without emphasis.
    assert "| From A | To B |" in doc.content and "LEAK" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}


def test_a_direct_off_or_on_does_not_toggle_and_an_old_format_stays_out():
    styles = style("Body", "<w:i/>", kind="paragraph") + style("Detail", "<w:i/>")
    former = "<w:rPrChange><w:rPr><w:i/></w:rPr></w:rPrChange>"
    body = paragraph(
        run("One ", CHAR + former)
        + run("two ", CHAR + '<w:i w:val="1"/>')
        + run("three.", '<w:i w:val="false"/>'),
        PARA,
    )
    body += paragraph(run("Four ") + run("five", CHAR))
    assert read(word(body, styles=styles)).content == "One *two* three.\n\nFour *five*"


def test_docx_switches_use_document_defaults_and_only_active_properties():
    defaults = "<w:docDefaults><w:rPrDefault><w:rPr><w:b/></w:rPr></w:rPrDefault></w:docDefaults>"
    styles = defaults + style("Detail", "<w:b/>")
    body = paragraph(run("Start ") + run("here ", CHAR) + run("today.", '<w:b w:val="0"/>'))
    assert read(word(body, styles=styles)).content == "**Start** here today."
    # A paragraph mark has its own emphasis. It does not change the letters of the paragraph.
    styles = style("Body", "<w:b/>", kind="paragraph") + style("Detail", "")
    styles = styles.replace("<w:rPr><w:b/>", "<w:pPr><w:rPr><w:b/></w:rPr></w:pPr><w:rPr><w:b/>")
    body = paragraph(run("Start ") + run("here", CHAR) + run(" today.", '<w:b w:val="0"/>'), PARA)
    assert read(word(body, styles=styles)).content == "**Start here** today."
