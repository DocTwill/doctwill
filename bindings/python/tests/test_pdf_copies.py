"""A line that is drawn again on its own letters, cut into other runs, is read once.

Programs for advertisements draw a line in one go and then word by word or letter by letter on the
same places. The page shows it once. The near misses are other letters on the same places.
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
