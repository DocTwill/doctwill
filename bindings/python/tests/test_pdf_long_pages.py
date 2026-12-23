"""A page with very many drawing commands is read like the same page with few."""

from __future__ import annotations

import random
import time
from pathlib import Path

import doctwill
import pytest

# More than the 256 KB above which the reader looks for the text objects first and reads each one alone.
DRAWING = "0.9 G\n" + "".join(f"{n % 600} 10 m {n % 600} 11 l S\n" for n in range(16_000))


def page(folder: Path, name: str, content: str, tags: tuple[str, ...] = (), size: str = "612 792") -> str:
    """`tags` are the objects of a tree of tags from number 6 on; the first one is its root."""
    data = content.encode("latin-1")
    root = b"/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>" if tags else b""
    objects = [
        b"<</Type/Catalog/Pages 2 0 R%b>>" % root,
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 %b]/Contents 4 0 R/StructParents 0"
            b"/Resources<</Font<</F1 5 0 R>>>>>>"
        )
        % size.encode(),
        b"<</Length %d>>stream\n%b\nendstream" % (len(data), data),
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        *(tag.encode() for tag in tags),
    ]
    out, places = b"%PDF-1.4\n", []
    for number, body in enumerate(objects, 1):
        places.append(len(out))
        out += b"%d 0 obj\n%b\nendobj\n" % (number, body)
    start = len(out)
    size = len(objects) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size + b"".join(b"%010d 00000 n \n" % p for p in places)
    out += b"trailer<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (size, start)
    path = folder / f"{name}.pdf"
    path.write_bytes(out)
    return str(path)


def texts(first: str, words: list[str]) -> str:
    """One text object that sets a value, and later ones that use it."""
    parts = [f"BT /F1 10 Tf 1 0 0 1 72 740 Tm {first} (The value is set on this line.) Tj ET"]
    for block, y in enumerate(range(700, 100, -90)):
        lines = " T* ".join(f"({w} of block {block} goes on to the end of its line) Tj" for w in words)
        parts.append(f"BT /F1 10 Tf 1 0 0 1 72 {y} Tm {lines} ET")
    return "\n".join(parts) + "\n"


@pytest.mark.parametrize(
    "first",
    ["12 TL", "0 -12 TD", "12 TL 0.8 Tc", "12 TL 6 Tw", "12 TL 70 Tz", "12 TL 3 Ts"],
    ids=["leading", "leading-by-a-move", "letter-space", "word-space", "width", "rise"],
)
def test_a_text_object_uses_the_values_of_an_earlier_one(tmp_path: Path, first: str) -> None:
    text = texts(first, ["Alpha", "Bravo", "Charlie", "Delta"])
    short = doctwill.load(page(tmp_path, "short", text))
    long = doctwill.load(page(tmp_path, "long", DRAWING + text))
    assert long.content == short.content
    words = [w for w in long.content.split() if w in ("Alpha", "Bravo", "Charlie", "Delta")]
    assert words == ["Alpha", "Bravo", "Charlie", "Delta"] * 7


@pytest.mark.parametrize(
    "line",
    [
        "QUATRE DOMAINES ET DES MISSIONS",
        "The office will speak to the press at 5:30 p.m. ET on Friday.",
        "The commands BT and ET stand around a text, and Do calls a form.",
    ],
    ids=["heading", "time", "commands"],
)
@pytest.mark.parametrize("last", [False, True], ids=["before-the-drawing", "after-it"])
def test_a_word_that_is_also_a_command_ends_no_text(tmp_path: Path, line: str, last: bool) -> None:
    text = f"BT /F1 10 Tf 14 TL 72 740 Td ({line}) Tj T* (The bridge stays closed until noon.) Tj ET\n"
    short = doctwill.load(page(tmp_path, "short", text))
    long = doctwill.load(page(tmp_path, "long", DRAWING + text if last else text + DRAWING))
    assert long.content == short.content
    assert line in long.content and "The bridge stays closed until noon." in long.content
    assert not long.warnings


