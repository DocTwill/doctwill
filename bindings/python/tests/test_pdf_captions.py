"""Generated PDFs: captions that the page text tears apart, and text that has to stay as it is."""

import re
from collections import Counter

import doctwill
import pytest

W, H = 612, 792
FONTS = {"r": "Helvetica", "b": "Helvetica-Bold", "i": "Helvetica-Oblique"}
TAGS = re.compile(r"(</?[bi]>)")


class Page:
    """Draw with y counted from the top of the page. <b> and <i> change the font inside a line."""

    def __init__(self, canvas):
        self.canvas = canvas
        self.drawn = Counter()

    def text(self, x, y, value, size=9.0):
        font = "r"
        for part in TAGS.split(value):
            if TAGS.fullmatch(part):
                font = "r" if part[1] == "/" else part[1]
            elif part:
                self.canvas.setFont(FONTS[font], size)
                self.canvas.drawString(x, H - y, part)
                x += self.canvas.stringWidth(part, FONTS[font], size)
        self.drawn.update(letters(TAGS.sub("", value)))
        return x

    def lines(self, x, y, lines, size=9.0, step=12.0):
        for line in lines:
            self.text(x, y, line, size)
            y += step
        return y

    def middle(self, x, y, value, size=9.0):
        self.text(x - self.canvas.stringWidth(value, FONTS["r"], size) / 2, y, value, size)


def letters(text):
    return Counter(c for c in text if c.isalnum())


class Result:
    def __init__(self, path, page):
        self.doc = doctwill.load(path)
        raw = self.doc.content.encode()
        self.blocks = [(b["kind"], raw[b["start"] : b["end"]].decode()) for b in self.doc.blocks]
        self.drawn = page.drawn

    def text(self):
        return [text for kind, text in self.blocks if not kind.startswith("table")]

    def rows(self):
        return [text for kind, text in self.blocks if kind.startswith("table")]

    def box(self, text):
        n = [text for _, text in self.blocks].index(text)
        return self.doc.metadata["block_boxes"][str(n)]

    def complete(self):
        """No letter of the page comes or goes."""
        return letters(self.doc.content) == self.drawn


def read(path, draw):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(W, H), invariant=1)
    page = Page(canvas)
    draw(page)
    canvas.showPage()
    canvas.save()
    return Result(path, page)


PROSE = [
    "The plants were kept in one house and each of them had its own pot of soil that",
    "we weighed twice a week. Those that had no water for ten days lost their leaves",
    "at the end of the trial and were taken out of the house for the second count of",
    "all stems, which two members of the team did without knowing the group.",
]
COLUMN = [
    "The plants were kept in one house and each of",
    "them had its own pot of soil that we weighed",
    "twice a week. Those that had no water for ten",
    "days lost their leaves at the end of the trial",
    "and were taken out of the house for the second",
    "count of all stems, which two members of the",
    "team did without knowing the group.",
]
ROWS = [
    ("Plot", "Stems", "Leaves", "Weight"),
    *((f"North {n}", f"{20 + n}", f"{411 + n}", f"{n}.5") for n in range(6)),
]


def columns(page, y):
    for x in (56, 316):
        end = page.lines(x, y, COLUMN, 10, 13)
    return end


def table(page, y, ruled=True, xs=(60, 160, 250, 340)):
    """Rows with a border around each cell, or only in columns."""
    step = 16 if ruled else 12
    for n, row in enumerate(ROWS):
        for x, value in zip(xs, row, strict=True):
            page.text(x + 4, y + step * n + 11, value, 8)
    end = y + step * len(ROWS)
    if ruled:
        for n in range(len(ROWS) + 1):
            page.canvas.line(xs[0], H - y - step * n, 440, H - y - step * n)
        for x in (*xs, 440):
            page.canvas.line(x, H - y, x, H - end)
    return end


