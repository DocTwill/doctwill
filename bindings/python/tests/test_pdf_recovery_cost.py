"""The time for recovering PDF object tables should not depend on line-ending style."""

import time

import doctwill
import pytest
from test_pdf_lost_objects import FONT, WORDS, page


def populated(count, sep):
    objects = page(b"BT /F 12 Tf 72 700 Td (" + WORDS.encode() + b") Tj ET") | {5: FONT}
    # A long list of references in a file that lost the cross-reference table.
    for n in range(count):
        objects[10 + n] = (
            b"<</Type/Entry/Title(Morning opening hours and information on the weekly schedule)/Source 3 0 R/Code 124/Next [%d 0 R]>>"
            % (11 + n)
        )
    raw = b"%PDF-1.5\n" + b"".join(b"%d 0 obj\n%s\nendobj\n" % (n, body) for n, body in objects.items())
    return raw.replace(b"\n", sep)


@pytest.mark.parametrize("ending", [b"\r", b"\r\n"])
def test_a_cut_file_with_carriage_returns_is_read_once(ending):
    def seconds(file):
        start = time.process_time()
        doc = doctwill.load_bytes("index.pdf", file)
        took = time.process_time() - start
        assert doc.content.strip() == WORDS
        return took

    seconds(populated(16, b"\n"))
    usual = min(seconds(populated(3900, b"\n")) for _ in range(2))
    other = min(seconds(populated(3900, ending)) for _ in range(2))
    assert other < 4 * usual + 0.03
