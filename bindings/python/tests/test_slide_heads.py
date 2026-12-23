"""The headings within a slide, as a poster has them: lines that look alike, each above the text that it names."""

import time

import doctwill
import pytest
from test_office_text import picture, read, shape
from test_slide_sight import slides
from test_slide_titles import line, text

# Left, top, width and height in thousands of EMU, on a slide of 9144 by 6858.
TITLE = (500, 200, 8000, 700)
TOPS = [(500 + 2800 * n, 1500, 2600, 400) for n in range(3)]
BELOW = [(500 + 2800 * n, 2000, 2600, 2500) for n in range(3)]
WIDE = (500, 1200, 8000, 5400)
NAMES = ["Background", "Methods", "Results"]
WORDS = [
    "Rain falls on the hills of the island for nine months of the year, says the office.",
    "We asked sixty farmers in twelve villages how they keep the water for the dry months.",
    "Most of them dig ponds, and a few share a tank with the farm next to theirs.",
]


def content(*shapes):
    return [line for line in read(slides("".join(shapes)), "a.pptx").content.splitlines() if line]


def bold(words, size=1800):
    return line(words, size, 'b="1"')


def listed(paragraph, mark='<a:buChar char="•"/>'):
    return paragraph.replace("<a:p>", f"<a:p><a:pPr>{mark}</a:pPr>")


HEAD = text(TITLE, line("Water on the island", 3200), kind="title")
HEADS = [text(place, bold(name), number=10 + n) for n, (place, name) in enumerate(zip(TOPS, NAMES))]
TEXTS = [text(place, line(words), number=20 + n) for n, (place, words) in enumerate(zip(BELOW, WORDS))]
READ = [part for name, words in zip(NAMES, WORDS) for part in (f"### {name}", words)]


def test_headings_in_a_row_stand_each_above_its_text():
    # Whether all headings were drawn first, or last, or each before its text.
    for shapes in (HEADS + TEXTS, TEXTS + HEADS, [own for both in zip(HEADS, TEXTS) for own in both]):
        assert content(HEAD, *shapes) == ["## Water on the island", *READ]


def test_headings_of_a_slide_without_a_title_have_its_level():
    assert content(*HEADS, *TEXTS) == [part.replace("###", "##") for part in READ]


def test_larger_letters_make_a_heading_as_bold_ones_do():
    large = [own.replace('sz="1800" b="1"', 'sz="2400"') for own in HEADS]
    assert content(HEAD, *large, *TEXTS) == ["## Water on the island", *READ]
    # A frame that shrinks its text draws the same letters a little smaller.
    shrunk = HEADS[1].replace("<a:bodyPr/>", '<a:bodyPr><a:normAutofit fontScale="92500"/></a:bodyPr>')
    small = TEXTS[1].replace('sz="1800"', 'sz="1600"')
    assert shrunk != HEADS[1]
    parts = content(HEAD, HEADS[0], shrunk, HEADS[2], TEXTS[0], small, TEXTS[2])
    assert parts == ["## Water on the island", *READ]


WAYS = {
    "a paragraph above the text": lambda name, words: bold(name) + line(words),
    "a break between them": lambda name, words: (bold(name) + line(words)).replace("</a:p><a:p>", "<a:br/>"),
    "a break with blanks in its end": lambda name, words: (bold(name) + line(words)).replace(
        "</a:p><a:p>", "<a:br><a:rPr/></a:br\n >"
    ),
    "an empty line between them": lambda name, words: bold(name) + line("") + line(words),
    "properties of its own": lambda name, words: listed(bold(name), "<a:buNone/>") + line(words),
    "points below it": lambda name, words: bold(name) + listed(line(words)),
}


@pytest.mark.parametrize("way", sorted(WAYS))
def test_the_first_line_of_a_box_can_be_its_heading(way):
    own = [WAYS[way](*both) for both in zip(NAMES, WORDS)]
    mark = "- " if "points" in way else ""
    said = [part if part.startswith("#") else mark + part for part in READ]
    boxes = [text(place, lines, number=30 + n) for n, (place, lines) in enumerate(zip(BELOW, own))]
    assert content(HEAD, *boxes) == ["## Water on the island", *said]
    # The same within one box.
    assert content(HEAD, text(WIDE, *own)) == ["## Water on the island", *said]


