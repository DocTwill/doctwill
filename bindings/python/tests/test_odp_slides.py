"""Slides of OpenDocument: the order in which one reads them, their titles, and the places of their pictures."""

import re
import time

import doctwill
import pytest
from test_opendocument import XLINK, load, p, package

LOOKS = {
    "small": (12, False),
    "text": (18, False),
    "bold": (18, True),
    "head": (28, False),
    "large": (40, False),
}
STYLES = "".join(
    f'<style:style style:name="{name}" style:family="{family}"><style:text-properties fo:font-size="{size}pt" '
    f'fo:font-weight="{"bold" if bold else "normal"}"/></style:style>'
    for name, (size, bold) in LOOKS.items()
    for family in ("text", "paragraph", "graphic", "presentation")
)
STYLES += (
    '<style:style style:name="hushed" style:family="text"><style:text-properties text:display="none"/></style:style>'
    '<style:style style:name="quiet" style:family="paragraph"><style:text-properties text:display="none"/></style:style>'
    '<style:style style:name="raised" style:family="text"><style:text-properties style:text-position="super 58%"/>'
    "</style:style>"
    '<style:style style:name="arabic" style:family="paragraph"><style:paragraph-properties style:writing-mode="rl-tb"/>'
    "</style:style>"
)
COMMON = (
    '<office:automatic-styles><style:page-layout style:name="L"><style:page-layout-properties '
    'fo:page-width="28cm" fo:page-height="21cm"/></style:page-layout></office:automatic-styles>'
    '<office:master-styles><draw:layer-set><draw:layer draw:name="secret" draw:display="none"/></draw:layer-set>'
    '<style:master-page style:name="M" style:page-layout-name="L"/></office:master-styles>'
)
TITLE = ' presentation:class="title"'


def spot(place):
    return " ".join(f'svg:{k}="{v}cm"' for k, v in zip(("x", "y", "width", "height"), place, strict=True))


def box(text, place, look="text", more=""):
    """A text box. Its letters look like this if they say nothing themselves."""
    text = text if text.startswith("<") else p(text)
    frame = f'<draw:frame draw:style-name="{look}" {spot(place)}{more}>'
    return f"{frame}<draw:text-box>{text}</draw:text-box></draw:frame>"


def picture(name, place, more="", inside=""):
    href = f'{XLINK} xlink:href="Pictures/{name}"'
    return f"<draw:frame {spot(place)}{more}><draw:image {href}/>{inside}</draw:frame>"


def span(text, look):
    return f'<text:span text:style-name="{look}">{text}</text:span>'


def group(*shapes, more=""):
    return f"<draw:g{more}>{''.join(shapes)}</draw:g>"


def deck(*slides, more=""):
    return "".join(
        f'<draw:page draw:master-page-name="M"{more}>{"".join(shapes)}</draw:page>' for shapes in slides
    )


def read(*slides):
    return load("odp", deck(*slides), STYLES, COMMON)


def said(doc, kind=""):
    """The blocks of a deck, or those of a kind, without the marks of a heading."""
    raw = doc.content.encode()
    own = [raw[b["start"] : b["end"]].decode() for b in doc.blocks if not kind or b["kind"] == kind]
    return [text.removeprefix("## ") for text in own]


def lines(*shapes):
    return said(read(shapes))


HEAD, LEFT, RIGHT = (2, 1, 24, 2), (2, 5, 11, 3), (15, 5, 11, 3)
BELOW = [(2, 9, 11, 3), (15, 9, 11, 3)]


def test_a_slide_is_read_by_place_where_the_drawn_order_contradicts_it():
    shapes = [
        box("Right one", RIGHT),
        box("Left two", BELOW[0]),
        box("Right two", BELOW[1]),
        box("Left one", LEFT),
        box("Results", HEAD, "large", TITLE),
    ]
    told = ["Results", "Left one", "Left two", "Right one", "Right two"]
    assert lines(*shapes) == told
    # The parts of a group come together, and each of them by its place.
    inner = group(box("Right one", RIGHT), group(box("Left two", BELOW[0]), box("Left one", LEFT)))
    assert lines(inner, box("Results", HEAD, "large", TITLE)) == ["Results", *told[1:4]]
    # A link around a drawing has no place of its own.
    link = f'<draw:a {XLINK} xlink:href="https://example.org/">{box("Left one", LEFT)}</draw:a>'
    assert lines(box("Left two", BELOW[0]), link) == ["Left one", "Left two"]


