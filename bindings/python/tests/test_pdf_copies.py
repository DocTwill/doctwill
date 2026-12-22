"""A line that is drawn again on its own letters, cut into other runs, is read once.

Programs for advertisements draw a line in one go and then word by word or letter by letter on the
same places, and others paint a text two or four times to make it bold. The page shows it once. The
near misses are other letters on the same places.
"""

import pytest
from test_pdf_order import read, t, width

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
