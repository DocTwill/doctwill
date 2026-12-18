"""An OpenType program can combine a Unicode cmap with CID-keyed CFF outlines."""

from struct import pack

import doctwill
import pytest
from test_pdf_characters import stream
from test_pdf_mapping import composite, page


def index(*entries):
    offsets = [1]
    for value in entries:
        offsets.append(offsets[-1] + len(value))
    return pack(">HB", len(entries), 1) + bytes(offsets) + b"".join(entries)


def opentype():
    # The charset assigns CID 500 to GID 1 and CID 400 to GID 2.
    header = bytes([1, 0, 4, 4]) + index(b"Orchid")
    strings = index(b"Adobe", b"Identity") + b"\0\0"
    ros = bytes([248, 27, 248, 28, 139, 12, 30])
    first = len(header + index(ros + bytes(4)) + strings)
    top = index(ros + bytes([139 + first, 15, 139 + first + 5, 17]))
    charset = pack(">BHH", 0, 500, 400)
    outline = bytes([139, 139, 21, 239, 139, 139, 239, 39, 139, 5, 14])
    cff = header + top + strings + charset + index(b"\x0e", outline, outline)
    groups = [(0x2F00, 1), (0x4E00, 1), (0x6708, 2)]
    body = b"".join(pack(">III", c, c, gid) for c, gid in groups)
    cmap = pack(">HHHHI", 0, 1, 3, 10, 12) + pack(">IIII", 12 << 16, 16 + len(body), 0, len(groups)) + body
    tables = {b"CFF ": cff, b"cmap": cmap, b"maxp": pack(">IH", 0x5000, 3)}
    directory = pack(">4sHHHH", b"OTTO", 3, 32, 1, 16)
    contents = b""
    for tag, table in tables.items():
        directory += pack(">4sIII", tag, 0, 60 + len(contents), len(table))
        contents += table + bytes(-len(table) % 4)
    return directory + contents


@pytest.mark.parametrize("codes, expected", [(b"01F40190", "一月"), (b"00010002", "")])
def test_the_cff_charset_selects_the_glyph_before_reverse_lookup(tmp_path, codes, expected):
    font = composite(descriptor=b"/FontDescriptor 7 0 R").replace(b"CIDFontType2", b"CIDFontType0")
    desc = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile3 8 0 R>>"
    data = stream(opentype(), b"/Subtype/OpenType")
    doc = doctwill.load(page(tmp_path / "outlines.pdf", font, b"<" + codes + b"> Tj", {7: desc, 8: data}))
    assert doc.content.strip() == expected
    assert bool(doc.warnings) == (not expected)