def test_two_lines_alike_are_one_heading():
    for between in ("</a:p><a:p>", "<a:br/>"):
        long = (bold("Methods and") + bold("instruments")).replace("</a:p><a:p>", between)
        own = [bold("Background"), long, bold("Results")]
        boxes = [text(place, name, line(words)) for place, name, words in zip(BELOW, own, WORDS)]
        said = [part.replace("Methods", "Methods and instruments") for part in READ]
        assert content(HEAD, *boxes) == ["## Water on the island", *said]


def test_a_line_behind_a_colon_is_a_heading_of_its_own():
    # The first line names what comes, and the second one is the heading of its text.
    own = [bold("Goals:") + bold(name) + line(words) for name, words in zip(NAMES, WORDS)]
    boxes = [text(place, lines) for place, lines in zip(BELOW, own)]
    said = [part for name, words in zip(NAMES, WORDS) for part in ("**Goals:**", f"### {name}", words)]
    assert content(HEAD, *boxes) == ["## Water on the island", *said]
    # The text below a heading can begin with such a line.
    more = [bold(name) + line("We say:") + line(words, 1700) for name, words in zip(NAMES, WORDS)]
    boxes = [text(place, lines) for place, lines in zip(BELOW, more)]
    said = [part for name, words in zip(NAMES, WORDS) for part in (f"### {name}", "We say:", words)]
    assert content(HEAD, *boxes) == ["## Water on the island", *said]


ROWS = [[f"{words} That is said of the year {2020 + n}." for words in WORDS] for n in range(3)]
CELLS = [
    [text((500 + 2800 * n, 2000 + 1300 * at, 2600, 1100), line(words)) for n, words in enumerate(row)]
    for at, row in enumerate(ROWS)
]


def test_a_table_without_lines_is_read_by_columns():
    said = [part for n, name in enumerate(NAMES) for part in (f"### {name}", *(row[n] for row in ROWS))]
    rows = [cell for row in CELLS for cell in row]
    columns = [cell for n in range(3) for cell in (row[n] for row in CELLS)]
    for cells in (rows, columns):
        for shapes in (HEADS + cells, cells + HEADS):
            assert content(HEAD, *shapes) == ["## Water on the island", *said]
    # A column can have one cell less.
    assert content(HEAD, *HEADS, *rows[:-1]) == ["## Water on the island", *said[:-1]]


def test_a_table_that_no_order_brings_below_its_headings_has_none():
    # The headings and the first row are one group, and the other rows are none of it.
    first = grouped(60, *HEADS, *CELLS[0])
    said = content(HEAD, first, *CELLS[1], *CELLS[2])
    assert not [own for own in said if own.startswith("###")]
    assert sorted(said[1:]) == sorted(
        [*(f"**{name}**" for name in NAMES), *(own for row in ROWS for own in row)]
    )


def test_a_heading_keeps_its_links_and_what_stands_higher():
    raised = bold("Results").replace(
        "</a:p>", '<a:r><a:rPr sz="1800" b="1" baseline="30000"/><a:t>2</a:t></a:r></a:p>'
    )
    own = [bold("Background"), bold("Methods"), raised]
    boxes = [text(place, name, line(words)) for place, name, words in zip(BELOW, own, WORDS)]
    assert "### Results<sup>2</sup>" in content(HEAD, *boxes) or "### Results²" in content(HEAD, *boxes)


def test_a_line_like_the_headings_above_a_picture_is_one():
    more = text((500, 4700, 2600, 400), bold("Places"), number=40)
    place = (
        '<p:spPr><a:xfrm><a:off x="500000" y="5200000"/><a:ext cx="2600000" cy="1400000"/></a:xfrm></p:spPr>'
    )
    under = picture("A map").replace("<p:spPr/>", place)
    said = content(HEAD, *HEADS, *TEXTS, more, under)
    assert "### Places" in said
    # Alone, and with nothing below it, it is a remark.
    assert "**Places**" in content(HEAD, *HEADS, *TEXTS, more)


REST = (500, 4800, 8000, 1600)
FOUR, NINE, TEN = (
    "Rain on the hills",
    "Rain falls on the hills of the whole island",
    "Rain falls on the hills of the whole island today",
)


def two(words, more):
    """Two headings above as many texts, and other words below them."""
    boxes = [text(place, line(words), number=20 + n) for n, place in enumerate(BELOW[:2])]
    return [*HEADS[:2], *boxes, text(REST, line(" ".join(["water"] * more)), number=50)]


