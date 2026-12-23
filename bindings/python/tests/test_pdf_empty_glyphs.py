"""A font can have letters that draw nothing, and a dot that stands for a sentence.

Each font here has the signs from the space to the tilde as boxes, and the same signs once more, 96 codes later,
without an outline. The file says for both what they stand for.
"""

import warnings
import zlib
from struct import pack

import doctwill
import pytest
from test_pdf_hidden_text import SCAN, _page, _scan, _stream, _t

FIRST, COUNT = 0x20, 95
BOX = (50, 0, 450, 700)


def _drawn(text):
    return text.encode()


def _empty(text):
    return bytes(byte + 96 for byte in text.encode())


def _boxes(**others):
    """The box of each code of one byte, or None for no outline."""
    boxes = {FIRST + n: BOX if n else None for n in range(COUNT)}
    boxes |= {FIRST + 96 + n: None for n in range(COUNT)}
    return boxes | {int(code[1:]): box for code, box in others.items()}


def _to_unicode(width, more=None):
    texts = {FIRST + n + shift: chr(FIRST + n) for n in range(COUNT) for shift in (0, 96)} | (more or {})
    lines = [f"<{code:0{2 * width}X}> <{text.encode('utf-16-be').hex()}>" for code, text in texts.items()]
    blocks = [lines[at : at + 100] for at in range(0, len(lines), 100)]
    body = "\n".join(f"{len(block)} beginbfchar\n" + "\n".join(block) + "\nendbfchar" for block in blocks)
    space = f"1 begincodespacerange <{'00' * width}> <{'FF' * width}> endcodespacerange\n"
    head = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X def\n"
    return _stream((head + space + body + "\nendcmap end end").encode())


def _outline(box):
    """A TrueType glyph: nothing, a box, or the parts that make it."""
    if box is None:
        return b""
    if isinstance(box, bytes):
        return box
    x0, y0, x1, y1 = box
    head = pack(">hhhhh", 1, x0, y0, x1, y1) + pack(">HH", 3, 0)
    return head + b"\1\1\1\1" + pack(">hhhh", x0, 0, x1 - x0, 0) + pack(">hhhh", y0, y1 - y0, 0, y0 - y1)


def _truetype(boxes, em=1000, change=dict.items, short=0, missing=None):
    codes = sorted(boxes)
    glyphs = [_outline(missing), *(_outline(boxes[code]) for code in codes)]
    glyphs = [glyph + bytes(-len(glyph) % 4) for glyph in glyphs]
    places = [sum(map(len, glyphs[:n])) for n in range(len(glyphs) + 1)]
    places_of = {code: n for n, code in enumerate(codes, 1)}
    numbers = [places_of.get(code, 0) for code in range(256)]
    table = pack(">HHHHH", 6, 10 + 512, 0, 0, 256) + pack(">256H", *numbers)
    tables = {
        b"cmap": pack(">HHHHI", 0, 1, 1, 0, 12) + table,
        b"glyf": b"".join(glyphs),
        b"head": pack(
            ">IIIIHHQQhhhhHHhhh", 0x10000, 0, 0, 0x5F0F3CF5, 0, em, 0, 0, 0, 0, em, em, 0, 8, 2, 1, 0
        ),
        b"hhea": pack(
            ">IhhhHhhhhhhhhhhhH", 0x10000, 800, -200, 0, 500, 0, 0, 500, 1, 0, 0, 0, 0, 0, 0, 0, len(glyphs)
        ),
        b"hmtx": pack(">Hh", 500, 0) * len(glyphs),
        b"loca": pack(f">{len(places)}I", *places),
        b"maxp": pack(">IH", 0x10000, len(glyphs)) + pack(">13H", 4, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0),
    }
    tables = sorted(change(tables), key=lambda table: table[0])
    out, body = pack(">IHHHH", 0x10000, len(tables), 64, 2, 48), b""
    for name, data in tables:
        size = len(data) - (short if name == b"loca" else 0)
        out += name + pack(">III", 0, 12 + 16 * len(tables) + len(body), size)
        body += data + bytes(-len(data) % 4)
    return out + body


