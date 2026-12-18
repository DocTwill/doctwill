"""A small PDF does not make the second reading of a page list or unpack without end."""

import doctwill
from test_pdf_object_streams import labels
from test_pdf_words import page, stream

# A map to Unicode with one range of four billion codes, and the letter L and the
# digits by themselves. The second reader's library lists each code of a range
# by itself.
MAP = (
    b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n"
    b"1 begincodespacerange <00> <FF> endcodespacerange\n"
    b"1 beginbfrange <00000000> <FFFFFFFF> <0041> endbfrange\n"
    b"11 beginbfchar <4C> <004C>"
    + b"".join(b" <%02X> <00%02X>" % (c, c) for c in range(0x30, 0x3A))
    + b" endbfchar\n"
    b"endcmap CMapName currentdict /CMap defineresource pop end end"
)
FONT = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding/ToUnicode 6 0 R>>"


def test_a_font_map_of_four_billion_codes_is_not_listed(tmp_path):
    path = page(tmp_path / "map.pdf", labels(), objects={5: FONT, 6: stream(MAP)})
    doc = doctwill.load(path)
    assert "L00" in doc.content and "L79" in doc.content
