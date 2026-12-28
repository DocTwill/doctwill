"""Word 97 files, written byte by byte after [MS-DOC]."""

import re
import struct

import doctwill
import pytest
from test_hidden_pictures import compound_file

# Where the file information block keeps the length of each story, in the order of the text.
BODY, FOOTNOTES, HEADERS, MACROS, COMMENTS, ENDNOTES, BOXES, HEADER_BOXES = range(0x4C, 0x6C, 4)
HIDDEN = struct.pack("<HB", 0x083C, 1)
DELETED = struct.pack("<HB", 0x0800, 1)
SPECIAL = struct.pack("<HB", 0x0855, 1)
SUPERSCRIPT, SUBSCRIPT = (struct.pack("<HB", 0x2A48, script) for script in (1, 2))
# The story of each kind of note, where the file names its references and its texts, and what it says about each.
NOTES = {
    "footnote": (FOOTNOTES, 0xAA, 0xB2, 2),
    "endnote": (ENDNOTES, 0x20A, 0x212, 2),
    "comment": (COMMENTS, 0xBA, 0xC2, 30),
}


def symbol(font, code):
    """The properties of a character that was inserted from the font with this number."""
    return struct.pack("<HHH", 0x6A09, font, code)


def paragraph_page(ends, records):
    """A page with the style number and the properties of each paragraph that ends here."""
    page, free = bytearray(512), 510
    page[511] = len(records)
    struct.pack_into(f"<{len(ends)}I", page, 0, *ends)
    for i, (number, properties) in enumerate(records):
        size = 2 + len(properties)
        record = bytes([(size + 1) // 2]) if size % 2 else bytes([0, size // 2])
        record += struct.pack("<H", number) + properties
        free = (free - len(record)) & ~1
        page[free : free + len(record)] = record
        page[4 * len(ends) + 13 * i] = free // 2
    return bytes(page)


def style_sheet(styles):
    """Paragraph styles, each with the number that Word gives a style of its own and with its stored name. One with
    properties of characters behind these two is a character style, unless the style that it is based on stands
    between them. Then properties of paragraphs can stand last."""
    sheet = struct.pack("<10H", 18, len(styles), 10, 1, 91, 15, 0, 0, 0, 0)
    for i, (built_in, name, *more) in enumerate(styles):
        base, look, place = (*(more or [0xFFF, b""]), b"")[:3] if len(more) != 1 else (None, *more, b"")
        kind = (0xFFF2, 1) if base is None else (base << 4 | 1, 2)
        entry = struct.pack("<6H", built_in, *kind, 0, 0, len(name)) + name.encode("utf-16-le") + bytes(2)
        for part in [look] if base is None else [struct.pack("<H", i) + place, look]:
            entry += struct.pack("<H", len(part)) + part + bytes(len(part) % 2)
        sheet += struct.pack("<H", len(entry)) + entry
    return sheet


def word_97(stories, fonts=(), wide=False, tables=(), data=b"", styles=(), marks=(), objects=()):
    """`stories` holds the runs of each story, (text, properties), `tables` more of the table stream. `marks` gives
    every paragraph its style and its properties, for the `styles` of `style_sheet`. A font is a name, or a name and
    the number of its character set, which is 2 for symbols. `objects` are the streams of each embedded object."""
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
    faces = [(font, 0) if isinstance(font, str) else font for font in fonts]
    names = [bytes([0, 0, 0, kind]) + bytes(35) + name.encode("utf-16-le") + bytes(2) for name, kind in faces]
    place = start if wide else 2 * start | 0x40000000
    if marks:
        stops = [start, *(start + width * at for at, sign in enumerate(text, 1) if sign in "\r\f\x07")]
        firsts = range(0, len(marks), 8)
        page += b"".join(paragraph_page(stops[i : i + 9], marks[i : i + 8]) for i in firsts)
        places = [*(stops[i] for i in firsts), stops[-1]]
        numbers = range((start + len(body)) // 512 + 1, (start + len(body)) // 512 + 1 + len(firsts))
        paragraphs = struct.pack(f"<{len(places) + len(numbers)}I", *places, *numbers)
        tables = [*tables, (0x102, paragraphs)]
    tables = [(0xA2, style_sheet(styles or [(0, "Normal")])), *tables]
    for at, record in [
        (0xFA, struct.pack("<III", ends[0], ends[-1], (start + len(body)) // 512)),
        (0x112, struct.pack("<HH", len(names), 0) + b"".join(bytes([len(n)]) + n for n in names)),
        (0x1A2, struct.pack("<BIIIHIH", 2, 16, 0, len(text), 0, place, 0)),
        *tables,
    ]:
        struct.pack_into("<II", head, at, len(table), len(record))
        table += record
    text = bytes(head) + body + bytes(page)
    streams = {"WordDocument": text, "0Table": bytes(table), "Data": data}
    streams = {name: text.ljust(4096, b"\0") for name, text in streams.items() if text}
    if objects:
        streams["ObjectPool"] = {
            f"_{i}": {name: bytes(4096) for name in names} for i, names in enumerate(objects)
        }
    return compound_file(streams)


def officeart(kind, body, instance=0, version=15):
    """A record of a drawing, after [MS-ODRAW]."""
    return struct.pack("<HHI", instance << 4 | version, kind, len(body)) + body


def shape(number, text, *flags, about=0):
    """A shape and the number of its text. Each of the flags stands in a property table of its own."""
    tables = [(0xF00B, [(0x80, text << 16), *((0x3BF, value) for value in flags[:1])])]
    tables += [(0xF122, [(0x3BF, value)]) for value in flags[1:]]
    body = officeart(0xF00A, struct.pack("<II", number, about), version=2)
    for kind, entries in tables:
        entry = b"".join(struct.pack("<HI", *entry) for entry in entries)
        body += officeart(kind, entry, len(entries), 3)
    return officeart(0xF004, body)


def group(number, inner, *flags):
    """A group of shapes. Its first shape stands for the group."""
    return officeart(0xF003, shape(number, 0, *flags, about=1) + inner)


def box(text, properties=b"", record=shape, top=0):
    """A character that a text box is anchored to, for `boxed`. `record` gives the drawing of the shape with this
    number and this text, whose outermost shape has a number that is higher by `top`."""
    return [(text, b"")] if isinstance(text, str) else text, properties, record, top


def boxed(body, header=(), first=(), tables=(), **more):
    """A Word 97 file whose body holds runs and boxes, as its header does, and the header of a first page that is
    not on show."""
    stories, tables, drawings = {}, list(tables), officeart(0xF000, b"")
    if header or first:
        header = [*header, ("\r", b""), *first, ("\r", b"")]
    for label, (runs, own, story, texts, places) in enumerate(
        [(body, BODY, BOXES, 0x25A, 0x1DA), (header, HEADERS, HEADER_BOXES, 0x26A, 0x1E2)]
    ):
        ends, entries, spots, shapes, at = [0], b"", [], shape(1024 * label + 1024, 0, about=5), 0
        for i, item in enumerate(runs):
            if len(item) == 4:
                text, properties, record, top = item
                number = 1024 * label + 1040 + 16 * i
                stories.setdefault(story, []).extend([*text, ("\r", b"")])
                ends.append(ends[-1] + sum(len(text) for text, _ in text) + 1)
                entries += struct.pack("<8xHIII", 0, 0, number, 0)
                shapes += record(number, len(ends) - 1)
                spots.append((at, struct.pack("<I22x", number + top)))
                item = ("\x08", SPECIAL + properties)
            stories.setdefault(own, []).append(item)
            at += len(item[0])
        if spots:
            stories[story].append(("\r", b""))
            plc = struct.pack(f"<{len(ends) + 1}I", *ends, ends[-1] + 1)
            tables.append((texts, plc + entries + struct.pack("<8xH12x", 1)))
            plc = struct.pack(f"<{len(spots) + 1}I", *(cp for cp, _ in spots), at)
            tables.append((places, plc + b"".join(place for _, place in spots)))
            drawings += bytes([label]) + officeart(0xF002, officeart(0xF003, shapes))
    if header:
        # Six separators, then the headers and footers of the section: even, odd, first.
        size = sum(1 if len(item) == 4 else len(item[0]) for item in header)
        mine = size - sum(1 if len(item) == 4 else len(item[0]) for item in [*first, ("\r", b"")])
        cps = [0] * 8 + [mine] * 3 + [size] * 3
        tables.append((0xF2, struct.pack("<14I", *cps)))
    return word_97(stories, tables=[*tables, (0x22A, drawings)], **more)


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
    remark = box([("Below ", b""), ("(", mu), ("m", b"")])
    path = tmp_path / "dose.doc"
    path.write_bytes(boxed([remark, *body], fonts=fonts, wide=wide))
    line = "Dose 15 μg (daily) 🗹🗹 done A€\ufffd\ufffd and no more"
    doc = doctwill.load(path)
    assert line in doc.content and "Below μm" in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}
    assert not [c for c in doc.content if c < " " and c != "\n"]
    [result] = doctwill.ingest(str(path))
    assert any(line in chunk["text"] for chunk in result.chunks)
    # Only the search representation uses the canonical micro sign.
    assert any("15 µg (daily) 🗹🗹 done" in text for text, _ in result.records())


@pytest.mark.parametrize("wide", [False, True])
def test_signs_of_an_unknown_symbol_font_of_word_97_are_no_letters(tmp_path, wide):
    """The font draws an ornament for the code of a letter, and nobody has listed which."""
    fonts = ["Symbol", ("Ornaments", 2), "Company Letters"]
    body = [
        ("Berg", b""),
        ("(", symbol(1, 0xF072)),
        (" und Tal (", b""),
        ("(", symbol(0, 0xF061)),
        ("(", symbol(2, 0xF041)),
        # The code of a bullet in Symbol is one of its own signs here, but a blank is a blank in every font.
        ("(", symbol(1, 0xF0B7)),
        ("(", symbol(1, 0xF020)),
        ("x) \r", b""),
    ]
    path = tmp_path / "ornaments.doc"
    path.write_bytes(word_97({BODY: body}, fonts, wide))
    doc = doctwill.load(path)
    assert "Berg und Tal (αA x)" in doc.content
    assert [
        said
        for said in doc.warnings
        if "symbol fonts" in said and "Ornaments" in said and "Letters" not in said
    ]
    # A note with such a mark has a number of its own instead.
    mill = note("footnote", " Of oak.", symbol(1, 0xF043), mark="(")
    path.write_bytes(noted([("Mill", b""), mill, (".\r", b"")], fonts=fonts, wide=wide))
    assert doctwill.load(path).content.split("\n\n") == ["Mill[^1].", "[^1]: Of oak."]


@pytest.mark.parametrize("wide", [False, True])
def test_a_sign_of_word_97_that_is_underlined_by_itself_is_less_or_equal(tmp_path, wide):
    """Who has no `≤` to type underlines a `<`: `0° < θ ≤ 5°`."""
    line = struct.pack("<HB", 0x2A3E, 1)
    texts = {
        "0° < θ ≤ 5°": [("0° < o ", b""), ("<", line), (" 5°", b"")],
        "≥60%": [(">", line), ("60%", b"")],
        "at  ≥  4": [("at", b""), ("  >  ", line), ("4", b"")],
        "Below ≤-5": [("Below ", b""), ("<", line), ("-5", b"")],
        # An arrow, and a word between two signs.
        "Go on -> page 7": [("Go on -", b""), (">", line), (" page 7", b"")],
        "Back <- page 6": [("Back ", b""), ("<", line), ("- page 6", b"")],
        "Type <b> for bold": [("Type ", b""), ("<", line), ("b", b""), (">", line), (" for bold", b"")],
        # The words beside it are underlined too, or there is no line.
        "p < 5": [("p < 5", line)],
        "q <5": [("q ", b""), ("<", struct.pack("<HB", 0x2A3E, 0)), ("5", b"")],
        "r < 5": [("r", b""), (" < ", line), ("5", line)],
        # The line belongs to a link.
        "See > now": [("See \x13 REF top \x14", b""), (">", line), ("\x15 now", b"")],
    }
    runs = [run for text in texts.values() for run in [*text, ("\r", b"")]]
    path = tmp_path / "limits.doc"
    path.write_bytes(word_97({BODY: runs}, ["Times New Roman"], wide))
    shown = [text.replace("θ", "o") for text in texts]
    assert doctwill.load(path).content.replace("\\", "").split("\n\n") == shown


@pytest.mark.parametrize("wide", [False, True])
@pytest.mark.parametrize(
    "line, shown",
    [
        # Word 95 wrote the page numbers of a table of contents this way.
        ("Purpose\t{ GOTOBUTTON _Toc1  { PAGEREF _Toc1 |7}}", "Purpose\t7"),
        ("See { GOTOBUTTON ZEqn7 \\* MERGEFORMAT { REF ZEqn7 |(2.1)}} too", "See (2.1) too"),
        ("Press { GOTOBUTTON page2 Go to { REF a |page 2} now} here", "Press Go to page 2 now here"),
        ("Press { MACROBUTTON Go Page { REF a |two} now} here", "Press Page two now here"),
        ("Press { GOTOBUTTON page2 Go to page 2} here", "Press Go to page 2 here"),
        # The target is no text, wherever it comes from, nor is what stands in the code of another field.
        ("Press { GOTOBUTTON page2 }here", "Press here"),
        ("Press { GOTOBUTTON { REF a |LEAK} }here", "Press here"),
        ("Pay { IF { GOTOBUTTON a { REF b |LEAK}} = 1 |no} tax", "Pay no tax"),
    ],
)
def test_the_text_of_a_button_in_word_97_shows_with_the_fields_in_it(tmp_path, wide, line, shown):
    marks = str.maketrans("{|}", "\x13\x14\x15")
    path = tmp_path / "button.doc"
    path.write_bytes(word_97({BODY: [(line.translate(marks) + "\r", b"")]}, ["Times New Roman"], wide))
    assert doctwill.load(path).content.replace("\\", "").strip() == shown


@pytest.mark.parametrize("wide", [False, True])
def test_hidden_words_in_a_button_of_word_97_stay_out(tmp_path, wide):
    runs = [("Go \x13 GOTOBUTTON a SEEN one, ", b""), ("LEAK a, ", HIDDEN), ("\x13 REF a \x14", b"")]
    runs += [("LEAK b", HIDDEN), ("\x15\x13 REF b \x14SEEN two\x15\x15 now\r", b"")]
    path = tmp_path / "button.doc"
    path.write_bytes(word_97({BODY: runs}, ["Times New Roman"], wide))
    assert doctwill.load(path).content.strip() == "Go SEEN one, SEEN two now"


@pytest.mark.parametrize("wide", [False, True])
def test_letters_in_a_symbol_font_of_word_97_are_the_signs_that_word_draws(tmp_path, wide):
    """`F` in the font for mathematics of WordPerfect is the µ of `5 µg`, and `m` in Symbol is a μ too."""
    fonts = [
        "Times New Roman",
        "Symbol",
        "WP MathA",
        "WP TypographicSymbols",
        "Wingdings",
        ("Monotype Sorts", 2),
    ]

    def drawn(font, text):
        return text, struct.pack("<HH", 0x4A4F, font)

    body = [("5 ", b""), drawn(1, "m"), ("g, 6 ", b""), drawn(2, "F"), ("g, ", b""), drawn(2, "#")]
    body += [(" 7, ", b""), drawn(3, "A"), ("NHTSA", b""), drawn(3, "="), ("s", b""), drawn(3, "@")]
    body += [
        (" Box ", b""),
        drawn(4, "\uf06e" if wide else "n"),
        (" (", b""),
        ("(", symbol(5, 0xF072)),
        drawn(0, " m)\r"),
    ]
    path = tmp_path / "dose.doc"
    path.write_bytes(word_97({BODY: body}, fonts, wide))
    doc = doctwill.load(path)
    assert doc.content.lstrip("# ") == "5 μg, 6 µg, ≤ 7, “NHTSA’s” Box ◼ (❒ m)"
    assert not [said for said in doc.warnings if "symbol fonts" in said]
    # No font is called Wingdings2. Word takes another one, which has letters if the file does not say symbols.
    fonts = ["Times New Roman", "Wingdings2", "SymbolMT", ("Wingdings3", 2), "wingdings 2"]
    code = [drawn(1, "\uf052"), (" Bed, ", b"")] if wide else []
    body = [drawn(1, "_ Chair, "), drawn(2, "300 mg/m², "), *code, drawn(3, "h"), (" ", b""), drawn(4, "R")]
    path.write_bytes(word_97({BODY: [*body, ("\r", b"")]}, fonts, wide))
    shown = doctwill.load(path).content.replace("\\", "")
    assert shown == "_ Chair, 300 mg/m², " + "☑ Bed, " * wide + "🡑 ☑"
    fonts = ["Times New Roman", "Symbol"]
    # More signs than a text with one byte a character has room for keep their letters.
    letters = "abcdefghijklmnopqrstuvwxyz"
    path.write_bytes(word_97({BODY: [drawn(1, letters), (" end\r", b"")]}, fonts, wide))
    shown = doctwill.load(path).content.lstrip("# ")
    assert len(shown) == 30 and shown.endswith(" end")
    signs = "αβχδεφγηιϕκλμνοπθρστυϖωξψζ"
    assert all(sign in (letter, greek) for sign, letter, greek in zip(shown, letters, signs))
    assert sum(map(str.__eq__, shown, signs)) >= (26 if wide else 10)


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


@pytest.mark.parametrize("wide", [False, True])
def test_control_characters_of_a_word_97_file_draw_nothing(tmp_path, wide):
    path = tmp_path / "column.doc"
    body = "Two columns\rBefore the end\x0eafter it\r\x0eA new column\rPage -\0- of\0\0two\0\r\0\0\rThe end\r"
    path.write_bytes(word_97({BODY: [(body, b"")]}, wide=wide))
    lines = [line for line in doctwill.load(path).content.split("\n") if line]
    assert lines == [
        "Two columns",
        "Before the end",
        "after it",
        "A new column",
        "Page -- of two",
        "The end",
    ]
    [result] = doctwill.ingest(str(path))
    assert not [c for text, _ in result.records() for c in text if c < " " and c not in "\n\t"]


def note(kind, text, properties=b"", mark="", by=0):
    """A run that refers to a note, for `noted`. The text of the note can be a list of runs."""
    return kind, text, properties, mark, by


def noted(body, authors=(), late=0, **more):
    """A Word 97 file whose body holds runs and notes. The first `late` references name the character after theirs."""
    runs, texts, marks, at = [], {}, {}, 0
    for item in body:
        if len(item) == 2:
            runs.append(item)
        else:
            kind, text, properties, mark, by = item
            sign = mark or ("\5" if kind == "comment" else "\2")
            runs.append((sign, properties if mark else SPECIAL + properties))
            text = [(text, b"")] if isinstance(text, str) else text
            # A mark from a symbol font is one in the text of the note too.
            own = properties if mark == "(" else b""
            texts.setdefault(kind, []).append([(sign, own), *text, ("\r", b"")])
            about = (
                struct.pack("<H", 0 if mark else 1)
                if kind != "comment"
                else bytes(20) + struct.pack("<H8x", by)
            )
            marks.setdefault(kind, []).append((at + (late > 0), about))
            late -= 1
        at += len(runs[-1][0])
    stories, tables = {BODY: runs}, []
    for kind, (story, references, places, _) in NOTES.items():
        if kind in texts:
            stories[story] = [*(run for runs in texts[kind] for run in runs), ("\r", b"")]
            sizes = [sum(len(text) for text, _ in runs) for runs in texts[kind]]
            ends = [sum(sizes[:i]) for i in range(len(sizes) + 1)]
            tables.append((places, struct.pack(f"<{len(ends) + 1}I", *ends, ends[-1] + 1)))
            cps = struct.pack(f"<{len(ends)}I", *(cp for cp, _ in marks[kind]), at)
            tables.append((references, cps + b"".join(about for _, about in marks[kind])))
    names = b"".join(struct.pack("<H", len(name)) + name.encode("utf-16-le") for name in authors)
    return word_97(stories, tables=[*tables, (0x1BA, names)], **more)


def shown(doc):
    """The paragraphs of a document, and the texts of its passages and search units."""
    [result] = doctwill.ingest(doc)
    units = [text for text, _ in result.records()]
    return doctwill.load(doc).content.split("\n\n"), [chunk["text"] for chunk in result.chunks], units


@pytest.mark.parametrize("wide", [False, True])
def test_notes_and_comments_of_a_word_97_file_stand_after_the_text_that_refers_to_them(tmp_path, wide):
    body = [
        ("The mill stands since 1870", b""),
        note("footnote", " Built by the river."),
        (" and grinds rye", b""),
        note("comment", "Really rye?", by=1),
        (".\r", b""),
        ("It has two stones", b""),
        note("footnote", " One is cracked.\rIt still turns.", mark="*"),
        (" of granite", b""),
        note("endnote", " After the survey."),
        (" and a wheel", b""),
        note("footnote", " Of oak."),
        (".\r", b""),
        ("Nobody lives there.\r", b""),
    ]
    path = tmp_path / "mill.doc"
    path.write_bytes(noted(body, authors=["Ada", "Bob"], wide=wide))
    paragraphs, passages, units = shown(path)
    assert paragraphs == [
        "The mill stands since 1870[^1] and grinds rye.",
        "[^1]: Built by the river.",
        "**Comment (Bob):** Really rye?",
        "It has two stones[^*] of granite[^i] and a wheel[^2].",
        "[^*]: \\* One is cracked.  \n    It still turns.",
        "[^2]: Of oak.",
        "Nobody lives there.",
        "[^i]: After the survey.",
    ]
    assert any("since 1870[^1]" in text and "Built by the river" in text for text in passages)
    assert any("since 1870" in text and "Built by the river" in text for text in units)


def test_notes_of_a_word_97_file_that_only_hidden_or_deleted_text_refers_to(tmp_path):
    body = [
        ("SEEN one", b""),
        note("footnote", " LEAK in a deleted note.", DELETED),
        note("footnote", " SEEN two."),
        (" LEAK", HIDDEN),
        note("footnote", " LEAK in a hidden note.", HIDDEN),
        note("comment", "LEAK about hidden words.", HIDDEN),
        (" SEEN three.\r", b""),
        ("LEAK", HIDDEN),
        note("footnote", " LEAK in a hidden paragraph.", HIDDEN, mark="**"),
        note("endnote", " LEAK in a hidden endnote.", HIDDEN),
        note("comment", "LEAK about a hidden paragraph."),
        ("\r", HIDDEN),
        ("SEEN four", b""),
        note("comment", "SEEN five."),
        note("comment", "LEAK of a deleted comment.", DELETED),
        note("footnote", " SEEN six.", mark="**"),
        (".\r", b""),
    ]
    path = tmp_path / "held.doc"
    path.write_bytes(noted(body, authors=["Ada"]))
    paragraphs, passages, units = shown(path)
    assert paragraphs == [
        "SEEN one[^1] SEEN three.",
        "[^1]: SEEN two.",
        "SEEN four[^**].",
        "**Comment (Ada):** SEEN five.",
        "[^**]: ** SEEN six.",
    ]
    for texts in (passages, units):
        text = "\n".join(texts)
        assert "LEAK" not in text
        assert all(f"SEEN {n}" in text for n in ("one", "two", "three", "four", "five", "six"))
    assert doctwill.load(path).metadata["hidden_content"] == {"text": 2, "notes": 3, "comments": 2}


def test_references_of_a_word_97_file_that_name_the_next_character(tmp_path):
    body = [
        ("Advocates", b""),
        note("footnote", " Natural persons."),
        (" and banks", b""),
        note("footnote", " With a licence."),
        (".\rNothing else.\r", b""),
    ]
    path = tmp_path / "late.doc"
    path.write_bytes(noted(body, late=2))
    assert doctwill.load(path).content.split("\n\n") == [
        "Advocates[^1] and banks[^2].",
        "[^1]: Natural persons.",
        "[^2]: With a licence.",
        "Nothing else.",
    ]


@pytest.mark.parametrize("wide", [False, True])
def test_the_title_of_a_word_97_file_is_a_heading(tmp_path, wide):
    styles = [(0, "Normal"), (1, "heading 1"), (62, "Title"), (74, "Subtitle")]
    lines = [
        ("Harbour board, March 2025", 0),
        ("Repair of the northern quay", 2),
        ("For the members of the board.", 3),
        ("Survey", 1),
        ("The quay was measured in spring.", 0),
    ]
    text = "".join(line + "\r" for line, _ in lines)
    marks = [(number, b"") for _, number in lines]
    path = tmp_path / "quay.doc"
    path.write_bytes(word_97({BODY: [(text, b"")]}, wide=wide, styles=styles, marks=marks))
    doc = doctwill.load(path)
    assert [line for line in doc.content.split("\n") if line][1:] == [
        "# Repair of the northern quay",
        "For the members of the board.",
        "# Survey",
        "The quay was measured in spring.",
    ]


BOLD, NOT_AS_BOLD = (struct.pack("<HB", 0x0835, value) for value in (1, 0x81))


@pytest.mark.parametrize("data", [b"", bytes(16)])
def test_lines_that_only_look_like_headings_of_a_word_97_file(tmp_path, data):
    """A line without a style for headings can be a title, or a heading in capitals, if text follows that it can name.
    The numbers of years, sums and equations and the lines of a table of contents are none."""
    names = [(1, "heading 1"), (2, "heading 2"), (4094, "Heading 1,h1"), (62, "Title")]
    styles = [(0, "Normal"), *((*name, 0, BOLD) for name in names)]
    measured = "The quay was measured in spring, and two piles were found broken."
    lines = [
        ("Annual report\r", 0, "# Annual report"),
        (f"{measured}\r", 0, measured),
        ("OVERVIEW\r", 0, "OVERVIEW"),
        ("RESULTS\t12\r", 0, "RESULTS\t12"),
        (f"{measured}\r", 0, measured),
        ("2,50 €\r", 0, "2,50 €"),
        ("§ 2\r", 0, "## § 2"),
        (f"{measured}\r", 0, measured),
        ("2004\r", 0, "2004"),
        ("2005\r", 2, "## 2005"),
        (f"{measured}\f", 0, measured),
        ("Remarks\r", 0, "Remarks"),
        ("Two piles were replaced.\f", 0, "Two piles were replaced."),
        ("NOTES\r", 0, "### NOTES"),
        (f"{measured}\f", 0, measured),
        ("Appendix\r", 1, "# Appendix"),
        ("A list of the piles.\f", 0, "A list of the piles."),
        ("Drawings\r", 3, "# Drawings"),
        ("One for each pile.\f", 0, "One for each pile."),
        ("Second report\r", 4, "# Second report"),
        ("The year after.\r", 0, "The year after."),
    ]
    text = "".join(line for line, *_ in lines)
    ends = [0, *(at for at, sign in enumerate(text, 1) if sign == "\f"), len(text)]
    table = struct.pack(f"<{len(ends)}I", *ends) + struct.pack("<HIHI", 0, 0xFFFFFFFF, 0, 0) * (len(ends) - 1)
    marks = [(style, b"") for _, style, _ in lines]
    path = tmp_path / "quay.doc"
    path.write_bytes(
        word_97({BODY: [(text, b"")]}, data=data, styles=styles, marks=marks, tables=[(0xCA, table)])
    )
    assert [line for line in doctwill.load(path).content.split("\n") if line] == [line for *_, line in lines]


UNDERLINED, RED = struct.pack("<HB", 0x2A3E, 1), struct.pack("<HB", 0x2A42, 6)
GREEN = struct.pack("<H4B", 0x6870, 0, 90, 0, 0)
SMALL, USUAL, LARGE = (struct.pack("<HH", 0x4A43, points) for points in (20, 24, 32))


@pytest.mark.parametrize(
    ("styles", "looks"),
    [
        (
            # Each style adds something to the one that it is based on, or takes it away.
            [
                (1, 0, BOLD + LARGE),
                (2, 1, USUAL),
                (3, 2, NOT_AS_BOLD + UNDERLINED),
                (4, 2, RED),
                (5, 2, GREEN),
            ],
            [(1, BOLD + LARGE), (2, BOLD), (3, UNDERLINED), (4, BOLD + RED), (5, BOLD + GREEN)],
        ),
        # Of two styles for one level, that of most paragraphs
        (
            [(1, 0, BOLD + LARGE), (2, 0, UNDERLINED), (2, 0, BOLD), (2, 0, BOLD)],
            [(2, BOLD), (1, BOLD + LARGE)],
        ),
        # Two styles that are based on each other have the size of letters without one.
        ([(1, 2, BOLD), (2, 1, UNDERLINED)], [(1, BOLD + UNDERLINED + SMALL)]),
    ],
)
def test_a_line_that_looks_like_the_headings_of_a_word_97_file_has_their_level(tmp_path, styles, looks):
    """The file says how the styles of its headings look. A line that looks so by hand stands beside them."""
    known = dict.fromkeys(styles)
    sheet = [(0, "Normal", 0xFFF, USUAL)] + [
        (level, f"heading {level}", base, look) for level, base, look in known
    ]
    measured = "The quay was measured in spring, and two piles were found broken."
    runs, marks, shown = [], [], []
    for i, (level, look) in enumerate([(style[0], style) for style in styles] + looks):
        stated = i < len(styles)
        runs += [(f"Quay {'ABCDEFGHIJKL'[i]}\r", b"" if stated else look), (f"{measured}\r", b"")]
        marks += [(1 + list(known).index(look) if stated else 0, b""), (0, b"")]
        shown += [f"{'#' * level} Quay {'ABCDEFGHIJKL'[i]}"]
    path = tmp_path / "quay.doc"
    path.write_bytes(word_97({BODY: runs}, styles=sheet, marks=marks))
    lines = re.sub(r"[*_]|</?u>", "", doctwill.load(path).content).split("\n")
    assert [line for line in lines if line.startswith("#")] == shown


PLAIN, NOT_AS_SLANTED, CAPITALS = (
    struct.pack("<HB", code, value) for code, value in [(0x0835, 0), (0x0836, 0x81), (0x083B, 1)]
)
IN_THE_MIDDLE = struct.pack("<HB", 0x2461, 1)
MEASURED = "The quay was measured in spring, and two piles were found broken."


def headings(path, rows, styles):
    """The headings of a file whose rows are the runs of a paragraph, or its text, and the number of its style."""
    runs, marks = [], []
    for text, style in rows:
        text = [(text, b"")] if isinstance(text, str) else text
        runs += [*text[:-1], (text[-1][0] + "\r", text[-1][1])]
        marks.append((style, b""))
    path.write_bytes(word_97({BODY: runs}, styles=[(0, "Normal", 0xFFF, USUAL), *styles], marks=marks))
    lines = re.sub(r"[*_]|</?u>", "", doctwill.load(path).content).split("\n")
    return [line.lstrip("# ") for line in lines if line.startswith("#")]


@pytest.mark.parametrize(
    "look", [(BOLD,), (CAPITALS,), (LARGE,), (UNDERLINED,), (RED, IN_THE_MIDDLE), (b"", IN_THE_MIDDLE)]
)
def test_the_look_of_a_style_of_ones_own_in_a_word_97_file(tmp_path, look):
    """Lines in a style of the author's own are headings if the style sets them apart, as in a new file."""
    names = ["Piles", "Cranes", "Roads"]
    rows = [(MEASURED, 0)] + [row for name in names for row in ((name, 1), (MEASURED, 0))]
    path = tmp_path / "quay.doc"
    assert headings(path, rows, [(4094, "Mine", 0, *look)]) == names
    assert headings(path, rows, [(4094, "Mine", 0, b"")]) == []
    # The style of all text says the same of every line.
    usual = [(text, 0) for text, _ in rows]
    assert headings(path, usual, [(4094, "Mine", 0, *look)]) == []


@pytest.mark.parametrize("off", [PLAIN, NOT_AS_BOLD])
def test_lines_of_a_word_97_file_that_are_not_as_their_style_says(tmp_path, off):
    """Whole paragraphs switch off what their style says, and some letters do."""
    rows = [
        (MEASURED, 0),
        ("Piles", 1),
        (MEASURED, 0),
        ([("Both of them are made of wood", off)], 1),
        (MEASURED, 0),
        ([("Cranes and the roads to the", b""), (" ", off), ("quay", b"")], 1),
        (MEASURED, 0),
        ([("Gates", off), (" of the quay", b"")], 1),
        (MEASURED, 0),
    ]
    path, mine = tmp_path / "quay.doc", (4094, "Mine", 0, BOLD)
    assert headings(path, rows, [mine]) == ["Piles", "Cranes and the roads to the quay"]
    # The other way round: the style is plain, and some of its paragraphs are bold.
    bold = [([(text, BOLD)], 1) if text == "Piles" else (MEASURED, 1) for text, _ in rows[:3]]
    assert headings(path, bold, [(4094, "Mine", 0, b"")]) == ["Piles"]


def test_letters_of_a_word_97_file_in_a_style_for_letters(tmp_path):
    def within(style):
        return struct.pack("<HH", 0x4A30, style)

    strong, weak = (4094, "Strong", BOLD), (4094, "Weak", PLAIN)
    rows = [
        (MEASURED, 0),
        ([("Piles", within(2))], 0),
        (MEASURED, 0),
        ([("Both of them are made of wood", within(3))], 1),
        (MEASURED, 0),
        ([("Cranes", within(3) + BOLD)], 1),
        (MEASURED, 0),
    ]
    styles = [(4094, "Mine", 0, BOLD), strong, weak]
    assert headings(tmp_path / "quay.doc", rows, styles) == ["Piles", "Cranes"]


def test_two_styles_of_a_word_97_file_with_one_name(tmp_path):
    """Only the letters tell which of the two a paragraph has."""
    rows = [(MEASURED, 0), ("Piles", 1), (MEASURED, 0), ("Two of the gates", 2), (MEASURED, 0)]
    path, mine = tmp_path / "quay.doc", (4094, "Mine", 0, BOLD)
    assert headings(path, rows, [mine, (4094, "Mine", 0, b"")]) == ["Piles"]
    assert headings(path, rows, [mine, mine]) == ["Piles", "Two of the gates"]


@pytest.mark.parametrize("off", [PLAIN, NOT_AS_BOLD])
def test_a_caption_of_a_word_97_file_that_does_not_look_as_its_style_says(tmp_path, off):
    rows = [
        ("Table 1: Piles of the northern quay\r", b"", 1),
        ("Oak\x07", b"", 0),
        ("12\x07", b"", 0),
        ("\x07", b"", 0),
        (f"{MEASURED}\r", b"", 0),
        ("Table 2: Piles of the southern quay\r", off, 1),
        ("Ash\x07", b"", 0),
        ("14\x07", b"", 0),
        ("\x07", b"", 0),
        (f"{MEASURED}\r", b"", 0),
    ]
    cell = struct.pack("<HB", 0x2416, 1)
    row = cell + struct.pack("<HBHHB3h", 0x2417, 1, 0xD608, 8, 2, 0, 1440, 2880)
    looks = {"\r": b"", "\x07": cell}
    marks = [(style, row if text == "\x07" else looks[text[-1]]) for text, _, style in rows]
    styles = [(0, "Normal", 0xFFF, USUAL), (34, "caption", 0, BOLD)]
    path = tmp_path / "quay.doc"
    path.write_bytes(word_97({BODY: [(text, look) for text, look, _ in rows]}, styles=styles, marks=marks))
    doc = doctwill.load(path)
    raw = doc.content.encode()
    captions = [raw[b["start"] : b["end"]].decode() for b in doc.blocks if b["kind"] == "caption"]
    assert [re.sub(r"[*]", "", caption) for caption in captions] == [rows[0][0][:-1], rows[5][0][:-1]]


def test_letters_of_a_word_97_file_that_are_the_opposite_of_their_style(tmp_path):
    """In a style that is bold or slanted they are plain, and in any other they are bold or slanted."""
    slanted = struct.pack("<HB", 0x0836, 1)
    lines = [
        ("Two piles were found broken, and the road is closed.", 1, NOT_AS_BOLD, ""),
        ("Both of them are made of wood, as the others are.", 2, NOT_AS_SLANTED, ""),
        ("The harbour master closes the road to the quay.", 0, NOT_AS_BOLD, "**"),
        ("New piles come in the spring of the next year.", 0, NOT_AS_SLANTED, "*"),
        ("The gates stay open for those who work there.", 1, NOT_AS_SLANTED, "***"),
    ]
    runs = [(f"{text}\r", look) for text, _, look, _ in lines]
    styles = [(0, "Normal", 0xFFF, USUAL), (4094, "Mine", 0, BOLD), (4094, "Other", 0, slanted)]
    path = tmp_path / "quay.doc"
    marks = [(style, b"") for _, style, *_ in lines]
    path.write_bytes(word_97({BODY: runs}, styles=styles, marks=marks))
    shown = [f"{mark}{text}{mark}" for text, *_, mark in lines]
    assert doctwill.load(path).content.split("\n\n") == shown
    # One statement about letters in both styles stays what it is.
    both = "".join(f"{text}\r" for text, *_ in lines[:3])
    marks = [(style, b"") for style in (1, 0, 0)]
    path.write_bytes(word_97({BODY: [(both, NOT_AS_BOLD)]}, styles=styles, marks=marks))
    assert doctwill.load(path).content.split("\n\n")[1:] == [f"**{text}**" for text, *_ in lines[1:3]]


def test_an_ellipsis_alone_in_a_paragraph_of_a_word_97_file(tmp_path):
    """In a text of one byte for each character, the ellipsis has the number of a control character. The headings that
    the file states depend on the count of its paragraphs."""
    styles = [(0, "Normal"), (1, "heading 1")]
    lines = [
        ("Harbour board", 0),
        ("SURVEY", 1),
        ("…", 0),
        ("The quay was measured.", 0),
        ("PILES", 1),
        ("……", 0),
    ]
    text = "".join(line + "\r" for line, _ in lines)
    path = tmp_path / "quay.doc"
    marks = [(number, b"") for _, number in lines]
    path.write_bytes(word_97({BODY: [(text, b"")]}, data=bytes(16), styles=styles, marks=marks))
    shown = ["Harbour board", "# SURVEY", "…", "The quay was measured.", "# PILES", "……"]
    assert [line for line in doctwill.load(path).content.split("\n") if line] == shown


class Form:
    """The fields of an old form, with their data as Word stores them ([MS-DOC] 2.9.78)."""

    def __init__(self):
        self.data = b""

    def field(self, kind, state=25, default=0, entries=(), properties=b"", end=""):
        """The runs of a field that nobody changed when `state` is 25."""
        number = {"FORMCHECKBOX": 1, "FORMDROPDOWN": 2}[kind]
        texts = [struct.pack("<H", len(text)) + text.encode("utf-16-le") for text in entries]
        data = struct.pack("<IHHH", 0xFFFFFFFF, number | state << 2, 0, 20)
        data += struct.pack("<H", 2) + "Q1".encode("utf-16-le") + bytes(2)
        data += struct.pack("<H", default) + bytes(5 * 4)
        if number == 2:
            data += struct.pack("<HHH", 0xFFFF, len(texts), 0) + b"".join(texts)
        place = struct.pack("<HI", 0x6A03, len(self.data)) + struct.pack("<HB", 0x0806, 1)
        self.data += struct.pack("<IH", 68 + len(data), 68) + bytes(62) + data
        return [
            (f"\x13 {kind} ", properties),
            ("\x01", SPECIAL + place + properties),
            (f"{end}\x15", properties),
        ]


@pytest.mark.parametrize("wide", [False, True])
def test_boxes_and_lists_of_an_old_word_form_show_their_state(tmp_path, wide):
    form = Form()
    colours = ["Rouge", "Un choix nettement plus long que le nom du champ", "Κόκκινο"]
    body = [
        ("Married: ", b""),
        *form.field("FORMCHECKBOX", 1),
        (" yes ", b""),
        *form.field("FORMCHECKBOX", 0, default=1),
        (" no ", b""),
        *form.field("FORMCHECKBOX", default=1, end="\x14"),
        (" not said.\r", b""),
        ("Colours: ", b""),
        *form.field("FORMDROPDOWN", 1, entries=colours),
        (", ", b""),
        *form.field("FORMDROPDOWN", default=2, entries=colours),
        (" or ", b""),
        *form.field("FORMDROPDOWN", entries=colours),
        (", ", b""),
        *form.field("FORMDROPDOWN", 7, entries=colours),
        *form.field("FORMDROPDOWN"),
        ("nothing else.\r", b""),
    ]
    remark = box([*form.field("FORMCHECKBOX", 1), (" in a box.", b"")])
    path = tmp_path / "form.doc"
    path.write_bytes(boxed([*body[:-1], remark, body[-1]], wide=wide, data=form.data))
    paragraphs, passages, units = shown(path)
    assert paragraphs == [
        "Married: ☒ yes ☐ no ☒ not said.",
        f"Colours: {colours[1]}, Κόκκινο or Rouge, nothing else.",
        "☒ in a box.",
    ]
    for texts in (passages, units):
        assert any("Married: ☒ yes ☐ no" in text for text in texts)
        assert any(f"Colours: {colours[1]}, Κόκκινο or Rouge" in text for text in texts)


def test_hidden_and_deleted_fields_of_an_old_word_form_stay_out(tmp_path):
    form = Form()
    body = [
        ("SEEN one ", b""),
        *form.field("FORMDROPDOWN", 0, entries=["LEAK a"], properties=HIDDEN),
        *form.field("FORMDROPDOWN", 0, entries=["LEAK b"], properties=DELETED),
        *form.field("FORMDROPDOWN", 0, entries=["SEEN two"]),
        (".\r", b""),
        *form.field("FORMCHECKBOX", 1, properties=HIDDEN),
        ("LEAK c\r", HIDDEN),
        box([*form.field("FORMCHECKBOX", 1), ("LEAK d", b"")], HIDDEN),
        ("SEEN three.\r", b""),
    ]
    path = tmp_path / "form.doc"
    path.write_bytes(boxed(body, data=form.data))
    paragraphs, passages, units = shown(path)
    assert paragraphs == ["SEEN one SEEN two.", "SEEN three."]
    assert not [text for text in passages + units if "LEAK" in text or "☒" in text]
    assert doctwill.load(path).metadata["hidden_content"] == {"text": 2, "shapes": 1}


@pytest.mark.parametrize("wide", [False, True])
def test_deleted_text_leaves_the_notes_of_a_word_97_file(tmp_path, wide):
    def runs(n):
        return [(f" SEEN {n}", b""), (" LEAK", DELETED), (" of it.", b"")]

    body = [
        ("SEEN one", b""),
        note("footnote", runs("two")),
        note("comment", runs("three")),
        note("endnote", runs("four")),
        (" LEAK", DELETED),
        (".\r", b""),
    ]
    path = tmp_path / "deleted.doc"
    path.write_bytes(noted(body, wide=wide))
    paragraphs, passages, units = shown(path)
    assert paragraphs == [
        "SEEN one[^1][^i].",
        "[^1]: SEEN two of it.",
        "**Comment:** SEEN three of it.",
        "[^i]: SEEN four of it.",
    ]
    assert not [text for text in passages + units if "LEAK" in text]
    assert "hidden_content" not in doctwill.load(path).metadata


# That Word does not show a shape, and that this flag counts ([MS-ODRAW] §2.3.4.44).
HIDE = 0x20002


def checked(path, seen, shapes=None):
    """Every box on show comes, and no other. `shapes` counts those that Word hides."""
    doc = doctwill.load(path)
    paragraphs, passages, units = shown(path)
    for texts in (paragraphs, passages, units):
        assert not [text for text in texts if "LEAK" in text]
        assert all(any(words in text for text in texts) for words in seen)
    assert doc.metadata.get("hidden_content", {}).get("shapes") == shapes
    return doc


@pytest.mark.parametrize("wide", [False, True])
def test_text_boxes_that_word_97_hides_stay_out(tmp_path, wide):
    body = [
        ("SEEN 0", b""),
        box("SEEN 1"),
        box("LEAK", record=lambda n, t: shape(n, t, HIDE)),
        # The flag alone does not count.
        box("SEEN 2", record=lambda n, t: shape(n, t, 2)),
        box("SEEN 3", record=lambda n, t: shape(n, t, 0x20000, 1 << 31)),
        box("LEAK", record=lambda n, t: shape(n, t, HIDE, 1 << 31)),
        box("LEAK", record=lambda n, t: shape(n, t, 1 << 31, HIDE)),
        box("SEEN 4", record=lambda n, t: group(n + 1, shape(n, t)), top=1),
        box("LEAK", record=lambda n, t: group(n + 1, shape(n, t), HIDE), top=1),
        box("LEAK", record=lambda n, t: group(n + 2, group(n + 1, shape(n, t)), HIDE), top=2),
        # A box that goes on in another one, which is hidden.
        box("LEAK", record=lambda n, t: group(n + 1, shape(n, t) + shape(n + 2, t, HIDE)), top=1),
        box("LEAK", HIDDEN),
        box([("LEAK\rLEAK (", b""), ("(", symbol(0, 0xF06D)), (" SEEN", HIDDEN)], HIDDEN),
        # These are gone or not in use, not hidden.
        ("\x13 IF 1 = 2 ", b""),
        box("LEAK"),
        ("\x14\x15", b""),
        box("LEAK", DELETED),
        box("LEAK", record=lambda n, t: shape(n, t, about=8)),
        box([("SEEN 5", b""), (" LEAK", HIDDEN), (" LEAK", DELETED)]),
        (".\r", b""),
    ]
    path = tmp_path / "boxes.doc"
    path.write_bytes(boxed(body, fonts=["Symbol"], wide=wide))
    doc = checked(path, [f"SEEN {i}" for i in range(6)], 8)
    assert doc.content.count("SEEN") == 6 and "μ" not in doc.content
    assert not doc.warnings and "incomplete" not in doc.metadata


def test_text_boxes_of_the_headers_of_a_word_97_file(tmp_path):
    hidden = box("LEAK", record=lambda n, t: shape(n, t, HIDE))
    path = tmp_path / "headers.doc"
    path.write_bytes(
        boxed(
            [("SEEN 1", b""), box("SEEN 2"), hidden, (".\r", b"")],
            [("SEEN 3", b""), box("SEEN 4"), hidden, box("LEAK", HIDDEN)],
            [("LEAK", b""), box("LEAK")],
        )
    )
    doc = checked(path, [f"SEEN {i}" for i in range(1, 5)], 3)
    assert not doc.warnings


def test_a_text_of_two_boxes_of_the_headers_of_a_word_97_file(tmp_path):
    """LibreOffice writes the header a second time for the first page, also where that is not in use, and gives the box
    in it the text of the box in the first one."""
    both = {}

    def once(number, text):
        # The shape in the header of the first page has a text of its own here. It gets that of the other box.
        return shape(number, both.setdefault("text", text))

    path = tmp_path / "headers.doc"
    header = [("SEEN 1", b""), box("SEEN 2", record=once)]
    path.write_bytes(boxed([("SEEN 3.\r", b"")], header, [("LEAK", b""), box("LEAK", record=once)]))
    doc = checked(path, ["SEEN 1", "SEEN 2", "SEEN 3"])
    assert not doc.warnings
    # A box that Word hides keeps the text out, also where another one has it.
    both.clear()
    header = [("SEEN 1", b""), box("LEAK", record=once), box("LEAK", record=lambda n, t: shape(n, 1, HIDE))]
    path.write_bytes(boxed([("SEEN 3.\r", b"")], header, [("LEAK", b""), box("LEAK", record=once)]))
    checked(path, ["SEEN 1", "SEEN 3"], 2)


def damaged(file, pair, *values):
    """The file with other values where the file information block names a part of the table stream."""
    at = file.index(struct.pack("<HH", 0xA5EC, 0x00C1)) + pair
    return file[:at] + struct.pack("<II", *values) + file[at + 8 :]


def test_text_boxes_that_cannot_be_checked_stay_out(tmp_path):
    body = [("SEEN 1", b""), box("LEAK"), (".\r", b"")]
    short = officeart(0xF004, officeart(0xF00A, bytes(8), version=2) + officeart(0xF00B, b"", 9, 3))
    file = boxed(body)
    files = {
        "no text of its shape": boxed([body[0], box("LEAK", record=lambda n, t: b""), body[2]]),
        "no place of its shape": boxed([body[0], box("LEAK", top=5), body[2]]),
        "no drawing": damaged(file, 0x22A, 0, 0),
        "no places": damaged(file, 0x1DA, 0, 0),
        "a drawing that ends early": boxed(
            [body[0], box("LEAK", record=lambda n, t: shape(n, t) + short), body[2]]
        ),
        "an unreadable list of sections": damaged(file, 0xCA, 1 << 24, 20),
        "no table stream of this name": damaged(file, 10, 0x200, 0),
    }
    for name, file in files.items():
        path = tmp_path / "boxes.doc"
        path.write_bytes(file)
        doc = checked(path, ["SEEN 1"])
        assert any("text boxes" in warning for warning in doc.warnings), name
        assert doc.metadata["incomplete"] is True, name


def test_deleted_text_leaves_a_word_97_file_without_notes(tmp_path):
    body = [("SEEN 1", b""), box([("SEEN 2", b""), (" LEAK", DELETED)]), (".\r", b"")]
    path = tmp_path / "deleted.doc"
    path.write_bytes(boxed(body))
    checked(path, ["SEEN 1", "SEEN 2"])
    path.write_bytes(boxed([("SEEN 1.\r", b"")], [("SEEN 2", b""), (" LEAK", DELETED)]))
    checked(path, ["SEEN 1", "SEEN 2"])


@pytest.mark.parametrize("wide", [False, True])
def test_objects_inside_of_a_word_97_file_bring_no_text_that_nobody_wrote(tmp_path, wide):
    # The page shows a picture of each object, and no line such as "Embedded OLE Object".
    path = tmp_path / "objects.doc"
    body = [("SEEN 1.\r", b""), ("SEEN 2.\r", b"")]
    path.write_bytes(word_97({BODY: body}, wide=wide))
    plain = doctwill.load(path)
    assert plain.content.split("\n\n") == ["SEEN 1.", "SEEN 2."]
    assert "embedded_packages_omitted" not in plain.metadata
    (passages,) = doctwill.ingest(path)
    kinds = ["Workbook", "WordDocument", "PowerPoint Document", "Equation Native", "Package", "\1CompObj"]
    for objects in ([[kind] for kind in kinds], [["\1Ole", kinds[0]]] * 3):
        path.write_bytes(word_97({BODY: body}, wide=wide, objects=objects))
        doc = doctwill.load(path)
        assert doc.content == plain.content
        assert doc.metadata["embedded_packages_omitted"] is True
        assert doc.metadata["embedded_package_types"] == {"OLE object": len(objects)}
        (result,) = doctwill.ingest(path)
        assert result.metadata["embedded_package_count"] == len(objects)
        assert any("Embedded files" in w for w in result.warnings)
        assert [p["text"] for p in result.chunks] == [p["text"] for p in passages.chunks]
    path.write_bytes(word_97({BODY: [("\r", b"")]}, wide=wide, objects=[["Workbook"]]))
    empty = doctwill.load(path)
    assert not empty.content.strip() and empty.metadata["embedded_packages_omitted"] is True


def raised(points):
    """The properties of text that is moved up by so many half points."""
    return struct.pack("<Hh", 0x4845, points)


def plain(count):
    """So many paragraphs in the usual style, for `word_97`."""
    return {"styles": [(0, "Normal")], "marks": [(0, b"")] * count}


@pytest.mark.parametrize("wide", [False, True])
def test_raised_text_on_a_page_of_many_runs_of_a_word_97_file(tmp_path, wide):
    # One page of properties holds up to 101 runs. The shared reader leaves out every page of more than 63.
    runs = [run for i in range(35) for run in [(" 10" if i else "10", b""), (str(i % 10), SUPERSCRIPT)]]
    path = tmp_path / "powers.doc"
    path.write_bytes(word_97({BODY: [*runs, ("\r", b"")]}, wide=wide, **plain(1)))
    line = " ".join(f"10<sup>{i % 10}</sup>" for i in range(35))
    assert doctwill.load(path).content.lstrip("# ") == line


@pytest.mark.parametrize("wide", [False, True])
def test_raised_text_of_a_character_style_of_a_word_97_file(tmp_path, wide):
    looks = [("Mark", SUPERSCRIPT), ("Index", SUBSCRIPT), ("Strong", struct.pack("<HB", 0x0835, 1))]
    styles = [(0, "Normal"), *((0x0FFE, name, look) for name, look in looks)]
    mark, index, strong = (struct.pack("<HH", 0x4A30, i) for i in (1, 2, 3))
    runs = [
        ("Paid 1,234", b""),
        ("2", mark),
        (" for H", b""),
        ("2", index),
        ("O, ", b""),
        ("in full", strong),
    ]
    path = tmp_path / "styles.doc"
    body = [("Report\r", b""), *runs, (".\r", b"")]
    path.write_bytes(word_97({BODY: body}, wide=wide, styles=styles, marks=plain(2)["marks"]))
    assert "Paid 1,234<sup>2</sup> for H<sub>2</sub>O, " in doctwill.load(path).content


@pytest.mark.parametrize("wide", [False, True])
def test_text_of_a_word_97_file_that_is_only_moved_is_not_raised(tmp_path, wide):
    path = tmp_path / "form.doc"
    body = [
        ("Report\r", b""),
        # A mark, and a mark in two runs
        ("Paid 1,234", b""),
        ("2", raised(6)),
        (" and 56", b""),
        ("[", raised(8)),
        ("1]", raised(8)),
        (" in all\r", b""),
        # A line that stands in its place on a form, and a word that is moved by half a point
        ("Name of the company", raised(-6)),
        ("\r", b""),
        ("The ", b""),
        ("second", raised(1)),
        (" quarter\r", b""),
    ]
    path.write_bytes(word_97({BODY: body}, wide=wide, **plain(4)))
    lines = doctwill.load(path).content.split("\n\n")
    assert lines[1:] == [
        "Paid 1,234<sup>2</sup> and 56<sup>[1]</sup> in all",
        "Name of the company",
        "The second quarter",
    ]


@pytest.mark.parametrize("wide", [False, True])
def test_raised_text_in_the_notes_and_comments_of_a_word_97_file(tmp_path, wide):
    field = [("\x13", SPECIAL), (' HYPERLINK "https://example.org/2" ', b""), ("\x14", SPECIAL)]
    body = [
        ("The mill stands since 1870", b""),
        note(
            "footnote",
            [(" It has 10", b""), ("3", SUPERSCRIPT), ("LEAK", SUPERSCRIPT + HIDDEN), (" m", b"")]
            + [
                ("2", SUPERSCRIPT),
                (".", b""),
                (" LEAK", HIDDEN),
                ("\x07", SPECIAL),
                ("y", b""),
                ("i", SUBSCRIPT),
            ],
        ),
        (" and grinds rye", b""),
        note(
            "comment", [("H", b""), ("2", SUBSCRIPT), ("O or CO", b""), ("2", raised(-6)), ("?", b"")], by=1
        ),
        (" with two stones", b""),
        note(
            "footnote",
            [("\xa0The 7", b""), ("th", SUPERSCRIPT), (" costs 1,234", b""), ("2", SUPERSCRIPT)],
            mark="*",
        ),
        (" of granite", b""),
        note(
            "endnote",
            [(" See ", b""), *field, ("map 4", b""), ("b", SUPERSCRIPT), ("\x15", SPECIAL), (" and 5", b"")]
            + [
                ("a ", SUPERSCRIPT),
                ("c\r", SUPERSCRIPT),
                ("56", b""),
                ("a", SUPERSCRIPT),
                (" ", b""),
                ("b", SUPERSCRIPT),
            ],
        ),
        (".\r", b""),
    ]
    path = tmp_path / "mill.doc"
    path.write_bytes(noted(body, authors=["Ada", "Bob"], wide=wide))
    paragraphs, passages, units = shown(path)
    assert paragraphs == [
        "The mill stands since 1870[^1] and grinds rye with two stones[^*] of granite[^i].",
        "[^1]: It has 10<sup>3</sup> m<sup>2</sup>.\ty<sub>i</sub>",
        "**Comment (Bob):** H<sub>2</sub>O or CO<sub>2</sub>?",
        "[^*]: *\xa0The 7th costs 1,234<sup>2</sup>",
        "[^i]: See map 4<sup>b</sup> and 5<sup>a c</sup>  \n    56<sup>a b</sup>",
    ]
    assert any("10<sup>3</sup> m<sup>2</sup>" in text for text in passages)
    assert any("10^3 m2" in text for text in units)


@pytest.mark.parametrize("wide", [False, True])
def test_raised_text_in_the_boxes_and_margins_of_a_word_97_file(tmp_path, wide):
    area = [("An area of 5 km", b""), ("2", SUPERSCRIPT)]
    path = tmp_path / "boxes.doc"
    path.write_bytes(
        boxed(
            [
                *[("Area", b""), box([*area, (" in all\rat 10", b""), ("-6", SUPERSCRIPT)])],
                # Two lines with the same words of which only one is raised, and a sign of a symbol font
                *[box([("x2", b"")]), box([("x", b""), ("2", SUPERSCRIPT)])],
                box(
                    [("5", b""), ("(", symbol(0, 0xF020)), ("(", symbol(0, 0xF06D)), ("m", b"")]
                    + [("2", SUPERSCRIPT), ("(", symbol(0, 0xF02F)), ("s", b"")]
                ),
                (".\r", b""),
            ],
            [("Table 1", b""), ("b", SUPERSCRIPT), ("\r", b""), *area, box([("y", b""), ("i", SUBSCRIPT)])],
            fonts=[("Symbol", 2)],
            wide=wide,
        )
    )
    lines = doctwill.load(path).content.split("\n\n")
    assert sorted(lines) == sorted(
        [
            *["Table 1<sup>b</sup>", "An area of 5 km<sup>2</sup>", "y<sub>i</sub>", "Area."],
            *["An area of 5 km<sup>2</sup> in all", "at 10<sup>-6</sup>", "x2", "x2", "5 μm<sup>2</sup>/s"],
        ]
    )


def test_a_hidden_box_that_shares_its_text_with_the_body(tmp_path):
    # A fast save can use the same bytes twice, so they cannot leave the file.
    hidden = box("one word", record=lambda n, t: shape(n, t, HIDE))
    body = [("one word", b""), ("\r", b""), hidden, (".\r", b"")]
    text, start = len("one word\r\x08.\r"), 2 * 2048
    pieces = [(0, start), (text, start), (text + len("one word\r"), start + 8), (text + 11, 0)]
    clx = struct.pack("<4I", *(cp for cp, _ in pieces)) + b"".join(
        struct.pack("<HIH", 0, at | 0x40000000, 0) for _, at in pieces[:3]
    )
    path = tmp_path / "shared.doc"
    path.write_bytes(boxed(body, tables=[(0x1A2, struct.pack("<BI", 2, len(clx)) + clx)]))
    doc = doctwill.load(path)
    assert doc.content.count("one word") == 1
    assert any("text boxes" in warning for warning in doc.warnings)