def test_the_drawn_order_stands_where_the_places_agree():
    rows = [box("One", LEFT), box("Two", RIGHT), box("Three", BELOW[0]), box("Four", BELOW[1])]
    assert lines(*rows) == ["One", "Two", "Three", "Four"]
    columns = [rows[0], rows[2], rows[1], rows[3]]
    assert lines(*columns) == ["One", "Three", "Two", "Four"]
    # Nobody knows where a shape without a place stands. It stays behind the one before it.
    bare = "<draw:frame><draw:text-box><text:p>Bare</text:p></draw:text-box></draw:frame>"
    assert lines(rows[2], bare, rows[0]) == ["One", "Three", "Bare"]


@pytest.mark.parametrize(
    "steps",
    [
        # As LibreOffice writes it, and as PowerPoint does: around the corner, and around the middle.
        "rotate (1.5707963267949) translate (3cm 15cm)",
        "translate(-5cm -1cm) rotate(1.5707963267949) translate(4cm 10cm)",
    ],
)
def test_a_turned_shape_stands_where_one_sees_it(steps):
    turned = (
        f'<draw:frame draw:style-name="head" svg:width="10cm" svg:height="2cm" draw:transform="{steps}">'
        "<draw:text-box><text:p>Up the side</text:p></draw:text-box></draw:frame>"
    )
    text = [box("Below", (8, 12, 18, 3)), box("Beside", (8, 6, 18, 3))]
    doc = read([*text, turned])
    assert said(doc) == ["Up the side", "Beside", "Below"]
    # A line that runs up the slide is no title.
    assert said(doc, "heading") == []


def test_a_slide_in_arabic_is_read_from_the_right():
    text = '<text:p text:style-name="arabic">{}</text:p>'
    one, two, three = "العمود الأول", "العمود الثاني", "السطر الأخير"
    shapes = [
        box(text.format(two), LEFT),
        box(text.format(three), (2, 12, 24, 2)),
        box(text.format(one), RIGHT),
    ]
    assert lines(*shapes) == [one, two, three]


def heads(*shapes):
    doc = read(shapes)
    assert {b["level"] for b in doc.blocks if b["kind"] == "heading"} <= {2}
    return said(doc, "heading")


def test_the_text_that_looks_like_a_title_is_the_title():
    body = box("Sales grew in all regions", LEFT)
    assert heads(body, box("Results", HEAD, "head")) == ["Results"]
    assert heads(body, box("Results", HEAD, "bold")) == ["Results"]
    assert heads(body, box(p(span("Results", "head")), HEAD)) == ["Results"]
    assert heads(body, group(box("Results", HEAD, "head"))) == ["Results"]
    # It comes first, wherever the file has it.
    assert lines(body, group(box("Results", HEAD, "head")))[0] == "Results"
    # Letters like all others, two that are alike, and a line below the middle are none.
    assert heads(body, box("Results", HEAD)) == []
    assert heads(box("Costs", LEFT, "head"), box("Sales", RIGHT, "head"), box("Sums", BELOW[0])) == []
    assert heads(body, box("Results", (2, 14, 24, 2), "head")) == []
    # A placeholder says it for certain.
    assert heads(box("Large", LEFT, "large"), box("Results", HEAD, "text", TITLE)) == ["Results"]


def test_a_text_under_a_picture_is_no_title():
    shapes = [box("Results", HEAD, "head"), box("Sales grew", BELOW[0])]
    photo = picture("a.png", (0, 0, 28, 8))
    assert heads(photo, *shapes) == ["Results"]
    assert heads(*shapes, photo) == []


@pytest.mark.parametrize("kind", [TITLE, ""])
def test_smaller_lines_below_a_title_are_text(kind):
    body = box("Sales grew", LEFT)
    whole = p(span("Results", "large")) + p(span("of the second year", "large"))
    assert heads(body, box(whole, HEAD, more=kind)) == ["Results of the second year"]
    parted = p(span("Results", "large")) + p(span("Ada Novak", "text")) + p(span("2026", "text"))
    assert lines(body, box(parted, HEAD, more=kind)) == ["Results", "Ada Novak", "2026", "Sales grew"]
    # The same with breaks in one paragraph.
    broken = p(
        span("Results<text:line-break/>and costs<text:line-break/>", "large") + span("Ada Novak", "text")
    )
    assert lines(body, box(broken, HEAD, more=kind)) == ["Results and costs", "Ada Novak", "Sales grew"]
    # What is raised in both lines is raised in each.
    raised = p(span("Results", "large") + span("1<text:line-break/>1", "raised") + "Ada Novak")
    told = ["Results<sup>1</sup>", "<sup>1</sup>Ada Novak", "Sales grew"]
    assert lines(body, box(raised, HEAD, more=kind)) == told


