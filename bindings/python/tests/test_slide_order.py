"""The shapes of a slide are read by their places where these contradict the order in which they were drawn."""

import random
import time

import doctwill
import pytest
from test_office_text import group, picture, read, replaced, shape
from test_slide_places import spans
from test_slide_sight import FILL, HEIGHT, WIDTH, box, slides

# Left, top, width and height in thousands of EMU, on a slide of 9144 by 6858.
HEAD = (500, 300, 8000, 900)
LEFT, RIGHT = (500, 2000, 3800, 3500), (4900, 2000, 3800, 3500)
OVER_LEFT, OVER_RIGHT = (500, 1400, 3800, 500), (4900, 1400, 3800, 500)


def lines(*shapes):
    return [line for line in read(slides("".join(shapes)), "a.pptx").content.splitlines() if line]


def numbered(number, markup):
    return markup.replace('id="2"', f'id="{number}"')


def empty(size):
    return f'<a:p><a:endParaRPr sz="{size}"/></a:p>'


LONG = "Words that fill the width of their box, as the text of a slide does, and go on for some lines."
BELOW = "One row of words below the two columns, about as long as the slide is wide."
READ_BY_PLACE = {
    "the head drawn last": (
        shape("Body", LEFT) + shape("Head", HEAD),
        ["Head", "Body"],
    ),
    "the right column drawn first": (
        shape("Right", RIGHT) + shape("Left", LEFT) + shape("Head", HEAD),
        ["Head", "Left", "Right"],
    ),
    "heads drawn after the texts of two columns": (
        shape("One", LEFT) + shape("Two", RIGHT) + shape("First", OVER_LEFT) + shape("Second", OVER_RIGHT),
        ["First", "One", "Second", "Two"],
    ),
    "captions drawn before their boxes": (
        shape("Under one", (500, 5600, 3800, 500))
        + shape("Under two", (4900, 5600, 3800, 500))
        + box(LEFT, "One", 11)
        + box(RIGHT, "Two", 12),
        ["One", "Under one", "Two", "Under two"],
    ),
    "a group is one shape": (
        shape(BELOW, (500, 5600, 8200, 500))
        + group(shape("Lower", (500, 3600, 3800, 500)), shape(LONG, (500, 2000, 3800, 1500)))
        + shape(LONG, RIGHT),
        [LONG, "Lower", LONG, BELOW],
    ),
    "a label on a box is read behind the words of the box": (
        shape(BELOW, (500, 5600, 8200, 500))
        + box(LEFT, "Box", 11)
        + box(RIGHT, "Other box", 12)
        + shape("On the box", (800, 4600, 2000, 500)),
        ["Box", "On the box", "Other box", BELOW],
    ),
    "the empty part of a frame does not count": (
        shape("Lower", (500, 1500, 8000, 3000))
        + shape("Upper", (500, 300, 8000, 4000))
        + shape("Head", (500, 0, 8000, 300)),
        ["Head", "Upper", "Lower"],
    ),
    "only what one sees in two frames contradicts the drawn order": (
        shape("Lower", (500, 1500, 8000, 3000)) + shape("Upper", (500, 300, 8000, 4000)),
        ["Upper", "Lower"],
    ),
    "empty lines take as much room as they say": (
        shape(
            "", (500, 300, 8000, 4000), paragraphs=3 * empty(6000) + "<a:p><a:r><a:t>Lower</a:t></a:r></a:p>"
        )
        + shape("Upper", (500, 1500, 8000, 500)),
        ["Upper", "Lower"],
    ),
    "a box with the ground of a group that has none": (
        group(
            shape("Lower", (500, 1500, 8000, 3000)),
            shape("Upper", (500, 300, 8000, 4000)).replace("</p:spPr>", "<a:grpFill/></p:spPr>"),
        ).replace("<p:grpSpPr/>", "<p:grpSpPr><a:noFill/></p:grpSpPr>"),
        ["Upper", "Lower"],
    ),
    "a column that ends above the foot of the other": (
        shape("B", (4900, 1500, 3500, 500))
        + shape("C", (4900, 2100, 3500, 500))
        + shape("A", (500, 1500, 3500, 500))
        + shape(LONG, (500, 2100, 3500, 1100))
        + shape("D", (500, 3300, 3500, 500)),
        ["A", LONG, "D", "B", "C"],
    ),
}


@pytest.mark.parametrize("case", sorted(READ_BY_PLACE))
def test_places_that_contradict_the_drawn_order(case):
    shapes, shown = READ_BY_PLACE[case]
    assert lines(shapes) == shown