def test_two_headings_are_enough_where_half_of_the_slide_stands_below_them():
    said = [part for name in NAMES[:2] for part in (f"### {name}", TEN)]
    assert content(HEAD, *two(TEN, 22))[1:5] == said


def test_the_title_page_of_a_deck_names_people_and_has_no_headings():
    people = ["Anna Berg", "Li Wei", "Omar Haddad"]
    office = "Institute for Water and Weather of the Island, Department of Rivers, Harbour"
    page = HEAD + "".join(
        text(top, bold(name), number=10 + n) + text(below, line(office), number=20 + n)
        for n, (top, below, name) in enumerate(zip(TOPS, BELOW, people))
    )
    other = text(TITLE, line("Rain", 3200), kind="title")

    def heads(*pages):
        said = read(slides(*pages), "a.pptx").content.splitlines()
        return [own for own in said if own.startswith("### ")]

    assert not heads(page, other, other, other)
    # A deck of three slides has none, and neither is a later slide one, or one that says more.
    named = [f"### {name}" for name in people]
    assert heads(page, other, other) == heads(other, page, other, other) == named
    more = text(REST, line(" ".join(["water"] * 78)), number=50)
    assert heads(page + more, other, other, other) == named


OTHERS = {
    "two beside more words": lambda: two(TEN, 23),
    "two above nine words": lambda: two(NINE, 20),
    "names in a drawing": lambda: [
        *HEADS,
        *(text(place, line(FOUR), number=20 + n) for n, place in enumerate(BELOW)),
        text(REST, line(" ".join(WORDS)), number=50),
    ],
    "few words": lambda: [
        *HEADS,
        *(text(place, line(FOUR), number=20 + n) for n, place in enumerate(BELOW)),
    ],
    "names above names": lambda: [
        *HEADS,
        *(text(place, line("Office"), number=20 + n) for n, place in enumerate(BELOW)),
        text(REST, line(" ".join(WORDS)), number=50),
    ],
    "letters as those of the text": lambda: [
        *(text(place, line(name), number=10 + n) for n, (place, name) in enumerate(zip(TOPS, NAMES))),
        *TEXTS,
    ],
    "points of a list": lambda: [
        *(text(place, listed(bold(name)), number=10 + n) for n, (place, name) in enumerate(zip(TOPS, NAMES))),
        *TEXTS,
    ],
    "captions": lambda: [
        *(text(place, bold(f"Figure {n + 1}"), number=10 + n) for n, place in enumerate(TOPS)),
        *TEXTS,
    ],
    "addresses": lambda: [
        *(
            text(place, bold(f"www.{name}.org"), number=10 + n)
            for n, (place, name) in enumerate(zip(TOPS, NAMES))
        ),
        *TEXTS,
    ],
    "sentences": lambda: [
        *(text(place, bold(words), line(words * 3)) for place, words in zip(BELOW, WORDS)),
    ],
    "several above one text": lambda: [
        *(text((500, 1300 + 200 * n, 8000, 200), bold(name), number=10 + n) for n, name in enumerate(NAMES)),
        text((500, 2000, 8000, 3000), *map(line, WORDS), number=20),
    ],
    "marks that somebody typed": lambda: [
        *(text(place, bold(f"- {name}"), number=10 + n) for n, (place, name) in enumerate(zip(TOPS, NAMES))),
        *TEXTS,
    ],
    "conclusions": lambda: [
        *(text(place, bold(f"⇒ {name}"), number=10 + n) for n, (place, name) in enumerate(zip(TOPS, NAMES))),
        *TEXTS,
    ],
    "names above numbers": lambda: [
        *HEADS,
        *(
            text(place, line("12.4 / 40.7 / 31 / 5 / 18.2 / 6"), number=20 + n)
            for n, place in enumerate(BELOW)
        ),
        text(REST, line(" ".join(WORDS)), number=50),
    ],
    "far above the text": lambda: [
        *HEADS,
        *(text((left, 4000, wide, 2500), line(words)) for (left, _, wide, _), words in zip(BELOW, WORDS)),
    ],
}


@pytest.mark.parametrize("case", sorted(OTHERS))
def test_lines_that_nobody_would_call_headings(case):
    assert not [line for line in content(HEAD, *OTHERS[case]()) if line.startswith("###")]


