"""Word 97 files, written byte by byte after [MS-DOC]."""

import struct

import doctwill
import pytest
from test_hidden_pictures import compound_file

# Where the file information block keeps the length of each story, in the order of the text.
BODY, FOOTNOTES, HEADERS, MACROS, COMMENTS, ENDNOTES, BOXES, HEADER_BOXES = range(0x4C, 0x6C, 4)
HIDDEN = struct.pack("<HB", 0x083C, 1)


def symbol(font, code):
    """The properties of a character that was inserted from the font with this number."""
    return struct.pack("<HHH", 0x6A09, font, code)


def word_97(stories, fonts=(), wide=False, tables=()):
    """`stories` holds the runs of each story, (text, properties), and `tables` more of the table stream."""
    runs = [run for at in range(BODY, HEADER_BOXES + 1, 4) for run in stories.get(at, [])]
    if len(stories) > 1:
        runs.append(("\r", b""))
    width, start = 2 if wide else 1, 2048
    head, page, table = bytearray(start), bytearray(512), bytearray(8)
    struct.pack_into("<HH", head, 0, 0xA5EC, 0x00C1)
    for at, story in stories.items():
        struct.pack_into("<I", head, at, sum(len(text) for text, _ in story))
    ends, free = [start], 510
    page[511] = len(runs)
    for i, (text, properties) in enumerate(runs):
        ends.append(ends[-1] + width * len(text))
        if properties:
            free = (free - len(properties) - 1) & ~1
            page[free : free + len(properties) + 1] = bytes([len(properties)]) + properties
            page[4 * len(runs) + 4 + i] = free // 2
    struct.pack_into(f"<{len(ends)}I", page, 0, *ends)
    text = "".join(text for text, _ in runs)
    body = text.encode("utf-16-le" if wide else "cp1252")
    body += bytes(-len(body) % 512)
    names = [bytes(39) + name.encode("utf-16-le") + bytes(2) for name in fonts]
    place = start if wide else 2 * start | 0x40000000
    for at, data in [
        (0xFA, struct.pack("<III", ends[0], ends[-1], (start + len(body)) // 512)),
        (0x112, struct.pack("<HH", len(names), 0) + b"".join(bytes([len(n)]) + n for n in names)),
        (0x1A2, struct.pack("<BIIIHIH", 2, 16, 0, len(text), 0, place, 0)),
        *tables,
    ]:
        struct.pack_into("<II", head, at, len(table), len(data))
        table += data
    text = bytes(head) + body + bytes(page)
    return compound_file({"WordDocument": text.ljust(4096, b"\0"), "0Table": bytes(table).ljust(4096, b"\0")})


@pytest.mark.parametrize("wide", [False, True])
def test_characters_inserted_from_a_symbol_font(tmp_path, wide):
    fonts = ["Times New Roman", "Symbol", "Wingdings", "Company Signs"]
    mu, ticked, unknown = symbol(1, 0xF06D), symbol(2, 0xF0FE), symbol(3, 0xF041)
    body = [
        ("Dose 15 ", b""),
        ("(", mu),
        ("g (daily) ", b""),
        ("((", ticked),
        (" done ", b""),
        ("(", unknown),
        ("(", symbol(1, 0x20AC)),
        ("(", symbol(1, 0xF080)),
        # The code of the end of a cell.
        ("(", symbol(3, 7)),
        (" and ", b""),
        ("(", symbol(1, 0xF0B0) + HIDDEN),
        ("no more\r", b""),
    ]
    remark = [("Below ", b""), ("(", mu), ("m\r", b"")]
    path = tmp_path / "dose.doc"
    path.write_bytes(word_97({BODY: body, BOXES: remark}, fonts, wide))
    line = "Dose 15 μg (daily) 🗹🗹 done A€\ufffd\ufffd and no more"
    doc = doctwill.load(path)
    assert line in doc.content and "Below μm" in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}
    assert not [c for c in doc.content if c < " " and c != "\n"]
    [result] = doctwill.ingest(str(path))
    assert any(line in chunk["text"] for chunk in result.chunks)
    assert any("15 μg (daily) 🗹🗹 done" in text for text, _ in result.records())


@pytest.mark.parametrize("wide", [False, True])
def test_a_word_97_file_with_many_symbols(tmp_path, wide):
    # The controls that stand in for the signs of a text with one byte a character run out here.
    signs = "αβχδεφγηιϕκλμνοπ"
    runs = [run for i in range(16) for run in [("(", symbol(0, 0xF061 + i)), (f" {i} ", b"")]]
    path = tmp_path / "greek.doc"
    path.write_bytes(word_97({BODY: [*runs, ("\r", b"")]}, ["Symbol"], wide))
    words = doctwill.load(path).content.lstrip("# ").split()
    assert words[1::2] == [str(i) for i in range(16)]
    shown = "".join(words[::2])
    assert shown == signs if wide else shown[:12] == signs[:12] and set(shown[12:]) == {"\ufffd"}
