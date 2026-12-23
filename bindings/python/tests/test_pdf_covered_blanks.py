"""Blanks that are painted over the letter before them part no word."""

from __future__ import annotations

import pytest
from test_pdf_scripts import read, w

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
