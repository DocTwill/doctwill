"""Lines that a program paints in pieces are read as they stand on the page.

Layout and printing programs cut a line wherever they like: into pieces of a few letters, each at
its own place, some shown as a string and some as an array of strings (ISO 32000-1, 9.4.3). The
places in the file are right, so the line is read from left to right whatever shows its pieces.
"""

import itertools
import math
import random
import re

import doctwill
import pytest
from test_pdf_actual_text import DESCRIPTOR, USUAL, stream, usual, write
from test_pdf_page_titles import tagged
from test_pdf_page_titles import width as plain

LINES = [
    "Growing tomatoes on a balcony in the city",
    "Choose a pot that holds ten litres and has a hole in the floor;",
    "water that cannot run off makes the roots rot in a few days.",
    "Tie the stem to a stick as soon as it is as long as a hand.",
]


def width(text, size):
    return sum(usual(c) for c in text.encode("cp1252")) * size / 1000


def pdf(tmp_path, body, name="pieces.pdf"):
    path = tmp_path / name
    write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 4 0 R"
            b"/Resources<</Font<</Face 5 0 R>>>>>>",
            4: stream(body.encode("cp1252")),
            5: USUAL,
            6: DESCRIPTOR,
        },
    )
    return path


def shown(piece, way):
    """A piece as a string, as an array of one string or of two with a little kerning between them."""
    if way == "string" or len(piece) < 2:
        return f"({piece}) Tj"
    return f"[({piece[0]}) 17 ({piece[1:]})] TJ"


@pytest.mark.parametrize("size", [6, 11, 18])
@pytest.mark.parametrize("lengths", [(1, 2, 3), (1, 1, 2, 1), (4, 2, 7)])
@pytest.mark.parametrize("every", [2, 3, 5])
def test_pieces_of_a_line_stand_in_their_order_however_they_are_shown(tmp_path, size, lengths, every):
    ops, y, count = [f"BT /Face {size} Tf"], 760.0, 0
    for line in LINES:
        x, rest = 50.0, line
        while rest:
            piece, rest = rest[: lengths[count % len(lengths)]], rest[lengths[count % len(lengths)] :]
            way = "string" if count % every else "array"
            ops.append(f"1 0 0 1 {x:.3f} {y:.2f} Tm {shown(piece, way)}")
            x += width(piece, size)
            count += 1
        y -= 1.6 * size
    ops.append("ET")
    content = doctwill.load(pdf(tmp_path, "\n".join(ops))).content
    assert re.sub(r"[\s#]+", " ", content).strip() == " ".join(LINES)


def words(path):
    """The words of a file as load() and as ingest() give them, without the marks of Markdown."""
    passages = " ".join(chunk["text"] for part in doctwill.ingest(path) for chunk in part.chunks)
    return [re.sub(r"[\s#|]+|-{3,}", " ", text).split() for text in (doctwill.load(path).content, passages)]


def cut(line, places, x, y, size, tag="P"):
    """The pieces of a line of Helvetica, each an element of its own."""
    ends = [0, *(place for place in places if place < len(line)), len(line)]
    return [
        (tag, [[round(x + plain(line[:start]) * size / 10, 3), y, size, False, line[start:end]]])
        for start, end in itertools.pairwise(ends)
    ]


MORE = [
    "In June the plant wants food once a week.",
    "Pick off the shoots that grow between a leaf and the stem, or the plant puts all its strength",
    "into leaves. Brown spots come from water on them, so pour it on the soil in the early morning.",
    "A cold night in May",
    "Bring the pots in, or lay an old sheet over them, when the evening is clear and still.",
    "The first fruit is ripe about ten weeks later. It comes off the stem with a light turn, and",
    "the green ones ripen on a window sill, next to an apple.",
]


@pytest.mark.parametrize("seed", range(8))
def test_pieces_of_a_line_are_one_line_whatever_their_tags_say(tmp_path, seed):
    """Word tags each piece of a line with tracked changes, and lists some of them behind the page."""
    dice = random.Random(seed)
    size, first, later, y = dice.choice([8, 10, 11]), [], [], 740
    for line in LINES + MORE:
        y -= round(1.4 * size)
        places = sorted(dice.sample(range(1, len(line)), dice.randint(0, 3)))
        for k, piece in enumerate(cut(line, places, 60, y, size)):
            (later if k and dice.random() < 0.6 else first).append(piece)
    path = tagged(tmp_path / "tracked.pdf", [("", first + later)])
    for found in words(path):
        assert found == " ".join(LINES + MORE).split()


def test_a_number_that_touches_its_title_stands_behind_it(tmp_path):
    titles = ["Scope of the works", "Access to the site", "Noise and working hours", "Handing over"]
    ends = [f" {'.' * (30 - len(title))} {4 + 7 * i}" for i, title in enumerate(titles)]
    first = [cut(title, (), 60, 700 - 16 * i, 10)[0] for i, title in enumerate(titles)]
    later = [cut(t + e, (len(t),), 60, 700 - 16 * i, 10)[1] for i, (t, e) in enumerate(zip(titles, ends))]
    path = tagged(tmp_path / "contents.pdf", [("", first + later)])
    found = re.sub(r"[.\s|]+", " ", doctwill.load(path).content)
    assert [found.find(f"{title} {4 + 7 * i}") >= 0 for i, title in enumerate(titles)] == [True] * 4, found