def _number(value):
    return b"\x1c" + pack(">h", value)


def _index(entries):
    if not entries:
        return b"\0\0"
    places = [1 + sum(map(len, entries[:n])) for n in range(len(entries) + 1)]
    return pack(">HB", len(entries), 2) + pack(f">{len(places)}H", *places) + b"".join(entries)


def _charstring(box):
    """A CFF glyph: nothing but two hints, a box, or the program itself."""
    if box is None:
        return _number(10) + _number(20) + b"\x01" + b"\x0e"
    if isinstance(box, bytes):
        return box
    x0, y0, x1, y1 = box
    start = _number(x0) + _number(y0) + b"\x15"
    return start + _number(x1 - x0) + _number(y1 - y0) + _number(x0 - x1) + b"\x06" + b"\x0e"


# Subroutines of a CFF font, called by -107 and up: one draws a box, one has only hints, one calls itself.
SUBROUTINES = [
    _number(50) + _number(0) + b"\x15" + _number(400) + _number(700) + _number(-400) + b"\x06\x0b",
    _number(10) + _number(20) + b"\x01\x0b",
    _number(-105) + b"\x1d",
]


def _cff(boxes, matrix=b"", missing=None):
    codes = sorted(boxes)
    glyphs = _index([_charstring(missing), *(_charstring(boxes[code]) for code in codes)])
    names = _index([b"c%d" % code for code in codes])
    charset = b"\0" + b"".join(pack(">H", 391 + n) for n in range(len(codes)))
    start = b"\1\0\4\1" + _index([b"Orchid"])
    rest = names + _index(SUBROUTINES)

    def top(charset_at, glyphs_at):
        numbers = b"\x1d" + pack(">i", charset_at) + b"\x0f", b"\x1d" + pack(">i", glyphs_at) + b"\x11"
        return _index([matrix + b"".join(numbers)])

    at = len(start) + len(top(0, 0)) + len(rest)
    return start + top(at, at + len(charset)) + rest + charset + glyphs


def _simple(kind, program, key, more=None, codes=()):
    names = " ".join(f"{code}/c{code}" for code in codes)
    encoding = f"/Encoding<</Type/Encoding/Differences[{names}]>>" if codes else ""
    return {
        6: f"<</Type/Font/Subtype/{kind}/BaseFont/ABCDEF+Orchid{encoding}/ToUnicode 9 0 R/FontDescriptor 8 0 R"
        f"/FirstChar 0/LastChar 255/Widths[{'500 ' * 256}]>>",
        8: f"<</Type/FontDescriptor/FontName/ABCDEF+Orchid/Flags 4/FontBBox[0 0 1000 1000]/{key} 12 0 R>>",
        9: _to_unicode(1, more),
        12: _stream(program, b"/Subtype/Type1C" if key == "FontFile3" else b""),
    }


def truetype(more=None, em=1000, change=dict.items, short=0, missing=None, **boxes):
    return _simple("TrueType", _truetype(_boxes(**boxes), em, change, short, missing), "FontFile2", more)


def cff(more=None, matrix=b"", missing=None, change=bytes, **boxes):
    boxes = _boxes(**boxes)
    return _simple("Type1", change(_cff(boxes, matrix, missing)), "FontFile3", more, sorted(boxes))


def composite(more=None, **boxes):
    """Its codes have two bytes, and are the numbers of its glyphs."""
    boxes = _boxes(**boxes)
    glyphs = {code: boxes.get(code) for code in range(1, 256)}
    parts = _simple("TrueType", _truetype(glyphs), "FontFile2")
    parts[6] = (
        "<</Type/Font/Subtype/Type0/BaseFont/ABCDEF+Orchid/Encoding/Identity-H/DescendantFonts[7 0 R]/ToUnicode 9 0 R>>"
    )
    parts[7] = (
        "<</Type/Font/Subtype/CIDFontType2/BaseFont/ABCDEF+Orchid/DW 500/FontDescriptor 8 0 R/CIDToGIDMap/Identity"
        "/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>"
    )
    parts[9] = _to_unicode(2, more)
    return parts


