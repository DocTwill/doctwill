"""Blanks that are painted over the letter before them part no word."""

from __future__ import annotations

import doctwill
import pytest
from test_pdf_scripts import read, stream, w, write

BLANK = w(b" ", 1) * 1000


def line(array, font=b"F1"):
    return b"BT /%s 10 Tf 72 700 Td [%s] TJ ET" % (font, array)


@pytest.mark.parametrize(
    ("array", "words"),
    [
        # The pen goes back into the last letter, and the blank ends where that letter does.
        (b"(new cutt) %d ( ) (ing tools)" % BLANK, "new cutting tools"),
        (b"(new cutt) %d ( ) -44 (ing tools)" % (BLANK + 44), "new cutting tools"),
        # Two blanks for a joined letter that stands for three.
        (b"(cutti) 569 ( ) -6 ( ) -7 (ng tools)", "cutting tools"),
        # The way back behind the blank, and a wide move to the end of the letter.
        (b"(the diag )%d(nostika of all)" % BLANK, "the diagnostika of all"),
        (b"(Th) 507 ( ) %d (ere are many)" % (BLANK - 507), "There are many"),
    ],
)
def test_a_blank_over_the_last_letter_parts_no_word(tmp_path, array, words):
    assert words in read(tmp_path, line(array))


def test_a_blank_over_the_last_letter_of_another_run_parts_no_word(tmp_path):
    first = b"BT /F1 10 Tf 72 700 Td (Der Umschlag ) Tj %.3f 0 Td (seite folgt) Tj ET" % w(
        b"Der Umschlag", 10
    )
    assert "Der Umschlagseite folgt" in read(tmp_path, first)
    # A joined letter of a font of its own, and the word goes on behind a blank painted over it.
    back = w(b"Wir f", 10) - w(b" ", 10)
    second = b"BT /F1 10 Tf 72 700 Td (Wir ) Tj %.3f 0 Td /F2 10 Tf (f) Tj %.3f 0 Td /F1 10 Tf ( ahren heute) Tj ET"
    assert "Wir fahren heute" in read(tmp_path, second % (w(b"Wir ", 10), back - w(b"Wir ", 10)))


def test_a_narrow_blank_still_parts_two_words(tmp_path):
    """Justified text takes some of the blank back, and letters may be set closer than they are wide."""
    assert "one two three" in read(tmp_path, line(b"(one )150(two )140(three)"))
    assert "one two three" in read(tmp_path, line(b"(one) 60 ( ) 60 (two) ( ) 120 (three)"))
    close = b"BT /F1 10 Tf -0.9 Tc 72 700 Td (one two three) Tj ET"
    assert "one two three" in read(tmp_path, close)


def test_a_way_back_behind_the_last_string_takes_no_blank(tmp_path):
    """The next text has a place of its own, and there is a gap of 0.2 em before it."""
    at = w(b"one two", 10) + 2
    text = b"BT /F1 10 Tf 72 700 Td [(one two )%d] TJ %.3f 0 Td (three) Tj ET" % (BLANK, at)
    assert "one two three" in read(tmp_path, text)


def test_a_blank_of_letters_set_apart_and_moved_together_stays(tmp_path):
    """The spacing behind each letter is taken back, and the pen seems to stand on the last letter."""
    letters = (
        b"253".join(b"(%c)" % c for c in b"Trade")
        + b"253( )%d" % BLANK
        + b"253".join(b"(%c)" % c for c in b"Name")
    )
    text = b"BT /F1 10 Tf 2.53 Tc 72 700 Td [%s] TJ ET" % letters
    assert "Trade Name" in read(tmp_path, text)


def test_a_blank_that_is_shown_by_itself_stays(tmp_path):
    """The text of a scan: each word and each blank has a size and a place of its own."""
    end = 72 + w(b"og", 7.15) * 0.95
    text = (
        b"BT /F1 7.15 Tf 0.95 0 0 1.05 72 700 Tm (og) Tj /F1 7.5 Tf 1 0 0 1 %.3f 700 Tm ( ) Tj "
        b"/F1 8.06 Tf 1.07 0 0 0.931 %.3f 700 Tm (Blekinge) Tj ET" % (end, end)
    )
    assert "og Blekinge" in read(tmp_path, text)


@pytest.mark.parametrize(
    ("shown", "words"),
    [
        # Code 147 is the joined fi, and the pen stands 0.012 em inside it behind the blank.
        (b"[(The of\\223) 284 ( ) 6 (ce in the \\223) 284 ( ) 6 (eld)] TJ", "The office in the field"),
        # The joined letter ends at 33.35.
        (b"(The of\\223 ) Tj 33.05 0 Td (ce) Tj", "The office"),
        # A plain letter: the two words may stand as close as this where the widths are not right.
        (b"[(The end) 284 ( ) 6 (of all)] TJ", "The end of all"),
        # Far inside the joined letter: another text begins there.
        (b"[(The of\\223) 400 ( ) 6 (ce)] TJ", "The offi ce"),
    ],
)
def test_the_next_letter_may_reach_into_a_joined_one(tmp_path, shown, words):
    path = tmp_path / "joined.pdf"
    write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
            4: stream(b"BT /F1 10 Tf 72 700 Td %s ET" % shown),
            5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding<</BaseEncoding/WinAnsiEncoding"
            b"/Differences[147/fi]>>>>",
        },
    )
    assert words in doctwill.load(path).content
