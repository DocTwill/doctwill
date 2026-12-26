"""The first page of a paper with a side column.

The title and the authors stand over the full width, the text at the right, and a
narrow column at the left tells how to cite the paper and when it came in. The page
is read from the title over the authors to the end of the text, and the side column
comes last. What stands left of the text above it is no side column.
"""

import re

import doctwill
import pytest
from test_pdf_columns import order
from test_pdf_order import key, page, t
from test_pdf_raised import BODY, body, read, runs, up
from test_pdf_scripts import w

SIDE = [
    b"Citation: One, A.; Two, B.",
    b"Received: 1 May 2020",
    b"Accepted: 2 June 2020",
    b"Published: 3 July 2020",
    b"Copyright: the authors",
    b"Licensee: a publisher",
]
TITLE = b"A paper about the water of small rivers and the lakes"


def words(k):
    return b"line %d says what the water did there on one more day of the year" % k


def column(x, y, lines, size=9, step=13):
    return [runs(x, y - step * k, (line, size, 0)) for k, line in enumerate(lines)]


def paper(*head, space=45):
    """`head` stands above the text, which begins `space` points right of the side column."""
    edge = 36 + max(w(line, 8) for line in SIDE) + space
    text = [runs(edge, 640 - 17 * k, body(words(k))) for k in range(26)]
    return [*head, *text, *column(36, 560, SIDE, size=8, step=40)]


def in_order(text, parts):
    places = [text.find(part) for part in parts]
    return -1 not in places and places == sorted(places)


@pytest.mark.parametrize("draw", ["first", "last", "between"])
@pytest.mark.parametrize("paired", [False, True])
@pytest.mark.parametrize("edge", ["left", "right"])
@pytest.mark.parametrize("lower", ["none", "body", "heading", "bridge", "divider"])
@pytest.mark.parametrize("count", [3, 6])
def test_a_small_abstract_keeps_its_side_column_out_of_the_paper(tmp_path, draw, paired, edge, lower, count):
    title = "New models for predicting floods across two valleys"
    byline = [["Anna Miller and Beth Foster"]]
    if paired:
        byline = [["Anna Miller", "University of the North"], ["Beth Foster", "University of the South"]]
    head = t(42, 45, title, 17, b"F2")
    for i, author in enumerate(byline):
        for j, text in enumerate(author):
            head += t(42 + 280 * i, 76 + 17 * j, text, 10 if j else 12)
    if lower == "divider":
        head += b"42 673 m 548 673 l S\n"
    summary = [
        "Rivers across the district need a new system for the analysis",
        "of flooding and the impact of heavy rainfall on the surrounding",
        "fields. Our study reports data from ten stations in two valleys.",
        "The teams collected samples over one month and measured the",
        "flow rates of two major tributaries near the dam. The next trial",
        "will continue the series through winter.",
    ][:count]
    notes = ["Published in spring", "Review completed", "Received last July", "Office series", "Issue eight"]
    notes = notes[:count]
    margin, main = (42, 180) if edge == "left" else (423, 42)
    a = [t(margin, 145 + 17 * i, line, 8) for i, line in enumerate(notes)]
    b = [t(main, 145 + 14 * i, line, 10) for i, line in enumerate(summary)]
    middle = a + b if draw == "first" else b + a
    if draw == "between":
        middle = [a[i] + b[i] for i in range(len(a))] + b[len(a) :]
    body = []
    if lower != "none":
        body = [[f"Section {i} covers the region of station {j}." for j in range(8)] for i in range(2)]
    tail = b"".join(
        t(42 + 278 * i, 265 + 13 * j, text, 10)
        for i, lines in enumerate(body)
        for j, text in enumerate(lines)
    )
    crossing = []
    if lower == "heading":
        crossing = ["Methods for choosing sites in the two valleys"]
        tail = t(42, 240, crossing[0], 14, b"F2") + tail
    if lower == "bridge":
        crossing = ["Only sites with continuous readings entered the final survey."]
        tail = t(42, 240, crossing[0], 10) + tail
    doc = doctwill.load(page(tmp_path / "research.pdf", head + b"".join(middle) + tail))
    assert key(doc.content) == order([title], *byline, summary, crossing, *body, notes)
    if crossing:
        assert any(line.strip("#* ") == crossing[0] for line in doc.content.splitlines())
    assert not doc.tables


