"""Text that a page draws through a form: found however the call is written."""

import doctwill
import pytest

FONT = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"


def pdf(objects):
    data, table = "%PDF-1.7\n", ""
    for n, body in enumerate(objects, 1):
        table += f"{len(data):010} 00000 n \n"
        data += f"{n} 0 obj\n{body}\nendobj\n"
    size = len(objects) + 1
    end = f"xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{len(data)}\n%%EOF\n"
    return (data + end).encode("latin-1")


def stream(body, head=""):
    return f"<<{head}/Length {len(body)}>>stream\n{body}\nendstream"


@pytest.mark.parametrize("call", ["0 TL/Fm0 Do", "0 TL /Fm0 Do", "q/Fm0 Do Q", "[]0 d/Fm0\nDo"])
def test_a_form_call_glued_to_the_operator_before_it_is_followed_on_a_large_page(call):
    """A page whose stream passes 256 KB is scanned for its text first; `TL/Fm0 Do` is legal and Adobe writes it."""
    path = "0 0 m 10.5 3.25 22.75 7.125 31 12 c 40 20 50 30 60 40 c f\n" * 4600
    assert len(path) > 256 * 1024
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</XObject<</Fm0 5 0 R>>>>>>",
        stream(f"q 1 0 0 1 100 200 cm\n{path}Q\nq 0 g 0 G {call} Q"),
        stream(
            "BT /F 16 Tf 242 50 Td (NextPage.example)Tj ET",
            "/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F 6 0 R>>>>",
        ),
        FONT,
    ]
    doc = doctwill.load_bytes("drawing.pdf", pdf(objects))
    assert "NextPage.example" in doc.content, (call, doc.warnings)
