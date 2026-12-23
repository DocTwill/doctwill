"""The title of a slide whose author wrote it into a plain text box, and the lines below a title in its box."""

import doctwill
import pytest
from test_office_text import group, picture, read, replaced, shape
from test_slide_sight import FILL, frame, slides

# Left, top, width and height in thousands of EMU, on a slide of 9144 by 6858.
HEAD, BODY = (500, 300, 8000, 700), (500, 2000, 8000, 3500)
LEFT, RIGHT = (500, 300, 3800, 700), (4900, 300, 3800, 700)


def line(words, size=1800, more="", inside=""):
    return f'<a:p><a:r><a:rPr sz="{size}" {more}>{inside}</a:rPr><a:t>{words}</a:t></a:r></a:p>'


def text(place, *lines, number=2, **more):
    return shape("", place, paragraphs="".join(lines), **more).replace('id="2"', f'id="{number}"')


def content(*shapes, **more):
    return [line for line in read(slides("".join(shapes), **more), "a.pptx").content.splitlines() if line]


GREW = text(BODY, line("Sales grew by a tenth."), line("Costs fell."))
SAID = ["Sales grew by a tenth.", "Costs fell."]
TITLES = {
    "the largest letters": text(HEAD, line("Results", 2800)),
    "bold where the others are not": text(HEAD, line("Results", 1800, 'b="1"')),
    "two lines alike": text(HEAD, line("Results", 2800), line("of the year", 2800)),
    "a member of a group": group(text(HEAD, line("Results", 2800))),
    "a frame that is mirrored": text(HEAD, line("Results", 2800)).replace("<a:xfrm>", '<a:xfrm flipH="1">'),
    "below other text and much larger": text((500, 0, 8000, 250), line("Yearly meeting", 1000), number=9)
    + text(HEAD, line("Results", 2800)),
}


@pytest.mark.parametrize("case", sorted(TITLES))
def test_a_plain_text_box_that_looks_like_the_title(case):
    title = "## Results of the year" if "two lines" in case else "## Results"
    above = ["Yearly meeting"] if "other text" in case else []
    # Whether it is drawn first or last.
    for shapes in (GREW + TITLES[case], TITLES[case] + GREW):
        assert content(shapes) == [title, *above, *SAID]


OTHERS = {
    "letters as large as the others": text(HEAD, line("Results")),
    "smaller letters": text(HEAD, line("Results", 1400, 'b="1"')),
    "heads of two columns": text(LEFT, line("Sales", 2800)) + text(RIGHT, line("Costs", 2800)),
    "a number": text(HEAD, line("2026", 2800)),
    "an address": text(HEAD, line("www.example.org", 2800)),
    "a long sentence": text(HEAD, line(" ".join(["results"] * 26), 2800)),
    "in the lower half": text((500, 5800, 8000, 700), line("Results", 2800)),
    "turned": text(HEAD, line("Results", 2800)).replace("<a:xfrm>", '<a:xfrm rot="5400000">'),
    "lines that run down": text(HEAD, line("Results", 2800)).replace(
        "<a:bodyPr/>", '<a:bodyPr vert="vert"/>'
    ),
    "a remark laid on the text": text((900, 2100, 4000, 700), line("Really?", 2800)),
    "below other text and hardly larger": text((500, 0, 8000, 250), line("Meeting", 1000)).replace(
        'sz="1000"', 'sz="2000"'
    )
    + text(HEAD, line("Results", 2800)),
    "points of a list": text(
        HEAD,
        *(
            line(words, 2800).replace("<a:p>", '<a:p><a:pPr><a:buChar char="-"/></a:pPr>')
            for words in ("Sales", "Costs")
        ),
    ),
}


@pytest.mark.parametrize("case", sorted(OTHERS))
def test_a_text_that_nobody_would_call_the_title(case):
    for shapes in (GREW + OTHERS[case], OTHERS[case] + GREW):
        assert not [line for line in content(shapes) if line.startswith("#")]


def test_a_text_alone_on_its_slide_is_the_title_if_somebody_made_it_large():
    assert content(text(BODY, line("Questions?", 4000))) == ["## Questions?"]
    assert content(text(BODY, line("Questions?"))) == ["Questions?"]
    assert content(text(BODY, line("Questions?", 4000)) + picture("A hand")) == [
        "## Questions?",
        "<!-- picture: A hand -->",
    ]


def test_a_placeholder_for_the_title_with_words_is_the_title():
    head, large = shape("Results", HEAD, "title"), text(BODY, line("+10 %  sales", 6000))
    assert content(large, head) == ["## Results", "+10 %  sales"]
    # One without words says nothing.
    assert content(shape("", HEAD, "title"), GREW, text(HEAD, line("Results", 2800))) == ["## Results", *SAID]


