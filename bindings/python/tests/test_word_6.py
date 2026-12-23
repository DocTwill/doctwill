"""Files of Word 2, 6 and 95, written byte by byte after the Word for Windows 6.0 file format."""

import struct
import time

import doctwill
import pytest
from test_hidden_pictures import compound_file

WINDOWS, MACINTOSH = 0xA5DC, 0xA699
HIDDEN, SHOWN, AS_STYLE, OTHER_THAN_STYLE = (bytes([92, value]) for value in (1, 0, 0x80, 0x81))
DELETED, BOLD = bytes([65, 1]), bytes([85, 1])
START = 1024
IN_TABLE = bytes([24, 1])


def styled(number):
    """The properties of a run in the character style with this number."""
    return struct.pack("<BH", 80, number)


def style(name, properties=b"", base=0xFFF, character=False, built_in=0xFFE, lines=b""):
    """An entry of the style sheet: paragraph styles hold a record for paragraphs first, with the properties `lines`.
    Styles that are Word's own have a number for it, from 1 to 9 for the levels of headings and 62 for the title of a
    document."""
    records = [properties] if character else [struct.pack("<H", 0) + lines, properties]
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


def coded(text, codec):
    """The text as the East Asian versions keep it: the code of each letter in two bytes, the lower one first."""
    return b"".join(bytes(letter.encode(codec)[::-1]).ljust(2, b"\0") for letter in text)


def word_6(
    paragraphs, styles=(), magic=WINDOWS, wide=False, notes=0, pieces=None, groups=(), codec=None, fonts=()
):
    """`paragraphs` holds the style number and the runs, (text, properties), of each paragraph, and some of its own
    properties. The last `notes` of them are footnotes. `pieces` cuts the text for a fast save: how many characters,
    and their property word. `codec` is the page of a file of East Asia, and `fonts` the character set of each font."""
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
    ending = ["\7" if b"".join(own).startswith(IN_TABLE) else "\r" for _, _, *own in paragraphs]
    texts = [
        "".join(text for text, _ in parts) + end
        for (_, parts, *_), end in zip(paragraphs, ending, strict=True)
    ]
    text, late = "".join(texts), sum(map(len, texts[len(texts) - notes :]))
    body = coded(text, codec) if codec else text.encode("utf-16-le" if wide else "cp1252")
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
    listed_fonts = b"".join(struct.pack("<BBHB", 9, 0, 400, set_) + b"Font\0" for set_ in fonts)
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
        (0xD0, struct.pack("<H", len(listed_fonts) + 2) + listed_fonts),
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
EASTERN = [
    (0xA697, "cp932", (), "管理職のお知らせ", "ﾎﾞﾙﾄは小屋にあります"),
    (0xA698, "cp949", (), "새 문서를 만들려면", "볼트는 창고에 있습니다"),
    (0xA699, "cp950", (), "建立新文件", "在 [檔案] 功能表上"),
    # The fonts tell the page where the first number of the file does not.
    (WINDOWS, "gbk", (0, 2, 134), "螺丝在仓库里", "第二章 价格"),
]


@pytest.mark.parametrize(("magic", "codec", "fonts", "title", "words"), EASTERN)
@pytest.mark.parametrize("fast", [False, True])
def test_the_letters_of_east_asian_word_95(tmp_path, magic, codec, fonts, title, words, fast):
    styles = [style("Normal", built_in=0), style("heading 1", BOLD, built_in=1)]
    lines = [
        (1, [(title, b"")]),
        (0, [("SEEN 12 ", b""), (words, BOLD), ("LEAK " + words, HIDDEN)]),
        (0, [("Note: " + title, b"")]),
    ]
    size = sum(len(text) for _, runs in lines for text, _ in runs) + len(lines)
    pieces = [(7, 0), (size - 7, 0)] if fast else None
    path = tmp_path / "east.doc"
    path.write_bytes(
        word_6(lines, styles, magic, wide=True, notes=1, pieces=pieces, codec=codec, fonts=fonts)
    )
    doc = checked(path, [title, "SEEN 12", words])
    assert doc.content.startswith(f"# {title}\n\nSEEN 12 {words}\n\nNote: {title}")
    assert not [warning for warning in doc.warnings if "East Asian" in warning]
    assert doc.metadata["hidden_content"]