TRIAL = [
    (
        "<b>Figure 2.</b> Height of the plants in the second week of the trial (<i>p</i> < 0.05) and in the last week"
        " (<i>p</i> < 0.01) for both"
    ),
    "groups, with the range in each week.",
]
PANELS = [
    " Growth of the plants in both groups over time. Shown are the mean height",
    "(with the range) for the watered plants (<b>left</b>) and for the plants without water (<b>right</b>) in",
    "each week of the trial; (<b>A</b>) in the first year, (<b>B</b>) in the second year.",
]
PLAIN = (
    " Growth of the plants in both groups over time. Shown are the mean height (with the range) for the watered"
    " plants (left) and for the plants without water (right) in each week of the trial; (A) in the first year,"
    " (B) in the second year."
)


def figure(page, lines, size=8.5):
    """A figure across both columns of a page and its caption."""
    y = columns(page, 60) + 10
    page.canvas.rect(56, H - y - 120, 500, 110)
    end = page.lines(56, y + 136, lines, size, 11)
    columns(page, end + 14)
    return y + 136


def test_pieces_that_a_font_change_scattered_come_together(tmp_path):
    result = read(tmp_path / "scattered.pdf", lambda page: figure(page, TRIAL))
    assert result.complete()
    # Band-aware two-column splitting keeps the full-width caption intact on the
    # first pass without tearing it across the inline italic font switch.
    caption = (
        "**Figure 2.** Height of the plants in the second week of the trial (*p* < 0.05) and in the last week"
        " (*p* < 0.01) for both groups, with the range in each week."
    )
    assert caption in result.text()
    # Nothing is left of the pieces, and the columns around them have not changed.
    prose = " ".join(COLUMN)
    assert sorted(re.sub(r"\s+", " ", t) for t in result.text()) == sorted([caption] + 4 * [prose])
    # The box is that of the printed lines.
    x0, y0, x1, y1 = result.box(caption)
    assert (x0, round(y1 - y0)) == (56, 20) and 460 < x1 < 480


@pytest.mark.parametrize("ruled", [True, False])
@pytest.mark.parametrize("name", ["Table 2.", "Figure 2."])
def test_lines_of_a_caption_become_one_block_beside_a_table(tmp_path, name, ruled):
    lines = [f"<b>{name}</b>{PANELS[0]}", *PANELS[1:]]

    def draw(page):
        y = page.lines(60, 60, PROSE, 10, 13) + 14
        if name.startswith("Table"):
            y = table(page, page.lines(60, y, lines), ruled)
        else:
            y = page.lines(60, table(page, y, ruled) + 20, lines)
        page.lines(60, y + 24, PROSE, 10, 13)

    result = read(tmp_path / "beside.pdf", draw)
    assert result.complete()
    assert [t.replace("*", "") for t in result.text() if name in t] == [name + PLAIN]
    # The table still names its own blocks.
    (found,) = result.doc.tables
    rows = result.blocks[found["start_block"] : found["end_block"]]
    assert [text for _, text in rows] == result.rows()
    assert len(rows) == found["rows"] == len(ROWS)
    for row, (_, text) in zip(ROWS, rows, strict=True):
        assert [c.strip() for c in text.splitlines()[0].strip("|").split("|")] == list(row)


def test_labels_in_the_picture_keep_their_own_letters(tmp_path):
    def draw(page):
        y = table(page, page.lines(60, 60, PROSE, 10, 13), ruled=False) + 10
        for x, letter, side in ((80, "A", "left"), (260, "B", "right")):
            page.canvas.rect(x, H - y - 100, 120, 90)
            page.text(x - 14, y + 20, f"<b>{letter}</b>", 11)
            page.text(x + 10, y + 112, side, 8)
        page.lines(60, y + 134, [f"<b>Figure 2.</b>{PANELS[0]}", *PANELS[1:]])

    result = read(tmp_path / "labels.pdf", draw)
    assert result.complete()
    text = [t.replace("*", "") for t in result.text()]
    assert "Figure 2." + PLAIN in text
    assert {"A", "B", "left", "right"} <= set(text)


def test_small_name_above_its_title_belongs_to_the_caption(tmp_path):
    def draw(page):
        page.text(60, 100, "TABLE 1", 6.5)
        title = [
            "Stems and leaves of the plants that had water in each week of the trial and of",
            "those that had none.",
        ]
        table(page, page.lines(60, 111, title, 8.5, 10.5))

    result = read(tmp_path / "small.pdf", draw)
    assert result.complete()
    (caption,) = result.text()
    assert caption == (
        "TABLE 1 Stems and leaves of the plants that had water in each week of the trial and of those that had none."
    )


