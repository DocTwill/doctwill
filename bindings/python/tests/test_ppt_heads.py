"""The headings within a slide of a binary deck (.ppt, .pps). The rules are those of PPTX slides."""

import time

import doctwill
import pytest
from test_ppt_order import HEAD, TITLE
from test_ppt_order import deck as several
from test_ppt_titles import content, deck, line, text
from test_slide_heads import FOUR, NAMES, NINE, TEN, WORDS

# Left, top, width and height on a slide of 5760 by 4320.
TOPS = [(300 + 1760 * n, 950, 1640, 250) for n in range(3)]
BELOW = [(300 + 1760 * n, 1260, 1640, 1500) for n in range(3)]
WIDE = (300, 800, 5160, 3400)
TITLED = text(HEAD, line("Water on the island", 32), kind=TITLE)
HEADS = [text(place, line(name, 18, True)) for place, name in zip(TOPS, NAMES)]
TEXTS = [text(place, line(words)) for place, words in zip(BELOW, WORDS)]
READ = [part for name, words in zip(NAMES, WORDS) for part in (f"### {name}", words)]


def test_headings_in_a_row_stand_each_above_its_text():
    # Whether all headings were drawn first, or last, or each before its text.
    for shapes in (HEADS + TEXTS, TEXTS + HEADS, [own for both in zip(HEADS, TEXTS) for own in both]):
        assert content(TITLED, *shapes) == ["## Water on the island", *READ]
    assert content(*HEADS, *TEXTS) == [part.replace("###", "##") for part in READ]


def test_larger_letters_make_a_heading_as_bold_ones_do():
    large = [text(place, line(name, 24)) for place, name in zip(TOPS, NAMES)]
    assert content(TITLED, *large, *TEXTS) == ["## Water on the island", *READ]


WAYS = {
    "a paragraph above the text": lambda name, words: [line(name, 18, True), line(words)],
    "an empty line between them": lambda name, words: [line(name, 18, True), line(""), line(words)],
    "points below it": lambda name, words: [line(name, 18, True), line(words, bullet=True)],
}


@pytest.mark.parametrize("way", sorted(WAYS))
def test_the_first_line_of_a_box_can_be_its_heading(way):
    own = [WAYS[way](*both) for both in zip(NAMES, WORDS)]
    mark = "- " if "points" in way else ""
    said = [part if part.startswith("#") else mark + part for part in READ]
    boxes = [text(place, *lines) for place, lines in zip(BELOW, own)]
    assert content(TITLED, *boxes) == ["## Water on the island", *said]
    # The same within one box.
    whole = text(WIDE, *(part for lines in own for part in lines))
    assert content(TITLED, whole) == ["## Water on the island", *said]


def test_two_lines_alike_are_one_heading():
    names = [["Background"], ["Methods and", "instruments"], ["Results"]]
    said = [part.replace("Methods", "Methods and instruments") for part in READ]
    boxes = [
        text(place, *(line(name, 18, True) for name in own), line(words))
        for place, own, words in zip(BELOW, names, WORDS)
    ]
    assert content(TITLED, *boxes) == ["## Water on the island", *said]


def test_a_table_without_lines_is_read_by_columns():
    rows = [[f"{words} That was said in {2020 + n}." for words in WORDS] for n in range(2)]
    cells = [
        text((300 + 1760 * n, 1260 + 1300 * at, 1640, 1200), line(words))
        for at, row in enumerate(rows)
        for n, words in enumerate(row)
    ]
    said = [part for n, name in enumerate(NAMES) for part in (f"### {name}", rows[0][n], rows[1][n])]
    assert content(TITLED, *HEADS, *cells) == ["## Water on the island", *said]
    assert content(TITLED, *cells, *HEADS) == ["## Water on the island", *said]


REST = (300, 3000, 5160, 1200)


def two(words, more):
    """Two headings above as many texts, and other words below them."""
    boxes = [text(place, line(words)) for place in BELOW[:2]]
    return [*HEADS[:2], *boxes, text(REST, line(" ".join(["water"] * more)))]


def test_two_headings_are_enough_where_half_of_the_slide_stands_below_them():
    said = [part for name in NAMES[:2] for part in (f"### {name}", TEN)]
    assert content(TITLED, *two(TEN, 22))[1:5] == said


def test_the_title_page_of_a_deck_has_no_headings():
    def heads(*pages):
        said = doctwill.load_bytes("a.ppt", several(*pages)).content.splitlines()
        return [own for own in said if own.startswith("### ")]

    page, other = [TITLED, *HEADS, *TEXTS], [text(HEAD, line("Rain", 32), kind=TITLE)]
    assert not heads(page, other, other, other)
    named = [f"### {name}" for name in NAMES]
    assert heads(page, other, other) == heads(other, page, other, other) == named


OTHERS = {
    "two beside more words": lambda: two(TEN, 23),
    "two above nine words": lambda: two(NINE, 20),
    "names in a drawing": lambda: [
        *HEADS,
        *(text(place, line(FOUR)) for place in BELOW),
        text(REST, line(" ".join(WORDS))),
    ],
    "few words": lambda: [*HEADS, *(text(place, line(FOUR)) for place in BELOW)],
    "letters as those of the text": lambda: [
        *(text(place, line(name)) for place, name in zip(TOPS, NAMES)),
        *TEXTS,
    ],
    "points of a list": lambda: [
        *(text(place, line(name, 18, True, bullet=True)) for place, name in zip(TOPS, NAMES)),
        *TEXTS,
    ],
}


@pytest.mark.parametrize("case", sorted(OTHERS))
def test_lines_that_nobody_would_call_headings(case):
    said = content(TITLED, *OTHERS[case]())
    assert not [own for own in said if own.startswith("###")]


def test_a_slide_of_many_headings_is_read_in_time():
    lines = [
        own for n in range(20_000) for own in (line(f"Part {n}", 18, True), line("It rains on the hills."))
    ]
    data = deck(TITLED, text(WIDE, *lines))
    start = time.perf_counter()
    said = [own for own in doctwill.load_bytes("a.ppt", data).content.splitlines() if own]
    assert time.perf_counter() - start < 30
    assert said[1:3] == ["### Part 0", "It rains on the hills."] and len(said) == 40_001
