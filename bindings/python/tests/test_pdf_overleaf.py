"""Paragraphs of a PDF that go on behind the end of a page: one text, in two blocks with their own page."""

import doctwill
import pytest
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from reportlab.pdfgen.canvas import Canvas
from test_pdf_paragraphs import FIFTH, FOURTH, LAST, MORE, THIRD, WORDS, broken
from test_pdf_paragraphs import FONT as TIMES

ROOM = 360


def pages(path, *parts, size=10, foot=True, font=TIMES):
    """A file with one page for each part: lines, or a line with its place, size and font."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    for number, lines in enumerate(parts, 41):
        y = 740
        for line in lines:
            text, x, em, face = line if isinstance(line, tuple) else (line, 72, size, font)
            canvas.setFont(face, em)
            canvas.drawString(x, y, text)
            y -= 1.3 * size
        if foot:
            canvas.setFont(TIMES, 9)
            canvas.drawCentredString(252, 40, str(number))
        canvas.showPage()
    canvas.save()
    return doctwill.load(path / "a.pdf")


def texts(document):
    return [text for text in document.content.split("\n\n") if text]


def lines(*words):
    return [line for text in words for line in broken(text, ROOM)]


@pytest.mark.parametrize("at", [1, 2])
def test_a_paragraph_goes_on_behind_the_end_of_a_page(tmp_path, at):
    first, second = broken(MORE, ROOM)[:at], broken(MORE, ROOM)[at:]
    found = pages(tmp_path, [*lines(WORDS, THIRD), *first], [*second, *lines(LAST, FOURTH)])
    assert texts(found) == [WORDS, THIRD, MORE, LAST, FOURTH]
    halves = " ".join(first), " ".join(second)
    raw = found.content.encode()
    blocks = [(b["source"]["page"], raw[b["start"] : b["end"]].decode()) for b in found.blocks]
    assert blocks == [(1, WORDS), (1, THIRD), (1, halves[0]), (2, halves[1]), (2, LAST), (2, FOURTH)]


def test_a_sentence_can_be_longer_than_a_page(tmp_path):
    long = " ".join(["the mill by the river ground the corn of nine villages and"] * 30)
    words = f"In that year {long} it stood until the flood."
    all_lines = lines(words)
    found = pages(tmp_path, [*lines(WORDS), *all_lines[:9]], all_lines[9:20], [*all_lines[20:], *lines(LAST)])
    assert texts(found) == [WORDS, words, LAST]


def small(text, room=380):
    return [(line, 72, 8, TIMES) for line in broken(text, room)]


NOTE = "a The county keeps the old maps of the river in the cellar of its hall."
CAPTION = "Figure 2. The two bridges of the town and the mill on the other bank of the river."


@pytest.mark.parametrize("below", [[], [NOTE]], ids=["nothing below", "a note below"])
@pytest.mark.parametrize("above", [[], [CAPTION]], ids=["nothing above", "a caption above"])
def test_what_stands_between_the_halves_stays_on_its_page(tmp_path, below, above):
    """It goes out of the way of the sentence, and the pages stay in order."""
    first, second = broken(MORE, ROOM)[:2], broken(MORE, ROOM)[2:]
    found = pages(
        tmp_path,
        [*lines(WORDS, THIRD), *first, *([""] if below else []), *small(" ".join(below))],
        [*small(" ".join(above)), *([""] if above else []), *second, *lines(LAST)],
    )
    assert texts(found) == [WORDS, THIRD, *below, MORE, *above, LAST]
    raw, boxes = found.content.encode(), found.metadata["block_boxes"]
    told = [(b["source"]["page"], raw[b["start"] : b["end"]].decode()) for b in found.blocks]
    halves = [(1, " ".join(first)), (2, " ".join(second))]
    assert told == [
        *((1, text) for text in [WORDS, THIRD, *below]),
        *halves,
        *((2, text) for text in [*above, LAST]),
    ]
    tops = {text: boxes[str(i)][1] for i, (_, text) in enumerate(told)}
    assert all(tops[text] > tops[halves[0][1]] for text in below)
    assert all(tops[text] < tops[halves[1][1]] for text in above)


def test_a_table_stays_a_table_between_the_halves(tmp_path):
    first, second = broken(MORE, ROOM)[:2], broken(MORE, ROOM)[2:]
    rows = [("Year", "Mills", "Bridges"), ("1720", "9", "2"), ("1811", "7", "3"), ("1902", "4", "5")]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(TIMES, 10)
    for i, line in enumerate([*lines(WORDS, THIRD), *first]):
        canvas.drawString(72, 740 - 13 * i, line)
    canvas.showPage()
    canvas.setFont(TIMES, 10)
    canvas.grid([72, 172, 272, 372], [760 - 18 * i for i in range(5)])
    for i, row in enumerate(rows):
        for j, cell in enumerate(row):
            canvas.drawString(76 + 100 * j, 748 - 18 * i, cell)
    for i, line in enumerate([*second, *lines(LAST)]):
        canvas.drawString(72, 660 - 13 * i, line)
    canvas.save()
    found = doctwill.load(tmp_path / "a.pdf")
    assert [text for text in texts(found) if "|" not in text] == [WORDS, THIRD, MORE, LAST]
    (table,) = found.tables
    raw = found.content.encode()
    held = [
        raw[b["start"] : b["end"]].decode() for b in found.blocks[table["start_block"] : table["end_block"]]
    ]
    assert "Bridges" in held[0] and "1902" in held[-1]
    assert found.content.index("Bridges") > found.content.index(MORE)


def test_the_last_paragraph_of_a_page_can_begin_in_another_column(tmp_path):
    """Its place is there, and its last line is found by its words."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    middle = broken(MORE, 220)
    for part in [
        [[*broken(WORDS, 220), *middle[:2]], [*middle[2:], *broken(FOURTH, 220)[:-3]]],
        [[*broken(FOURTH, 220)[-3:], *broken(LAST, 220)], broken(FIFTH, 220)],
    ]:
        canvas.setFont(TIMES, 10)
        for x, column in zip((60, 320), part, strict=True):
            for i, line in enumerate(column):
                canvas.drawString(x, 740 - 12 * i, line)
        canvas.showPage()
    canvas.save()
    assert texts(doctwill.load(tmp_path / "a.pdf")) == [WORDS, MORE, FOURTH, LAST, FIFTH]


