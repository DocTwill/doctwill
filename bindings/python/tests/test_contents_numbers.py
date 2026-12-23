"""The number of a page stands beside its title in contents, wherever a page paints it: behind the title, or in front of
it as in a magazine."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas

FONT, SIZE = "Times-Roman", 11
LEFT, RIGHT, TOP, STEP, SHEETS = 72, 300, 700, 20, 90
TITLES = [
    ["The Mill by the River"],
    ["Flour and Water"],
    ["The Flood and the Repairs in the", "Winter after It"],
    ["The Second Wheel"],
    ["Who Paid the Miller"],
    ["The Oven in the Cellar of the Old", "House and the Bread for the Village"],
    ["The Railway"],
    ["The Last Harvest"],
]
PAGES = [4, 6, 10, 13, 13, 26, 33, 41]
MORE = [
    ["The Garden"],
    ["A Walk to the Lake"],
    ["Letters from the Readers of", "Our Last Number"],
    ["Calendar"],
]
LATER = [48, 52, 57, 60]
STORY = ["Three owners in forty years, and none of them", "could keep the water out of the cellar."]


class Page:
    """A page on which the parts of the entries can be painted in any order."""

    def __init__(self, path, name="Contents"):
        self.path = path
        self.canvas = Canvas(str(path), pagesize=(612, 792), invariant=1)
        self.canvas.setFont("Times-Bold", 16)
        self.canvas.drawString(LEFT, TOP + 40, name)

    def write(self, x, y, text, right=False, size=SIZE, font=FONT):
        self.canvas.setFont(font, size)
        (self.canvas.drawRightString if right else self.canvas.drawString)(x, y, str(text))

    def lines(self):
        for _ in range(SHEETS):
            self.canvas.showPage()
        self.canvas.save()
        document = doctwill.load(self.path)
        assert not any(block["kind"].startswith("table") for block in document.blocks), document.content
        return [line for line in document.content.split("\n") if line]


def places(titles, top=TOP, more=0):
    """The baseline of the first line of each title."""
    out = []
    for title in titles:
        out.append(top)
        top -= STEP + 12 * (len(title) - 1) + more
    return out


def behind(titles, pages):
    return [f"{' '.join(title)}\t{page}" for title, page in zip(titles, pages, strict=True)]


def front(titles, pages):
    return [f"{page} {' '.join(title)}" for title, page in zip(titles, pages, strict=True)]


@pytest.mark.parametrize("last", [False, True], ids=["first line", "last line"])
@pytest.mark.parametrize("group", [2, 3, 5, 8])
def test_numbers_painted_behind_a_few_titles(tmp_path, group, last):
    """The number stands on the first or on the last line of its title."""
    page, tops = Page(tmp_path / "a.pdf"), places(TITLES)
    for start in range(0, len(TITLES), group):
        for top, title in list(zip(tops, TITLES))[start : start + group]:
            for n, line in enumerate(title):
                page.write(LEFT, top - 12 * n, line)
        for top, title, number in list(zip(tops, TITLES, PAGES))[start : start + group]:
            page.write(RIGHT, top - 12 * (len(title) - 1) * last, number, right=True)
    assert page.lines() == ["# Contents", *behind(TITLES, PAGES)]


def test_two_columns_with_their_numbers_apart(tmp_path):
    page = Page(tmp_path / "a.pdf")
    columns = [(0, TITLES, PAGES), (260, MORE, LATER)]
    for shift, titles, _ in columns:
        for top, title in zip(places(titles), titles):
            for n, line in enumerate(title):
                page.write(LEFT + shift, top - 12 * n, line)
    for start in range(0, 8, 3):
        for shift, titles, pages in columns:
            for top, title, number in list(zip(places(titles), titles, pages))[start : start + 3]:
                page.write(RIGHT + shift, top - 12 * (len(title) - 1), number, right=True)
    assert page.lines() == ["# Contents", *behind(TITLES, PAGES), *behind(MORE, LATER)]


def test_stories_below_the_titles(tmp_path):
    """A newsletter paints each title with its story, and then the numbers."""
    page = Page(tmp_path / "a.pdf", "Inhalt")
    titles = [title for title in TITLES if len(title) == 1]
    tops = places(titles, more=40)
    for top, (title,) in zip(tops, titles):
        page.write(LEFT, top, title, font="Times-Bold")
        for n, line in enumerate(STORY):
            page.write(LEFT, top - 13 * (n + 1), line, size=9)
    for top, number in zip(tops, PAGES):
        page.write(RIGHT + 60, top, f"S. {number}", right=True, font="Times-Bold")
    lines = page.lines()
    assert lines[1::2] == [f"**{title}\tS. {number}**" for (title,), number in zip(titles, PAGES)]
    assert lines[2::2] == [" ".join(STORY)] * len(titles)


@pytest.mark.parametrize("place", ["line", "large", "middle", "second", "huge"])
@pytest.mark.parametrize("first", ["numbers", "titles", "groups"])
def test_numbers_in_front_of_the_titles(tmp_path, first, place):
    """On the line of the title, in larger type there, between two lines, on the second one, or as high as both."""
    titles = (
        [[*title, "by a Neighbour"][:2] for title in TITLES]
        if place in ("middle", "second", "huge")
        else TITLES
    )
    page, tops = Page(tmp_path / "a.pdf", "Inhaltsverzeichnis"), places(titles, more=8)
    size, below = {
        "line": (SIZE, 0),
        "large": (22, 4),
        "middle": (SIZE, 6),
        "second": (SIZE, 12),
        "huge": (26, 14),
    }[place]

    def numbers(part):
        for top, number in list(zip(tops, PAGES))[part]:
            page.write(LEFT, top - below, number, size=size)

    def words(part):
        for top, title in list(zip(tops, titles))[part]:
            for n, line in enumerate(title):
                page.write(LEFT + 50, top - 12 * n, line)

    parts = [slice(n, n + 3) for n in range(0, 8, 3)] if first == "groups" else [slice(None)]
    for part in parts:
        for draw in (words, numbers) if first == "titles" else (numbers, words):
            draw(part)
    assert page.lines() == ["# Inhaltsverzeichnis", *front(titles, PAGES)]


def test_two_columns_with_numbers_in_front(tmp_path):
    page = Page(tmp_path / "a.pdf", "Sumario")
    columns = [(0, TITLES, PAGES), (260, MORE, LATER)]
    for shift, titles, pages in columns:
        for top, number in zip(places(titles), pages):
            page.write(LEFT + shift, top, number)
        for top, title in zip(places(titles), titles):
            for n, line in enumerate(title):
                page.write(LEFT + 30 + shift, top - 12 * n, line)
    assert page.lines() == ["# Sumario", *front(TITLES, PAGES), *front(MORE, LATER)]


def test_another_text_stays_beside_the_contents(tmp_path):
    """It is painted between the titles and their numbers."""
    page, tops = Page(tmp_path / "a.pdf"), places(TITLES)
    for top, title in zip(tops, TITLES):
        for n, line in enumerate(title):
            page.write(LEFT, top - 12 * n, line)
    words = [
        "This number is about the mill.",
        "All of its owners have written",
        "to us, and their letters are",
        "on the last pages.",
    ]
    for n, line in enumerate(words):
        page.write(360, TOP - 13 * n, line)
    for top, title, number in zip(tops, TITLES, PAGES):
        page.write(RIGHT, top - 12 * (len(title) - 1), number, right=True)
    lines = page.lines()
    assert [line for line in lines if "\t" in line] == behind(TITLES, PAGES)
    assert " ".join(words) in lines


@pytest.mark.parametrize("name", ["Contents", "The Mill"])
def test_the_numbers_of_the_lines_stay_apart(tmp_path, name):
    """A brief counts its lines at the margin, also on the page of its contents."""
    page = Page(tmp_path / "a.pdf", name)
    for n in range(12):
        page.write(LEFT, TOP - 24 * n, n + 1)
    words = [
        "The",
        "mill",
        "was",
        "sold",
        "in",
        "the",
        "spring",
        "and",
        "the",
        "new",
        "owner",
        "paid",
        "for",
        "the",
        "repairs",
        "of",
        "the",
        "wheel",
    ]
    for n in range(12):
        page.write(LEFT + 40, TOP - 24 * n, " ".join((words[n:] + words)[:9]))
    text = "\n".join(page.lines())
    assert " ".join((words[3:] + words)[:9]) in text and "4 " + " ".join((words[3:] + words)[:9]) not in text


def test_only_contents_have_numbers_in_front(tmp_path):
    """Nothing on this page names contents. What the numbers count there is not known."""
    page, tops = Page(tmp_path / "a.pdf", "Prizes of the Fair"), places(TITLES)
    for top, number in zip(tops, PAGES):
        page.write(LEFT, top, number)
    for top, title in zip(tops, TITLES):
        for n, line in enumerate(title):
            page.write(LEFT + 50, top - 12 * n, line)
    assert not set(front(TITLES, PAGES)) & set(page.lines())
