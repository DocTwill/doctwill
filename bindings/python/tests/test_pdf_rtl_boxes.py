"""Drawn boxes before labels read from right to left."""

import unicodedata

import doctwill
import pytest
from test_pdf_forms import CROSS, square
from test_pdf_rtl_columns import shown
from test_pdf_rtl_line import letters, read


def content(lines):
    return " ".join(line.removeprefix("- ") for line in lines)


@pytest.mark.parametrize(
    ("logical", "words"),
    [
        (False, ["דואר אישי", "מספר טלפון", "כתובת אתר"]),
        (True, ["رقم الهاتف", "بريد شخصي", "رقم المكتب"]),
        (True, ["تلفن محل", "شماره دفتر", "نشانی خانه"]),
    ],
)
@pytest.mark.parametrize("late", [False, True])
def test_a_drawn_check_precedes_an_rtl_label(tmp_path, logical, words, late):
    chars = letters([[("R", word)] for word in words])
    labels = [
        shown(chars, word[::-1] if logical else word, 365, 242 - i * 24, 10) for i, word in enumerate(words)
    ]
    assert read(tmp_path, chars, labels) == words
    boxes = [square(372, 241 - i * 24).encode() for i in range(3)]
    boxes.append(CROSS.format(x=374, y=219, r=380, t=225).encode())
    lines = read(tmp_path, chars, labels + boxes if late else boxes + labels)
    expected = [sign + " " + label for sign, label in zip("☐☒☐", words, strict=True)]
    assert content(lines) == " ".join(expected), lines
    (item,) = doctwill.ingest(tmp_path / "page.pdf")
    ingested = unicodedata.normalize("NFKC", " ".join(chunk["text"] for chunk in item.chunks))
    assert all(unit in ingested for unit in expected)


def test_squares_far_from_an_rtl_label_are_not_boxes(tmp_path):
    words = ["דואר אישי", "מספר טלפון"]
    chars = letters([[("R", word)] for word in words])
    labels = [shown(chars, word, 274, 242 - i * 24, 10) for i, word in enumerate(words)]
    shapes = [square(372, 241 - i * 24).encode() for i in range(2)]
    assert " ".join(read(tmp_path, chars, labels + shapes)) == " ".join(words)


@pytest.mark.parametrize("marked", [True, False])
def test_adjacent_rtl_words_keep_their_order_after_the_box(tmp_path, marked):
    words = ["דואר אישי", "מספר טלפון", "כתובת אתר"]
    chars = letters([[("R", word)] for word in words])
    labels = []
    for i, line in enumerate(words):
        a, b = line.split()
        labels.extend(
            [
                shown(chars, a, 365, 242 - i * 24, 10),
                shown(chars, b, 365 - 6 * (len(a) + 1), 242 - i * 24, 10),
            ]
        )
    boxes = [square(372, 241 - i * 24).encode() for i in range(3)]
    if marked:
        boxes.append(CROSS.format(x=374, y=219, r=380, t=225).encode())
    assert read(tmp_path, chars, labels) == words
    signs = "☐☒☐" if marked else "☐☐☐"
    assert content(read(tmp_path, chars, labels + boxes)) == " ".join(
        sign + " " + word for sign, word in zip(signs, words, strict=True)
    )


@pytest.mark.parametrize("marked", [False, True])
def test_one_drawn_box_at_the_right_margin(tmp_path, marked):
    word = "מספר טלפון"
    chars = letters([[("R", word)]])
    draws = [shown(chars, word, 365, 242, 10), square(372, 241).encode()]
    if marked:
        draws.append(CROSS.format(x=374, y=243, r=380, t=249).encode())
    assert content(read(tmp_path, chars, draws)) == ("☒ " if marked else "☐ ") + word