def test_a_damaged_header_of_east_asian_word_95_stays_as_it_is(tmp_path):
    path = tmp_path / "east.doc"
    data = word_6([(0, [("建立 7 " * 40, b"")])], magic=0xA699, wide=True, codec="cp950")
    at = data.index(struct.pack("<HH", 0xA699, 0x65))
    path.write_bytes(data)
    assert "建立 7" in doctwill.load(path).content
    # The text begins at the header, and it is longer than the file.
    for place, value in [(0x18, 0), (0x18, 8), (0x34, 1 << 20)]:
        broken = bytearray(data)
        struct.pack_into("<I", broken, at + place, value)
        path.write_bytes(broken)
        assert "建立 7" in doctwill.load(path).content or place == 0x18


def test_letters_of_east_asian_word_95_that_are_not_known(tmp_path):
    path = tmp_path / "east.doc"
    data = word_6([(0, [("建立 7", b"")])], magic=0xA699, wide=True, codec="cp950")
    code = coded("建", "cp950")
    path.write_bytes(data.replace(code, b"\xff\xff"))
    doc = doctwill.load(path)
    assert doc.content == "\ufffd立 7"
    assert any("not known in its code page" in warning for warning in doc.warnings)
    # Nothing in this file says which page it has.
    path.write_bytes(word_6([(0, [("建立 7", b"")])], wide=True, codec="cp950", fonts=(0,)))
    doc = doctwill.load(path)
    assert "7" in doc.content
    assert any("They can be wrong" in warning for warning in doc.warnings)
    path.write_bytes(word_6([(0, [("Bolt 7", b"")])], wide=True, codec="cp950", fonts=(0,)))
    assert not doctwill.load(path).warnings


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
        # The first byte of `不` in Unicode is that of the end of a paragraph.
        paragraphs.append((0, [("Go \x13 GOTOBUTTON a 不要\x15 now", b"")]))
        lines.append("Go 不要 now")
    path = tmp_path / "old.doc"
    path.write_bytes(word_6(paragraphs, magic=magic, wide=wide, codec="cp950" if wide else None))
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


def look(level, kind=255, before="", after="", start=1, above=False, spaced=False, more=b""):
    """The two properties that say what stands in front of a paragraph: the look of its mark, and its level, which is
    10 for a number, 11 for a bullet and 12 for nothing."""
    letters = (before + after).encode("latin-1")
    said = struct.pack("<5B5xH4x4s", kind, len(before), len(after), 4 * above, 2 * spaced, start, more)
    return bytes([12, 52]) + said + letters + bytes(32 - len(letters)) + bytes([13, level])


DOT, STEP = look(11, after="\xb7"), look(10, 0, after=".")
NO_MARK = bytes([13, 0])


