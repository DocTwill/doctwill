"""The straight quote of the fonts that every reader has, in files that tell no widths.

Its code is the one that a curly quote has in Adobe's own encoding, and it is much narrower:
180 against 333 thousandths in Times."""

import doctwill
import pytest
from test_pdf_scripts import stream, write

# The widths that Adobe tells for these fonts, in thousandths.
STRAIGHT = {
    b"Times-Roman": 180,
    b"Times-Bold": 278,
    b"Times-Italic": 214,
    b"Helvetica": 191,
    b"Helvetica-Bold": 238,
}
ONE = {
    b"Times-Roman": 500,
    b"Times-Bold": 500,
    b"Times-Italic": 500,
    b"Helvetica": 556,
    b"Helvetica-Bold": 556,
}


def read(tmp_path, name, encoding, text):
    path = tmp_path / "a.pdf"
    font = b"<</Type/Font/Subtype/Type1/BaseFont/%s/Encoding %s>>" % (name, encoding)
    page = b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>"
    write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: page,
            4: stream(text),
            5: font,
        },
    )
    return doctwill.load(path).content


@pytest.mark.parametrize("name", STRAIGHT)
@pytest.mark.parametrize("encoding", [b"/WinAnsiEncoding", b"<</Type/Encoding/Differences[39/quotesingle]>>"])
def test_a_word_behind_straight_quotes_stands_apart(tmp_path, name, encoding):
    """Each quote that is taken for a wide one moves the end of the text to the right, over the gap."""
    end = 72 + (4 * STRAIGHT[name] + 5 * ONE[name]) / 100
    text = b"BT /F1 10 Tf 72 700 Td (1'2'3'4'5) Tj %.3f 0 Td (678) Tj ET" % (end + 2.5 - 72)
    assert "1'2'3'4'5 678" in read(tmp_path, name, encoding, text)
