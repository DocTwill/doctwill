"""Blanks that are painted over the letter before them part no word."""

from __future__ import annotations

import itertools

import doctwill
import pytest
from test_pdf_mapping import composite, page, to_unicode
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


def test_each_covered_blank_of_a_line_goes(tmp_path):
    """Three runs, the first two of which end with a blank that the next one covers."""
    runs = [b"Der Umschlag ", b"seite folgt ", b"en wir ", b"klich heute"]
    ways = [w(run.rstrip(), 10) for run in runs]
    text = b"".join(b"(%s) Tj %.3f 0 Td " % (run, way) for run, way in zip(runs, ways, strict=True))
    out = read(tmp_path, b"BT /F1 10 Tf 72 700 Td %s ET" % text)
    assert "Der Umschlagseite folgten wirklich heute" in out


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


def joined(path, runs):
    """Runs of a composite font, each as (way from the start of the one before, letters). Its list gives some glyphs
    two letters, which have one width: a glyph is 6 wide and the blank 2.5."""
    codes = {" ": 3, "fl": 4, "ti": 5, "  t": 6} | {c: ord(c) for c in "aeistu"}
    told = b"\n".join(b"<%04x> <%s>" % (n, c.encode("utf-16-be").hex().encode()) for c, n in codes.items())
    font = composite(extra=b"/ToUnicode 9 0 R", descriptor=b"/W[3[250]]")
    more = {9: stream(to_unicode(b"%d beginbfchar\n%s\nendbfchar" % (len(codes), told), width=2))}
    shown = b" ".join(
        b"%.2f 0 Td <%s> Tj" % (way, b"".join(b"%04x" % codes[c] for c in run)) for way, run in runs
    )
    return doctwill.load(page(path, font, b"/Ink 10 Tf " + shown, more)).content.strip()


@pytest.mark.parametrize("rest", [["i", "s", "t"], ["t", "ti", "s", "t"]])
def test_a_joined_letter_further_on_changes_nothing(tmp_path, rest):
    """The blank stands at the start of the second run and lies over the fl."""
    runs = [(0, ["a", "fl"]), (9.5, [" ", "u", "t", "e", *rest])]
    assert joined(tmp_path / "list.pdf", runs) == "aflute" + "".join(rest)


def test_a_joined_letter_at_the_end_of_a_run_in_the_middle_of_a_line(tmp_path):
    """The third run begins 0.03 em inside the "ti" that ends the second one."""
    runs = [(0, ["a", "fl"]), (9.5, [" ", "u", "ti"]), (11.7, [" ", "s", "t"])]
    assert joined(tmp_path / "line.pdf", runs) == "aflutist"


def test_a_line_whose_words_are_set_one_by_one(tmp_path):
    """The words stand a blank and 0.17 em apart, as in a justified line. The way back over the "ti" is no gap that
    the others are measured by."""
    words = ["aute", "u", "stea", "tease", "seat", "u", "suite"]
    runs = [(0, [*"aute", " "]), (28.2, [*"sta", "ti"]), (21.5, [" ", *"st", " "]), (18.7, [*words[0], " "])]
    runs += [(6 * len(before) + 4.2, [*word, " "]) for before, word in itertools.pairwise(words)]
    assert joined(tmp_path / "words.pdf", runs) == " ".join(["aute", "statist", *words])


def test_the_hyphen_of_a_line_end_touches_its_letter(tmp_path):
    """Each syllable ends with a blank that the next one is painted over, and so is the one before the hyphen."""
    path = tmp_path / "hyphen.pdf"
    # "A good incom" is 61.14 wide, "pre" 14.45.
    shown = b"(A good incom ) Tj 61.14 0 Td (pre ) Tj 14.45 0 Td (-) Tj -75.59 -12 Td (hension of it) Tj"
    write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
            4: stream(b"BT /F1 10 Tf 72 700 Td %s ET" % shown),
            5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        },
    )
    assert doctwill.load(path).content.strip() == "A good incomprehension of it"


def test_a_glyph_that_stands_for_blanks_and_a_letter(tmp_path):
    """Its one width is not that of the blanks. It begins at the last letter and ends where that one does."""
    assert joined(tmp_path / "one.pdf", [(0, ["a", "fl"]), (6, ["  t"])]).split() == ["afl", "t"]