@pytest.mark.parametrize(("magic", "wide"), KINDS)
def test_the_marks_of_the_lists_of_word_6(tmp_path, magic, wide):
    """Word 6 has no lists. Each paragraph says how its mark looks, and Word counts those that follow each other."""
    parts = [
        ("We need:", b""),
        ("bolts", DOT),
        ("nuts", DOT),
        ("Do this:", b""),
        ("drill", STEP),
        ("clean", STEP),
        # In the list, without a mark
        ("with water", look(12, 0)),
        ("screw", STEP),
        ("The end of the list.", b""),
        ("again", STEP),
        # Word 97 gave each paragraph its number when it wrote such a file.
        ("four", look(10, 0, after=")", start=4)),
        ("five", look(10, 0, after=")", start=5)),
        ("letters", look(10, 4, before="(", after=")", start=3)),
        ("more letters", look(10, 4, before="(", after=")", start=3)),
        ("roman", look(10, 1, after=".", start=9)),
        ("part", look(10, 0, before="5.", after=" ", start=2)),
        ("sign", look(10, 255, before="?")),
        ("dash", look(10, 0, after="-")),
        # A mark that nobody sees
        ("without a letter", look(11)),
        ("with a blank", look(10, after=" ")),
    ]
    path = tmp_path / "old.doc"
    path.write_bytes(word_6([(0, [(text, b"")], own) for text, own in parts], magic=magic, wide=wide))
    document = doctwill.load(path)
    assert [line for line in document.content.replace("\\", "").split("\n") if line] == [
        "We need:",
        "- bolts",
        "- nuts",
        "Do this:",
        "1. drill",
        "2. clean",
        "with water",
        "3. screw",
        "The end of the list.",
        "1. again",
        "4) four",
        "5) five",
        "- (c) letters",
        "- (d) more letters",
        "- IX. roman",
        "- 5.2 part",
        "- sign",
        "- 1- dash",
        "without a letter",
        "with a blank",
    ]
    assert not document.warnings
    (result,) = doctwill.ingest(path)
    assert "2. clean" in " ".join(chunk["text"] for chunk in result.chunks)


@pytest.mark.parametrize(
    ("starts", "shown"),
    [([2, 1, 1, 1], [2, 3, 4, 5]), ([1, 2, 3, 1, 2], [1, 2, 3, 1, 2]), ([3, 3, 4], [3, 4, 5])],
)
def test_a_list_of_word_6_counts_on(tmp_path, starts, shown):
    """The first number that a paragraph names counts only where a list begins. Word 97 wrote into each its own number."""
    path = tmp_path / "old.doc"
    path.write_bytes(word_6([(0, [("x", b"")], look(10, 0, after=".", start=n)) for n in starts]))
    found = doctwill.load(path).content.replace("\\", "").split("\n")
    assert [line for line in found if line] == [f"{n}. x" for n in shown]


def test_the_marks_of_word_6_that_a_style_gives(tmp_path):
    styles = [
        style("Normal"),
        style("List Bullet", base=0, lines=DOT),
        style("List Number", base=0, lines=STEP),
        style("My list", base=2),
    ]
    lines = [(1, "one", b""), (1, "two", NO_MARK), (2, "three", b""), (3, "four", b""), (0, "five", b"")]
    path = tmp_path / "old.doc"
    path.write_bytes(word_6([(n, [(text, b"")], own) for n, text, own in lines], styles))
    assert doctwill.load(path).content.split("\n\n") == ["- one", "two", "1. three\n2. four", "five"]


def test_the_numbers_of_the_headings_of_word_6(tmp_path):
    """As Word itself wrote them into the contents of a paper of ETSI, where level 3 comes right behind level 1."""
    styles = [
        style("Normal"),
        style("heading 1", built_in=1, lines=look(1, 0, after=".", above=True)),
        style("heading 2", base=1, built_in=2, lines=look(2, 0, above=True)),
        style("heading 3", base=2, built_in=3, lines=look(3, 0, before=".", above=True)),
        # A style for titles that is made from a heading has no number.
        style("TT", base=1),
    ]
    lines = [
        (4, "Contents", "# Contents"),
        (1, "Scope", "# 1. Scope"),
        (1, "Definitions", "# 2. Definitions"),
        (3, "Symbols", "### 2.1.1 Symbols"),
        (3, "Letters", "### 2.1.2 Letters"),
        (0, "Words.", "Words."),
        (1, "Single MS", "# 3. Single MS"),
        (2, "Constraints", "## 3.1 Constraints"),
        (3, "Bands", "### 3.1.1 Bands"),
        (2, "Results", "## 3.2 Results"),
        (3, "Range", "### 3.2.1 Range"),
    ]
    path = tmp_path / "old.doc"
    path.write_bytes(word_6([(number, [(text, b"")]) for number, text, _ in lines], styles))
    document = doctwill.load(path)
    assert document.content.replace("\\", "").split("\n\n") == [line for *_, line in lines]
    assert not document.warnings