@pytest.mark.parametrize(
    ("prose", "end", "start", "word"),
    [
        # The file writes the word in one piece too.
        ("We weighed them according to the rule.", "accord-", "ing", "according"),
        ("ACCORDING to the rule we weighed them.", "accord-", "ing", "according"),
        # Nothing in the file tells, and "ing" is no word of its own: a divided word is far more common than a
        # compound divided at its hyphen.
        ("We weighed them by the same rule.", "accord-", "ing", "according"),
        # Both parts stand alone as words, and the whole never does.
        ("The term ran long.", "long-", "term", "long-term"),
        # It does if it stands inside a line, also in another form of the word.
        ("The ground-water was low. Groundwater is clear.", "ground-", "water", "ground-water"),
        ("A web-server counts. These webservers are new.", "web-", "servers", "web-servers"),
        # A part of a longer word, and two words that share their end.
        ("The metaanalytic and analytic view.", "meta-analy-", "tic", "meta-analytic"),
        ("The leftand side and the left side.", "left-", "and right-hand", "left- and right-hand"),
        # The hyphen of a longer word stays, and no space comes behind it.
        ("We met them in the house.", "face-", "to-face", "face-to-face"),
        ("Upto now we weighed them.", "up-", "to-date", "up-to-date"),
    ],
)
def test_file_decides_about_a_word_that_the_line_divides(tmp_path, prose, end, start, word):
    def draw(page):
        page.text(60, 60, prose, 10)
        lines = [
            f"Table 4. Stems and leaves of the plants with water in each week, {end}",
            f"{start} to the plot.",
        ]
        table(page, page.lines(60, 100, lines))

    result = read(tmp_path / "divided.pdf", draw)
    assert result.complete()
    assert result.text() == [
        prose,
        f"Table 4. Stems and leaves of the plants with water in each week, {word} to the plot.",
    ]
    # Every later block still has its own text.
    assert [row.splitlines()[0].split("|")[1].strip() for row in result.rows()] == [row[0] for row in ROWS]


def test_divided_word_of_a_caption_in_one_piece(tmp_path):
    def draw(page):
        page.text(60, 60, "We weighed them according to the rule.", 10)
        lines = ["Figure 4. Height of the plants in each week of the trial, accord-", "ing to the plot."]
        page.lines(60, 100, [f"<i>{line}</i>" for line in lines])
        page.lines(60, 160, PROSE, 10, 13)

    result = read(tmp_path / "whole.pdf", draw)
    assert (
        "*Figure 4. Height of the plants in each week of the trial, according to the plot.*" in result.text()
    )
    assert re.sub(r"\s+", " ", result.text()[-1]) == " ".join(PROSE)
    assert result.complete()


def test_titles_on_lines_of_their_own_stay_apart(tmp_path):
    titles = ["Table 3", "Income by region", "Years ended 31 December"]

    def draw(page):
        for n, title in enumerate(titles):
            page.middle(250, 100 + 13 * n, title, 10)
        table(page, 140)

    result = read(tmp_path / "titles.pdf", draw)
    assert result.text() == titles


@pytest.mark.parametrize(
    "end,joined", [(".", False), (", for both groups and all houses of the trial.", True)]
)
def test_short_line_with_a_full_stop_ends_a_caption(tmp_path, end, joined):
    caption = "<b>Figure 2.</b> Height of the plants in each week (<i>p</i> < 0.05)" + end
    below = "The plants were kept in one house and each of them had its own pot of soil that we weighed."

    def draw(page):
        y = columns(page, 60) + 10
        page.canvas.rect(56, H - y - 120, 500, 110)
        page.text(56, y + 136, caption, 8.5)
        # No more room than between the lines of a caption.
        columns(page, page.lines(56, y + 149, [below], 8.5) + 14)

    result = read(tmp_path / "below.pdf", draw)
    assert result.complete()
    text = [t.replace("*", "") for t in result.text()]
    caption = TAGS.sub("", caption)
    assert (f"{caption} {below}" in text) == joined
    assert ({caption, below} <= set(text)) != joined


