"""Soft hyphens of a PDF: a printed one is a hyphen, and one that is not printed is nothing."""

from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write

BEFORE = b"BT /F 11 Tf 72 720 Td (The committee compared both groups once more) Tj ET"
AFTER = b"BT /F 11 Tf 72 676 Td (All other results are listed in the appendix) Tj ET"


def read(path: Path, line: bytes, names="\xad"):
    """The text of a page whose font H has a hyphen that the file calls `names`."""
    code = names.encode("utf-16-be").hex().encode()
    cmap = (
        b"begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
        b"1 beginbfchar\n<41> <%s>\nendbfchar\nendcmap" % code
    )
    content = b"\n".join([BEFORE, b"BT /F 11 Tf 72 704 Td %s ET" % line, AFTER])
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/H 6 0 R>>>>>>",
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/ABCDEF+Hyphen/FirstChar 65/LastChar 65"
        b"/Widths[333]/ToUnicode 7 0 R>>",
        7: stream(cmap),
    }
    return " ".join(doctwill.load(write(path / "a.pdf", objects)).content.split())


@pytest.mark.parametrize("names", ["\xad", "-\xad", "-\xad\u2010\u2011", "\u2010-\xad"])
def test_a_printed_soft_hyphen_is_a_hyphen(tmp_path: Path, names):
    """The printing system of a Mac names a hyphen by all of its kinds."""
    glyph = b"/H 11 Tf (A) Tj /F 11 Tf"
    line = b"(Call us at 603) Tj %s (862) Tj %s (1567 on any day) Tj" % (glyph, glyph)
    assert "at 603-862-1567 on any day" in read(tmp_path, line, names)


def test_two_printed_hyphens_stay_two(tmp_path: Path):
    line = b"(A range of 10) Tj /H 11 Tf (AA) Tj /F 11 Tf (20 is written so) Tj"
    assert "of 10--20 is" in read(tmp_path, line, "-")


@pytest.mark.parametrize(
    ("name", "blanks"),
    [("00AD", b"( )Tj"), ("00AD", b"[( )]TJ"), ("00AD00AD", b"[( )278( )]TJ")],
    ids=["Tj", "TJ", "two"],
)
def test_a_place_where_a_word_may_be_divided_shows_nothing(tmp_path: Path, name, blanks):
    """InDesign writes a blank there, and the pen goes back for the next letters."""
    line = b"(Er zijn veel mogelijk)Tj /Span<</ActualText<FEFF%s>>> BDC %s EMC"
    line = line % (name.encode(), blanks) + b" [278(heden)]TJ ( voor een bedrijf)Tj"
    assert "veel mogelijkheden voor een bedrijf" in read(tmp_path, line)


def test_of_two_places_behind_each_other_one_is_printed(tmp_path: Path):
    line = b"(Call us at 603)Tj /Span<</ActualText<FEFF00AD00AD>>> BDC [( )278(-)]TJ EMC"
    assert "at 603-862 on any day" in read(tmp_path, line + b" (862 on any day)Tj")


def test_a_printed_soft_hyphen_at_the_end_of_a_line_leaves_no_blank(tmp_path: Path):
    """In this file each hyphen is a soft one, so it says no more than a plain one."""
    glyph = b"/H 11 Tf (A) Tj /F 11 Tf"
    line = b"(All of the well) Tj %s (known sites and the inter) Tj %s 0 -14 Td (war years) Tj"
    text = read(tmp_path, line % (glyph, glyph))
    assert "well-known sites" in text and "inter- war" not in text


def test_a_soft_hyphen_divides_beside_plain_ones(tmp_path: Path):
    """The words stand so far apart that the one below is not the rest of the word."""

    def line(*words):
        return b" ".join(b"(%s) Tj %.1f 0 Td" % word for word in words)

    first = line((b"The", 28.4), (b"by-laws", 46.7), (b"name", 36.9), (b"the", 24.7))
    second = line((b"skrivere", 47.9), (b"of", 18.6), (b"that", 27.7), (b"town", 32.6))
    glyph = b"(kancelli) Tj /H 11 Tf (A) Tj /F 11 Tf -136.7 -14 Td"
    text = read(tmp_path, first + glyph + second + b"(has) Tj 27.1 0 Td (more) Tj")
    assert "by-laws" in text and "the kancelliskrivere of that" in text