def test_a_paragraph_of_one_line_below_a_title_goes_on(tmp_path):
    """The lines above the title show the edge of the column."""
    title = ("The bridge of the lower town", 72, 14, "Times-Bold")
    foot = [*lines(WORDS, THIRD), "", title, "", *broken(MORE, ROOM)[:1]]
    found = pages(tmp_path, foot, [*broken(MORE, ROOM)[1:], *lines(LAST)])
    assert [text.lstrip("# ") for text in texts(found)] == [WORDS, THIRD, title[0], MORE, LAST]


TITLE = ("The Mills of the Lower River", 72, 16, "Times-Bold")


@pytest.mark.parametrize(
    "foot, head",
    [
        ([], lines(MORE)),
        (lines(WORDS)[:1], lines(LAST)),
        (lines(MORE)[:2], [TITLE, "", *lines(LAST)]),
        (lines(MORE)[:1] + ["of the old"], ["the mill", "the inn", "the bridge"]),
        (lines(MORE)[:2], [(line, 72, 7, TIMES) for line in lines(MORE)[2:]]),
        (lines(MORE)[:2], ["- the first of the wheels", "- the second of the wheels", *lines(LAST)]),
    ],
    ids=["a full stop", "a capital letter", "a title", "a short line", "smaller letters", "a list"],
)
def test_another_text_begins_on_the_next_page(tmp_path, foot, head):
    found = pages(tmp_path, [*lines(WORDS, THIRD), *foot], head)
    last = max(b["end"] for b in found.blocks if b["source"]["page"] == 1)
    assert found.content.encode()[last : last + 2] == b"\n\n"


def test_a_slide_of_one_line_does_not_go_on(tmp_path):
    """No other line shows where a column of its page ends."""
    found = pages(
        tmp_path, ["what we have learnt from the flood"], ["our plans for the next spring"], foot=False
    )
    assert len(texts(found)) == 2


CHINESE = (
    "河边的磨坊为九个村庄磨面，直到那年春天的洪水冲走了水轮和半个底层。没有人受伤，因为磨坊主在夜里听见了冰裂的声音。"
    "两年以后，兄弟们在对岸建了一座更大的磨坊，铁轴是用船从海边运来的。旧的磨石今天还在旅店的花园里，夏天孩子们坐在上面。"
    "议会在市场楼上的大厅里开了三个晚上的会，听取了每一位船主的话，并在收获之前把清单送到了县里。"
)


@pytest.mark.parametrize("at", [2, 3])
def test_no_blank_comes_between_two_chinese_letters(tmp_path, at):
    """The first sentence ends with the second line, and the third one ends within a sentence."""
    pdfmetrics.registerFont(UnicodeCIDFont("STSong-Light"))
    rows = [CHINESE[:29], CHINESE[29:58], *(CHINESE[i : i + 29] for i in range(58, len(CHINESE), 29))]
    found = pages(tmp_path, rows[:at], rows[at:], font="STSong-Light", size=12)
    assert "".join(found.content.split()) == CHINESE
    assert len(texts(found)) == (1 if at == 3 else 2)


