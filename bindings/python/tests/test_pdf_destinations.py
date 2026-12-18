"""A ToUnicode destination can span 512 bytes (Adobe Technical Note 5411)."""

import doctwill
import pytest
from test_pdf_characters import document, to_unicode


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
    path = document(tmp_path / "limit.pdf", to_unicode(section), b"<01>")
    doc = doctwill.load(path)
    assert doc.content.strip() == "αβ" * 128
