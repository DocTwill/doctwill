"""A painted text that does not show itself is read if its own outline is drawn at its place.

A headline can have letters in the colour of the paper with a rim around each of them, and a program can paint the
shape of a letter over the letter. Whatever else is drawn at the place of a hidden text says something else.
"""

import time
from struct import pack

import pytest
from test_pdf_empty_glyphs import _number, cff, composite, read, show, truetype
from test_pdf_hidden_text import _t

# The lines of some letters. The O and the A have an inner one.
LETTERS = {
    "A": ["40 0 200 700 300 700 460 0 340 0 310 160 190 160 160 0", "215 270 285 270 250 450"],
    "E": ["60 0 60 700 440 700 440 590 180 590 180 410 400 410 400 300 180 300 180 110 440 110 440 0"],
    "H": ["60 0 60 700 180 700 180 410 320 410 320 700 440 700 440 0 320 0 320 290 180 290 180 0"],
    "I": ["190 0 190 700 310 700 310 0"],
    "K": ["60 0 60 700 180 700 180 420 320 700 450 700 290 370 460 0 330 0 200 290 180 250 180 0"],
    "L": ["60 0 60 700 180 700 180 120 440 120 440 0"],
    "N": ["60 0 60 700 170 700 330 260 330 700 440 700 440 0 330 0 170 440 170 0"],
    "O": [
        "160 0 50 150 50 550 160 700 340 700 450 550 450 150 340 0",
        "200 120 300 120 330 200 330 500 300 580 200 580 170 500 170 200",
    ],
    "S": ["60 0 60 120 310 120 310 290 60 290 60 700 440 700 440 580 180 580 180 410 440 410 440 0"],
    "T": ["190 0 190 580 40 580 40 700 460 700 460 580 310 580 310 0"],
}
WORDS = "SEEN ON THE LINE"
HIDDEN = "TAKE THE LEAK"
LAST = _t(72, 400, "SEEN_last")
BOX = ["50 0 50 700 450 700 450 0"]


def _points(line):
    numbers = [int(number) for number in line.split()]
    return list(zip(numbers[::2], numbers[1::2]))


def _glyph(lines):
    """The lines of a letter as a TrueType glyph."""
    lines = [_points(line) for line in lines]
    points = [point for line in lines for point in line]
    xs, ys = zip(*points)
    ends = [sum(map(len, lines[: n + 1])) - 1 for n in range(len(lines))]
    out = pack(">hhhhh", len(lines), min(xs), min(ys), max(xs), max(ys)) + pack(f">{len(ends)}HH", *ends, 0)
    steps = [[b - a for a, b in zip((0, *side), side)] for side in (xs, ys)]
    return out + b"\1" * len(points) + b"".join(pack(f">{len(side)}h", *side) for side in steps)


def _charstring(lines):
    """The same as a CFF glyph."""
    out, last = b"", (0, 0)
    for line in lines:
        for n, point in enumerate(_points(line)):
            out += _number(point[0] - last[0]) + _number(point[1] - last[1]) + (b"\x05" if n else b"\x15")
            last = point
    return out + b"\x0e"


GLYPHS = {f"c{ord(letter)}": _glyph(lines) for letter, lines in LETTERS.items()}
FONTS = {
    "TrueType": truetype(**GLYPHS),
    "CFF": cff(**{f"c{ord(letter)}": _charstring(lines) for letter, lines in LETTERS.items()}),
    "two bytes for each letter": composite(**GLYPHS),
}


def draw(text, paint, x=72.0, y=600.0, size=12, letters=LETTERS, turn=False):
    """The outlines of a text at its place. With `turn`, each line begins elsewhere and goes the other way."""
    out = ""
    for letter in text:
        for line in letters.get(letter, []):
            points = [f"{x + a * size / 1000:.3f} {y + b * size / 1000:.3f}" for a, b in _points(line)]
            if turn:
                points = [*points[3:], *points[:3]][::-1]
            out += f"{points[0]} m {' '.join(f'{point} l' for point in points[1:])} h\n"
        x += size / 2
    return f"{out}{paint}\n" if paint in ("f", "f*") else out.replace("h\n", f"h {paint}\n")


def _white(text, wide=False):
    return "1 g\n" + show(72, 600, text.encode(), wide) + "0 g\n"


RED = "1 0 0 RG 0.3 w\n"
# A grey picture over the text.
PICTURE = "q 300 0 0 24 60 590 cm BI /W 1 /H 1 /CS /G /BPC 8 /F /AHx ID 80> EI Q\n"


