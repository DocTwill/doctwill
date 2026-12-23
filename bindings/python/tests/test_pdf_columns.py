"""A page of several columns is read one column after the other.

The gutter of a page that is found first can lie between two pairs of columns, or beside a pair.
Each half is then parted again, or the two columns that it holds are woven into each other line
by line. The columns of a table, whose rows count, are not read that way.
"""

import random

import doctwill
import pytest
from test_pdf_order import FONTS, H, key, page, stream, t, width, write

TITLE = "The river report of the year"
# The type of a page with so many columns.
SIZES = {3: 8, 4: 6}
WORDS = [
    "the",
    "a",
    "of",
    "and",
    "to",
    "in",
    "on",
    "by",
    "for",
    "from",
    "river",
    "town",
    "harbour",
    "bridge",
    "report",
    "council",
    "staff",
    "water",
    "road",
    "plan",
    "budget",
    "year",
    "spring",
    "winter",
    "north",
    "south",
    "first",
    "second",
    "small",
    "large",
    "new",
    "old",
    "open",
    "quiet",
    "rose",
    "fell",
    "asked",
    "said",
    "found",
    "made",
    "kept",
    "sent",
    "read",
    "wrote",
    "paid",
    "built",
    "moved",
    "opened",
    "closed",
    "over",
    "under",
    "behind",
    "before",
    "after",
]


def beside(texts, gutter, top=90, size=9, mixed=False):
    """Justified columns of prose side by side, painted one after the other or in a mixed order."""
    room, cells = (492 - gutter * (len(texts) - 1)) / len(texts), []
    for c, text in enumerate(texts):
        for n, line in enumerate(text):
            space = (room - width(line, size)) / line.count(" ")
            place = (60 + c * (room + gutter), top + 11 * n)
            cells.append(b"%.3f Tw " % space + t(*place, line, size))
    if mixed:
        random.Random(1).shuffle(cells)
    return b"".join(cells) + b"0 Tw\n"


def prose(count, gutter, lines, size=9):
    """The lines of columns of running text. No two of them are the same."""
    room = (492 - gutter * (count - 1)) / count
    pick, texts = random.Random(count), []
    for _ in range(count):
        text, line = [], pick.choice(WORDS)
        while len(text) < lines:
            word = pick.choice(WORDS)
            if width(f"{line} {word}", size) > room:
                text.append(line)
                line = word
            else:
                line += f" {word}"
        texts.append(text)
    return texts


def articles(count, gutter, seed, size, low=700):
    """Columns of short articles, each below its number. Their lines do not stand at the same heights."""
    room, step = (492 - gutter * (count - 1)) / count, 1.2 * size
    pick, lines, content, number = random.Random(seed), [], b"", 0
    for c in range(count):
        left, top = 60 + c * (room + gutter), 90
        while True:
            number += 1
            title = f"Article {number}"
            part, line, long = [], pick.choice(WORDS), pick.randint(3, 12)
            while len(part) < long:
                word = pick.choice(WORDS)
                if width(f"{line} {word}", size) > room:
                    part.append(line)
                    line = word
                else:
                    line += f" {word}"
            if top + step * (len(part) + 1) > low:
                break
            content += b"0 Tw " + t(left + (room - width(title, size)) / 2, top, title, size)
            for n, line in enumerate(part):
                space = (room - width(line, size)) / line.count(" ") if n < len(part) - 1 else 0
                content += b"%.3f Tw " % space + t(left, top + step * (n + 1), line, size)
            lines += [title, *part]
            top += step * (len(part) + 1 + pick.choice([0.6, 1, 1.5]))
    return lines, content + b"0 Tw\n"


def order(*parts):
    return key(" ".join(line for part in parts for line in part))


@pytest.mark.parametrize("mixed", [False, True], ids=["in-turn", "mixed"])
@pytest.mark.parametrize("gutter", [10, 14, 18])
@pytest.mark.parametrize("count", [2, 3, 4, 5])
def test_columns_are_read_one_after_the_other(tmp_path, count, gutter, mixed):
    size = {4: 7, 5: 6.5}.get(count, 9)
    texts = prose(count, gutter, 40, size)
    content = t(60, 60, TITLE, 18) + beside(texts, gutter, size=size, mixed=mixed)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *texts) in key(text), text


@pytest.mark.parametrize(("count", "seed"), [(3, 1), (3, 2), (3, 6), (3, 22), (3, 34), (4, 2), (4, 15)])
def test_columns_of_short_articles(tmp_path, count, seed):
    """Some titles stand beside a line of the next column. The page as it was painted goes back up its columns there."""
    lines, content = articles(count, 9, seed, SIZES[count])
    text = doctwill.load(page(tmp_path / "a.pdf", t(60, 60, TITLE, 18) + content)).content
    assert order([TITLE], lines) in key(text), text


def test_the_article_above_comes_before_the_one_below(tmp_path):
    texts = prose(3, 18, 48)
    above, below = [text[:24] for text in texts], [text[24:] for text in texts]
    second = "A second report on the harbour of the town"
    content = t(60, 60, TITLE, 18) + beside(above, 18)
    content += t(60, 390, second, 18) + beside(below, 18, top=420)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *above, [second], *below) in key(text), text


def test_columns_that_were_painted_through_two_articles(tmp_path):
    """Each column was painted at once, with its part of the article above and its part of the one below."""
    texts, size = prose(3, 18, 48, 8), 8
    above, below = [text[:24] for text in texts], [text[24:] for text in texts]
    second = "A second report on the harbour of the town"
    content = t(60, 60, TITLE, 18) + t(60, 390, second, 18)
    for turn in range(3):
        for part, top in ((above, 90), (below, 420)):
            content += beside([part[turn] if c == turn else [] for c in range(3)], 18, top=top, size=size)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *above, [second], *below) in key(text), text