def test_the_headings_stand_over_the_passages_of_their_text(tmp_path):
    path = tmp_path / "a.pptx"
    long = [own.replace(words, words * 20) for own, words in zip(TEXTS, WORDS)]
    path.write_bytes(slides("".join([HEAD, *HEADS, *long])))
    [result] = doctwill.ingest(path, chunk_size=512)
    passages = [passage["text"] for passage in result.chunks]
    assert len(passages) == 3
    for name, words, passage in zip(NAMES, WORDS, passages):
        assert f"### {name}\n{words}" in passage


def test_a_slide_of_a_hundred_thousand_headings_is_read_in_time():
    lines = [bold(f"Part {n}") + line("It rains on the hills.") for n in range(100_000)]
    start = time.perf_counter()
    said = content(HEAD, text(WIDE, *lines))
    assert time.perf_counter() - start < 30
    assert said[1:3] == ["### Part 0", "It rains on the hills."] and len(said) == 200_001
    # The same with lines alike that each end with a colon.
    lines = [bold(f"Part {n}:") for n in range(100_000)]
    start = time.perf_counter()
    said = content(HEAD, text(WIDE, *lines, line(" ".join(WORDS))))
    assert time.perf_counter() - start < 30 and len(said) == 100_002


def grouped(number, *shapes):
    """Shapes in a group that stands where they stand."""
    frame = '<a:off x="0" y="0"/><a:ext cx="9144000" cy="6858000"/><a:chOff x="0" y="0"/><a:chExt cx="9144000" cy="6858000"/>'
    return (
        f'<p:grpSp><p:nvGrpSpPr><p:cNvPr id="{number}" name="Group {number}"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>'
        f"<p:grpSpPr><a:xfrm>{frame}</a:xfrm></p:grpSpPr>{''.join(shapes)}</p:grpSp>"
    )


def test_a_heading_in_a_group_of_its_own_stands_above_its_text():
    # A drawn label is a group of a text and a frame without words.
    frame = shape("", TOPS[0])
    labels = [grouped(60 + n, frame, own) for n, own in enumerate(HEADS)]
    assert content(HEAD, *labels, *TEXTS) == ["## Water on the island", *READ]
    texts = [grouped(70 + n, own) for n, own in enumerate(TEXTS)]
    assert content(HEAD, *labels, *texts) == ["## Water on the island", *READ]


def test_boxes_in_steps_are_read_as_they_are_drawn():
    # Each pair stands a little higher than the one before, as on a line of years.
    def moved(place, n):
        return (place[0], place[1] + 1200 - 500 * n, *place[2:])

    steps = [
        own
        for n, (name, words) in enumerate(zip(NAMES, WORDS))
        for own in (
            text(moved(BELOW[n], n), line(words), number=20 + n),
            text(moved(TOPS[n], n), bold(name), number=10 + n),
        )
    ]
    assert content(HEAD, *steps) == ["## Water on the island", *READ]


def test_a_table_below_a_heading_is_read_behind_it():
    cells = "".join(
        f"<a:tc><a:txBody><a:bodyPr/>{line(words)}</a:txBody><a:tcPr/></a:tc>" for words in ("Farm", "Pond")
    )
    table = (
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="80" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
        '<p:xfrm><a:off x="500000" y="5200000"/><a:ext cx="2600000" cy="800000"/></p:xfrm>'
        '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr/>'
        '<a:tblGrid><a:gridCol w="1300000"/><a:gridCol w="1300000"/></a:tblGrid>'
        f'<a:tr h="400000">{cells}</a:tr><a:tr h="400000">{cells}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>'
    )
    more = text((500, 4700, 2600, 400), bold("Places"), number=40)
    said = content(HEAD, table, *HEADS, *TEXTS, more)
    assert said[said.index("### Places") + 1].startswith("| Farm")


def test_a_label_and_its_value_are_no_heading():
    # A line that is bold only at its beginning.
    names = [
        bold(name).replace("</a:p>", '<a:r><a:rPr sz="1800"/><a:t> – two</a:t></a:r></a:p>') for name in NAMES
    ]
    boxes = [text(place, name, line(words)) for place, name, words in zip(BELOW, names, WORDS)]
    assert not [own for own in content(HEAD, *boxes) if own.startswith("###")]
    # A sign behind the bold letters is no value.
    names = [
        bold(name).replace("</a:p>", '<a:r><a:rPr sz="1800"/><a:t>:</a:t></a:r></a:p>') for name in NAMES
    ]
    boxes = [text(place, name, line(words)) for place, name, words in zip(BELOW, names, WORDS)]
    assert len([own for own in content(HEAD, *boxes) if own.startswith("###")]) == 3
