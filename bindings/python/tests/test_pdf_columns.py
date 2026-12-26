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


@pytest.mark.parametrize("size", [11, 17])
@pytest.mark.parametrize("order", [[0, 1, 2, 3], [0, 2, 1, 3], [2, 3, 0, 1]], ids=["across", "down", "late"])
@pytest.mark.parametrize("right", [235, 340])
def test_short_texts_belong_to_their_own_titles(tmp_path, size, order, right):
    words = ["Opening times", "Support desk", "Mondays and Fridays", "555 0140"]
    runs = [
        t(72, 100, words[0], size, b"F2"),
        t(right, 100, words[1], size, b"F2"),
        t(72, 134, words[2], 11),
        t(right, 134, words[3], 11),
    ]
    shown = b"".join(runs[n] for n in order)
    doc = doctwill.load(page(tmp_path / "sections.pdf", shown))
    assert key(doc.content) == key(" ".join(words[n] for n in (0, 2, 1, 3)))
    assert not doc.tables
    assert not doc.metadata.get("ordered_table_pages")


def test_a_row_of_values_under_column_headers_stays_a_row(tmp_path):
    words = ["Fixed expenses", "Variable expenses", "119.50", "201.25"]
    text = b"".join(
        t(72 + 232 * (i % 2), 100 + 34 * (i // 2), word, 11, b"F2" if i < 2 else b"F1")
        for i, word in enumerate(words)
    )
    doc = doctwill.load(page(tmp_path / "values.pdf", text))
    assert key(doc.content) == key(" ".join(words))


@pytest.mark.parametrize("gap", [28, 51, 109])
@pytest.mark.parametrize("paired", [True, False], ids=["names-first", "portraits"])
@pytest.mark.parametrize("repeated", [False, True], ids=["vignettes", "repeated-name"])
def test_each_portrait_keeps_its_name(tmp_path, gap, paired, repeated):
    names = ["Morgan Avery", "Warren Reed"]
    stories = [
        [
            "Morgan is an independent artist",
            "who works in the north and uses",
            "materials found locally to make",
            "ceramics for private collectors.",
        ],
        [
            "Warren started his career as an",
            "architect and stayed on to lead",
            "the construction project of the",
            "city railway station last year.",
        ],
    ]
    if not repeated:
        stories[0][0] = "She is an artist. She is a potter"
        stories[1][0] = "He is a designer. He began as an"
    labels = [t(72 + col * 260, 110, name, 11) for col, name in enumerate(names)]
    texts = [
        b"".join(t(72 + col * 260, 110 + gap + 13 * i, line, 11) for i, line in enumerate(story))
        for col, story in enumerate(stories)
    ]
    panels = labels + texts if paired else [labels[0], texts[0], labels[1], texts[1]]
    doc = doctwill.load(page(tmp_path / "portraits.pdf", b"".join(panels)))
    assert key(doc.content) == order([names[0]], stories[0], [names[1]], stories[1])


@pytest.mark.parametrize("size", [11, 13, 17])
@pytest.mark.parametrize("gap", [23, 74])
@pytest.mark.parametrize("late", [False, True], ids=["titles-first", "titles-last"])
def test_titles_painted_in_a_separate_pass_stand_before_their_text(tmp_path, size, gap, late):
    headings = ["Market opening", "Harbour closing"]
    stories = [
        [
            "The market opens at sunrise and",
            "runs through the early morning.",
            "People from local farms bring in",
            "produce by road from the hills.",
        ],
        [
            "The harbour closes on Fridays to",
            "allow staff to check the lamps.",
            "Crews on night shifts tie boats",
            "along the western pier at dusk.",
        ],
    ]
    titles = b"".join(t(72 + i * 260, 90, name, size, b"F2") for i, name in enumerate(headings))
    body = b"".join(
        t(72 + i * 260, 90 + gap + row * 13, word, 11)
        for i, story in enumerate(stories)
        for row, word in enumerate(story)
    )
    shown = body + titles if late else titles + body
    doc = doctwill.load(page(tmp_path / "headings.pdf", shown))
    assert key(doc.content) == order([headings[0]], stories[0], [headings[1]], stories[1])
    assert not doc.tables


def test_four_headings_drawn_together_stay_with_their_paragraphs(tmp_path):
    names = ["Market opening", "Harbour closing", "Island trips", "Garden visits"]
    bodies = []
    titles = []
    expected = []
    for i, name in enumerate(names):
        x = 72 + 260 * (i % 2)
        top = 90 + 230 * (i // 2)
        lines = [
            f"The announcement of event {i + 1} is",
            "available from the visitor office.",
            "Arrangements can change in poor",
            "weather. Please ask for updates.",
        ]
        bodies.extend(t(x, top + 74 + 13 * n, text, 11) for n, text in enumerate(lines))
        titles.append(t(x, top, name, 17, b"F2"))
        expected.append(order([name], lines))
    doc = doctwill.load(page(tmp_path / "late.pdf", b"".join(bodies + titles)))
    assert all(key(doc.content).count(paragraph) == 1 for paragraph in expected)
    assert not doc.tables


@pytest.mark.parametrize("across", [True, False], ids=["articles", "columns"])
@pytest.mark.parametrize("wrapped", [False, True], ids=["short", "tall"])
@pytest.mark.parametrize("columns", [False, True], ids=["drawn-across", "drawn-down"])
def test_two_interrupted_sentences_show_which_way_the_page_flows(tmp_path, across, wrapped, columns):
    pieces = [
        ["The first survey covered all houses", "where restoration work began before"],
        ["the recent flood. All houses were", "examined again the following day."],
        ["The local school committee decided", "to restore the assembly hall after"],
        ["the school term. The new roof will", "be completed before the next term."],
    ]
    panels = []
    for n, part in enumerate(pieces):
        row, column = divmod(n, 2)
        if not across:
            row, column = column, row
        lines = part
        if wrapped:
            words = " ".join(part).split()
            lines = [" ".join(words[i : i + 4]) for i in range(0, len(words), 4)]
        top = 98 + (120 if wrapped else 94) * row
        text = b"".join(t(60 + 260 * column, top + 13 * i, line, 11) for i, line in enumerate(lines))
        panels.append((column if columns else row, row if columns else column, text))
    runs = b"".join(data for _, _, data in sorted(panels))
    doc = doctwill.load(page(tmp_path / "articles.pdf", runs))
    assert key(doc.content) == order(*pieces)
    raw = doc.content.encode()
    assert len(doc.blocks) == 4
    for i, block in enumerate(doc.blocks):
        text = raw[block["start"] : block["end"]].decode()
        assert key(text) == order(pieces[i])
        x, y = doc.metadata["block_boxes"][str(i)][:2]
        row, column = divmod(i, 2)
        assert (x > 300) == bool(column if across else row)
        assert (y > 150) == bool(row if across else column)


@pytest.mark.parametrize("across", [True, False], ids=["articles", "columns"])
def test_the_first_reading_can_have_joined_the_wrong_column_edges(tmp_path, across):
    panels = [
        [
            "The river fishermen sent notice to",
            "the residents of the western hills",
            "during the first half of September",
            "while the level of the water was",
        ],
        [
            "still high. The landing had to be",
            "cleared of several tonnes of sand.",
            "The work should be finished early",
            "in the morning of the first day.",
        ],
        [
            "Friends of the city library asked",
            "the local council to pay for four",
            "new shelves for the reference books",
            "and a cabinet for storing all the",
        ],
        [
            "journals and magazines. Members",
            "pledged to donate the rest of the",
            "furniture before the festival in",
            "the first days of autumn.",
        ],
    ]
    painted = [0, 1, 2, 3] if across else [0, 2, 1, 3]
    gap = 63 if across else 122
    runs = b"".join(
        t(60 + 260 * (i % 2), 88 + gap * (i // 2) + 13 * j, line, 11)
        for i, k in enumerate(painted)
        for j, line in enumerate(panels[k])
    )
    doc = doctwill.load(page(tmp_path / "articles.pdf", runs))
    assert key(doc.content) == order(*panels)
    assert not doc.tables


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


def test_two_authors_beside_each_other_are_read_before_the_columns(tmp_path):
    """White across the whole page parts them from the text, so nobody reads a column between the two."""
    left, right = prose(2, 18, 40)
    authors = [
        ["Anna Berger", "School of rivers and bridges", "Town college, Graz"],
        ["Boris Adler", "Office of the old harbour", "Town council, Linz"],
    ]
    content = t(60, 60, TITLE, 18) + beside([left, right], 18, top=150)
    for x, author in zip((100, 360), authors, strict=True):
        content += b"".join(t(x, 84 + 11 * n, line) for n, line in enumerate(author))
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *authors, left, right) in key(text), text


@pytest.mark.parametrize("count", [5, 7])
@pytest.mark.parametrize("size", [9, 12])
def test_the_text_beside_the_first_point_of_an_agenda_is_read_before_the_other_points(tmp_path, size, count):
    """The view goes down all of the points and back up to the text, which was painted in its place."""
    names = [
        "THE AIM",
        "THE STAFF",
        "WHO CAME TO THE OLD BRIDGE",
        "THE MAYOR",
        "THE HARBOUR",
        "THE TOWN",
        "THE PLAN",
    ]
    points = [f"{n}. {name}" for n, name in enumerate(names[:count], 1)]
    text, last = prose(2, 18, 9)[0], ["HOW THE YEAR WAS FOR YOU", "SCHOOL", "WHAT YOU DO WELL"]
    content = t(60, 60, "THE TALK OF THE YEAR", 11, b"F2") + t(470, 60, "Paper 7", 11, b"F2")
    content += t(60, 90, points[0], size, b"F2")
    content += b"".join(t(200, 90 + 14 * n + 14 * (n > 6), line, size) for n, line in enumerate(text))
    content += b"".join(t(60, 243 + 28 * n, line, size, b"F2") for n, line in enumerate(points[1:]))
    content += b"".join(t(125, 212 + 28 * count + 25 * n, line, 10) for n, line in enumerate(last))
    found = key(doctwill.load(page(tmp_path / "a.pdf", content)).content).replace(key("Paper 7"), "")
    assert order(points[:1], text, points[1:], last) in found, found


@pytest.mark.parametrize("high", [0, 7])
@pytest.mark.parametrize("step", [80, 130])
@pytest.mark.parametrize("count", [3, 4])
def test_cards_are_read_row_by_row_and_each_of_them_whole(tmp_path, count, step, high):
    """White from side to side parts the rows, also where every second card stands a little higher."""
    names = ["The red bridge", "The old harbour", "The quiet road", "The north gate", "The small tower"]
    content, cards = t(60, 60, TITLE, 18), []
    for n in range(3 * count):
        lines = [f"{names[n % 5]} {n + 1}", f"built in {1801 + 7 * n}", "stone and wood"]
        top = 120 + n // count * step + high * (n % count % 2)
        for m, line in enumerate(lines):
            content += t(60 + n % count * 492 / count, top + 11 * m, line)
        cards.append(lines)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *cards) in key(text), text


@pytest.mark.parametrize(("count", "step", "pitch"), [(3, 100, 16), (4, 100, 16), (4, 130, 20)])
def test_a_line_that_several_cards_have_stays_in_its_card(tmp_path, count, step, pitch):
    """The cards were painted column by column and are read row by row. No line of one goes to another."""
    names = [
        "Bridge",
        "Harbour",
        "Road",
        "Gate",
        "Tower",
        "Mill",
        "School",
        "Market",
        "Garden",
        "Well",
        "Church",
        "Inn",
    ]
    kinds, times = ["stone", "wood", "brick"], ["all year", "in summer", "in spring", "on Mondays"]
    content, cards = t(60, 60, TITLE, 18), []
    for n in range(3 * count):
        kind, time = kinds[n * 5 % 3], times[n * 3 % 4]
        cards.append([names[n], f"Made of: {kind}", f"Opening: {time}", f"Number: {301 + 17 * n}"])
    for n in sorted(range(3 * count), key=lambda n: n % count):
        for m, line in enumerate(cards[n]):
            place = (60 + n % count * 492 / count, 130 + n // count * step + pitch * m)
            content += t(*place, line, 9 if m else 11, b"F1" if m else b"F2")
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *cards) in key(text), text


@pytest.mark.parametrize(("count", "step"), [(4, 190), (6, 190), (6, 160)])
def test_steps_that_stand_in_rows_are_read_by_their_numbers(tmp_path, count, step):
    """A picture stands below each step of a manual, and only the numbers say that it goes on beside it."""
    texts = [
        ["Take the cord off its hook, and then", "the screen with the small key."],
        ["Lift the cover off the wheel, and take", "the clip and the black ring out as", "shown."],
        [
            "Take the wheel and the ring out, then",
            "the end of the cord from the wheel,",
            "and pull it out at the foot.",
        ],
        ["Put the new cord in from below and tie", "its strap to the wheel."],
        ["Tie the ring to the end of the strap", "and use the lug to lead the strap", "into the frame."],
        [
            "Hang the hook at the end of the rail,",
            "put the ring, the clip and the cover",
            "back, and try it.",
        ],
    ]
    content, steps = t(60, 60, "A new cord for the rower", 18), []
    for n, lines in enumerate(texts[:count]):
        lines = [f"{n + 1}. {lines[0]}", *lines[1:]]
        for m, line in enumerate(lines):
            content += t(60 + 270 * (n % 2) + (14 if m else 0), 110 + step * (n // 2) + 14 * m, line, 11)
        steps.append(lines)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order(["A new cord for the rower"], *steps) in key(text), text


@pytest.mark.parametrize("count", [4, 6])
@pytest.mark.parametrize("down", [False, True], ids=["across", "down"])
@pytest.mark.parametrize("offset", [0, 3])
@pytest.mark.parametrize("end", [".", r"\)"])
def test_one_line_steps_keep_the_order_of_their_numbers(tmp_path, count, down, offset, end):
    instructions = [
        "Unplug the device.",
        "Release the latch.",
        "Slide the cover out.",
        "Clean the metal contacts.",
        "Replace the cover.",
        "Reconnect the plug.",
    ]
    steps = [f"{n + 1}{end} {words}" for n, words in enumerate(instructions[:count])]
    content = t(60, 60, "Service instructions", 18)
    # Always paint across. On one page the numbering runs down each column.
    for i in range(count):
        row, col = divmod(i, 2)
        n = col * (count // 2) + row if down else i
        content += t(60 + 270 * col, 110 + 160 * row + offset * col, steps[n], 11)
    doc = doctwill.load(page(tmp_path / "steps.pdf", content))
    assert key(doc.content) == key("Service instructions" + "".join(steps))
    assert not doc.tables
    assert not doc.metadata.get("ordered_table_pages")
    if not down:
        assert doc.metadata["reflowed_pages"] == [1]


@pytest.mark.parametrize("numbers", [[1, 1, 2, 2], [1, 2, 3, 5], [1.2, 2.3, 3.4, 4.5]])
def test_missing_or_repeated_steps_and_decimals_do_not_prove_row_order(tmp_path, numbers):
    rows = ["Unplug the device.", "Release the latch.", "Slide the cover out.", "Clean the contacts."]
    steps = [f"{n}. {words}" for n, words in zip(numbers, rows, strict=True)]
    content = t(60, 60, "Service instructions", 18)
    for i, words in enumerate(steps):
        content += t(60 + 270 * (i % 2), 110 + 160 * (i // 2), words, 11)
    doc = doctwill.load(page(tmp_path / "values.pdf", content))
    assert key(doc.content) == key("Service instructions" + "".join(steps[::2] + steps[1::2]))


@pytest.mark.parametrize("turns", [False, True], ids=["in-turn", "by-paragraph"])
@pytest.mark.parametrize("gap", [12, 30])
def test_a_law_in_two_languages_is_read_one_after_the_other(tmp_path, gap, turns):
    """Its paragraphs and its titles begin at the same heights, but no sentence goes on in the other column."""
    texts, at, top, painted, columns = prose(2, 18, 60), 0, 90, [[], []], [[], []]
    for n, lines in enumerate([(5, 4), (6, 7), (4, 4), (7, 5), (5, 6)]):
        if n == 3:
            for c, title in enumerate(["II. The view of the town", "II. The view of the river"]):
                painted[c].append(t(60 + 255 * c, top, title, 9, b"F2"))
                columns[c].append(title)
            top += 21
        for c, count in enumerate(lines):
            part = texts[c][at : at + count]
            part = [part[0].capitalize(), *part[1:-1], part[-1] + "."]
            painted[c].append(beside([part if c == n else [] for n in range(2)], 18, top=top))
            columns[c] += part
        at += max(lines)
        top += 11 * max(lines) + gap
    groups = zip(*painted, strict=True) if turns else painted
    parts = [part for group in groups for part in group]
    text = doctwill.load(page(tmp_path / "a.pdf", b"".join(parts))).content
    assert order(*columns) in key(text), text


@pytest.mark.parametrize("pen", ["thin", "wide"])
def test_a_line_between_two_columns_holds_each_of_them_together(tmp_path, pen):
    """Two leaflets beside each other have the same titles at the same heights, and are painted row by row."""
    texts, columns, content = prose(2, 30, 24), [[], []], b"305.5 100 1 610 re f\n"
    if pen == "wide":
        # Short strokes of a pen that is as wide as each piece of the line is high.
        pieces = [(100, 57), (157, 120), (277, 20), (297, 413)]
        content = b"".join(
            b"%d w 305.8 %.1f m 306.2 %.1f l S\n" % (h, y + h / 2, y + h / 2) for y, h in pieces
        )
    heads = [["The red bridge", "Model A 7"], ["The old harbour", "Model B 12"]]
    for c, head in enumerate(heads):
        content += b"".join(t(60 + 261 * c, 110 + 18 * n, line, 12, b"F2") for n, line in enumerate(head))
        columns[c] += head
    for n, (top, title) in enumerate([(180, "What it does"), (330, "What it costs")]):
        for c, text in enumerate(texts):
            part = [title, *text[8 * n : 8 * n + 5 + n], "a year"]
            content += t(60 + 261 * c, top, title, 12, b"F2")
            content += b"".join(t(60 + 261 * c, top + 16 + 11 * m, line) for m, line in enumerate(part[1:]))
            columns[c] += part
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order(*columns) in key(text), text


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