def test_the_word_that_the_end_of_a_page_cuts_is_whole(tmp_path):
    foot = "The council met in the hall above the market and heard the owners of the har-"
    head = "bour and of the boats for three evenings before it wrote its list to the county."
    found = pages(tmp_path, [*lines(WORDS, THIRD), foot], [head, *lines(FIFTH)])
    assert texts(found) == [WORDS, THIRD, foot[:-1] + head, FIFTH]


def test_full_width_table_precedes_text_resuming_in_one_column(tmp_path):
    """A spanning table opens the page before either column starts."""
    path = tmp_path / "wide.pdf"
    canvas = Canvas(str(path), invariant=1)
    canvas.setFont(TIMES, 10)
    first, second = broken(MORE, 210)[:2], broken(MORE, 210)[2:]
    for i, line in enumerate([*broken(WORDS, 210), *broken(THIRD, 210), *first]):
        canvas.drawString(72, 740 - 13 * i, line)
    canvas.showPage()
    canvas.setFont(TIMES, 10)
    canvas.grid([72, 222, 372, 522], [760 - 18 * i for i in range(5)])
    for i, row in enumerate(
        [("Year", "Output", "Capacity"), ("1710", "9", "17"), ("1762", "8", "14"), ("1850", "4", "9")]
    ):
        for j, cell in enumerate(row):
            canvas.drawString(76 + 150 * j, 748 - 18 * i, cell)
    for i, line in enumerate([*second, *broken(LAST, 210)]):
        canvas.drawString(72, 661 - 13 * i, line)
    for i, line in enumerate(broken(FOURTH, 210)):
        canvas.drawString(312, 661 - 13 * i, line)
    canvas.save()
    doc = doctwill.load(path)
    assert doc.content.index("Capacity") < doc.content.index(second[0])
    assert doc.content.count("Capacity") == 1
    assert doc.blocks[doc.tables[0]["start_block"]]["source"]["page"] == 2


@pytest.mark.parametrize("where", ["before", "after"])
@pytest.mark.parametrize("label", ["DUTY MANAGER", "Chief Engineer"])
def test_a_bold_label_stays_before_its_statement_across_a_page_break(tmp_path, where, label):
    """A new speaker can complete the previous speaker's sentence."""
    first, second = broken(MORE, ROOM)[:2], broken(MORE, ROOM)[2:]
    mark = (label, 72, 10, "Times-Bold")
    left = [*lines(WORDS, THIRD), *first]
    right = [*second, *lines(LAST, FOURTH)]
    if where == "before":
        left.extend(["", mark])
    else:
        right[:0] = [mark, ""]
    doc = pages(tmp_path, left, right)
    text = doc.content
    assert text.index(first[-1]) < text.index(label) < text.index(second[0]), text
    raw = text.encode()
    blocks = [(raw[b["start"] : b["end"]].decode(), b["source"]["page"]) for b in doc.blocks]
    assert [page for words, page in blocks if label in words] == [1 if where == "before" else 2]


def test_a_bold_figure_caption_can_still_interrupt_a_continuation(tmp_path):
    first, second = broken(MORE, ROOM)[:2], broken(MORE, ROOM)[2:]
    doc = pages(
        tmp_path,
        [*lines(WORDS, THIRD), *first],
        [("Figure 4. Side view", 72, 10, "Times-Bold"), "", *second, *lines(LAST, FOURTH)],
    )
    assert MORE in doc.content
    assert doc.content.count("Figure 4") == 1


@pytest.mark.parametrize("where", ["before", "after"])
@pytest.mark.parametrize(
    ("annotation", "size"),
    [("Q", 10), ("West 12", 10), ("Average annual cost 2015", 10), ("Survey area", 8)],
)
def test_bold_chart_annotations_do_not_start_a_new_statement(tmp_path, where, annotation, size):
    first, second = broken(MORE, ROOM)[:2], broken(MORE, ROOM)[2:]
    mark = (annotation, 72, size, "Times-Bold")
    left = [*lines(WORDS, THIRD), *first]
    right = [*second, *lines(LAST, FOURTH)]
    if where == "before":
        left.extend(["", mark])
    else:
        right[:0] = [mark, ""]
    doc = pages(tmp_path, left, right)
    assert MORE in doc.content
    assert doc.content.count(annotation) == 1
