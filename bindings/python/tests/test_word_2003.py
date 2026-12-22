"""Word 2003 stores a document as one XML file, in names of its own. All files here are made up, with the markup
that Word writes."""

import re

import doctwill
import pytest

SPACES = (
    'xmlns:w="http://schemas.microsoft.com/office/word/2003/wordml" '
    'xmlns:wx="http://schemas.microsoft.com/office/word/2003/auxHint" '
    'xmlns:aml="http://schemas.microsoft.com/aml/2001/core" '
    'xmlns:st1="urn:schemas-microsoft-com:office:smarttags" xmlns:own="urn:example:invoice"'
)


def read(body, styles="", name="a.xml"):
    data = f"<w:wordDocument {SPACES}><w:styles>{styles}</w:styles><w:body><wx:sect>{body}</wx:sect></w:body></w:wordDocument>"
    return doctwill.load_bytes(name, data.encode())


def run(text, look=""):
    return f"<w:r><w:rPr>{look}</w:rPr><w:t>{text}</w:t></w:r>"


def paragraph(content, look=""):
    return f"<w:p><w:pPr>{look}</w:pPr>{content if content.startswith('<') else run(content)}</w:p>"


def marked(kind, content, more=""):
    return f'<aml:annotation aml:id="1" w:type="Word.{kind}"{more}><aml:content>{content}</aml:content></aml:annotation>'


def comment(text, look=""):
    mark = marked("Comment", paragraph(text), ' aml:author="Ada"')
    return f"<w:r><w:rPr>{look}</w:rPr>{mark}</w:r>"


def table(*rows):
    cells = ("".join(f"<w:tc>{cell}</w:tc>" for cell in row) for row in rows)
    return "<w:tbl>" + "".join(f"<w:tr>{row}</w:tr>" for row in cells) + "</w:tbl>"


def test_inserted_text_is_text_and_deleted_text_is_not():
    deleted = marked("Deletion", "<w:r><w:delText>LEAK</w:delText></w:r>" + run("LEAK"))
    doc = read(
        paragraph(run("We ship to ") + marked("Insertion", run("Oslo")) + deleted + run("."))
        + marked("Insertion", paragraph("A new paragraph."))
        + table([paragraph(marked("Insertion", run("Bolt"))), marked("Insertion", paragraph("4"))])
    )
    assert doc.content == "We ship to Oslo.\n\nA new paragraph.\n\n| Bolt | 4 |\n| --- | --- |"


def test_a_comment_stands_in_the_run_of_its_mark():
    vanish = "<w:vanish/>"
    doc = read(
        paragraph(run("Due on Monday.") + comment("Which one?"))
        + table([paragraph(run("Bolt") + comment("Which size?")), paragraph("4")])
        + paragraph(run("Last.") + run("LEAK", vanish) + comment("LEAK too", vanish))
    )
    assert doc.content.split("\n\n") == [
        "Due on Monday.",
        "**Comment (Ada):** Which one?",
        "| Bolt | 4 |\n| --- | --- |",
        "**Comment (Ada):** Which size?",
        "Last.",
    ]
    assert doc.metadata["hidden_content"] == {"text": 2}


def test_smart_tags_borders_and_own_xml_only_stand_around_text():
    place = f'<st1:place w:st="on"><st1:City w:st="on">{run("Oslo")}</st1:City></st1:place>'
    rows = table([paragraph("Bolt"), paragraph("4")], [paragraph("Nut"), paragraph("7")])
    rows = re.sub("(<w:tr>.*?</w:tr>)", r"<own:item>\1</own:item>", rows)
    rows = re.sub("(<w:tc>.*?</w:tc>)", r"<own:p>\1</own:p>", rows)
    doc = read(
        f"<wx:pBdrGroup><wx:borders/>{paragraph('Price list')}</wx:pBdrGroup>"
        + f"<own:p>{paragraph(run('We ship to ') + place + run('.'))}{rows}</own:p>"
        + f"<w:tbl><w:tr><w:tc><own:t>{paragraph(place)}</own:t></w:tc></w:tr></w:tbl>"
    )
    assert doc.content == (
        "Price list\n\nWe ship to Oslo.\n\n| Bolt | 4 |\n| --- | --- |\n| Nut | 7 |\n\n| Oslo |\n| --- |"
    )


@pytest.mark.parametrize("name", ["a.xml", "a.doc"])
def test_text_that_a_style_hides_stays_out_unless_the_run_shows_it(name, tmp_path):
    def style(kind, name, vanish="", more=""):
        look = f"<w:rPr>{vanish}</w:rPr>"
        return f'<w:style w:type="{kind}" w:styleId="{name}"{more}><w:name w:val="{name}"/>{look}</w:style>'

    off = '<w:vanish w:val="off"/>'
    styles = (
        style("paragraph", "Secret", "<w:vanish/>", ' w:default="on"')
        + style("paragraph", "Open")
        + style("character", "Hides", "<w:vanish/>")
        + style("character", "Shows", off)
    )
    here = '<w:pStyle w:val="Open"/>'
    body = (
        paragraph(run("SEEN1") + run("LEAK1", '<w:rStyle w:val="Hides"/>'), here)
        + paragraph("LEAK2")
        + paragraph(run("LEAK3", '<w:rStyle w:val="Shows"/>') + run("SEEN2", off))
        + paragraph(run("SEEN3") + comment("LEAK4"), here)
    )
    doc = read(body, styles, name)
    file = tmp_path / name
    file.write_bytes(
        f"<w:wordDocument {SPACES}><w:styles>{styles}</w:styles><w:body>{body}</w:body></w:wordDocument>".encode()
    )
    (result,) = doctwill.ingest(file)
    units = " ".join(text for text, _ in result.records())
    for text in (doc.content, " ".join(c["text"] for c in result.chunks), units):
        assert "LEAK" not in text
        assert all(word in text for word in ("SEEN1", "SEEN2", "SEEN3"))