def type3(more=None, start=b"500 0 d0", **boxes):
    boxes = _boxes(**boxes)
    drawn = [code for code, box in boxes.items() if box]
    names = " ".join(f"{code}/c{code}" for code in boxes)
    procedures = " ".join(f"/c{code} {13 if code in drawn else 14} 0 R" for code in boxes)
    return {
        6: f"<</Type/Font/Subtype/Type3/FontBBox[0 0 1000 1000]/FontMatrix[0.001 0 0 0.001 0 0]/FirstChar 0/LastChar 255"
        f"/Widths[{'500 ' * 256}]/Encoding<</Type/Encoding/Differences[{names}]>>/CharProcs<<{procedures}>>"
        "/Resources<<>>/ToUnicode 9 0 R>>",
        9: _to_unicode(1, more),
        13: _stream(b"500 0 0 0 500 700 d1 50 0 400 700 re f"),
        14: _stream(start),
    }


FONTS = {
    "TrueType": truetype,
    "CFF": cff,
    "two bytes for each letter": composite,
    "drawn by content streams": type3,
    "drawn by content streams with a box": lambda **more: type3(
        start=b"500 0 0 0 500 700 d1 q 0 0 m Q", **more
    ),
}


def show(x, y, codes, wide=False):
    codes = b"".join(b"\0" + bytes([code]) for code in codes) if wide else codes
    return f"BT /F2 12 Tf 1 0 0 1 {x} {y} Tm <{codes.hex()}> Tj ET\n"


def read(tmp_path, content, font, resources="", more=None):
    path = _page(tmp_path / "page.pdf", content, resources, "", font | (more or {}), fonts="/F2 6 0 R")
    with warnings.catch_warnings(record=True) as told:
        warnings.simplefilter("always")
        loaded, taken = doctwill.load(path), next(iter(doctwill.ingest(path)))
    texts = [loaded.content, "\n".join(passage["text"] for passage in taken.chunks)]
    return texts, loaded, " ".join(str(one.message) for one in told)


@pytest.mark.parametrize("name", FONTS)
def test_letters_without_an_outline_are_not_read(tmp_path, name):
    wide = name.startswith("two")
    content = show(72, 700, _drawn("SEEN_boxes stand here"), wide) + show(
        72, 600, _empty("LEAK of a sentence"), wide
    )
    content += show(72, 500, _drawn("SEEN_then ") + _empty("LEAK between") + _drawn(" SEEN_after"), wide)
    texts, loaded, told = read(tmp_path, content + _t(72, 400, "SEEN_last"), FONTS[name]())
    for text in texts:
        assert "LEAK" not in text and "sentence" not in text and "between" not in text
        assert [
            word
            for word in ("SEEN_boxes stand here", "SEEN_then", "SEEN_after", "SEEN_last")
            if word not in text
        ] == []
    assert loaded.metadata["hidden_content"]["text"] == 2 and not told


@pytest.mark.parametrize("name", FONTS)
def test_letters_without_an_outline_over_a_scan_are_its_text_layer(tmp_path, name):
    content = SCAN + show(72, 600, _empty("SEEN in a scan"), name.startswith("two"))
    texts, loaded, _ = read(tmp_path, content, FONTS[name](), "/XObject<</X1 10 0 R>>", {10: _scan()})
    assert ["SEEN in a scan" in text for text in texts] == [True, True]
    assert not loaded.metadata.get("hidden_content")


# The first f of "Griffin" draws three letters, and two codes without an outline follow it.
THREE = {"c102": (50, 0, 1300, 700)}


@pytest.mark.parametrize("name", ["TrueType", "CFF", "two bytes for each letter"])
def test_the_rest_of_a_ligature_has_no_outline_of_its_own(tmp_path, name):
    codes = _drawn("Grif") + _empty("fi") + _drawn("n")
    texts, loaded, _ = read(tmp_path, show(72, 600, codes, name.startswith("two")), FONTS[name](**THREE))
    assert ["Griffin" in text for text in texts] == [True, True]
    assert not loaded.metadata.get("hidden_content")