@pytest.mark.parametrize(
    "between",
    [
        "ET Q\nEMC /P <</MCID 1>> BDC q 4 0 0 4 0 0 cm BT",
        "(Q) Tj ET Q\nEMC\n/P <</MCID 1>> BDC\nq 4 0 0 4 0 0 cm\nBT",
    ],
    ids=["one-line", "lines"],
)
@pytest.mark.parametrize("last", [False, True], ids=["before-the-drawing", "after-it"])
def test_a_text_leaves_the_scale_of_the_one_before_it(tmp_path: Path, between: str, last: bool) -> None:
    """The scale of the first text was set before its tag. In both scales the second text would stand above the page."""
    first = "q 4 0 0 4 0 0 cm\n/P <</MCID 0>> BDC BT /F1 3 Tf 18 180 Td (The first line is as wide as the page.) Tj"
    text = f"{first} {between} /F1 3 Tf 18 170 Td (The second line stands below it.) Tj ET Q\nEMC\n"
    short = doctwill.load(page(tmp_path, "short", text))
    long = doctwill.load(page(tmp_path, "long", DRAWING + text if last else text + DRAWING))
    assert long.content == short.content
    assert "The second line stands below it." in long.content


# All in one size, so that only the tags tell a heading and an item from a paragraph.
TAGGED = [
    ("H1", "Opening hours of the reading room"),
    ("P", "The room is open on all days of the week, and nobody needs a card for it."),
    ("LI", "Bring a pencil and a sheet of paper"),
    ("LI", "Leave your coat at the desk"),
    ("H1", "How to borrow a book"),
    ("P", "Books go out for four weeks. After that a letter comes by post, and it asks for the book."),
]


