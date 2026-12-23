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


def style(name, properties=b"", base=0xFFF, character=False, built_in=0xFFE):
    """An entry of the style sheet: paragraph styles hold a record for paragraphs first. Styles that are Word's own
    have a number for it, from 1 to 9 for the levels of headings and 62 for the title of a document."""
    records = [properties] if character else [struct.pack("<H", 0), properties]
    entry = struct.pack("<4H", built_in, base << 4 | 1 + character, len(records), 0)
    entry += bytes([len(name)]) + name.encode() + b"\0"
    for record in records:
        entry += bytes(len(entry) % 2) + struct.pack("<H", len(record)) + record
    return entry


def index(ends, records, step, place=None):
    """A page with the runs that end here. A record has its size in units of `step`, and a `place` of so many bytes on
    the page. Equal ones stand there once."""
    place = place or (1 if step == 1 else 7)
    page, free, held = bytearray(512), 510, {}
    page[511] = len(records)
    struct.pack_into(f"<{len(ends)}I", page, 0, *ends)
    for i, record in enumerate(records):
        if record and record not in held:
            free = (free - len(record) - 1) & ~1
            page[free : free + len(record) + 1] = bytes([len(record) // step]) + record
            held[record] = free // 2
        page[4 * len(ends) + i * place] = held.get(record, 0)
    return bytes(page)


def indexes(ends, records, step, page):
    """The same for any number of runs: as many pages as they need, from this one on, and the list that names them."""
    firsts, free, held = [], 0, set()
    for n, record in enumerate(records):
        need = 11 + (record not in held) * (len(record) + 2)
        if need > free:
            firsts.append(n)
            free, held = 500, set()
            need = 13 + len(record)
        free -= need
        held.add(record)
    parts = zip(firsts, [*firsts[1:], len(records)], strict=True)
    pages = [index(ends[first : last + 1], records[first:last], step) for first, last in parts]
    listed = struct.pack(f"<{len(pages) + 1}I", *(ends[n] for n in firsts), ends[-1])
    return pages, listed + struct.pack(f"<{len(pages)}H", *range(page, page + len(pages)))


def word_6(paragraphs, styles=(), magic=WINDOWS, wide=False, notes=0, pieces=None, groups=()):
    """`paragraphs` holds the style number and the runs, (text, properties), of each paragraph, and for one of a table
    its own properties. The last `notes` of them are footnotes. `pieces` cuts the text for a fast save: how many
    characters, and their property word."""
    runs, numbers, width = [], [], 2 if wide else 1
    ends, marks = [START], [START]
    for number, parts, *own in paragraphs:
        properties = b"".join(own)
        numbers.append(struct.pack("<H", number) + properties + bytes(len(properties) % 2))
        for text, properties in parts:
            runs.append(properties)
            ends.append(ends[-1] + width * len(text))
        ends[-1] += width
        marks.append(ends[-1])
    texts = ["".join(text for text, _ in parts) + ("\7" if own else "\r") for _, parts, *own in paragraphs]
    text, late = "".join(texts), sum(map(len, texts[len(texts) - notes :]))
    body = text.encode("utf-16-le" if wide else "cp1252")
    body += bytes(-len(body) % 512)
    page = (START + len(body)) // 512
    signs, named = indexes(ends, runs, 1, page)
    lines, listed = indexes(marks, numbers, 2, page + len(signs))
    page += len(signs + lines)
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
        (0xB8, named),
        (0xC0, listed),
        (0x160, clx if pieces else b""),
    ]:
        struct.pack_into("<II", head, at, 512 * page + len(more), len(record))
        more += record
    text = bytes(head) + body + b"".join(signs + lines) + bytes(more)
    return compound_file({"WordDocument": text + bytes(-len(text) % 512) + bytes(4096)})


def word_2(runs, marks=(), names=()):
    """A flat file. The record of a run begins with flags, among them bold (1), deleted (4) and hidden (128). `marks`
    gives each paragraph the number of its style. `names` are those of the styles from 0 on."""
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
    pages = index(ends, [bytes(flags) for _, flags in runs], 1)
    if marks:
        stops = [START, *(START + at for at, sign in enumerate(text, 1) if sign == ord("\n"))]
        last = struct.pack("<IIH", ends[0], ends[-1], (START + len(body)) // 512)
        last += struct.pack("<IIH", stops[0], stops[-1], (START + len(body)) // 512 + 1)
        # Two of Word's own styles stand before the first one: one that is used, and one that is not.
        listed = b"\0\xff" + b"".join(bytes([len(name)]) + name.encode() for name in names)
        sheet = struct.pack("<HH", 2, len(listed) + 2) + listed
        pages += index(stops, [bytes([number, *bytes(6), 0]) for number in marks], 2, place=1)
        struct.pack_into("<IH", head, 0xA0, START + len(body) + 1024, 10)
        struct.pack_into("<IH", head, 0xA6, START + len(body) + 1034, 10)
        struct.pack_into("<IH", head, 0x5E, START + len(body) + 1044, len(sheet))
        last += sheet
    return bytes(head) + body + pages + last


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


MEASURED = "The quay was measured in spring, and two piles were found broken."


@pytest.mark.parametrize(("magic", "wide"), KINDS)
def test_the_styles_of_a_word_6_file_state_its_headings(tmp_path, magic, wide):
    """A line in capitals is no heading for its letters alone, and the lines of one paragraph share its style."""
    path = tmp_path / "old.doc"
    styles = [
        style("Normal"),
        style("Kop 1", built_in=1),
        style("Kop 2", built_in=2),
        style("Titel", built_in=62),
        style("Part", base=2),
    ]
    lines = [
        (0, "BOARD OF THE HARBOUR", "BOARD OF THE HARBOUR"),
        (0, "14 March 2025", "14 March 2025"),
        (3, "Repair of the quay", "# Repair of the quay"),
        (0, "For the members:\x0bplease read it.", "For the members:|please read it."),
        (1, "SURVEY", "# SURVEY"),
        (0, "", ""),
        (0, MEASURED, MEASURED),
        (2, "Piles", "## Piles"),
        (0, MEASURED, MEASURED),
        (4, "Boards", "## Boards"),
        (0, "OAK, NO PINE", "OAK, NO PINE"),
    ]
    path.write_bytes(word_6([(number, [(text, b"")]) for number, text, _ in lines], styles, magic, wide))
    shown = [line for *_, lines in lines for line in lines.split("|") if line]
    assert [line for line in doctwill.load(path).content.split("\n") if line] == shown


def test_the_styles_of_a_word_2_file_state_its_headings(tmp_path):
    path = tmp_path / "old.doc"
    lines = [
        ("Repair of the quay", 1, "# Repair of the quay"),
        ("For the members of the board.", 0, "For the members of the board."),
        ("Survey", 254, "# Survey"),
        (MEASURED, 0, MEASURED),
        ("Piles", 253, "## Piles"),
        ("OAK, NO PINE", 0, "OAK, NO PINE"),
    ]
    file = word_2([(text + "\r\n", [0]) for text, *_ in lines], [n for _, n, _ in lines], ["Normal", "Title"])
    path.write_bytes(file)
    assert [line for line in doctwill.load(path).content.split("\n") if line] == [line for *_, line in lines]


IN_TABLE = bytes([24, 1])


def row(edges, *cells, joined=(), grey=False, more=b""):
    """The paragraphs of a row of a table: its cells, and its end, which says where they stand. `joined` numbers the
    cells that are one with that before them, and `more` stands behind the definition."""
    flags = [2 if n in joined else int(n + 1 in joined) for n in range(len(cells))]
    value = bytes([len(cells)]) + struct.pack(f"<{len(edges)}h", *edges)
    value += b"".join(bytes([flag, *bytes(9)]) for flag in flags)
    define = bytes([190]) + struct.pack("<H", len(value) + 1) + value
    if grey:
        define += bytes([191, 2 * len(cells)]) + struct.pack("<H", 5 << 10) * len(cells)
    end = IN_TABLE + bytes([25, 1]) + define + more
    return [*((0, [(cell, b"")], IN_TABLE) for cell in cells), (0, [], end)]


def tables(path):
    return [(t["rows"], t["columns"], len(t["merges"])) for t in doctwill.load(path).to_dict()["tables"]]


@pytest.mark.parametrize(("magic", "wide"), KINDS)
def test_a_table_of_word_6_has_the_columns_that_a_person_sees(tmp_path, magic, wide):
    path = tmp_path / "old.doc"
    rows = [
        row((0, 2000, 4000, 6000), "Part", "Pieces", "Price", grey=True),
        # Word rounds the edges of each row by itself, and an author draws them by hand.
        row((0, 2012, 4000, 6000), "Bolt", "10", "0.20"),
        row((-8, 2000, 3985, 6010), "Nut", "20", "0.10"),
    ]
    text = [(0, [("Before.", b"")]), *rows[0], *rows[1], *rows[2], (0, [("Between.", b"")])]
    # A cell that is merged across stands for each of its columns, and the others are empty.
    wider = row((0, 2000, 4000, 6000), "Part", "In stock", "", joined=[2])
    text += [*wider, *row((0, 2000, 4000, 6000), "", "Berlin", "Bonn"), *rows[1], (0, [("Behind.", b"")])]
    path.write_bytes(word_6(text, magic=magic, wide=wide))
    assert tables(path) == [(3, 3, 0), (3, 3, 1)]
    content = doctwill.load(path).content
    assert (
        "| Part | Pieces | Price |\n| --- | --- | --- |\n| Bolt | 10 | 0.20 |\n| Nut | 20 | 0.10 |" in content
    )
    assert "In stock</t" in content and 'colspan="2"' in content
    (result,) = doctwill.ingest(path)
    assert any("In stock" in chunk["text"] and "Berlin" in chunk["text"] for chunk in result.chunks)


def test_cells_of_word_6_that_are_one_lose_no_words(tmp_path):
    path = tmp_path / "old.doc"
    edges = (0, 3000, 6000)
    other = row(edges, "Bolt", "10")
    # Word leaves the merged cell empty. A file in which it is not keeps it.
    path.write_bytes(word_6([*row(edges, "SEEN one", "SEEN two", joined=[1]), *other, (0, [("End.", b"")])]))
    checked(path, ["SEEN one", "SEEN two", "Bolt"])
    assert tables(path) == [(2, 2, 0)]
    # A row alone is a frame around its words, also where the merged cell has no width.
    path.write_bytes(word_6([*row((0, 6000, 6000), "SEEN three", "", joined=[1]), (0, [("End.", b"")])]))
    assert doctwill.load(path).content.split() == ["SEEN", "three", "End."]
    # Codes behind the definition change the row in a way that it does not say, so nothing is joined.
    late = row(edges, "SEEN four", "", joined=[1], more=bytes([195, 0, 1]))
    path.write_bytes(word_6([*late, *other, (0, [("End.", b"")])]))
    checked(path, ["SEEN four", "Bolt"])
    assert tables(path) == [(2, 2, 0)]


def test_definitions_of_rows_of_word_6_that_cannot_be_right(tmp_path):
    path = tmp_path / "old.doc"
    good = row((0, 2000, 4000), "SEEN one", "SEEN two")
    end = IN_TABLE + bytes([25, 1])
    cells = good[:2]
    for bad in (
        b"",
        bytes([190]),
        bytes([190, 0, 0]),
        bytes([190, 1, 0]),
        bytes([190, 2, 0, 200]),
        bytes([190, 255, 255, 2, 0, 0]),
        # More cells than a row can have, and edges that go backwards
        bytes([190, 4, 0, 64, 0, 0]),
        bytes([190, 8, 0, 2]) + struct.pack("<3h", 4000, 2000, -9),
        bytes([190, 8, 0, 2]) + struct.pack("<3h", 0, 0, 0),
    ):
        path.write_bytes(word_6([*good, *cells, (0, [], end + bad), *good, (0, [("SEEN three.", b"")])]))
        checked(path, ["SEEN one", "SEEN two", "SEEN three."])
        assert sum(rows for rows, _, _ in tables(path)) == 3