@pytest.mark.parametrize("name", ["TrueType", "CFF", "two bytes for each letter"])
def test_a_letter_does_not_bring_a_sentence_without_an_outline(tmp_path, name):
    wide = name.startswith("two")
    content = show(72, 600, _drawn("A") + _empty("nd_LEAK_the_rest_of_it"), wide) + _t(72, 400, "SEEN_last")
    texts, loaded, _ = read(tmp_path, content, FONTS[name]())
    assert ["LEAK" in text or "rest" in text for text in texts] == [False, False]
    assert loaded.metadata["hidden_content"]


@pytest.mark.parametrize("font", [truetype, cff])
@pytest.mark.parametrize("missing", [BOX, None])
def test_a_code_without_a_glyph_shows_the_first_one(tmp_path, font, missing):
    # In many fonts that is a box, and a reader sees that a letter is there. It is no sentence.
    more = {0xF0: "ă", 0xF1: "LEAK of a sentence"}
    content = show(72, 700, b"\xf0" * 5) + show(72, 600, b"\xf1") + _t(72, 400, "SEEN_last")
    texts, loaded, _ = read(tmp_path, content, font(more, missing=missing))
    assert ["ă" * 5 in text for text in texts] == [missing is not None] * 2
    assert ["LEAK" in text for text in texts] == [False, False]
    assert loaded.metadata["hidden_content"]["text"] == 1 + (missing is None)


# A dot, a dash, a ligature and a word of a stamp, each in one glyph.
SAYS = {"!": "LEAK says a dot", "'": "LEA", "-": "LEAK says a dash", "&": "SEf", '"': "SEEN_words of a stamp"}
SIGNS = {
    "c33": (50, 0, 150, 100),
    "c39": (50, 0, 150, 100),
    "c45": (50, 250, 950, 310),
    "c38": (50, 0, 600, 700),
    "c34": (50, 0, 9000, 700),
}


@pytest.mark.parametrize("name", ["TrueType", "CFF", "two bytes for each letter"])
def test_a_glyph_says_no_more_than_it_has_room_for(tmp_path, name):
    wide = name.startswith("two")
    signs = "".join(show(72, 700 - 60 * n, sign.encode(), wide) for n, sign in enumerate(SAYS))
    more = {ord(sign): text for sign, text in SAYS.items()}
    texts, loaded, _ = read(tmp_path, signs + _t(72, 300, "SEEN_last"), FONTS[name](more=more, **SIGNS))
    assert ["LEA" in text for text in texts] == [False, False]
    assert ["SEf" in text and "SEEN_words of a stamp" in text for text in texts] == [True, True]
    assert loaded.metadata["hidden_content"]["text"] == 3


# What one glyph shows, although its text has several letters.
ONE_SIGN = [
    "1/8",
    "1\u20448",
    "13/16",
    "TM",
    "No.",
    "a.m.",
    "km\u00b2",
    "kg",
    "VIII",
    "c/o",
    "ffi",
    "\u682a\u5f0f\u4f1a\u793e",
]


@pytest.mark.parametrize("sign", ONE_SIGN)
def test_a_fraction_is_one_sign(tmp_path, sign):
    # A font that is not in the file, whose encoding has a letter for it.
    encoding = "/Encoding/WinAnsiEncoding/ToUnicode 9 0 R"
    font = {6: f"<</Type/Font/Subtype/Type1/BaseFont/Helvetica{encoding}>>"}
    font[9] = _to_unicode(1, {ord("l"): sign, ord("j"): "LEAK of words"})
    content = show(72, 600, b"SEEN_8 l of it") + show(72, 500, b"SEEN_j")
    texts, loaded, _ = read(tmp_path, content, font)
    assert [f"SEEN_8 {sign} of it" in text for text in texts] == [True, True]
    assert ["LEAK" in text for text in texts] == [False, False]
    assert loaded.metadata["hidden_content"] == {"text": 1}


