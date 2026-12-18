"""An operand inside a stream does not terminate that stream."""

import doctwill
import pytest
from test_pdf_characters import stream, write


@pytest.mark.parametrize(
    "stop", [b"/Plain", b"Plain", b"14 Tf", b"(second)", b"endstream label", b"endstreamX", None]
)
@pytest.mark.parametrize("ending", [b"", b" % comment\n", b"\x00"])
def test_stream_boundary_requires_the_endstream_keyword(tmp_path, stop, ending):
    body = (
        b"BT /Plain 12 Tf 20 240 Td (first endstream label endstreamX) Tj "
        b"0 -30 Td /Plain 14 Tf (second) Tj ET"
    )
    length = len(body) if stop is None else body.rindex(stop)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Contents 4 0 R"
            b"/Resources<</Font<</Plain 5 0 R>>>>>>"
        ),
        4: b"<</Length %d>>\nstream\n" % length + body + b"\nendstream" + ending,
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: stream(b"BT /Plain 12 Tf 10 50 Td (elsewhere) Tj ET"),
    }
    doc = doctwill.load(write(tmp_path / "short.pdf", objects))
    assert doc.content.split() == ["first", "endstream", "label", "endstreamX", "second"]