@pytest.mark.parametrize("authors", [2, 3, 4])
@pytest.mark.parametrize("draw", ["byline", "names", "late"])
@pytest.mark.parametrize("headed", [False, True])
@pytest.mark.parametrize("lower", [False, True])
def test_a_full_width_abstract_keeps_each_author_with_their_address(tmp_path, authors, draw, headed, lower):
    title = "Annual surveys of wildlife in coastal habitats"
    names = [
        ["Leslie Gray", "Marine College", "Westport"],
        ["River Bell", "Research Centre", "Dunhill"],
        ["Chris Finch", "School of Physics", "Cliffside"],
        ["Bailey Moss", "City University", "Marina"],
    ][:authors]
    cells = [
        [t(46 + i * (520 // authors), 82 + j * 15, word, 10 if j else 12) for j, word in enumerate(group)]
        for i, group in enumerate(names)
    ]
    if draw != "byline":
        cells = list(zip(*cells, strict=True))
        if draw == "late":
            cells = cells[1:] + cells[:1]
    head = t(46, 48, title, 17, b"F2") + b"".join(item for group in cells for item in group)
    label = ["Summary"] if headed else []
    if headed:
        head += t(46, 146, label[0], 13, b"F2")
    abstract = [
        "Continuous measurements on both banks revealed marked variations between the depths",
        "of the channel at high and low tide. We compared data from four instruments and found",
        "that the speed of the current made a difference to the size of the waves at the banks.",
        "A longer survey would allow us to understand the effect on the farms near the estuary.",
    ]
    text = b"".join(t(46, 166 + 14 * i, words, 10) for i, words in enumerate(abstract))
    groups = []
    if lower:
        groups = [[f"Report {i} includes the readings for day {j}." for j in range(5)] for i in range(2)]
        text += b"".join(
            t(46 + i * 274, 252 + j * 13, line, 10)
            for i, lines in enumerate(groups)
            for j, line in enumerate(lines)
        )
    doc = doctwill.load(page(tmp_path / "authors.pdf", head + text))
    assert key(doc.content) == order([title], *names, label, abstract, *groups)
    assert not doc.tables


@pytest.mark.parametrize("space", [45, 12, 7])
def test_the_numbers_of_authors_stay_at_their_names(tmp_path, space):
    names = [body(b"Anna One"), up(b"1"), body(b", Berta Two"), up(b"2"), body(b", Clara Three"), up(b"1,2")]
    head = [
        runs(36, 740, (TITLE, 16, 0)),
        runs(36, 700, *names, body(b" and Dora Four"), up(b"2")),
    ]
    text = read(tmp_path, *paper(*head, space=space))
    names = "Anna One<sup>1</sup>, Berta Two<sup>2</sup>, Clara Three<sup>1,2</sup> and Dora Four<sup>2</sup>"
    assert names in text, text
    order = ["A paper", "Anna", "line 0 says", "line 25 says", *(line.decode() for line in SIDE)]
    assert in_order(text, order), text


@pytest.mark.parametrize("marker", ["*", "†", "1."])
@pytest.mark.parametrize("after", [False, True], ids=["before-right-column", "after-both"])
@pytest.mark.parametrize("closed", [False, True])
def test_a_footnote_cannot_interrupt_a_sentence_between_columns(tmp_path, marker, after, closed):
    left = [
        "The visiting committee arrived on",
        "a warm afternoon in early spring.",
        "We asked them to bring a report on",
        "the condition of the pier. The new",
        "method was chosen because the last",
        "attempt had proved unsuccessful.",
        "Two of the boats left the town in",
    ]
    right = [
        "the early morning. The others stayed",
        "until the storm passed over the hills.",
        "There were no further difficulties",
        "during the remainder of the work.",
        "Inspection of the storage sheds was",
        "postponed until next year, following",
        "changes to the original schedule.",
    ]
    if closed:
        left[-1] = "Two of the boats had already left."
        right[0] = "The others remained in the harbour"
    a = b"".join(t(62, 542 + 14 * n, line, 11) for n, line in enumerate(left))
    b = b"".join(t(324, 542 + 14 * n, line, 11) for n, line in enumerate(right))
    note = t(62, 640, marker + " Contact the author at the institute.", 11)
    content = a + (b + note if after else note + b)
    doc = doctwill.load(page(tmp_path / "notes.pdf", content))
    assert doc.content.count("Contact the author") == 1
    if closed:
        assert "already left." in doc.content
        assert "The others remained in the harbour" in doc.content
        if not after:
            assert doc.content.index("Contact the author") < doc.content.index("others remained")
    else:
        assert "town in the early morning" in doc.content
        assert order(left, right) in key(doc.content)
        assert doc.content.index("Contact the author") > doc.content.index("original schedule")


def test_short_lines_above_the_text_belong_to_the_title(tmp_path):
    head = [
        runs(36, 770, (b"Research Article", 10, 0)),
        runs(36, 740, (TITLE, 18, 0)),
        runs(36, 718, (b"in the hills", 18, 0)),
        runs(
            36,
            690,
            body(b"Anna One of the Institute for the Water of the Hills and the Rivers and Berta Two"),
        ),
        runs(36, 675, body(b"of the Lakes")),
    ]
    text = read(tmp_path, *paper(*head)).replace("#", "").replace("*", "")
    order = [
        "Research Article",
        "the lakes in the hills",
        "Berta Two of the Lakes",
        "line 0 says",
        "line 25",
        "Citation",
    ]
    assert in_order(text, order), text


def test_a_label_beside_the_title_is_no_part_of_it(tmp_path):
    """It has letters of its own size, and a blank between words is no wider than a
    third of their size."""
    head = [
        runs(122, 740, (b"OPEN", 16, 0)),
        runs(180, 740, (b"A paper about the water of", 24, 0)),
        runs(180, 712, (b"small rivers and lakes", 24, 0)),
        runs(180, 690, body(b"Anna One and Berta Two")),
    ]
    text = read(tmp_path, *paper(*head)).replace("#", "").replace("*", "")
    assert in_order(
        text, ["A paper about the water of small rivers and lakes", "Anna One", "line 25", "OPEN"]
    ), text


FIRST = [
    b"The study was received well and",
    b"it was published in the spring.",
    b"More about it stands in the book",
    b"that came out in the year after.",
    b"Its first part tells of the lakes",
    b"and its second one of the rivers.",
]


def numbered(*lines):
    return [b"number %d of the lines that fill" % k for k in range(*lines)]


def test_columns_of_text_are_no_side_column(tmp_path):
    """The first of them has words that a side column has too, and the last one is
    short, so most lines begin at the second one."""
    left, middle, right = FIRST + numbered(34), numbered(34, 79), numbered(79, 107)
    page = [*column(36, 734, left), *column(216, 734, middle), *column(396, 734, right)]
    text = read(tmp_path, *page)
    order = [
        "The study",
        "one of the rivers.",
        "number 0 of",
        "number 33 of",
        "number 34 of",
        "number 78 of",
        "number 79 of",
    ]
    assert in_order(text, order), text


def test_a_side_column_beside_a_text_in_columns(tmp_path):
    """The text is read in its columns, and what stands above them line by line: the
    spaces behind the names, one below the other, are no space between columns."""
    names = [b"Anna Catharina de One", b"Bertram William Two", b"Cora Elisabeth Six", b"Dorothea von der Ten"]
    authors = [[body(name), up(b"1"), (names[k - 1], BODY, 0, 12), up(b"2")] for k, name in enumerate(names)]
    head = [
        *column(170, 740, [TITLE[:32], TITLE[33:]], size=18, step=22),
        *[runs(170, 690 - 15 * k, *line) for k, line in enumerate(authors)],
    ]
    page = [*head, *column(36, 734, SIDE, size=7, step=30)]
    page += [*column(170, 600, numbered(40)), *column(380, 600, numbered(40, 60))]
    text = read(tmp_path, *page).replace("#", "").replace("*", "")
    order = [
        TITLE.decode(),
        *(f"{a.decode()}<sup>1</sup>" for a in names),
        "number 0 of",
        "number 39 of",
        "number 40 of",
    ]
    assert in_order(text, [*order, "number 59 of", *(line.decode() for line in SIDE)]), text
    for k, name in enumerate(names):
        assert f"{name.decode()}<sup>1</sup> {names[k - 1].decode()}<sup>2</sup>" in text, text


@pytest.mark.parametrize("title", [0, 20])
@pytest.mark.parametrize(("summary", "lines"), [(12, 24), (20, 10)])
def test_a_side_column_beside_the_abstract_alone(tmp_path, summary, lines, title):
    """Below them the text begins in two columns, whether most lines of the page are
    theirs or those of the abstract. The first column can begin with a title."""
    names = [
        body(b"Anna One"),
        up(b"1"),
        body(b", Berta Two"),
        up(b"2"),
        body(b" and Clara Three"),
        up(b"1,2"),
    ]
    told = [
        b"sentence %d of the summary about the water of the hills and the rivers" % k for k in range(summary)
    ]
    top = 640 - 13 * summary
    page = [runs(36, 740, (TITLE, 16, 0)), runs(36, 712, *names)]
    page += [*column(36, 680, SIDE, size=8, step=22), *column(200, 680, told)]
    page += [runs(36, top + 20, (b"The lakes", 11, 0))] if title else []
    page += [*column(36, top, numbered(lines)), *column(318, top, numbered(lines, 2 * lines))]
    text = read(tmp_path, *page).replace("#", "").replace("*", "")
    order = [
        TITLE.decode(),
        "Berta Two<sup>2</sup>",
        *(line.decode() for line in told),
        *(line.decode() for line in SIDE),
        *(["The lakes"] if title else []),
        *(line.decode() for line in numbered(2 * lines)),
    ]
    assert in_order(text, order), text


def test_the_name_of_the_journal_comes_before_a_title_beside_the_side_column(tmp_path):
    """The title begins at the edge of the abstract. The marks of the authors stand high, and some a
    little behind the name, where the page has a picture between them."""
    names = [body(b"Anna One,"), up(b"a", 8, 5.2), (b"Berta Two,", BODY, 0, 4), up(b"b", 8, 5.2, 14)]
    names += [(b"Clara Three", BODY, 0, 4), up(b"a", 8, 5.2), body(b" and Dora Four"), up(b"b", 8, 5.2)]
    told = [b"sentence %d of the summary about the water of the hills and the rivers" % k for k in range(12)]
    page = [runs(36, 760, (b"Journal of the Hills", 14, 0)), *column(36, 700, SIDE, size=8, step=30)]
    page += [*column(200, 730, [TITLE[:32], TITLE[33:]], size=16, step=18), runs(200, 690, *names)]
    page += [*column(200, 670, told), *column(36, 480, numbered(24)), *column(318, 480, numbered(24, 48))]
    text = read(tmp_path, *page).replace("#", "").replace("*", "")
    authors = (
        "Anna One,<sup>a</sup> Berta Two, <sup>b</sup> Clara Three<sup>a</sup> and Dora Four<sup>b</sup>"
    )
    order = ["Journal of the Hills", TITLE.decode(), authors, *(line.decode() for line in told)]
    order += [line.decode() for line in SIDE + numbered(48)]
    assert in_order(text, order), text


@pytest.mark.parametrize(
    ("size", "step", "lines"),
    [
        (9, 12, "Dahl MK, Motalleb J, / Nyberg L, Sand M, Sand M, / Nyberg J, Kuhn MK, One M,"),
        (7, 10, "One J, Motalleb R, Nyberg MK, / Two R, Hansen M, Isgaard L, / Walser M, and Three MK,"),
        (9, 12, "Kuhn L, Three M, Kuhn J, / Kuhn L, Three R, Hansen R, / Motalleb M, Three R, Hansen R,"),
    ],
    ids=["ends", "begins", "same"],
)
def test_boxes_behind_the_names_of_a_citation_draw_no_table(tmp_path, size, step, lines):
    page = []
    for k, line in enumerate(lines.encode().split(b" / ")):
        # The lines end at one place, and the boxes of two lines touch each other.
        x, y = 300 - w(line, size), 600 - step * k
        for part in re.findall(rb"and|\w+ \w+,", line):
            if part != b"and":
                page.append(b"1 g %.2f %.2f %.2f %d re f 0 g" % (x, y - 3, w(part, size), step))
            page.append(runs(x, y, (part, size, 0)))
            x += w(part + b" ", size)
    page += column(100, 700, numbered(6)) + column(100, 500, numbered(6, 12))
    text = read(tmp_path, *page)
    assert "|" not in text and "<table" not in text and lines.replace(" /", "") in text, text


def test_a_turned_strip_at_the_edge_says_nothing_about_the_columns(tmp_path):
    strip = b"BT /F1 9 Tf 0 1 -1 0 604 300 Tm (Journal of the Water of the Hills) Tj ET"
    left, right = FIRST + numbered(40), numbered(40, 92)
    text = read(tmp_path, strip, *column(36, 740, left), *column(292, 734, right))
    assert in_order(
        text, ["The study", "one of the rivers.", "number 39 of", "number 40 of", "number 91 of"]
    ), text