def test_a_title_is_not_cut_inside_a_phrase():
    def said(above, below):
        words = span("The stars ", "large") + span(f"{above}<text:line-break/>{below}", "head")
        return lines(box("Sales grew", LEFT), box(p(words), HEAD, more=TITLE))

    assert said("Analysis of", "196 stars") == ["The stars Analysis of 196 stars", "Sales grew"]
    assert said("Analysis", "Ada Novak") == ["The stars Analysis", "Ada Novak", "Sales grew"]


def test_two_lines_of_a_list_that_shows_no_mark_are_a_title():
    entries = [f"<text:list-item>{p(words)}</text:list-item>" for words in ("National Chapter", "Poland")]
    levels = "".join(f'<text:list-level-style-{{1}} text:level="{at}" {{2}}/>' for at in (1, 2))
    marks = "".join(
        f'<text:list-style style:name="{{0}}">{levels}</text:list-style>'.format(name, kind, look)
        for name, kind, look in (
            ("Point", "bullet", 'text:bullet-char="•"'),
            ("Blank", "bullet", 'text:bullet-char=" "'),
            ("Number", "number", 'style:num-format="1" style:num-suffix="."'),
            ("None", "number", 'style:num-format=""'),
        )
    )

    def said(style, *entries):
        entries = f'<text:list text:style-name="{style}">{"".join(entries)}</text:list>'
        head = box(entries, HEAD, "large", ' presentation:class="outline"')
        doc = load("odp", deck([head, box("Sales grew", LEFT)]), STYLES + marks, COMMON)
        return [
            doc.content.encode()[b["start"] : b["end"]].decode() for b in doc.blocks if b["kind"] == "heading"
        ]

    title = ["## National Chapter Poland"]
    assert said("Blank", *entries) == said("None", *entries) == title
    assert said("Point", *entries) == said("Number", *entries) == []
    # The header of a list has no mark either, whatever the others have.
    header = [entry.replace("list-item", "list-header") for entry in entries]
    assert said("Point", *header) == title
    # What a list inside of another one shows is a question of its own style, or of the one around it.
    inner = (
        f'<text:list-item><text:list text:style-name="{{0}}">{"".join(entries)}</text:list></text:list-item>'
    )
    assert said("Point", inner.format("None")) == title
    assert said("None", inner.format("Point")) == []


def test_a_title_in_a_list_keeps_its_number():
    entry = f"<text:list-item>{p('Results')}</text:list-item>"
    numbers = (
        '<text:list-style style:name="N"><text:list-level-style-number text:level="1" style:num-format="1" '
        'style:num-suffix="." text:start-value="3"/></text:list-style>'
    )
    bullets = numbers.replace("style-number", "style-bullet").replace('style:name="N"', 'style:name="B"')
    bullets = bullets.replace('style:num-format="1"', 'text:bullet-char="•"')
    for style, told in (("N", "3. Results"), ("B", "Results")):
        title = box(f'<text:list text:style-name="{style}">{entry}</text:list>', HEAD, "large", TITLE)
        doc = load("odp", deck([title, box("Sales grew", LEFT)]), STYLES + numbers + bullets, COMMON)
        assert said(doc, "heading") == [told]


LARGE, SMALL = (2, 5, 12, 9), (24, 18, 2, 2)


def test_a_picture_that_carries_content_has_a_sign():
    title = box("Results", HEAD, "large", TITLE)
    logo = picture("logo.png", (22, 0, 5, 4))
    named = "<svg:title>Pump</svg:title><svg:desc>The new pump in the yard</svg:desc>"
    slides = [
        [title, picture("a.png", LARGE), box("Below it", (2, 15, 12, 2)), logo],
        [title, picture("a.png", SMALL), logo],
        [
            title,
            picture("b.png", LARGE, inside=named),
            picture("c.png", SMALL, inside="<svg:desc>A dot</svg:desc>"),
            logo,
        ],
        [title, group(picture("c.png", LARGE)), logo],
    ]
    doc = read(*slides)
    told = [["Results"], ["Results"], ["Results"], ["Results"]]
    for block, text in zip(doc.blocks, said(doc), strict=True):
        if text != "Results":
            told[block["source"]["slide"] - 1].append(text)
    assert told == [
        ["Results", "<!-- picture -->", "Below it"],
        ["Results"],
        ["Results", "<!-- picture: Pump. The new pump in the yard -->", "<!-- picture: A dot -->"],
        ["Results", "<!-- picture -->"],
    ]