def test_two_lines_that_share_no_column_are_no_table(tmp_path):
    """The fields of a table stand below each other. Of these two lines only the first ones do."""
    text = prose(1, 0, 30)[0]
    signed = [(60, 500, "The clerk"), (400, 500, "The judge")]
    signed += [(60, 511, "Copy sent on"), (190, 511, "5 May"), (290, 511, "2021")]
    lines = [t(60, 90 + 11 * n, line) for n, line in enumerate(text)] + [t(*line) for line in signed]
    found = doctwill.load(page(tmp_path / "a.pdf", b"".join(lines))).content
    assert "|" not in found
    assert order(text, [line for *_, line in signed]) in key(found), found


@pytest.mark.parametrize("more", [1, 2, 12])
def test_a_column_that_ends_below_the_other_one_is_read_whole(tmp_path, more):
    left, right = prose(2, 18, 40)
    content = t(60, 60, TITLE, 18) + beside([left, right[: 40 - more]], 18)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], left, right[: 40 - more]) in key(text), text


def test_the_title_of_a_text_below_the_columns_stays_with_it(tmp_path):
    left, right = prose(2, 18, 40)
    right, text, title = right[:38], prose(1, 0, 6)[0], "What the town will do next"
    below = t(60, 90 + 11 * 40 + 24, title, 12) + beside([text], 0, top=90 + 11 * 40 + 42)
    content = t(60, 60, TITLE, 18) + beside([left, right], 18) + below
    found = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], left, right, [title], text) in key(found), found


@pytest.mark.parametrize("mixed", [False, True], ids=["in-turn", "mixed"])
@pytest.mark.parametrize("count", [2, 3])
def test_a_headline_across_the_columns_ends_those_above_it(tmp_path, count, mixed):
    texts, title = prose(count, 12, 44), "The harbour of the town opens again in spring"
    above, below = [text[:18] for text in texts], [text[18:] for text in texts]
    content = beside(above, 12, mixed=mixed) + t(60, 90 + 11 * 18 + 14, title, 16)
    content += beside(below, 12, top=90 + 11 * 18 + 40, mixed=mixed)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order(*above, [title], *below) in key(text), text


@pytest.mark.parametrize("count", [2, 3])
def test_a_block_apart_below_the_columns_follows_them(tmp_path, count):
    texts = prose(count, 18, 30)
    notes = ["Notes of the editor on the text", "are kept below the columns here"]
    below = b"".join(t(60, 90 + 11 * (34 + n), line) for n, line in enumerate(notes))
    content = t(60, 60, TITLE, 18) + beside(texts, 18) + below
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *texts, notes) in key(text), text


def test_a_line_that_ends_with_a_space_gets_no_second_one(tmp_path):
    texts = [[line + " " for line in text] for text in prose(3, 18, 40)]
    content = t(60, 60, TITLE, 18) + beside(texts, 18)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *texts) in key(text), text
    assert "  " not in text


def test_the_rows_of_a_table_without_rules_stay_together(tmp_path):
    names = ["Amsel", "Bussard", "Dohle", "Elster", "Fink", "Gimpel", "Habicht", "Kiebitz", "Lerche", "Meise"]
    towns = [
        "Aachen",
        "Bremen",
        "Dresden",
        "Erfurt",
        "Fulda",
        "Goslar",
        "Hameln",
        "Kassel",
        "Lindau",
        "Minden",
    ]
    rows = [
        (
            f"{towns[n % 10]} {names[n % 7]} and Partners",
            f"Office {names[(3 * n) % 10]} street {n + 11}",
            f"{names[(n + 4) % 10]} {towns[(n + 5) % 10]} of {1980 + n}",
            f"Account {4000 + 37 * n} is settled",
        )
        for n in range(40)
    ]
    content = t(60, 60, "Partners of the year", 18)
    for n, row in enumerate(rows):
        for c, cell in enumerate(row):
            content += t(60 + 126 * c, 90 + 11 * n, cell, 8)
    text = key(doctwill.load(page(tmp_path / "a.pdf", content)).content)
    assert [n for n, row in enumerate(rows) if key(" ".join(row)) not in text] == []


def test_a_link_over_two_lines_of_a_column(tmp_path):
    """Each line of a link has an area of its own. Across the columns they are two links, down a column they are one."""
    texts = prose(3, 18, 40)
    room = (492 - 2 * 18) / 3
    left = 60 + room + 18
    area = "<</Type/Annot/Subtype/Link/Rect[%.2f %.2f %.2f %.2f]/A<</S/URI/URI(https://example.org/plan)>>>>"
    tops = [90 + 11 * n for n in (20, 21)]
    links = [(area % (left, H - top - 2, left + room, H - top + 7)).encode() for top in tops]
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 %d]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>/Annots[98 0 R 99 0 R]>>" % H,
        4: stream(t(60, 60, TITLE, 18) + beside(texts, 18)),
        **FONTS,
        98: links[0],
        99: links[1],
    }
    text = doctwill.load(write(tmp_path / "a.pdf", objects)).content
    linked = " ".join(texts[1][20:22])
    assert f"[{linked}](https://example.org/plan)" in text
    assert order([TITLE], *texts) in key(text.replace("(https://example.org/plan)", "")), text