def test_a_font_that_is_not_in_the_file_shows_the_sign_of_its_encoding(tmp_path):
    encoding = "<</Type/Encoding/BaseEncoding/WinAnsiEncoding/Differences[1/fi]>>"
    font = {6: f"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding{encoding}/ToUnicode 9 0 R>>"}
    font[9] = _to_unicode(1, {ord("."): "LEA", 1: "fi"})
    content = show(72, 600, b".") + show(72, 500, b"SEEN_\1ne")
    texts, *_ = read(tmp_path, content, font)
    assert ["LEA" in text for text in texts] == [False, False]
    assert ["SEEN_fine" in text for text in texts] == [True, True]


SPECKS = {
    "specks": truetype(**{f"c{code}": (50, 0, 60, 10) for code in range(0x81, 0xE0)}),
    "specks of a CFF font": cff(**{f"c{code}": (50, 0, 60, 10) for code in range(0x81, 0xE0)}),
    "parts without an outline": truetype(
        **{
            f"c{code}": pack(">hhhhh", -1, 50, 0, 450, 700) + pack(">HHbb", 2, 200, 0, 0)
            for code in range(0x81, 0xE0)
        }
    ),
    "a letter pressed into a point": truetype(
        **{
            f"c{code}": pack(">hhhhh", -1, 50, 0, 450, 700) + pack(">HHbbh", 0xA, 40, 0, 0, 40)
            for code in range(0x81, 0xE0)
        }
    ),
    "a subroutine that only has hints": cff(
        **{f"c{code}": _number(-106) + b"\x1d\x0e" for code in range(0x81, 0xE0)}
    ),
    "a subroutine that calls itself": cff(
        **{f"c{code}": _number(-105) + b"\x1d\x0e" for code in range(0x81, 0xE0)}
    ),
}


@pytest.mark.parametrize("name", SPECKS)
def test_glyphs_that_only_seem_to_draw(tmp_path, name):
    content = show(72, 700, _drawn("SEEN_boxes")) + show(72, 600, _empty("LEAK of a sentence"))
    texts, loaded, _ = read(tmp_path, content, SPECKS[name])
    assert ["LEAK" in text or "sentence" in text for text in texts] == [False, False]
    assert ["SEEN_boxes" in text for text in texts] == [True, True]
    assert loaded.metadata["hidden_content"]


def _with_size(tables):
    head = tables[b"head"]
    return (tables | {b"head": head[:50] + b"\0\2" + head[52:]}).items()


# Places that give each letter without an outline one of the boxes.
FALSE = pack(">192I", *[0] * 96, *range(0, 96 * 36, 36))
ALL = {f"c{code}": BOX for code in range(0x81, 0xE0)}
# A program can say in an odd way where its outlines are. This is what viewers make of it.
ODD = {
    "places of a size that there is not": truetype(change=_with_size),
    "fewer places than glyphs": truetype(short=4 * 100),
    "a second table of places": truetype(change=lambda tables: [*tables.items(), *[(b"loca", FALSE)] * 2]),
    "outlines of another kind": truetype(change=lambda t: [*t.items(), (b"CFF ", _cff(_boxes(**ALL)))]),
    "no outlines": truetype(
        change=lambda t: [part for part in t.items() if part[0] not in (b"glyf", b"loca")]
    ),
}


@pytest.mark.parametrize("name", ODD)
def test_letters_without_an_outline_in_an_odd_program(tmp_path, name):
    content = show(72, 700, _drawn("SEEN_boxes")) + show(72, 600, _empty("LEAK of a sentence"))
    texts, loaded, _ = read(tmp_path, content + _t(72, 400, "SEEN_last"), ODD[name])
    assert ["LEAK" in text or "sentence" in text for text in texts] == [False, False]
    assert ["SEEN_last" in text for text in texts] == [True, True]
    assert ["SEEN_boxes" in text for text in texts] == [name != "no outlines"] * 2
    assert loaded.metadata["hidden_content"]


def test_a_font_that_viewers_do_not_open_is_not_judged(tmp_path):
    # They take another font then.
    font = truetype(change=lambda tables: [part for part in tables.items() if part[0] != b"hhea"])
    texts, *_ = read(tmp_path, show(72, 700, _empty("SEEN by another font")), font)
    assert ["SEEN by another font" in text for text in texts] == [True, True]