def test_passages_get_the_words_about_a_picture_and_no_sign(tmp_path):
    title = box("Results", HEAD, "large", TITLE)
    named = "<svg:desc>The new pump in the yard</svg:desc>"
    slides = [
        [title, picture("a.png", LARGE), box("Sales grew", RIGHT)],
        [title, picture("b.png", LARGE, inside=named)],
    ]
    path = tmp_path / "a.odp"
    path.write_bytes(package("odp", deck(*slides), STYLES, COMMON))
    (item,) = doctwill.ingest(path)
    text = " ".join(chunk["text"] for chunk in item.chunks)
    assert "The new pump in the yard" in text and "Sales grew" in text and "<!--" not in text
    assert [w for w in item.warnings if "slide 1 were not read" in w] == item.warnings


def test_slides_with_nothing_but_pictures_are_named():
    photo = picture("a.png", LARGE)
    empty = f'<draw:frame {spot(HEAD)}{TITLE} presentation:placeholder="true"><draw:text-box/></draw:frame>'
    doc = read([box("Results", HEAD, "large", TITLE)], [photo], [empty], [empty, picture("b.png", LARGE)])
    assert doc.warnings == [
        "No text in slides 2, 4: only pictures. OCR may be required.",
        "No text or picture in slide 3.",
    ]
    assert re.findall("<!--.*?-->", doc.content) == ["<!-- picture -->"] * 2
    # A file of nothing but pictures has no text.
    assert read([photo], [picture("b.png", LARGE)]).content == ""


def test_what_a_slide_hides_stays_out_of_its_title_and_its_signs():
    named = "<svg:desc>LEAK words about it</svg:desc>"
    secret, gone = ' draw:layer="secret"', ' draw:display="none"'
    words = p(span("SEEN title", "large") + '<text:span text:style-name="hushed"> LEAK span</text:span>')
    words += '<text:p text:style-name="quiet">LEAK line</text:p>'
    hidden = [
        box("LEAK layer", HEAD, "large", TITLE + secret),
        box("LEAK box", HEAD, "large", gone),
        picture("a.png", LARGE, secret, named),
        picture("b.png", LARGE, gone, named),
        group(picture("c.png", LARGE, inside=named), box("LEAK group", HEAD, "large"), more=gone),
        group(group(box("LEAK inner", HEAD, "large"), more=secret), box("SEEN inner", BELOW[0])),
    ]
    slides = [
        [*hidden, box(words, HEAD, more=TITLE), box("SEEN text", LEFT)],
        [*hidden, box(words, HEAD), box("SEEN text", LEFT)],
    ]
    body = deck(*slides) + deck([box("LEAK slide", HEAD)], more=' presentation:visibility="hidden"')
    doc = load("odp", body, STYLES, COMMON)
    assert "LEAK" not in str(doc.to_dict())
    assert said(doc) == ["SEEN title", "SEEN text", "SEEN inner"] * 2
    assert said(doc, "heading") == ["SEEN title"] * 2


@pytest.mark.parametrize("first, number", [(None, 1), ("0", 0), ("7", 7), ("continue", 1)])
def test_the_field_for_the_number_of_a_slide_shows_it(first, number):
    # The file holds a stand-in, nothing at all, or the number of another slide.
    fields = [
        p(f"<text:page-number>{held}</text:page-number>") for held in ("&lt;number&gt;", "", "‹#›", "1")
    ]
    foot = ' presentation:class="page-number"'
    slides = [[box(field, BELOW[1], more=foot), box(f"Words {at}", LEFT)] for at, field in enumerate(fields)]
    common = COMMON.replace("fo:page-width", f'style:first-page-number="{first}" fo:page-width')
    doc = load("odp", deck(*slides), STYLES, common if first else COMMON)
    assert said(doc) == [text for at in range(4) for text in (f"Words {at}", str(number + at))]


def test_pages_inside_of_each_other_cost_their_number():
    def seconds(pages):
        data = package("odp", '<draw:page draw:master-page-name="M">' * pages + "</draw:page>" * pages)
        took = []
        for _ in range(3):
            start = time.process_time()
            with pytest.raises(doctwill.LimitError, match="OpenDocument nesting"):
                doctwill.load_bytes("deck.odp", data)
            took.append(time.process_time() - start)
        return min(took)

    # Twice as many took four times as long, and 100,000 most of a minute.
    assert seconds(40_000) < 3 * seconds(20_000)