def upright(words, place):
    return shape(words, place).replace("<a:bodyPr/>", '<a:bodyPr vert="eaVert"/>')


def leaning(words, place, **more):
    """A paragraph as PowerPoint writes one of Arabic or Hebrew."""
    return shape(words, place, **more).replace("<a:p>", '<a:p><a:pPr algn="r" rtl="1"/>')


FROM_THE_RIGHT = {
    "Arabic": (leaning, "ميزانية السنة", "عدد الموظفين"),
    "Hebrew": (leaning, "תקציב השנה", "מספר העובדים"),
    "upright Japanese": (upright, "一番目の説明", "二番目の説明"),
}


@pytest.mark.parametrize("case", sorted(FROM_THE_RIGHT))
def test_a_slide_that_is_read_from_the_right_to_the_left(case):
    text, first, second = FROM_THE_RIGHT[case]
    right, left, head = text(first, RIGHT), text(second, LEFT), leaning("2026", HEAD, kind="title")
    for columns in (right + left, left + right, group(right, left), group(left, right)):
        assert lines(columns + head) == ["## 2026", first, second]
    # Four boxes in two rows, each row from its right end.
    grid = [text(first, (x, y, 3800, 1200)) for y in (2000, 5000) for x in (4900, 500)]
    grid = [box.replace(first, f"{first} {at}") for at, box in enumerate(grid)]
    assert lines(head, *grid) == ["## 2026", *(f"{first} {at}" for at in range(4))]


def test_where_only_the_paragraphs_say_from_the_right_the_file_decides():
    # English words, but the paragraphs say that they run from the right.
    left, right = leaning("Budget of the year", LEFT), leaning("Number of the staff", RIGHT)
    assert lines(left, right) == ["Budget of the year", "Number of the staff"]
    assert lines(right, left) == ["Number of the staff", "Budget of the year"]
    # One such paragraph among many others is a leftover.
    below = shape(BELOW, (500, 5600, 8200, 500))
    assert lines(right, left.replace(' algn="r" rtl="1"', ""), below)[:2] == [
        "Budget of the year",
        "Number of the staff",
    ]


def test_some_words_from_the_right_do_not_turn_a_slide():
    left = "The left column of a slide in English"
    # The points of the second one are no letters.
    for right in ("The word שלום means peace", "The first verse: בְּרֵאשִׁית בָּרָא אֱלֹהִים"):
        assert lines(shape(right, RIGHT), shape(left, LEFT)) == [left, right]
    # One upright label at the side of texts in rows.
    assert lines(shape(LONG, RIGHT), upright("第一章", LEFT)) == ["第一章", LONG]


def test_the_drawn_order_stands_where_no_place_contradicts_it():
    # From the top and from the left the two heads would follow each other.
    columns = [
        shape("First", OVER_LEFT),
        shape("One", LEFT),
        shape("Second", OVER_RIGHT),
        shape("Two", RIGHT),
    ]
    assert lines(*columns) == ["First", "One", "Second", "Two"]
    # Steps up to the right: none stands over the other or beside it.
    steps = [shape(f"Step {i}", (500 + 2000 * i, 5000 - 1200 * i, 1900, 1000)) for i in range(4)]
    assert lines(*steps) == ["Step 0", "Step 1", "Step 2", "Step 3"]


def inset(markup, **sides):
    """A text box that keeps so much of its frame free, in thousands of EMU, or anchors its words elsewhere."""
    said = "".join(f' {key}="{side}"' for key, side in sides.items())
    return markup.replace("<a:bodyPr/>", f"<a:bodyPr{said}/>")


