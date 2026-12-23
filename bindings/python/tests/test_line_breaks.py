"""A line break of a document is a line break of the page too, and an element in XML. Where the end of a line only wraps the text
of a file, as in Markdown, it stays the end of a line."""

from pathlib import Path

import doctwill
import pytest
from test_ocr_objects import opendocument
from test_office_text import paragraph, run, word
from test_plain_passages import named

BREAK = "<w:r><w:br/></w:r>"
FILES = {
    "break.docx": lambda: word(f"<w:p>{run('Kind regards')}{BREAK}{run('Eva')}</w:p>"),
    "break.odt": lambda: opendocument("odt", "<text:p>Kind regards<text:line-break/>Eva</text:p>"),
    "break.rtf": lambda: rb"{\rtf1\ansi Kind regards\line Eva\par}",
    "break.html": lambda: b"<p>Kind regards<br>Eva</p>",
    "break.eml": lambda: b"From: a@example.org\r\nContent-Type: text/plain\r\n\r\nKind regards\r\nEva\r\n",
    "break.txt": lambda: b"Kind regards\nEva\n",
    "windows.txt": lambda: b"Kind regards\r\nEva\r\n",
    "blanks.md": lambda: b"Kind regards  \nEva\n",
    "backslash.md": lambda: b"Kind regards\\\nEva\n",
}


def shown(name, data, to):
    page = doctwill.convert(named(name, data), to=to)
    return page.split("<body>")[1] if to == "html" else page


@pytest.mark.parametrize("name", FILES)
def test_a_line_break_is_an_element(name):
    data = FILES[name]()
    assert "<p>Kind regards<br>\nEva</p>" in shown(name, data, "html")
    assert "<p>Kind regards<br/>\nEva</p>" in shown(name, data, "xml")
    assert "Kind regards\nEva\n" in shown(name, data, "text")


@pytest.mark.parametrize(
    "name, data",
    [
        ("wrap.md", b"The first line\ngoes on.\n"),
        ("wrap.xml", b"<article><para>The first line\ngoes on.</para></article>"),
    ],
)
def test_a_line_that_was_full_goes_on(name, data):
    for to in ("html", "xml"):
        page = shown(name, data, to)
        assert "The first line\ngoes on." in page and "<br" not in page


def test_marks_go_on_over_a_line_break():
    page = b"<p>So <b>it<br>is</b></p><ul><li>one<br>two</li><li><i>three<br>four</i></li></ul>"
    html = shown("marks.html", page, "html")
    assert "<p>So <strong>it<br>\nis</strong></p>" in html
    assert "<li>one<br>\ntwo</li>\n<li><em>three<br>\nfour</em></li>" in html
    assert "*" not in html
    assert "- one\n  two\n- three\n  four\n" in shown("marks.html", page, "text")


def test_a_cell_has_its_line_breaks():
    etree = pytest.importorskip("lxml.etree")
    cell = f"<w:tc><w:tcPr><w:tcW w:w='2000'/></w:tcPr><w:p>{run('Unit')}{BREAK}{run('price')}</w:p></w:tc>"
    data = word(f"{paragraph(run('Costs'))}<w:tbl><w:tr>{cell}{cell}</w:tr><w:tr>{cell}{cell}</w:tr></w:tbl>")
    assert "<td>Unit<br>\nprice</td>" in shown("cell.docx", data, "html")
    xml = shown("cell.docx", data, "xml")
    assert '<cell column="2">Unit<br/>\nprice</cell>' in xml
    assert "Unit price\tUnit price\n" in shown("cell.docx", data, "text")
    schema = etree.XMLSchema(etree.parse(str(Path(__file__).resolve().parents[3] / "docs" / "convert.xsd")))
    schema.assertValid(etree.fromstring(xml.encode()))
