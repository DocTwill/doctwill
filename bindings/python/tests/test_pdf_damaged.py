"""A PDF whose pages cannot be found, even after its cross-reference table is rebuilt from the objects, is
refused at once in DocTwill's own words: it cannot be read as a PDF and may be damaged or cut short."""

import doctwill
import pytest

PAGE = b"<html><head><script src='/push.js'></script></head><body><p>Page not found</p></body></html>\n"
FONT = b"1 0 obj\n<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>\nendobj\n"


def refused(name, data):
    with pytest.raises(doctwill.DocumentError) as caught:
        doctwill.load_bytes(name, data)
    return str(caught.value)


def test_the_start_of_a_pdf_with_a_web_page_after_it():
    # The transfer stopped after the first object, and a web page was written after it.
    message = refused("cut.pdf", b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n" + FONT + PAGE * 20)
    assert "cut.pdf cannot be read as a PDF (" in message
    assert message.endswith("). The file may be damaged or cut short")


def test_a_trailer_whose_catalog_never_came():
    # A linearized file cut after its first-page trailer: the trailer names a catalog that is not in the file.
    head = b"%PDF-1.5\n19 0 obj\n<</Linearized 1/L 56403/N 3/T 55800>>\nendobj\n" + FONT
    trailer = b"trailer\n<</Size 22/Root 20 0 R/Prev 56000>>\nstartxref\n0\n%%EOF\n"
    message = refused("late.pdf", head + trailer + PAGE * 20)
    assert "late.pdf cannot be read as a PDF" in message
    assert message.endswith("The file may be damaged or cut short")


def test_a_header_and_then_only_a_long_web_page():
    message = refused("empty.pdf", b"%PDF-1.7\n" + PAGE * 50_000)
    assert "empty.pdf cannot be read as a PDF (" in message
    assert message.endswith("). The file may be damaged or cut short")


def test_the_whole_file_still_reads():
    content = b"BT /F1 12 Tf 72 700 Td (Harbour board minutes) Tj ET"
    objects = [
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        b"<</Length %d>>stream\n%s\nendstream" % (len(content), content),
        b"<</Type/Page/Parent 4 0 R/MediaBox[0 0 612 792]/Contents 2 0 R/Resources<</Font<</F1 1 0 R>>>>>>",
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        b"<</Type/Catalog/Pages 4 0 R>>",
    ]
    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start = len(out)
    out += b"xref\n0 6\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % o for o in offsets)
    out += b"trailer\n<</Size 6/Root 5 0 R>>\nstartxref\n%d\n%%%%EOF\n" % start
    assert doctwill.load_bytes("whole.pdf", bytes(out)).content.strip() == "Harbour board minutes"
