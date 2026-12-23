"""A line that is drawn again on its own letters, cut into other runs, is read once.

Programs for advertisements draw a line in one go and then word by word or letter by letter on the
same places, and others paint a text two or four times to make it bold. The page shows it once. The
near misses are other letters on the same places.
"""

import subprocess
import sys

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_order import FONTS, read, t, width

LINE = "HARBOUR  NORTH 26 near the old ferry"


def pieces(cut):
    """The words or the letters of the line with their places."""
    if cut == "letters":
        return [(i, c) for i, c in enumerate(LINE) if c != " "]
    out, start = [], 0
    for word in LINE.split(" "):
        if word:
            out.append((start, word + " "))
        start += len(word) + 1
    return out


@pytest.mark.parametrize("off", [0, 0.3], ids=["same-place", "beside"])
@pytest.mark.parametrize("backwards", [False, True], ids=["forwards", "backwards"])
@pytest.mark.parametrize("first", ["line", "pieces"])
@pytest.mark.parametrize("cut", ["words", "letters"])
def test_a_line_that_is_drawn_again_in_pieces_is_read_once(tmp_path, cut, first, backwards, off):
    whole = t(72, 200, LINE)
    parts = [t(72 + off + width(LINE[:at]), 200, piece) for at, piece in pieces(cut)]
    again = b"".join(reversed(parts) if backwards else parts)
    content = whole + again if first == "line" else again + whole
    text, _ = read(tmp_path / "twice.pdf", content)
    assert " ".join(text.split()) == " ".join(LINE.split())


def test_a_value_on_a_line_of_dots_stays(tmp_path):
    text, _ = read(tmp_path / "dots.pdf", t(72, 200, "Name " + "." * 40) + t(117, 200, "Smith"))
    assert "Smith" in text


def test_the_same_word_further_on_in_a_line_stays(tmp_path):
    text, _ = read(
        tmp_path / "again.pdf",
        t(72, 200, "the ferry and") + t(72 + width("the ferry and "), 200, "the ferry"),
    )
    assert " ".join(text.split()) == "the ferry and the ferry"


def show(places, size=9, top=200):
    """Strings that are shown in one text object, each one with a matrix of its own."""
    moves = b"".join(b"1 0 0 1 %.2f %.2f Tm (%s) Tj\n" % (x, 792 - top, text.encode()) for x, text in places)
    return b"BT /F1 %d Tf\n" % size + moves + b"ET\n"


@pytest.mark.parametrize("again", ["to right", "to left"])
@pytest.mark.parametrize("text", ["E", "POINTS", "Stage 1 of the race"])
def test_a_text_that_is_painted_several_times_to_make_it_bold_is_read_once(tmp_path, text, again):
    """The same letter at its own place was taken for the next one: "POINTSPOINTSPOINTS"."""
    steps = (0, 0.12, 0.24) if again == "to right" else (0.24, 0.12, 0)
    content = show([(72 + step, text) for step in steps]) + t(72, 220, "One line below")
    seen, _ = read(tmp_path / "bold.pdf", content)
    assert seen.replace("*", "").split() == (text + " One line below").split()


def test_the_words_of_a_line_that_is_painted_several_times_stay_apart(tmp_path):
    """The steps back made each word as wide as two, so that it reached the next one."""
    words = [(72, "FACTOR"), (135, "POINTS"), (195, "PERCENT")]
    steps = [(0, 200), (0.12, 200), (0, 199.76), (0.12, 199.76)]
    moves = b"".join(
        b"BT /F1 12 Tf\n"
        + b"".join(
            b"1 0 0 1 %.2f %.2f Tm (%s) Tj\n" % (x + step, 792 - top, word.encode()) for step, top in steps
        )
        + b"ET\n"
        for x, word in words
    )
    seen, _ = read(tmp_path / "head.pdf", moves + t(72, 220, "One line below"))
    assert seen.replace("*", "").split()[:3] == [word for _, word in words]


@pytest.mark.parametrize(("back", "letters"), [(470, 1), (60, 2)], ids=["bold", "next-letter"])
def test_a_letter_that_an_array_paints_again_is_read_once(tmp_path, back, letters):
    """`[(E)470(E)]TJ` goes back over the letter; `[(E)60(E)]TJ` brings two of them together."""
    word = b"BT /F1 9 Tf 1 0 0 1 72 592 Tm [(QUALIDAD)-40(E)%d(E)]TJ ET\n" % back
    seen, _ = read(tmp_path / "array.pdf", word + t(72, 220, "One line below"))
    assert seen.split()[0] == "QUALIDAD" + "E" * letters