def test_letters_take_their_size_from_the_placeholder_and_the_deck():
    # The text of the slide is a placeholder, whose letters the master makes larger than the box above.
    body = shape("\n".join(SAID), BODY, "body")
    head = text(HEAD, line("Results", 2400))
    data = slides(body + head)
    assert "## Results" in read(data, "a.pptx").content

    def style(size):
        styles = f'<p:txStyles><p:bodyStyle><a:lvl1pPr><a:defRPr sz="{size}"/></a:lvl1pPr></p:bodyStyle></p:txStyles>'
        return lambda xml: xml.replace("</p:sldMaster>", f"{styles}</p:sldMaster>")

    master = "ppt/slideMasters/slideMaster1.xml"
    assert "#" not in read(replaced(data, master, style(3200)), "a.pptx").content
    assert "## Results" in read(replaced(data, master, style(2000)), "a.pptx").content

    def usual(xml):
        size = '<p:defaultTextStyle><a:lvl1pPr><a:defRPr sz="3200" b="1"/></a:lvl1pPr></p:defaultTextStyle>'
        return xml.replace("</p:presentation>", f"{size}</p:presentation>")

    plain = slides(GREW + shape("Results", HEAD))
    assert "#" not in read(plain, "a.pptx").content
    assert "## Results" in read(replaced(plain, "ppt/presentation.xml", usual), "a.pptx").content


def test_the_first_lines_of_a_text_can_be_the_title():
    whole = text(BODY, line("Results", 4000), line(""), line(SAID[0]), line(SAID[1], more='b="1"'), number=7)
    above = text((500, 6000, 8000, 500), line("Source: the board"), number=8)
    # What follows in the box stays behind the title, also where the box was drawn last.
    for shapes in (whole + above, above + whole, above + group(whole)):
        doc = read(slides(shapes), "a.pptx")
        lines = [line for line in doc.content.splitlines() if line]
        assert lines == ["## Results", SAID[0], f"**{SAID[1]}**", "Source: the board"]
        assert doc.metadata["block_shapes"] == [7, 7, 7, 8]
    # A bold head over lines that are as large.
    assert content(text(BODY, line("Results", more='b="1"'), line(SAID[0]))) == ["## Results", SAID[0]]
    # Hardly larger is not enough.
    assert content(text(BODY, line("Results", 2000), line(SAID[0]))) == ["Results", SAID[0]]


def test_smaller_lines_in_the_placeholder_of_a_title_are_text():
    title = text(HEAD, line("Results", 4000), line("Board of the year", 2000), kind="ctrTitle")
    assert content(GREW, title) == ["## Results", "Board of the year", *SAID]
    # Lines alike are one title, as before.
    both = text(HEAD, line("Results", 4000), line("of the year", 4000), kind="title")
    assert content(both, GREW) == ["## Results of the year", *SAID]
    # So is a title that ends in larger letters.
    both = text(HEAD, line("Results", 2000), line("of the year", 4000), kind="title")
    assert content(both, GREW) == ["## Results of the year", *SAID]


def broken(*runs, mark="<a:br/>", more=""):
    """One paragraph whose lines end with a break. Each run is its words and the size of its letters."""
    parts = [f'<a:r><a:rPr sz="{size}"/><a:t>{words}</a:t></a:r>' for words, size in runs]
    return f"<a:p>{more}{mark.join(parts)}</a:p>"


@pytest.mark.parametrize("mark", ["<a:br/>", '<a:br><a:rPr lang="en-US" sz="4000"/></a:br>'])
@pytest.mark.parametrize("kind", ["title", ""])
def test_smaller_lines_behind_a_break_in_the_title_are_text(mark, kind):
    def said(*runs, more=""):
        head = text(HEAD, broken(*runs, mark=mark, more=more), kind=kind, number=7)
        doc = read(slides(GREW + head), "a.pptx")
        lines = [line.rstrip() for line in doc.content.splitlines() if line]
        return lines, doc.metadata["block_shapes"]

    # The rest is no point of a list, also where the title is one.
    for more in ("", '<a:pPr><a:buChar char="-"/></a:pPr>'):
        lines, shapes = said(("Results", 4000), ("The board", 2000), ("of the company", 2000), more=more)
        assert lines == ["## Results", "The board", "of the company", *SAID]
        assert shapes == [7, 7, 2, 2]
    # Lines alike, a last one in larger letters, and a sentence that goes on are one title.
    assert said(("Results", 4000), ("Of the year", 4000))[0] == ["## Results Of the year", *SAID]
    assert said(("Part 1", 2000), ("Results", 4000))[0] == ["## Part 1 Results", *SAID]
    assert said(("Results", 4000), ("of the year", 2000))[0] == ["## Results of the year", *SAID]
    # An address begins with a small letter too.
    lines = said(("Results", 4000), ("board@example.org", 2000))[0]
    assert lines == ["## Results", "board@example.org", *SAID]