def test_the_letters_order_texts_that_lie_on_one_another():
    # Heads drawn after their boxes, on the upper edge of each: half of a head stands above its box, or less.
    for top in (1750, 1650, 1950):
        rows = [
            inset(box((500, top + 250 + 1500 * i, 8000, 1200), f"Text {i}", 11), tIns="450000")
            + box((700, 1750 + 1500 * i, 5000, 500), f"Head {i}", 12)
            for i in range(3)
        ]
        assert lines(*rows) == [f"{kind} {i}" for i in range(3) for kind in ("Head", "Text")]
    # A number on the left end of a box.
    tags = [
        inset(box((500, 2000 + 1500 * i, 8000, 1000), f"Step {i}", 11), lIns="1000000")
        + box((600, 2100 + 1500 * i, 600, 500), str(i), 12)
        for i in range(3)
    ]
    assert lines(*tags) == [word for i in range(3) for word in (str(i), f"Step {i}")]
    # A remark that is drawn last and stands below the words of the box.
    assert lines(box(LEFT, "Box", 11), box((900, 4500, 2000, 500), "Remark", 12)) == ["Box", "Remark"]
    # What holds several texts comes first, wherever its name stands.
    room = inset(box((500, 1500, 8000, 4000), "Room", 11), anchor="b")
    inner = [box((800 + 3800 * i, 2000, 3500, 1000), f"Table {i}", 12 + i) for i in range(2)]
    assert lines(room, *inner) == ["Room", "Table 0", "Table 1"]
    foot = shape("Foot", (500, 5600, 8000, 500))
    assert lines(foot, room, *inner) == ["Room", "Table 0", "Table 1", "Foot"]


def test_the_top_title_is_the_heading():
    text = shape("A long statement that someone set as a title", (500, 3000, 8000, 900), kind="title")
    title = shape("Title", HEAD, kind="title")
    assert lines(text, title) == ["## Title", "A long statement that someone set as a title"]
    # A title that was drawn first and stands at the foot of the slide heads it all the same.
    assert lines(shape("Body", LEFT), shape("Title", (500, 5800, 8000, 900), kind="title")) == [
        "## Title",
        "Body",
    ]


def test_the_place_that_a_layout_gives():
    body, head = shape("Body", kind="body"), shape("Head", (500, 300, 8000, 900))
    layout = shape("Prompt", LEFT, kind="body")
    data = replaced(
        slides(body + head),
        "ppt/slideLayouts/slideLayout1.xml",
        lambda xml: xml.replace("</p:spTree>", layout + "</p:spTree>"),
    )
    assert read(data, "a.pptx").content.split() == ["Head", "Body"]


def test_every_text_cites_its_shape_after_the_change(tmp_path):
    path = tmp_path / "a.pptx"
    shapes = [
        numbered(21, shape("Right\nof two", RIGHT)),
        numbered(22, shape("Unseen", LEFT, hidden=True)),
        group(
            numbered(23, shape("Lower", (500, 4000, 3800, 500))),
            numbered(24, shape("Upper", (500, 2000, 3800, 500))),
        ),
        numbered(25, shape("Head", HEAD, kind="title")),
    ]
    path.write_bytes(slides("".join(shapes)))
    assert [(text, ref["shape"]) for text, ref in spans(path)] == [
        ("Upper", 24),
        ("Lower", 23),
        ("Right", 21),
        ("of two", 21),
    ]


def test_hidden_words_stay_hidden_in_another_order():
    shapes = [
        shape("SEEN below", (500, 5600, 8000, 500)),
        shape("LEAK", (1000, 2000, 3000, 1000)),
        box((900, 1900, 3200, 1200), "SEEN over it", 11, fill=FILL),
        shape("LEAK", (WIDTH + 10, 0, 3000, 1000)),
        shape("LEAK", LEFT, hidden=True),
        shape("SEEN head", HEAD),
    ]
    assert lines(*shapes) == ["SEEN head", "SEEN over it", "SEEN below"]


def test_a_picture_stands_where_it_is_seen():
    logo = picture("Flow of the water")
    drawn = logo.replace(
        "<p:spPr/>", "<p:spPr>{}</p:spPr>".format(shape("", LEFT).split("<p:spPr>")[1].split("</p:spPr>")[0])
    )
    shown = lines(shape("Below", (500, 5600, 8000, 500)), drawn, shape("Head", HEAD))
    assert shown == ["Head", "<!-- picture: Flow of the water -->", "Below"]


def test_slides_of_very_many_shapes_are_read_in_a_moment():
    # Small shapes all over the slide leave no lane free, and more than a slide can hold keep their order.
    lot = random.Random(3)
    words = [[f"w{at}x{i}" for i in range(count)] for at, count in enumerate([4000] + [300] * 40)]

    def spread(words):
        places = ((lot.randrange(WIDTH - 90), lot.randrange(HEIGHT - 60), 90, 60) for _ in words)
        return "".join(map(shape, words, places))

    data = slides(*map(spread, words))
    start = time.perf_counter()
    doc = doctwill.load_bytes("a.pptx", data)
    assert time.perf_counter() - start < 20
    assert doc.content.split()[:4000] == words[0]
    assert sorted(doc.content.split()) == sorted(word for slide in words for word in slide)
