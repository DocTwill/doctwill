"""The hidden text over a scan. Most programs write its words as they are read, some as they are painted, from the left.
Letters that only end words tell which: ם, ן, ץ, ף and ך, teh marbuta and alef maksura."""

import pytest
from test_pdf_characters import stream
from test_pdf_rtl_line import read

HEBREW = [
    "שלום לכם ילדים קטנים",
    "בשנת 1984 נבנה הנמל הישן",
    "אנחנו הולכים היום לים",
    "בן הדוד שלי גר כאן",
]
ARABIC = [
    "زرنا المدينة القديمة",
    "سنة 1984 بنيت المدرسة",
    "ذهبنا الى المكتبة العامة",
    "هذه حديقة صغيرة",
]


PAPER = {
    3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 420 300]/Contents 4 0 R"
    b"/Resources<</Font<</R 5 0 R>>/XObject<</Scan 30 0 R>>>>>>",
    # Pixels enough for the letters of a page.
    30: stream(
        b"\x5a" * 53 * 300,
        b"/Type/XObject/Subtype/Image/Width 420/Height 300/ColorSpace/DeviceGray/BitsPerComponent 1",
    ),
}


def scan(tmp_path, lines, turned):
    """A run for each line as it is read, or for each word as it is painted, the first one at the right."""
    chars = sorted({c for line in lines for c in line})
    draws = [b"q 420 0 0 300 0 0 cm /Scan Do Q"]
    for row, line in enumerate(lines):
        right = 380
        for run in line.split() if turned else [line]:
            right -= 6 * len(run)
            painted = run[::-1] if turned and not run.isdigit() else run
            code = bytes(chars.index(c) + 65 for c in painted).hex().encode()
            draws.append(b"BT 3 Tr /R 10 Tf %d %d Td <%s> Tj ET" % (right, 260 - 14 * row, code))
            right -= 6
    return " ".join(read(tmp_path, chars, draws, PAPER))


@pytest.mark.parametrize("turned", [False, True], ids=["as read", "as painted"])
@pytest.mark.parametrize("lines", [HEBREW, ARABIC], ids=["Hebrew", "Arabic"])
def test_the_words_of_a_scan_are_read_however_they_are_stored(tmp_path, lines, turned):
    assert scan(tmp_path, lines, turned) == " ".join(lines)


def test_two_odd_words_turn_no_page(tmp_path):
    """Words that begin with such a letter can be faults of the scan."""
    odd = ["םשה ןלך"]
    assert scan(tmp_path, odd, False) == odd[0]
    assert scan(tmp_path, [*HEBREW, "םשה ןלך ץבא"], False) == " ".join([*HEBREW, "םשה ןלך ץבא"])