@pytest.mark.parametrize("gap", [0, 0.3, 2])
def test_columns_keep_the_order_of_their_tags(tmp_path, gap):
    """Two columns of a scan can stand so close that a line of one touches a line of the other."""
    left = ["Bees need a dry box", "The lid must be tight", "Leave enough honey"]
    right = ["Mice come in the cold", "A narrow door helps", "Look at it in spring"]
    start = 60 + max(plain(line) for line in left) + 10 * gap
    columns = [
        ("P", [[x, 700 - 13 * i, 10, False, line] for i, line in enumerate(column)])
        for x, column in ((60, left), (round(start, 2), right))
    ]
    found = " ".join(doctwill.load(tagged(tmp_path / "columns.pdf", [("", columns)])).content.split())
    assert found == " ".join(left + right)


def results(tmp_path, columns, seed):
    """A page of a database program, which draws the cells of each row in an order of its own."""
    dice = random.Random(100 * columns + seed)
    streets = ["Mill Road", "Old Bridge", "Station Yard", "Castle Hill", "Lower Quay", "West Gate"]
    kinds = [
        lambda i: f"{i + 1}/59",
        lambda i: streets[i % 6],
        lambda i: str(dice.randint(2000, 2490)),
        lambda i: f"00:{20 + i // 4}:{dice.randint(10, 59)}.{dice.randint(10, 99)}",
        lambda i: f"{4 + i // 20:02}:{dice.randint(10, 59)}",
        lambda i: f"{6 + 5 * i}/402",
        lambda i: f"{4 + 4 * i}/258",
        lambda i: f"+00:{i // 3:02}:{dice.randint(10, 59)}",
        lambda i: f"{dice.randint(1, 9)},{dice.randint(100, 999)}.{dice.randint(10, 99)}",
        lambda i: dice.choice(["open", "closed", "waiting", "sent"]),
        lambda i: str(dice.randint(1, 9)),
        lambda i: f"{dice.choice('ABCDEFG')}{dice.randint(10, 99)}",
    ]
    kinds = dice.sample(kinds, columns)
    rows = [[kind(i) for kind in kinds] for i in range(55)]
    size, order = 6, dice.sample(range(columns), columns)
    widths = [max(width(row[c], size) for row in rows) for c in range(columns)]
    gap = min((510 - sum(widths)) / (columns - 1), dice.uniform(1, 5) * size)
    places = [40 + sum(widths[:c]) + c * gap for c in range(columns)]
    ops = [
        f"q 0 0 0 rg BT /Face {size} Tf 1 0 0 1 {places[c]:.3f} {790 - 8 * i} Tm ({row[c]}) Tj ET Q"
        for i, row in enumerate(rows)
        for c in order
    ]
    return rows, pdf(tmp_path, "\n".join(ops), f"results-{columns}-{seed}.pdf")


# Pages of which a second reading joined cells, and some that were right.
@pytest.mark.parametrize("columns, seed", [(9, 4), (9, 49), (9, 60), (4, 7), (7, 8), (12, 3)])
def test_cells_of_a_row_that_are_drawn_in_any_order_stay_apart(tmp_path, columns, seed):
    rows, path = results(tmp_path, columns, seed)
    for found in words(path):
        text = f" {' '.join(found)} "
        assert [row for row in rows if f" {' '.join(row)} " not in text] == []


@pytest.mark.parametrize("size", [10, 14, 18])
@pytest.mark.parametrize("shift", [0.03, 0.05])
def test_words_with_a_shadow_are_said_once(tmp_path, size, shift):
    """A slide paints its words twice, and beside a chart with many points the page is read a second time."""
    lines = [
        "Un deuxième bateau pour l’île : pourquoi ?",
        "1. Plus de visiteurs chaque année",
        "En 2024, le vieux bateau a transporté 214 000 personnes",
        "En 2025, elles étaient déjà 263 000, dont la moitié en été",
        "Pendant 31 jours, les derniers arrivés ont dû attendre le lendemain",
        "2. Ce que changerait un deuxième bateau",
        "Une traversée par heure, même en février",
        "De la place pour les vélos, qui restent aujourd’hui à quai",
        "Un bateau de réserve quand l’autre est au chantier",
        "3. Ce que cela coûte",
        "4,2 millions pour le bateau, dont un tiers payé par la région",
        "Deux équipages de plus, avec cinq employés chacun",
    ]
    wave = (f"{40 + 0.1 * i:.3f} {60 + 25 * math.sin(i / 9):.3f} l" for i in range(6000))
    ops = ["0.6 0.7 0.9 RG 0.5 w 40 60 m", *wave, "S"]
    for i, line in enumerate(lines):
        x, y = 40, 790 - 2 * size * i
        for piece in re.findall(r"[ -~]+|[^ -~]", line):
            for color, off in (("0.2 g", shift * size), ("0 0 0.6 rg", 0)):
                place = f"{x + off:.3f} {y - off:.3f}"
                ops.append(f"BT {color} /Face {size} Tf 1 0 0 1 {place} Tm ({piece}) Tj ET")
            x += width(piece, size)
    for found in words(pdf(tmp_path, "\n".join(ops))):
        assert found == " ".join(lines).split()