def test_marks_of_word_6_that_nobody_can_tell_are_reported(tmp_path):
    cases = [
        # A format without a known way to write it, letters of an unknown font, more letters than there are
        look(10, 77, after="."),
        look(10, 0, before="\xb0"),
        bytes([12, 52, 0, 200, 200]) + bytes(49) + bytes([13, 10]),
        bytes([12, 3, 0, 0, 0, 13, 10]),
        bytes([13, 10]),
        # A level of headings in a style that is none, and a number in a cell, where they go down or across
        look(3, 0, after="."),
    ]
    path = tmp_path / "old.doc"
    for own in cases:
        path.write_bytes(word_6([(0, [("SEEN one", b"")], own), (0, [("SEEN two", b"")])]))
        document = checked(path, ["SEEN one", "SEEN two"])
        assert document.content.split("\n\n") == ["SEEN one", "SEEN two"]
        assert any("list labels" in warning for warning in document.warnings), own
    cells = row((0, 2000, 4000), "Bolt", "10")
    cells[0] = (0, [("Bolt", b"")], IN_TABLE + STEP)
    path.write_bytes(word_6([*cells, *row((0, 2000, 4000), "Nut", "20"), (0, [("End.", b"")])]))
    document = doctwill.load(path)
    assert "| Bolt | 10 |" in document.content
    assert any("list labels" in warning for warning in document.warnings)


@pytest.mark.parametrize("behind", [[], row((0, 2000, 4000), "a", "b")])
def test_a_hidden_or_empty_paragraph_of_a_list_of_word_6_counts(tmp_path, behind):
    """The end of a line or of a page stands inside of a paragraph, whether the file has a table or not."""
    lines = [
        ("one", b""),
        ("LEAK", HIDDEN),
        ("", b""),
        ("four\x0bmore", b""),
        ("five\x0cSEEN", b""),
        ("six", b""),
    ]
    text = [(0, [part], STEP) for part in lines] + [(1, [("Head", b"")]), *behind]
    path = tmp_path / "old.doc"
    path.write_bytes(word_6(text, [style("Normal"), style("Title 1", built_in=1)]))
    found = doctwill.load(path).content.replace("\\", "").split("\n")
    found = [line.strip() for line in found if line]
    assert found[:7] == ["1. one", "4. four", "more", "5. five", "SEEN", "6. six", "# Head"]


def test_a_fast_save_of_word_6_changes_the_marks(tmp_path):
    path = tmp_path / "old.doc"
    text = [(0, [(word, b"")], STEP) for word in ("one", "two", "six")]
    # The second paragraph lost its number. Its code stands in the piece itself.
    path.write_bytes(word_6(text, pieces=[(4, 0), (4, 13 << 1), (4, 0)]))
    assert doctwill.load(path).content.split("\n\n") == ["1. one", "two", "1. six"]
    path.write_bytes(word_6(text, pieces=[(4, 0), (4, 1), (4, 0)], groups=[DOT]))
    assert doctwill.load(path).content.split("\n") == ["1. one", "- two", "1. six"]


def test_ten_thousand_marks_of_word_6(tmp_path):
    path = tmp_path / "old.doc"
    count = 10_000
    path.write_bytes(
        word_6([(0, [(f"w{n}", b"")], look(10, 0, after=".", start=n)) for n in range(1, count + 1)])
    )
    start = time.perf_counter()
    lines = doctwill.load(path).content.split("\n")
    assert (len(lines), lines[-1]) == (count, f"{count}. w{count}")
    assert time.perf_counter() - start < 5
