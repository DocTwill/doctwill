"""A page with very many drawing commands is read like the same page with few."""

from __future__ import annotations

import time
from pathlib import Path

import doctwill
import pytest

# More than the 256 KB above which the reader looks for the text objects first and reads each one alone.
DRAWING = "0.9 G\n" + "".join(f"{n % 600} 10 m {n % 600} 11 l S\n" for n in range(16_000))


def page(folder: Path, name: str, content: str, tags: tuple[str, ...] = ()) -> str:
    """`tags` are the objects of a tree of tags from number 6 on; the first one is its root."""
    data = content.encode("latin-1")
    root = b"/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>" if tags else b""
    objects = [
        b"<</Type/Catalog/Pages 2 0 R%b>>" % root,
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/StructParents 0"
            b"/Resources<</Font<</F1 5 0 R>>>>>>"
        ),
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


def test_a_text_in_other_words_behind_a_drawing_is_read_once(tmp_path: Path) -> None:
    text = (
        "BT /F1 11 Tf 72 700 Td (The price is) Tj ET /Span <</ActualText (ten euros)>> BDC\n{draw}"
        "BT /F1 11 Tf 136 700 Td (1) Tj ET\n{draw}BT /F1 11 Tf 142 700 Td (0 E) Tj ET\n{draw}EMC\n"
        "BT /F1 11 Tf 72 680 Td (The next line has its own words.) Tj ET\n"
    )
    short = doctwill.load(page(tmp_path, "short", text.format(draw="0.9 G\n")))
    long = doctwill.load(page(tmp_path, "long", text.format(draw=DRAWING)))
    assert long.content == short.content == "The price is ten euros\n\nThe next line has its own words."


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