def run(words, size):
    return f'<a:r><a:rPr sz="{size}"/><a:t>{words}</a:t></a:r>'


@pytest.mark.parametrize("kind", ["title", ""])
def test_a_title_is_not_cut_inside_a_phrase(kind):
    def said(above, below):
        lines = run("The stars ", 4400) + run(above, 2800) + "<a:br/>" + run(below, 2800)
        return content(GREW, text(HEAD, f"<a:p>{lines}</a:p>", kind=kind))

    assert said("Analysis of", "196 young stars") == ["## The stars Analysis of 196 young stars", *SAID]
    # Who wrote it is not part of it.
    assert said("Analysis", "Ada Novak") == ["## The stars Analysis", "Ada Novak", *SAID]


POINT = '<a:buChar char="•"/>'


def test_two_lines_in_a_placeholder_for_text_are_a_title_if_they_show_no_mark():
    def said(*lines, master="<a:buNone/>", own=""):
        lines = [line(words, 4000).replace("<a:p>", f"<a:p><a:pPr>{own}</a:pPr>") for words in lines]
        style = f"<p:txStyles><p:bodyStyle><a:lvl1pPr>{master}</a:lvl1pPr></p:bodyStyle></p:txStyles>"
        data = slides(GREW + text(HEAD, *lines, kind="body", number=7))
        end, part = "</p:sldMaster>", "ppt/slideMasters/slideMaster1.xml"
        doc = read(replaced(data, part, lambda xml: xml.replace(end, style + end)), "a.pptx")
        return [line for line in doc.content.splitlines() if line.startswith("#")]

    two = "National Chapter", "Poland (NC-PL)"
    title = ["## National Chapter Poland (NC-PL)"]
    assert said(*two) == said(*two, master=POINT, own="<a:buNone/>") == title
    # Each line has a mark, or somebody typed one.
    assert said(*two, master=POINT) == said(*two, own=POINT) == []
    assert said("- Sales", "- Costs") == said("1. Sales", "2. Costs") == []
    # More lines are points without a mark, unless they are one sentence.
    assert said("Title", "Author", "Source") == []
    whole = said("A reader", "designed for labs", "that supports your work")
    assert whole == ["## A reader designed for labs that supports your work"]


def test_two_lines_of_text_below_another_line_are_no_title():
    question = text((500, 300, 8000, 500), line("Any questions?", 1500, 'b="1"'))
    thanks = [line(words, 2400) for words in ("Thank you for listening.", "We are happy to answer.")]
    below = (500, 900, 8000, 1200)
    said = content(question, text(below, *thanks, kind="body", number=7))
    assert said == ["**Any questions?**", "Thank you for listening.", "We are happy to answer."]
    # One line is, and so are two in a plain text box.
    assert (
        content(question, text(below, thanks[0], kind="body", number=7))[0] == "## Thank you for listening."
    )
    assert content(question, text(below, *thanks, number=7))[0].startswith("## Thank you for listening. We")


def linked(data, address):
    link = f'<Relationship Id="web" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{address}" TargetMode="External"/>'
    part = "ppt/slides/_rels/slide1.xml.rels"
    return replaced(data, part, lambda xml: xml.replace("</Relationships>", f"{link}</Relationships>"))


def test_a_title_keeps_its_links():
    click = '<a:hlinkClick r:id="web"/>'
    for kind in ("title", ""):
        head = text(HEAD, line("Results", 2800, inside=click), kind=kind)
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


def test_a_title_that_nobody_sees_is_none():
    large = text(HEAD, line("LEAK", 4000), number=5)
    seen = text(HEAD, line("Results", 2800), number=6)
    cover = shape("", HEAD).replace("</p:spPr>", f'<a:prstGeom prst="rect"/>{FILL}</p:spPr>')
    beside = large.replace(frame(HEAD), frame((9500, 300, 8000, 700)))
    hidden = large.replace('hidden="0"', 'hidden="1"')
    for unseen in (large + cover, beside, hidden):
        assert content(unseen, seen, GREW) == ["## Results", *SAID]


def test_the_title_stands_over_the_passages_of_its_slide(tmp_path):
    path = tmp_path / "a.pptx"
    path.write_bytes(
        slides(GREW + text(HEAD, line("Results", 2800)), GREW + text(HEAD, line("Outlook", 2800)))
    )
    [result] = doctwill.ingest(path)
    [passage] = result.chunks
    assert passage["text"].startswith("## Results\nSales grew")
    assert "## Outlook\nSales grew" in passage["text"]