def test_sentence_about_a_figure_is_no_caption(tmp_path):
    lines = [
        "The height of the plants in both groups differed from the second week on, as shown in",
        "Figure 7. The plants that had water grew faster (<i>p</i> < 0.05) than those that had none and",
        "had more leaves at the end.",
    ]

    def draw(page):
        table(page, page.lines(60, 60, lines, 10, 13) + 10)

    result = read(tmp_path / "sentence.pdf", draw)
    text = [t.replace("*", "").replace("( ", "(") for t in result.text()]
    printed = " ".join(TAGS.sub("", line) for line in lines)
    assert " ".join(text) == printed
    # A caption would begin with the number and leave half a sentence above it.
    assert printed[printed.index("Figure 7.") :] not in text


def test_address_of_a_link_is_not_lost(tmp_path):
    address = "https://www.example.org/plots/map"

    def draw(page):
        y = figure(page, TRIAL)
        page.canvas.linkURL(address, (200, H - y - 3, 420, H - y + 9))

    result = read(tmp_path / "link.pdf", draw)
    linked = re.findall(rf"\[([^\]]*)\]\({re.escape(address)}\)", result.doc.content)
    # Only the words inside x=200..420 belong to the link; "Height of the plants in the"
    # (left of x=200) and "< 0.01) for both" (right of x=420) stay plain text.
    assert letters("".join(linked)) == letters("second week of the trial (p < 0.05) and in the last week (p")
    assert "Height of the plants in the [" in result.doc.content
    assert "< 0.01) for both" in result.doc.content
    assert letters(result.doc.content.replace(address, "")) == result.drawn


def test_caption_printed_twice_is_left_alone(tmp_path):
    def draw(page):
        y = table(page, page.lines(60, 60, PROSE, 10, 13) + 10)
        for shift in (0, 3):
            page.lines(60 + shift, y + 20 + shift, [f"<b>Figure 2.</b>{PANELS[0]}", *PANELS[1:]])

    result = read(tmp_path / "shadow.pdf", draw)
    # Both prints stay, each whole: the letters of the second one in its order, as the blanks between
    # overlapping prints are a guess. The page is listed as read in paint order for the text around
    # its ruled table, not for a caption put together.
    whole = [re.sub(r"[\s*]", "", t) for t in result.text() if "Figure" in t]
    assert whole == 2 * [re.sub(r"\s", "", "Figure 2." + PLAIN)]
    assert result.doc.metadata.get("reflowed_pages") == [1]


def test_list_of_figures_keeps_its_entries(tmp_path):
    lines = [f"Figure {n}. Growth of the plants in plot {n} {'.' * 40} {n + 10}" for n in range(1, 13)]
    result = read(tmp_path / "index.pdf", lambda page: table(page, page.lines(60, 60, lines) + 10))
    # A tab stands for the leaders of an entry.
    assert re.sub(r"[ .\t]+", " ", " ".join(result.text())) == re.sub(r"[ .]+", " ", " ".join(lines))
    # Listed for the text around its ruled table, which is read in paint order.
    assert result.doc.metadata.get("reflowed_pages") == [1]


def test_numbers_that_stood_apart_do_not_become_one(tmp_path):
    """The print has no blank between a raised number and the one before it."""

    def draw(page):
        y = page.lines(
            60, 100, ["Table 5. Plants with a weight of more than 10", "grams in both years of the trial."]
        )
        page.text(
            60 + page.canvas.stringWidth("Table 5. Plants with a weight of more than 10", "Helvetica", 9),
            96,
            "2",
            6,
        )
        table(page, y)

    result = read(tmp_path / "raised.pdf", draw)
    assert "102" not in result.doc.content


def test_many_captions_of_equal_words(tmp_path):
    """Every line offers the same words again and again."""
    words = "of the plants in the plot of the plants in the plot of the plants in the plot"

    def draw(page):
        for n in range(30):
            for x in (40, 320):
                page.lines(x, 40 + 24 * n, [f"<b>Figure {n + 1}.</b> Growth {words[: 30 + n]}", words], 6, 8)

    result = read(tmp_path / "equal.pdf", draw)
    assert result.complete()