@pytest.mark.parametrize(
    "marked",
    [
        "{tag} BDC {draw} {a} {b} EMC",
        "{tag} BDC {a} {draw} {b} EMC",
        "{tag} BDC {a} {b} {draw} EMC",
        "{tag} BDC q 1 0 0 1 0 0 cm {draw} {a} {b} Q EMC",
        "/Artifact BMC {draw} EMC {tag} BDC {a} {b} EMC",
        "{tag} BDC /Span <</ActualText (x)>> BDC EMC {draw} /Span <</Lang (en)>> BDC {a} {b} EMC EMC",
        "{tag} BDC {draw} /Span <</Lang (en)>> BDC {draw} {a} {draw} EMC {draw} {b} {draw} EMC",
        "{tag} BDC {a} {draw} /Artifact BMC BT /F1 1 Tf 9 9 Td (.) Tj ET EMC {draw} {b} EMC",
    ],
    ids=["before", "between", "after", "moved", "artifact", "inner", "everywhere", "artifact-between"],
)
def test_a_drawing_between_a_tag_and_its_text_takes_no_tag_away(tmp_path: Path, marked: str) -> None:
    content, items, tree = [], [], ["", "<</Type/StructElem/S/L/P 6 0 R/K[%s]>>"]
    kids = []
    for n, (role, words) in enumerate(TAGGED):
        first, rest = words.split(" ", 1)
        y = 700 - 24 * n
        a = f"BT /F1 11 Tf 72 {y} Td ({first}) Tj ET"
        b = f"BT /F1 11 Tf {72 + 7 * len(first)} {y} Td ({rest}) Tj ET"
        content.append(marked.format(tag=f"/{role} <</MCID {n}>>", draw="{draw}", a=a, b=b))
        number = 6 + len(tree)
        if role == "LI":
            tree.append(f"<</Type/StructElem/S/LI/P 7 0 R/K[{number + 1} 0 R]>>")
            tree.append(f"<</Type/StructElem/S/LBody/P {number} 0 R/Pg 3 0 R/K {n}>>")
            items.append(f"{number} 0 R")
            kids += ["7 0 R"] if len(items) == 1 else []
        else:
            tree.append(f"<</Type/StructElem/S/{role}/P 6 0 R/Pg 3 0 R/K {n}>>")
            kids.append(f"{number} 0 R")
    tree[0] = f"<</Type/StructTreeRoot/K[{' '.join(kids)}]>>"
    tree[1] %= " ".join(items)
    text = "\n".join(content)
    few = "".join(DRAWING.splitlines(keepends=True)[:3])
    # Together more than 256 KB, and between any two texts more than the reader looks back.
    many = "".join(DRAWING.splitlines(keepends=True)[: 1 + 16_000 // text.count("{draw}")])
    short = doctwill.load(page(tmp_path, "short", text.replace("{draw}", few), tuple(tree)))
    long = doctwill.load(page(tmp_path, "long", text.replace("{draw}", many), tuple(tree)))
    assert long.content == short.content
    assert "# Opening hours of the reading room\n" in long.content
    assert "- Leave your coat at the desk\n" in long.content


def test_tags_that_go_back_up_a_long_page_tell_no_order(tmp_path: Path) -> None:
    """All of them are paragraphs. They name the last column of a menu first, and each column from its foot to its head."""
    starters = ["Tomato soup with bread and butter", "Onion soup with cheese", "Garlic bread for two persons"]
    starters += [
        "Fried shrimps in a hot sauce",
        "Thin slices of raw beef with nuts",
        "Goat cheese with honey",
    ]
    desserts = ["Brownie with ice and cream", "Cheesecake with red berries", "Panna cotta from Greek yoghurt"]
    desserts += ["Tiramisu after an old recipe", "Two kinds of chocolate", "Ice cream for the children"]
    lines = []
    for x, title, dishes in ((60, "Starters", starters), (330, "Desserts", desserts)):
        lines += [(x, 700, title, 18), *((x, 670 - 40 * i, dish, 11) for i, dish in enumerate(dishes))]
    drawing = DRAWING[: len(DRAWING) // 6]
    texts = [f"BT /F1 {size} Tf {x} {y} Td ({words}) Tj ET" for x, y, words, size in lines]
    marked = "\n".join(f"/P <</MCID {n}>> BDC {drawing} {text} EMC" for n, text in enumerate(texts))
    order = [*range(len(lines))][::-1]
    tree = [f"<</Type/StructTreeRoot/K[{' '.join(f'{7 + n} 0 R' for n in order)}]>>"]
    tree += [f"<</Type/StructElem/S/P/P 6 0 R/Pg 3 0 R/K {n}>>" for n in range(len(lines))]
    tagged = doctwill.load(page(tmp_path, "tagged", marked, tuple(tree))).content
    plain = "\n".join(f"{drawing} {text}" for text in texts)
    assert tagged == doctwill.load(page(tmp_path, "plain", plain)).content
    assert [tagged.index(dish) for dish in starters] == sorted(tagged.index(dish) for dish in starters)


def test_a_text_in_other_words_behind_a_drawing_is_read_once(tmp_path: Path) -> None:
    text = (
        "BT /F1 11 Tf 72 700 Td (The price is) Tj ET /Span <</ActualText (10 EUR)>> BDC\n{draw}"
        "BT /F1 11 Tf 136 700 Td (1) Tj ET\n{draw}BT /F1 11 Tf 142 700 Td (0 E) Tj ET\n{draw}EMC\n"
        "BT /F1 11 Tf 72 680 Td (The next line has its own words.) Tj ET\n"
    )
    short = doctwill.load(page(tmp_path, "short", text.format(draw="0.9 G\n")))
    long = doctwill.load(page(tmp_path, "long", text.format(draw=DRAWING)))
    assert long.content == short.content == "The price is 10 EUR\n\nThe next line has its own words."


@pytest.mark.parametrize(
    "text", ["{marks} BT /F1 11 Tf 72 700 Td", "BT /F1 11 Tf 72 700 Td {marks}"], ids=["before", "inside"]
)
def test_marks_without_an_end_take_no_more_time_than_their_number(tmp_path: Path, text: str) -> None:
    """Each of them stands inside the one before it."""
    text = text.format(marks="/P BMC " * 300_000) + " (The first line.) Tj ET\n" + "EMC " * 300_000
    text += "BT /F1 11 Tf 72 680 Td (A line behind them.) Tj ET\n"
    start = time.perf_counter()
    document = doctwill.load(page(tmp_path, "marks", text))
    assert time.perf_counter() - start < 20
    assert document.content == "The first line.\n\nA line behind them."


def commands(kind: str, many: int) -> tuple[str, str]:
    """The commands of a page with so many texts, each of them with `al` in it, and the size of the page."""
    across = {"lines": 1, "leaders": 2, "cell": 2, "names first": 5, "ruled": 5, "table": 8}.get(kind, 10)
    wide, high = 700, 12 * (many // across) + 60
    draw, texts, lines = random.Random(3), [], []
    for n in range(many):
        row, column = divmod(n, across)
        x, y, text, size = 40 + 50 * column, high - 30 - 12 * row, f"halo{n % 97}", 10
        if kind == "gutter":
            x += 60 * (column > 4)
        elif kind == "table":
            x, text = 40 + 70 * column, f"{n * 37 % 1000}al" if column else f"Total {row}"
        elif kind == "ruled":
            x, text = 40 + 90 * column, f"{n * 37 % 1000}al"
            if column == 0 and row % 4 == 0:
                lines.append(f"40 {y + 9.5} m 500 {y + 9.5} l S")
        elif kind == "names first":
            x, text = 40 + 90 * column, f"{n * 37 % 1000}al" if column else f"Hall {row % 97} of it"
        elif kind == "leaders":
            x, text = (440, f"{row}al") if column else (40, f"Hall {row} {'.' * 60}")
        elif kind == "raised" and column % 2:
            y, text, size = y + 3, "al", 6
        elif kind == "covered" and n % 3 == 0:
            lines.append(f"1 g {x - 1} {y - 3} 48 11 re f 0 g")
        elif kind == "scattered":
            x, y = 40 + 5000 * draw.random(), 40 + 5000 * draw.random()
        elif kind == "one line":
            x, y = 40 + 50 * n, 40
        texts.append((column > 0, f"/F1 {size} Tf 1 0 0 1 {x:.2f} {y:.2f} Tm ({text}) Tj"))
    if kind == "names first":
        texts.sort(key=lambda text: text[0])
    elif kind == "cell":
        lines += [f"{x} 20 m {x} {high - 10} l S" for x in (35, 85, 180)]
        lines += [f"35 {y} m 180 {y} l S" for y in (20, high - 10)]
    elif kind == "scattered":
        wide, high = 5100, 5100
    elif kind == "one line":
        wide, high = 50 * many + 80, 792
    return "\n".join(["BT", *(text for _, text in texts), "ET", *lines, ""]), f"{wide} {high}"


@pytest.mark.parametrize(
    "kind",
    [
        *("words", "lines", "gutter", "table", "ruled", "names first", "leaders"),
        *("raised", "covered", "scattered", "cell", "one line"),
    ],
)
@pytest.mark.parametrize("most", [20_000, 100_000])
def test_the_time_for_a_page_grows_with_its_texts(tmp_path: Path, kind: str, most: int) -> None:
    """Four times as many texts may take a little more than four times as long, but not sixteen times. Some rules
    leave a page with very many texts alone, so that a smaller one is read as well."""

    def seconds(many: int) -> float:
        content, size = commands(kind, many)
        path = page(tmp_path, str(many), content, size=size)
        start = time.process_time()
        content = doctwill.load(path).content
        spent = time.process_time() - start
        assert content.count("al") >= many * (0.6 if kind == "covered" else 0.99)
        return spent

    # A machine that is busy for a moment is asked again.
    assert any(seconds(most) < 9 * seconds(most // 4) for _ in range(3))
