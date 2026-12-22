"""The title of a slide."""

from test_office_text import read, replaced, shape
from test_slide_sight import slides

# Left, top, width and height in thousands of EMU, on a slide of 9144 by 6858.
HEAD, BODY = (500, 300, 8000, 700), (500, 2000, 8000, 3500)


def line(words, size=1800, more="", inside=""):
    return f'<a:p><a:r><a:rPr sz="{size}" {more}>{inside}</a:rPr><a:t>{words}</a:t></a:r></a:p>'


def text(place, *lines, number=2, **more):
    return shape("", place, paragraphs="".join(lines), **more).replace('id="2"', f'id="{number}"')


GREW = text(BODY, line("Sales grew by a tenth."), line("Costs fell."))


def linked(data, address):
    link = f'<Relationship Id="web" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{address}" TargetMode="External"/>'
    part = "ppt/slides/_rels/slide1.xml.rels"
    return replaced(data, part, lambda xml: xml.replace("</Relationships>", f"{link}</Relationships>"))


def test_a_title_keeps_its_links():
    click = '<a:hlinkClick r:id="web"/>'
    head = text(HEAD, line("Results", 2800, inside=click), kind="title")
    doc = read(linked(slides(head + GREW), "https://example.org/a"), "a.pptx")
    assert doc.content.splitlines()[0] == "## [Results](https://example.org/a)"
    # A link goes on in the next line, and the rest of the title is plain.
    parts = line("Results", 2800, inside=click), line("of the year", 2800, inside=click), line("2026", 2800)
    doc = read(linked(slides(text(HEAD, *parts, kind="title")), "https://example.org/a"), "a.pptx")
    assert doc.content == "## [Results of the year](https://example.org/a) 2026"


def test_the_address_of_a_title_with_many_links_is_written_a_few_times():
    click = '<a:hlinkClick r:id="web"/>'
    run = "<a:r><a:rPr{0}>{1}</a:rPr><a:t>word </a:t></a:r>"
    runs = "".join(run.format("", click) + run.format(' baseline="30000"', "") for _ in range(2000))
    data = slides(text(HEAD, f"<a:p>{runs}</a:p>", kind="title"))
    doc = read(linked(data, "https://example.org/" + "a" * 2000), "a.pptx")
    assert 1 <= doc.content.count("example.org") <= 8 and len(doc.content) < 100_000
