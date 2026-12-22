"""Word 97 files, written byte by byte after [MS-DOC]."""

import struct

import doctwill
import pytest
from test_hidden_pictures import compound_file

# Where the file information block keeps the length of each story, in the order of the text.
BODY, FOOTNOTES, HEADERS, MACROS, COMMENTS, ENDNOTES, BOXES, HEADER_BOXES = range(0x4C, 0x6C, 4)
HIDDEN = struct.pack("<HB", 0x083C, 1)
DELETED = struct.pack("<HB", 0x0800, 1)
SPECIAL = struct.pack("<HB", 0x0855, 1)
# The story of each kind of note, where the file names its references and its texts, and what it says about each.
NOTES = {
    "footnote": (FOOTNOTES, 0xAA, 0xB2, 2),
    "endnote": (ENDNOTES, 0x20A, 0x212, 2),
    "comment": (COMMENTS, 0xBA, 0xC2, 30),
}


def symbol(font, code):
    """The properties of a character that was inserted from the font with this number."""
    return struct.pack("<HHH", 0x6A09, font, code)


def word_97(stories, fonts=(), wide=False, tables=(), data=b""):
    """`stories` holds the runs of each story, (text, properties), `tables` more of the table stream."""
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
    return compound_file({name: text.ljust(4096, b"\0") for name, text in streams.items() if text})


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
            texts.setdefault(kind, []).append([(sign, b""), *text, ("\r", b"")])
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
        "[^*]: \\* One is cracked.",
        "    It still turns.",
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
        "[^**]: \\** SEEN six.",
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
    remark = [*form.field("FORMCHECKBOX", 1), (" in a box.\r", b"")]
    path = tmp_path / "form.doc"
    path.write_bytes(word_97({BODY: body, BOXES: remark}, wide=wide, data=form.data))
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
        ("SEEN three.\r", b""),
    ]
    path = tmp_path / "form.doc"
    path.write_bytes(word_97({BODY: body}, data=form.data))
    paragraphs, passages, units = shown(path)
    assert paragraphs == ["SEEN one SEEN two.", "SEEN three."]
    assert not [text for text in passages + units if "LEAK" in text or "☒" in text]
    assert doctwill.load(path).metadata["hidden_content"] == {"text": 2}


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