def test_another_letter_at_the_place_of_the_last_one_stays_in_its_word(tmp_path):
    """Text recognition is not sure of the places of narrow letters."""
    letters = [(72, "f"), (76.5, "i"), (76.6, "n"), (81, "e")]
    seen, _ = read(tmp_path / "rough.pdf", show(letters) + t(72, 220, "One line below"))
    assert seen.split()[0] == "fine"


@pytest.mark.parametrize(
    ("index", "exponent"), [("i", "int"), ("a", "max"), ("1", "10"), ("2", "2"), ("ij", "ij")]
)
def test_an_index_under_an_exponent_that_begins_with_the_same_letter_stays(tmp_path, index, exponent):
    at = 72 + width("noise Z")
    text, _ = read(
        tmp_path / "scripts.pdf",
        t(72, 200, "noise Z")
        + t(at, 202.3, index, 6)
        + t(at, 196.6, exponent, 6)
        + t(at + width(exponent, 6) + 0.5, 200, " of a gene"),
    )
    kept = text.replace("<sub>", "").replace("</sub>", " ").replace("<sup>", "").replace("</sup>", " ")
    assert sorted("".join(kept.split())) == sorted("noiseZ" + index + exponent + "ofagene")


def test_a_word_on_the_end_of_one_that_is_set_too_wide_stays(tmp_path):
    """The widths of the font of a scanned page are too large, and "arthritis" ends over "is"."""
    at = 72 + width("believes that ")
    # The next word does not begin where the blank does: such a blank would be covered by it.
    end = at + width("arthritis") + 0.4
    words = [(at, "arthritis "), (at + width("arthrit"), "is "), (end, "painful ")]
    text, _ = read(
        tmp_path / "wide.pdf",
        t(72, 200, "believes that ") + b"".join(t(x, 200, word) for x, word in words),
    )
    assert text.split() == ["believes", "that", "arthritis", "is", "painful"]


def test_the_end_of_a_line_that_is_drawn_again_from_the_middle_of_a_word_is_read_once(tmp_path):
    at = 72 + width("What is their mis")
    text, _ = read(
        tmp_path / "part.pdf",
        t(72, 200, "What is their mission today") + t(at, 200, "sion today"),
    )
    assert text.split() == ["What", "is", "their", "mission", "today"]


def backwards(way, word, x):
    """A word whose letters are painted from right to left, each one before the one painted last."""
    if way == "matrices":
        return b"".join(t(x - width(word[:i]), 200, c) for i, c in enumerate(word))
    if way == "scale":
        return b"BT /F1 9 Tf -100 Tz 1 0 0 1 %.2f 592 Tm (%s) Tj 100 Tz ET\n" % (x, word.encode())
    if way == "widths":
        return t(x, 200, word, font=b"F3")
    moves = b" 1000 ".join(b"(%c)" % c for c in word.encode())
    return b"BT /F1 9 Tf 1 0 0 1 %.2f 592 Tm [%s] TJ ET\n" % (x, moves)


@pytest.mark.parametrize("way", ["moves", "scale", "widths", "matrices"])
@pytest.mark.parametrize("word", ["GF", "GFE", "GFEDC"])
def test_letters_that_are_painted_again_from_right_to_left_are_read_once(tmp_path, way, word):
    """A reading that does not end is stopped by the time limit."""
    line = "The river ABCDEFGH was seen here"
    path = write(
        tmp_path / "back.pdf",
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F1 5 0 R/F3 7 0 R>>>>>>",
            4: stream(t(72, 200, line) + backwards(way, word, 72 + width(line[: line.index(word[0])]))),
            **FONTS,
            7: FONTS[5].replace(b" 500", b" -500").replace(b"[500", b"[-500"),
        },
    )
    code = "import doctwill, sys; doctwill.load(sys.argv[1])"
    subprocess.run([sys.executable, "-c", code, str(path)], timeout=20, check=True)
    assert doctwill.load(path).content.split() == line.split()