@pytest.mark.parametrize("name", FONTS)
def test_letters_of_the_ground_with_their_rims_are_read(tmp_path, name):
    content = _white(WORDS, name.startswith("two")) + RED + draw(WORDS, "S")
    texts, loaded, _ = read(tmp_path, content + LAST, FONTS[name])
    assert [WORDS in text for text in texts] == [True, True]
    assert not loaded.metadata.get("hidden_content")


SHOWN = {
    "rims before their letters": RED + draw(WORDS, "S") + _white(WORDS),
    "rims that begin elsewhere": _white(WORDS) + RED + draw(WORDS, "S", turn=True),
    "thick rims": _white(WORDS) + "0 0 1 RG 1.2 w 1 j\n" + draw(WORDS, "S"),
    "shapes over their letters": show(72, 600, WORDS.encode()) + draw(WORDS, "f"),
    "shapes over letters under a box": show(72, 600, WORDS.encode())
    + "1 g 60 590 300 24 re f 0 0 0.5 rg\n"
    + draw(WORDS, "f*"),
    "one letter": _white("S") + RED + draw("S", "S") + _t(80, 600, "EEN ON THE LINE"),
    "letters on a turned line": f"q 0 1 -1 0 672 528 cm\n{_white(WORDS)}{RED}{draw(WORDS, 'S')}Q\n",
}


@pytest.mark.parametrize("name", SHOWN)
def test_the_outlines_of_the_letters_themselves_are_drawn(tmp_path, name):
    texts, loaded, _ = read(tmp_path, SHOWN[name] + LAST, FONTS["TrueType"])
    said = ["".join(text.split()) for text in texts]
    assert ["SEENONTHELINE" in text for text in said] == [True, True], texts
    assert not loaded.metadata.get("hidden_content")


NOT_SHOWN = {
    "rims of other words": _white(HIDDEN) + RED + draw("NOSE IN THE SKI", "S"),
    "a box for each letter": show(72, 600, HIDDEN.encode())
    + draw(HIDDEN, "f", letters=dict.fromkeys(LETTERS, BOX)),
    "rims below their letters": _white(HIDDEN) + RED + draw(HIDDEN, "S", y=594),
    "rims of larger letters": _white(HIDDEN) + RED + draw(HIDDEN, "S", size=18),
    "rims that nobody can tell from the paper": _white(HIDDEN) + "0.98 G 0.3 w\n" + draw(HIDDEN, "S"),
    "rims under a box": _white(HIDDEN) + RED + draw(HIDDEN, "S") + "1 g 60 590 300 24 re f 0 g\n",
    "rims under a picture": _white(HIDDEN) + RED + draw(HIDDEN, "S") + PICTURE,
    "rims of other words that end alike": _white("STAKE THE SLEAK") + RED + draw("NTAKE OHE NLEAK", "S"),
    "rims that a clip cuts away": f"{_white(HIDDEN)}q 72 500 200 20 re W n\n{RED}{draw(HIDDEN, 'S')}Q\n",
    "no rims": _white(HIDDEN),
}


@pytest.mark.parametrize("name", NOT_SHOWN)
def test_what_else_is_drawn_at_a_hidden_text_does_not_show_it(tmp_path, name):
    texts, loaded, _ = read(tmp_path, NOT_SHOWN[name] + LAST, FONTS["TrueType"])
    said = ["".join(text.split()) for text in texts]
    assert ["TAK" in text or "LEAK" in text for text in said] == [False, False], texts
    assert ["SEEN_last" in text for text in texts] == [True, True]
    assert loaded.metadata["hidden_content"]["text"] >= 1


def test_only_the_letters_whose_rims_are_drawn_are_read(tmp_path):
    content = _white("SEEN LEAK") + RED + draw("SEEN", "S")
    texts, loaded, _ = read(tmp_path, content + LAST, FONTS["TrueType"])
    assert ["LEAK" in text for text in texts] == [False, False]
    assert ["SEEN\n" in text or "SEEN \n" in text or text.startswith("SEEN") for text in texts] == [
        True,
        True,
    ]
    assert loaded.metadata["hidden_content"]["text"] == 1


def test_many_hidden_letters_under_many_lines_end_soon(tmp_path):
    def spent(count):
        lines = "".join(draw(HIDDEN, "S", y=600 - n / 50, size=11) for n in range(4 * count))
        content = RED + "".join(_white(HIDDEN) for _ in range(3 * count)) + lines + LAST
        start = time.process_time()
        texts, *_ = read(tmp_path, content, FONTS["TrueType"])
        assert ["SEEN_last" in text for text in texts] == [True, True]
        return time.process_time() - start

    # Each text is compared with each line at its place. Two things end that: a text with too
    # many lines there is not compared at all, and the steps for a page run out. Without both
    # the larger page took sixteen times as long as the smaller one.
    assert spent(80) < 10 * spent(20)
