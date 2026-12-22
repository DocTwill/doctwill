"""A page of several columns is read one column after the other.

The gutter of a page that is found first can lie between two pairs of columns, or beside a pair.
Each half is then parted again, or the two columns that it holds are woven into each other line
by line. The columns of a table, whose rows count, are not read that way.
"""

import random

import doctwill
import pytest
from test_pdf_order import key, page, t, width

TITLE = "The river report of the year"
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


def order(*parts):
    return key(" ".join(line for part in parts for line in part))


@pytest.mark.parametrize("mixed", [False, True], ids=["in-turn", "mixed"])
@pytest.mark.parametrize("gutter", [10, 14, 18])
@pytest.mark.parametrize("count", [2, 3, 4])
def test_columns_are_read_one_after_the_other(tmp_path, count, gutter, mixed):
    size = 9 if count < 4 else 7
    texts = prose(count, gutter, 40, size)
    content = t(60, 60, TITLE, 18) + beside(texts, gutter, size=size, mixed=mixed)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *texts) in key(text), text


def test_the_article_above_comes_before_the_one_below(tmp_path):
    texts = prose(3, 18, 48)
    above, below = [text[:24] for text in texts], [text[24:] for text in texts]
    second = "A second report on the harbour of the town"
    content = t(60, 60, TITLE, 18) + beside(above, 18)
    content += t(60, 390, second, 18) + beside(below, 18, top=420)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *above, [second], *below) in key(text), text


def test_a_block_apart_below_the_columns_follows_them(tmp_path):
    texts = prose(3, 18, 30)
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
