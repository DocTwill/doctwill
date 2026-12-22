"""Files of Word 2, 6 and 95, written byte by byte after the Word for Windows 6.0 file format."""

import struct

import doctwill
import pytest
from test_hidden_pictures import compound_file

WINDOWS, MACINTOSH = 0xA5DC, 0xA699
HIDDEN, SHOWN, AS_STYLE, OTHER_THAN_STYLE = (bytes([92, value]) for value in (1, 0, 0x80, 0x81))
DELETED, BOLD = bytes([65, 1]), bytes([85, 1])
START = 1024


def styled(number):
    """The properties of a run in the character style with this number."""
    return struct.pack("<BH", 80, number)


def style(name, properties=b"", base=0xFFF, character=False):
    """An entry of the style sheet: paragraph styles hold a record for paragraphs first."""
    records = [properties] if character else [struct.pack("<H", 0), properties]
    entry = struct.pack("<4H", 0xFFE, base << 4 | 1 + character, len(records), 0)
    entry += bytes([len(name)]) + name.encode() + b"\0"
    for record in records:
        entry += bytes(len(entry) % 2) + struct.pack("<H", len(record)) + record
    return entry


def index(ends, records, step):
    """A page with the runs that end here, and a list that names it. A record has its size in units of `step`."""
    page, free = bytearray(512), 510
    page[511] = len(records)
    struct.pack_into(f"<{len(ends)}I", page, 0, *ends)
    for i, record in enumerate(records):
        if record:
            free = (free - len(record) - 1) & ~1
            page[free : free + len(record) + 1] = bytes([len(record) // step]) + record
            page[4 * len(ends) + i * (1 if step == 1 else 7)] = free // 2
    return bytes(page)


def word_6(paragraphs, styles=(), magic=WINDOWS, wide=False, notes=0, pieces=None, groups=()):
    """`paragraphs` holds the style number and the runs, (text, properties), of each paragraph. The last `notes`
    of them are footnotes. `pieces` cuts the text for a fast save: how many characters, and their property word."""
    runs, numbers, width = [], [], 2 if wide else 1
    ends, marks = [START], [START]
    for number, parts in paragraphs:
        numbers.append(struct.pack("<H", number))
        for text, properties in parts:
            runs.append(properties)
            ends.append(ends[-1] + width * len(text))
        ends[-1] += width
        marks.append(ends[-1])
    texts = ["".join(text for text, _ in parts) + "\r" for _, parts in paragraphs]
    text, late = "".join(texts), sum(map(len, texts[len(texts) - notes :]))
    body = text.encode("utf-16-le" if wide else "cp1252")
    body += bytes(-len(body) % 512)
    page = (START + len(body)) // 512
    head, more = bytearray(START), bytearray()
    struct.pack_into("<HHHH", head, 0, magic, 0x65, 0, 0x0409)
    struct.pack_into("<H", head, 10, 0x1000 * wide | 4 * (pieces is not None))
    struct.pack_into("<II", head, 0x18, START, START + width * len(text))
    struct.pack_into("<II", head, 0x34, len(text) - late, late)
    sheet = struct.pack("<HHH", 4, len(styles), 8)
    sheet += b"".join(struct.pack("<H", len(entry)) + entry for entry in styles)
    clx = b"".join(b"\1" + struct.pack("<H", len(group)) + group for group in groups)
    cuts = [0]
    for size, _ in pieces or ():
        cuts.append(cuts[-1] + size)
    places = b"".join(
        struct.pack("<HIH", 0, START + width * at, prm)
        for at, (_, prm) in zip(cuts, pieces or (), strict=False)
    )
    clx += struct.pack("<BI", 2, 4 * len(cuts) + len(places)) + struct.pack(f"<{len(cuts)}I", *cuts) + places
    for at, record in [
        (0x60, sheet),
        (0xB8, struct.pack("<IIH", ends[0], ends[-1], page)),
        (0xC0, struct.pack("<IIH", marks[0], marks[-1], page + 1)),
        (0x160, clx if pieces else b""),
    ]:
        struct.pack_into("<II", head, at, START + len(body) + 1024 + len(more), len(record))
        more += record
    text = bytes(head) + body + index(ends, runs, 1) + index(marks, numbers, 2) + bytes(more)
    return compound_file({"WordDocument": text + bytes(-len(text) % 512) + bytes(4096)})


def word_2(runs):
    """A flat file. The record of a run begins with flags, among them bold (1), deleted (4) and hidden (128)."""
    text = "".join(text for text, _ in runs).encode()
    ends = [START]
    for part, _ in runs:
        ends.append(ends[-1] + len(part))
    body = text + bytes(-len(text) % 512)
    head = bytearray(START)
    struct.pack_into("<HHHH", head, 0, 0xA5DB, 45, 0, 0x0409)
    struct.pack_into("<II", head, 0x18, START, START + len(text))
    struct.pack_into("<I", head, 0x34, len(text))
    struct.pack_into("<IH", head, 0xA0, START + len(body) + 512, 10)
    last = struct.pack("<IIH", ends[0], ends[-1], (START + len(body)) // 512)
    return bytes(head) + body + index(ends, [bytes(flags) for _, flags in runs], 1) + last


def checked(path, seen):
    """What `load()` gives, after a look that it, the passages and the search units hold all that shows and no more."""
    doc = doctwill.load(path)
    (result,) = doctwill.ingest(path)
    passages = "\n".join(chunk["text"] for chunk in result.chunks)
    units = "\n".join(str(unit) for unit in result.records())
    for text in [doc.content, passages, units]:
        assert "LEAK" not in text
        for word in seen:
            assert word in text
    return doc


KINDS = [(WINDOWS, False), (MACINTOSH, False), (MACINTOSH, True)]


@pytest.mark.parametrize(("magic", "wide"), KINDS)
def test_words_that_a_word_6_file_hides_or_deletes_stay_out(tmp_path, magic, wide):
    path = tmp_path / "old.doc"
    paragraphs = [
        (0, [("SEEN one, ", b""), ("LEAK a, ", HIDDEN), ("SEEN two, ", BOLD), ("LEAK b.", BOLD + HIDDEN)]),
        (0, [("LEAK c, ", HIDDEN), ("LEAK d.", HIDDEN + BOLD)]),
        (0, [("SEEN three, ", b""), ("LEAK e, ", DELETED), ("SEEN four.", SHOWN)]),
        # What a field shows can be hidden, and its instruction never shows.
        (
            0,
            [
                ("SEEN five \x13", b""),
                ("PAGE", HIDDEN),
                ("\x14", b""),
                ("LEAK f", HIDDEN),
                ("\x15 SEEN six.", b""),
            ],
        ),
    ]
    path.write_bytes(word_6(paragraphs, magic=magic, wide=wide))
    doc = checked(path, ["SEEN one, SEEN two,", "SEEN three, SEEN four.", "SEEN five  SEEN six."])
    assert doc.metadata["hidden_content"] == {"text": 4}
    assert not doc.warnings


@pytest.mark.parametrize(("magic", "wide"), KINDS)
def test_the_page_numbers_in_a_table_of_contents_of_word_6(tmp_path, magic, wide):
    """They stand in the code of another field: `{ GOTOBUTTON _Toc1 { PAGEREF _Toc1 | 7 } }`."""
    button = "\x13 GOTOBUTTON _Toc1  \x13 PAGEREF _Toc1 \x14"
    paragraphs = [
        (0, [("Before", b"")]),
        (0, [("\x13 TOC \x14SEEN one\t" + button + "7\x15\x15", b"")]),
        (0, [("SEEN two\t" + button, b""), ("LEAK", HIDDEN), ("8\x15\x15\x15", b"")]),
        (0, [("Press \x13 GOTOBUTTON a ", b""), ("LEAK ", HIDDEN), ("SEEN three\x15 now", b"")]),
        (0, [("Pay \x13 IF " + button + "LEAK\x15\x15 = 1 \x14SEEN four\x15 tax", b"")]),
    ]
    lines = ["SEEN one\t7", "SEEN two\t8", "Press SEEN three now", "Pay SEEN four tax"]
    if wide:
        # The first byte of `č` is that of the end of a paragraph.
        paragraphs.append((0, [("Go \x13 GOTOBUTTON a tečka\x15 now", b"")]))
        lines.append("Go tečka now")
    path = tmp_path / "old.doc"
    path.write_bytes(word_6(paragraphs, magic=magic, wide=wide))
    assert checked(path, []).content.split("\n\n")[1:] == lines
    path = tmp_path / "older.doc"
    path.write_bytes(word_2([("Before\rSEEN one\t" + button + "7\x15\x15\r", b"\0")]))
    assert checked(path, []).content.split("\n\n")[1:] == lines[:1]


@pytest.mark.parametrize(("magic", "wide"), KINDS)
def test_styles_hide_words_of_a_word_6_file(tmp_path, magic, wide):
    path = tmp_path / "old.doc"
    styles = [
        style("Normal"),
        style("Veiled", OTHER_THAN_STYLE),
        style("From it", BOLD, base=1),
        style("Shown again", OTHER_THAN_STYLE, base=1),
        style("Odd", HIDDEN, character=True),
        style("Letters", BOLD, character=True),
    ]
    paragraphs = [
        (0, [("SEEN one, ", AS_STYLE), ("LEAK a, ", styled(4)), ("SEEN two.", styled(5))]),
        (
            1,
            [
                ("LEAK b, ", b""),
                ("SEEN three, ", SHOWN),
                ("LEAK c, ", AS_STYLE),
                ("SEEN four.", OTHER_THAN_STYLE),
            ],
        ),
        (2, [("LEAK d, ", BOLD), ("LEAK e.", styled(5))]),
        (3, [("SEEN five, ", b""), ("LEAK f, ", OTHER_THAN_STYLE), ("SEEN six.", styled(4) + SHOWN)]),
        (0, [("SEEN seven.", b"")]),
    ]
    path.write_bytes(word_6(paragraphs, styles, magic, wide))
    seen = ["SEEN one, SEEN two.", "SEEN three, SEEN four.", "SEEN five, SEEN six.", "SEEN seven."]
    doc = checked(path, seen)
    assert doc.metadata["hidden_content"] == {"text": 5}


@pytest.mark.parametrize("wide", [False, True])
def test_a_fast_save_hides_words_of_a_word_6_file(tmp_path, wide):
    path = tmp_path / "old.doc"
    paragraphs = [(0, [("SEEN one, LEAK a, SEEN two, LEAK b, LEAK c, ", b""), ("SEEN three.", HIDDEN)])]
    short, first, second = 92 << 1 | 1 << 8, 1, 3
    pieces = [(10, 0), (8, short), (10, 0), (8, first), (8, second), (12, 92 << 1)]
    # A property list that cannot be read to its end hides the text when it looks like it.
    groups = [BOLD + HIDDEN, bytes([250]) + HIDDEN]
    path.write_bytes(word_6(paragraphs, magic=MACINTOSH, wide=wide, pieces=pieces, groups=groups))
    checked(path, ["SEEN one, SEEN two, SEEN three."])


def test_hidden_words_in_a_footnote_of_a_word_6_file(tmp_path):
    path = tmp_path / "old.doc"
    paragraphs = [
        (0, [("SEEN one", b""), ("\2", bytes([117, 1])), (" and SEEN two.", b"")]),
        (0, [("\2", bytes([117, 1])), (" SEEN three, ", b""), ("LEAK a.", HIDDEN)]),
    ]
    path.write_bytes(word_6(paragraphs, notes=1))
    checked(path, ["SEEN one", "SEEN two.", "SEEN three,"])


def test_words_that_a_word_2_file_hides_or_deletes_stay_out(tmp_path):
    path = tmp_path / "old.doc"
    runs = [
        *[("SEEN one, ", []), ("LEAK a, ", [128]), ("SEEN two, ", [1, 0]), ("LEAK b.\r\n", [129, 0, 0])],
        *[("LEAK c.\r\n", [128]), ("SEEN three, ", [0]), ("LEAK d, ", [4]), ("SEEN four.\r\n", [])],
    ]
    path.write_bytes(word_2(runs))
    doc = checked(path, ["SEEN one, SEEN two,", "SEEN three, SEEN four."])
    assert doc.metadata["hidden_content"] == {"text": 3}


def test_formatting_of_a_word_6_file_that_cannot_be_read(tmp_path):
    path = tmp_path / "old.doc"
    file = word_6([(0, [("Before, ", b""), ("behind.", HIDDEN)])])
    at = file.index(struct.pack("<H", WINDOWS))
    path.write_bytes(file[: at + 0xB8] + struct.pack("<I", 1 << 30) + file[at + 0xBC :])
    assert any("Hidden DOC text" in warning for warning in doctwill.load(path).warnings)
    # Nothing to warn about in a file that hides nothing.
    file = word_6([(0, [("Before, ", b""), ("behind.", BOLD)])])
    path.write_bytes(file[: at + 0xB8] + struct.pack("<I", 1 << 30) + file[at + 0xBC :])
    assert not doctwill.load(path).warnings
