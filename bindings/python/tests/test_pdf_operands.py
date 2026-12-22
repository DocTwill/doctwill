"""PDF content recovery is bounded by the bytes encountered, including at EOF."""

import time

import doctwill
import pytest
from test_pdf_words import page, stream, text


@pytest.mark.parametrize("newline", [False, True])
def test_comment_after_form_name_ends_at_a_line_break(tmp_path, capfd, newline):
    class Reader:
        def recognize(self, picture, neighbors):
            return ""

    form = stream(
        text(36, 455, b"Painted"),
        b"/Type/XObject/Subtype/Form/BBox[0 0 600 780]/Resources<</Font<</F1 5 0 R>>>>",
    )
    name = b"/A%B\n Do" if newline else b"/A%B Do"
    body = text(35, 660, b"Retained") + b"1 0 0 1 0 0 cm " + name + b"\n"
    path = page(tmp_path / "form.pdf", body, objects={7: form}, resources=b"/XObject<</A 7 0 R>>")
    for ocr in (None, Reader()):
        doc = doctwill.load(path, ocr=ocr)
        assert "Retained" in doc.content
        assert ("Painted" in doc.content) is newline
    assert not capfd.readouterr().err


@pytest.mark.parametrize("opening", [b"[(Q)-7(2)", b"<< /Label "])
def test_unfinished_operands_do_not_hide_later_text(tmp_path, opening):
    # Broken operands are between two complete text objects. A bare letter
    # inside the damage is an operator to the recovering reader, so a cap
    # on *consecutive* failures alone cannot bound the work.
    body = text(40, 700, b"Opening") + b"BT /F1 12 Tf " + opening * 2200 + b" ET\n"
    path = page(tmp_path / "cut.pdf", body + text(40, 600, b"Closing"))
    start = time.process_time()
    doc = doctwill.load(path)
    assert time.process_time() - start < 2
    assert "Opening" in doc.content and "Closing" in doc.content
    assert any("operand" in note for note in doc.warnings)
    assert doc.metadata["incomplete"]
    (item,) = doctwill.ingest(path)
    assert item.status == "partial"
    clean = page(tmp_path / "next.pdf", text(40, 600, b"Following"))
    assert not any("operand" in w for w in doctwill.load(clean).warnings)


def test_damaged_trailer_with_many_short_lines_fails_promptly():
    # The same broken header can be repeated by a partial transfer. There
    # is only one final endobj. Scanning each growing prefix used to cost
    # the sum of all the line lengths accumulated so far.
    data = b"%PDF-1.7\n2 0 obj\n<< /Broken ?\n" + b"% missing\n" * 50_000 + b"endobj\n"
    start = time.process_time()
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("broken.pdf", data)
    assert time.process_time() - start < 2


def passages(path):
    return "\n".join(r["text"] for item in doctwill.ingest(path) for _, r in item.records())


@pytest.mark.parametrize("far", [False, True])
@pytest.mark.parametrize(
    "resource, command",
    [
        (b"Harbour#20Sans", b"Harbour#20Sans"),
        (b"Harbour", b"Harbou#72"),
        (b"Hafen#e4", b"Hafen\xe4"),
        (b"Hafen\xe4", b"Hafen\xe4"),
    ],
)
def test_a_font_is_found_by_a_name_with_escaped_characters(tmp_path, resource, command, far):
    table = b"".join(b"<%04X> <%04X>\n" % (ord(c) - 29, ord(c)) for c in "Bridgeopnsatw ")
    cmap = (
        b"/CIDInit/ProcSet findresource begin 12 dict begin begincmap\n"
        b"1 begincodespacerange <0000> <FFFF> endcodespacerange\n"
        b"14 beginbfchar\n" + table + b"endbfchar endcmap end end"
    )
    font = (
        b"<</Type/Font/Subtype/Type0/BaseFont/HarbourSans/Encoding/Identity-H/ToUnicode 8 0 R"
        b"/DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/HarbourSans/DW 600"
        b"/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>"
    )
    shown = b"".join(b"%04X" % (ord(c) - 29) for c in "Bridge opens at two")
    choose = b"/%s 12 Tf" % command
    gap = b"0 0 m 1 1 l S\n" * (400 if far else 1)
    # The second text object takes over the font of the first one.
    body = b"BT %s 40 700 Td ET\n%sBT 40 660 Td <%s> Tj ET" % (choose, gap, shown)
    fonts = b"/%s 7 0 R" % resource
    objects = {7: font, 8: stream(cmap)}
    path = page(tmp_path / "names.pdf", body, objects=objects, fonts=fonts)
    assert doctwill.load(path).content.strip() == "Bridge opens at two"
    assert "Bridge opens at two" in passages(path)