def test_a_note_holds_all_its_paragraphs_and_the_cells_of_its_table():
    note = f"<w:r><w:footnote>{paragraph('By size:')}{table([paragraph('A'), paragraph('B')])}{paragraph('Net.')}</w:footnote></w:r>"
    doc = read(paragraph(run("Prices.") + note) + paragraph("Next."))
    assert doc.content == "Prices.[^1]\n\n[^1]: By size:  \n    A  \n    B  \n    Net.\n\nNext."


def test_labels_of_lists_and_numbered_headings():
    def label(text, font="Times New Roman"):
        return f'<w:listPr><w:ilvl w:val="0"/><w:ilfo w:val="1"/><wx:t wx:val="{text}"/><wx:font wx:val="{font}"/></w:listPr>'

    head = '<w:pStyle w:val="H"/>'
    styles = '<w:style w:type="paragraph" w:styleId="H"><w:name w:val="heading 2"/></w:style>'
    doc = read(
        paragraph("Scope", head + label("1.2"))
        + paragraph("Plain", head + label("?", "Symbol"))
        + paragraph("Bolt", label("?", "Symbol"))
        + paragraph("Nut", label("ü", "Wingdings"))
        + paragraph("Ring", label("b)")),
        styles,
    )
    assert doc.content.split("\n\n") == ["## 1.2 Scope", "## Plain", "- Bolt", "- Nut", "b) Ring"]


def test_signs_and_a_field_that_a_header_leaves_open():
    begin = '<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r>'
    header = f'<w:sectPr><w:hdr w:type="odd">{paragraph(run("Report") + begin)}</w:hdr></w:sectPr>'
    sign = '<w:r><w:sym w:font="Wingdings" w:char="F0FC"/></w:r>'
    doc = read(paragraph(run("Paid ") + sign) + header)
    assert doc.content == "Report\n\nPaid ✓"


def test_letters_in_a_symbol_font_are_the_signs_that_word_draws():
    def drawn(font, text):
        return f'<w:r><w:rPr><w:rFonts w:ascii="{font}" w:h-ansi="{font}"/></w:rPr><w:t>{text}</w:t></w:r>'

    body = run("5 ") + drawn("Symbol", "m") + run("g, 6 ") + drawn("WP MathA", "\uf046") + drawn("Arial", "g")
    assert read(paragraph(body)).content == "5 μg, 6 µg"
    # No font is called Wingdings2. Word takes another one, which has letters if the file does not say symbols.
    fonts = "".join(
        f'<w:font w:name="{name}"><w:charset w:val="{kind}"/></w:font>'
        for name, kind in [("Wingdings2", "00"), ("Wingdings3", "02"), ("Wingdings 2", "00")]
    )
    body = drawn("Wingdings2", "_ Chair, \uf052 Bed ") + drawn("Wingdings3", "h") + drawn("Wingdings 2", "R")
    data = f"<w:wordDocument {SPACES}><w:fonts>{fonts}</w:fonts><w:body>{paragraph(body)}</w:body></w:wordDocument>"
    shown = doctwill.load_bytes("a.xml", data.encode()).content
    assert shown.replace("\\", "") == "_ Chair, ☑ Bed ↑☑"


def test_signs_of_an_unknown_symbol_font_are_no_letters():
    """The font draws an ornament for the code of a letter, and nobody has listed which."""
    sign = '<w:r><w:sym w:font="{}" w:char="{}"/></w:r>'.format
    fonts = "".join(
        f'<w:font w:name="{name}"><w:charset w:val="{kind}"/></w:font>'
        for name, kind in [("Ornaments", "02"), ("Company Letters", "00")]
    )
    body = paragraph(run("Berg") + sign("Ornaments", "F072") + run(" und Tal ") + sign("Symbol", "F061"))
    body += paragraph(run("Letter ") + sign("Company Letters", "F041") + sign("Ornaments", "F0B7"))
    data = f"<w:wordDocument {SPACES}><w:fonts>{fonts}</w:fonts><w:body><wx:sect>{body}</wx:sect></w:body></w:wordDocument>"
    doc = doctwill.load_bytes("a.xml", data.encode())
    assert doc.content == "Berg und Tal α\n\nLetter A"
    [notice] = [said for said in doc.warnings if "symbol fonts" in said]
    assert "Ornaments" in notice and "Letters" not in notice
