"""Arrays whose blanks are written as character spacing, which a move takes back inside a word."""

from __future__ import annotations

import pytest
from test_pdf_scripts import read


def line(spacing, array):
    return b"BT /F1 10 Tf %g Tc 72 700 Td [%s] TJ ET" % (spacing, array)


@pytest.mark.parametrize(
    "spacing, array, text",
    [
        (3.7, b"(ea)-10(l)370(o)", "e a lo"),
        (3.7, b"(ea)-10(l)370(o)370(w)370(e)370(r)", "e a lower"),
        (8.015, b"(1)-562(3)-569(5)-343(1)803(1)7(1)803(3)-15(1)803(51)803(7)", "1 3 5 11 13 15 17"),
        (2.5, b"(o)250(f)-5(a)-5(h)250(y)250(b)250(r)250(i)250(d)", "of a hybrid"),
    ],
)
def test_spacing_that_is_taken_back_inside_a_word_is_a_blank(tmp_path, spacing, array, text):
    assert read(tmp_path, line(spacing, array)) == text


@pytest.mark.parametrize(
    "spacing, array, text",
    [
        # Letters that are only set apart are one word, also where two of them are kerned.
        (3.0, b"(H)-10(E)-10(A)60(V)10(Y)", "HEAVY"),
        (0.4, b"(a line )40(of text)", "a line of text"),
        # So they are if one gap of many is taken back, or if a blank is written.
        (2.5, b"(poten)250(tial)", "potential"),
        (2.5, b"(two )-250(wo)250(rds)", "two words"),
    ],
)
def test_letters_set_apart_stay_as_they_were(tmp_path, spacing, array, text):
    assert read(tmp_path, line(spacing, array)) == text
