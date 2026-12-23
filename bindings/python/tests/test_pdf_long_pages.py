"""A page with very many drawing commands is read like the same page with few."""

from __future__ import annotations

from pathlib import Path

import doctwill
import pytest

# More than the 256 KB above which the reader looks for the text objects first and reads each one alone.
DRAWING = "0.9 G\n" + "".join(f"{n % 600} 10 m {n % 600} 11 l S\n" for n in range(16_000))


def page(folder: Path, name: str, content: str) -> str:
    data = content.encode("latin-1")
    objects = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        b"<</Length %d>>stream\n%b\nendstream" % (len(data), data),
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    ]
    out, places = b"%PDF-1.4\n", []
    for number, body in enumerate(objects, 1):
        places.append(len(out))
        out += b"%d 0 obj\n%b\nendobj\n" % (number, body)
    start = len(out)
    out += b"xref\n0 6\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % p for p in places)
    out += b"trailer<</Size 6/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % start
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
