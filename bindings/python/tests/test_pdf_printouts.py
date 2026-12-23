"""Rows of a printout, each of them one string in which blanks part the columns."""

import doctwill
import pytest
from test_pdf_tracking import stream, write

TITLE = "RAIN GAUGES NORTH VALLEY     WEEK 05        MILLIMETRES"
ROWS = [
    "STATION            MO   TU   SUM  N    MEAN    HIGHEST",
    "UPPER MILL         12    7    19  2    9.52    12.5",
    "OLD FERRY           8   15    23  2   11.48    15.0",
    "WEST GATE           6    9    15  2    7.56     9.5",
    "LONG BARN          11    4    15  2    7.71    11.0",
    "ALL STATIONS       37   35    72       9.07    15.0",
]


def printout(tmp_path, lines, spacing=0.0, size=7.4):
    """The lines in Courier, with `spacing` ems after each letter (ISO 32000-1, 9.3.2)."""
    shows = b" ".join(b"(%s) Tj T*" % line.encode() for line in lines)
    content = b"BT /F1 %g Tf 1 0 0 1 60 700 Tm %g TL %g Tc %s ET" % (size, size + 1, spacing * size, shows)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Courier/Encoding/WinAnsiEncoding>>",
    }
    return doctwill.load(str(write(tmp_path / "printout.pdf", objects))).content


@pytest.mark.parametrize("spacing", [0, 0.05, 0.11, 0.14, 0.2, 0.3])
@pytest.mark.parametrize("title", [[], [TITLE, ""]], ids=["rows", "titled"])
def test_a_number_that_is_set_wide_keeps_its_point(tmp_path, spacing, title):
    text = printout(tmp_path, title + ROWS, spacing)
    for number in ("9.52", "11.48", "7.56", "7.71", "9.07", "12.5", "15.0"):
        assert number in text and number.replace(".", " ") not in text, text


@pytest.mark.parametrize("spacing", [0, 0.05, 0.11, 0.14, 0.2, 0.3])
@pytest.mark.parametrize("title", [[], [TITLE, ""]], ids=["rows", "titled"])
def test_each_row_comes_once(tmp_path, spacing, title):
    """As a row of a table or as a line of a printout, but not as both."""
    text = printout(tmp_path, title + ROWS, spacing)
    for name in ("STATION ", "UPPER", "FERRY", "WEST", "BARN", "STATIONS", "11.48", "7.56"):
        assert text.count(name) == 1, text
    assert "```" not in text, text