def _private(size, data=b"", away=0):
    """A CFF font with a Private DICT of a size, which begins with the data at the end of the program."""

    def entry(start):
        return b"\x1d" + pack(">i", size) + b"\x1d" + pack(">i", start) + b"\x12"

    start = len(_cff(_boxes(), entry(0)))
    return cff(matrix=entry(start + away), change=lambda program: program + data)


WIDTH, CALLED = b"\x8b\x14", b"\x8d\x13"
# Whether viewers open a program that is damaged, or only odd. They take another font for one that they do not open.
OPENED = {
    "a height of 15 units": (truetype(em=15), False),
    "a height of 16 units": (truetype(em=16), True),
    "a height of 16384 units": (truetype(em=16384), True),
    "a height of 16385 units": (truetype(em=16385), False),
    "without its last byte": (cff(change=lambda program: program[:-1]), False),
    "a Private DICT": (_private(2, WIDTH), True),
    "a Private DICT that goes on beyond the end": (_private(3, WIDTH), False),
    "a Private DICT of no size beyond the end": (_private(0, away=1000), True),
    "subroutines": (_private(2, CALLED + b"\0\1\1\1\2\x0b"), True),
    "subroutines that go on beyond the end": (_private(2, CALLED + b"\0\1\1\1\3\x0b"), False),
}


@pytest.mark.parametrize("name", OPENED)
def test_a_damaged_program_is_only_judged_where_viewers_open_it(tmp_path, name):
    font, opened = OPENED[name]
    texts, *_ = read(tmp_path, show(72, 700, _empty("of another font")), font)
    assert ["of another font" in text for text in texts] == [not opened] * 2


@pytest.mark.parametrize("damaged", [False, True], ids=["sound", "damaged"])
@pytest.mark.parametrize("name", ["TrueType", "CFF", "two bytes for each letter"])
def test_a_program_whose_data_is_damaged_hides_no_letters(tmp_path, name, damaged):
    # Its glyphs are not those of the author: some draw nothing, and others stand for other letters.
    font = FONTS[name]()
    program = font[12].split(b"stream\n", 1)[1].rsplit(b"\nendstream", 1)[0]
    data = zlib.compress(program)
    # The last four bytes are the sum of the data.
    data = data[:-1] + bytes([data[-1] ^ damaged])
    font[12] = _stream(data, b"/Filter/FlateDecode" + b"/Subtype/Type1C" * (name == "CFF"))
    content = show(72, 700, _empty("the harbour master"), wide=name.startswith("two"))
    texts, *_ = read(tmp_path, content + _t(72, 400, "SEEN_last"), font)
    assert ["the harbour master" in text for text in texts] == [damaged] * 2
    assert all("SEEN_last" in text for text in texts)


def test_a_font_with_a_tiny_scale_shows_nothing(tmp_path):
    # Ten times ten thousand units for the height of a letter.
    matrix = b"\x1e\x0a\x00\x00\x01\xff" + b"\x8b\x8b" + b"\x1e\x0a\x00\x00\x01\xff" + b"\x8b\x8b\x0c\x07"
    texts, *_ = read(tmp_path, show(72, 700, _drawn("LEAK")) + _t(72, 400, "SEEN_last"), cff(matrix=matrix))
    assert ["LEAK" in text for text in texts] == [False, False]


def test_a_glyph_drawn_by_a_subroutine_is_read(tmp_path):
    boxes = {f"c{code}": _number(-107) + b"\x1d\x0e" for code in range(0x41, 0x7B)}
    texts, *_ = read(tmp_path, show(72, 700, _drawn("SEEN_by_a_subroutine")), cff(**boxes))
    assert ["SEEN_by_a_subroutine" in text for text in texts] == [True, True]


def test_a_sign_without_an_outline_is_no_hidden_text(tmp_path):
    # Many fonts have a sign for the blank.
    content = show(72, 700, _drawn("SEEN_one") + _empty("$") + _drawn("SEEN_two"))
    _, loaded, told = read(tmp_path, content, truetype())
    assert not loaded.metadata.get("hidden_content") and not told
