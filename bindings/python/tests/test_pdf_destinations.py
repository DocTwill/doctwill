"""A ToUnicode destination can span 512 bytes (Adobe Technical Note 5411)."""

import doctwill
import pytest
from test_pdf_characters import document, stream, to_unicode
from test_pdf_mapping import page, type3


@pytest.mark.parametrize("form", ["char", "array", "wrapped", "range"])
def test_an_oversized_destination_cannot_swallow_the_next_glyph(tmp_path, form):
    large = b"<" + b"0394" * 257 + b">"
    if form == "char":
        section = b"3 beginbfchar\n<01><0058>\n<02>" + large + b"\n<03><0059>\nendbfchar"
    elif form == "range":
        section = b"3 beginbfrange\n<01><01><0058>\n<02><02>" + large + b"\n<03><03><0059>\nendbfrange"
    else:
        gap = b"\n" if form == "wrapped" else b" "
        section = b"1 beginbfrange\n<01><03>[<0058>" + gap + large + gap + b"<0059>]\nendbfrange"
    path = document(tmp_path / "long.pdf", to_unicode(section), b"<0102020203>")
    doc = doctwill.load(path)
    assert "".join(doc.content.split()) == "XY"


def test_a_legal_destination_at_the_limit_is_preserved(tmp_path):
    section = b"1 beginbfchar\n<01><" + b"03B1 03B2 " * 128 + b">\nendbfchar"
    # A glyph that is wide enough for all of them.
    font = type3([b"line"]).replace(b"[600 ]", b"[99000]") + b"/ToUnicode 8 0 R"
    line = stream(b"99000 0 d0 0 0 98000 700 re f")
    section = section.replace(b"<01>", b"<41>")
    path = page(
        tmp_path / "limit.pdf",
        font,
        b".25 0 0 .25 40 300 Tm (A) Tj",
        {7: line, 8: stream(to_unicode(section))},
    )
    doc = doctwill.load(path)
    assert doc.content.strip() == "αβ" * 128
