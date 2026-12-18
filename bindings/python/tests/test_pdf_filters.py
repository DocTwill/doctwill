"""The filters of a stream and their parameters can stand in objects of their own (ISO 32000-1 §7.3.10)."""

import base64
import zlib

import doctwill
import pytest
from test_pdf_characters import write

BODY = b"BT /Plain 12 Tf 20 240 Td (The body of this page) Tj 0 -30 Td (is kept behind a reference) Tj ET"
WORDS = ["The", "body", "of", "this", "page", "is", "kept", "behind", "a", "reference"]
FLATE = zlib.compress(BODY)
ASCII = base64.a85encode(FLATE) + b"~>"


def up_rows(data, columns):
    """PNG rows with the predictor "up", as /Predictor 12 announces them."""
    data += b" " * (-len(data) % columns)
    above, out = bytes(columns), b""
    for i in range(0, len(data), columns):
        row = data[i : i + columns]
        out += b"\x02" + bytes((a - b) % 256 for a, b in zip(row, above, strict=True))
        above = row
    return zlib.compress(out)


@pytest.mark.parametrize(
    ("entries", "data"),
    [
        (b"/Filter/FlateDecode", FLATE),
        (b"/Filter 10 0 R", FLATE),
        (b"/Filter[10 0 R]", FLATE),
        (b"/Filter 11 0 R", ASCII),
        (b"/Filter[12 0 R 10 0 R]", ASCII),
        (b"/Filter 13 0 R", FLATE),
        (b"/Filter 10 0 R/DecodeParms 14 0 R", up_rows(BODY, 20)),
        (b"/Filter[10 0 R]/DecodeParms[14 0 R]", up_rows(BODY, 20)),
        (b"/Filter/FlateDecode/DecodeParms<</Predictor 15 0 R/Columns 16 0 R>>", up_rows(BODY, 20)),
        (b"/Filter 17 0 R", BODY),
    ],
    ids=lambda v: v.decode() if v[:1] == b"/" else "",
)
def test_a_filter_behind_a_reference_keeps_the_page(tmp_path, entries, data):
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Contents[6 0 R 4 0 R]"
            b"/Resources<</Font<</Plain 5 0 R>>>>>>"
        ),
        4: b"<<%b/Length %d>>\nstream\n%b\nendstream" % (entries, len(data), data),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        # A stamp beside it: the page is not empty, so nothing looks wrong.
        6: b"<</Length 48>>\nstream\nBT /Plain 8 Tf 20 10 Td (Downloaded today) Tj ET\nendstream",
        10: b"/FlateDecode",
        11: b"[/ASCII85Decode/FlateDecode]",
        12: b"/ASCII85Decode",
        13: b"10 0 R",
        14: b"<</Predictor 15 0 R/Columns 16 0 R>>",
        15: b"12",
        16: b"20",
        17: b"null",
    }
    doc = doctwill.load(write(tmp_path / "filters.pdf", objects))
    assert doc.content.split() == [*WORDS, "Downloaded", "today"]
