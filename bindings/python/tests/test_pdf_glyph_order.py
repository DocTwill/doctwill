"""A font that only numbers its glyphs. The order of the glyphs tells the letters, and their forms must prove it."""

import json
import random
import time
import zlib
from struct import pack, unpack

import doctwill
import pytest
from test_pdf_characters import stream
from test_pdf_mapping import composite, page

TEXT = "The quick brown fox jumps over the lazy dog"
FOX = "The quick brown fox jumps"
RUSSIAN = "Съешь же ещё этих мягких французских булок"


def measures(table):
    parts = table.split()
    return {c: tuple(map(int, parts[at + 1 : at + 4])) for at, c in enumerate(parts) if at % 4 == 0}


# The width, the lower and the upper edge of letters in Liberation Sans, in
# thousandths of the em.
LETTERS = measures("""
T 611 0 688 a 556 -10 538 b 556 -10 725 c 500 -10 538 d 556 -10 725 e 556 -10 538 f 278 0 724 g 556 -208 537
h 556 0 725 i 222 0 725 j 222 -208 725 k 500 0 725 l 222 0 725 m 833 0 538 n 556 0 538 o 556 -10 538 p 556 -208 538
q 556 -208 538 r 333 0 538 s 500 -10 537 t 278 -8 646 u 556 -10 528 v 500 0 528 w 722 0 528 x 500 0 528
y 500 -208 528 z 500 0 528 – 556 220 287 ’ 222 465 688 “ 333 465 688 ” 333 465 688
С 722 -10 698 а 556 -10 538 б 573 -10 733 в 531 0 528 г 365 0 528 е 556 -10 538 ж 669 0 528 з 458 -10 538
и 559 0 528 к 438 0 528 л 583 -10 528 м 688 0 528 н 552 0 528 о 556 -10 538 р 556 -208 538 с 500 -10 538 т 458 0 528
у 500 -208 528 ф 823 -208 725 х 500 0 528 ц 573 -199 528 ш 802 0 528 щ 823 -199 528 ъ 625 0 528 ь 521 0 528
э 510 -10 538 я 542 0 528 ё 556 -10 538
0 556 -10 698 1 556 0 688 2 556 0 698 3 556 -10 698 4 556 0 688 5 556 -10 688 6 556 -10 698 7 556 0 688 8 556 -10 698
9 556 -10 698 . 278 0 107 , 278 -128 107 - 333 227 305 : 278 0 528 / 278 -10 725 ( 333 -207 725 ) 333 -207 725
[ 278 -210 725 ] 278 -210 725 | 260 -210 729 ş 500 -208 538 ţ 278 -217 551 â 556 -10 734
""")

# An accent, drawn as one closed line or more above the letter e.
ACUTE = [[(240, 600), (300, 736), (400, 736), (300, 600)]]
GRAVE = [[(256, 600), (156, 736), (256, 736), (316, 600)]]
DOTS = [[(x, 600), (x, 685), (x + 80, 685), (x + 80, 600)] for x in (150, 320)]


# From where to where the lower and the upper end of a figure or a bracket go, in
# parts of its width, and its holes. All others are boxes.
ENDS = {
    "0": (0.4, 0.6, 0.4, 0.6, 1),
    "1": (0.35, 0.6, 0.35, 0.6, 0),
    "2": (0, 1, 0.4, 0.6, 0),
    "3": (0.3, 0.6, 0.3, 0.6, 0),
}
ENDS |= {
    "4": (0.6, 0.8, 0.6, 0.8, 1),
    "5": (0.3, 0.6, 0.1, 0.9, 0),
    "6": (0.4, 0.6, 0.4, 0.7, 1),
    "7": (0.2, 0.4, 0, 1, 0),
}
ENDS |= {
    "8": (0.4, 0.6, 0.4, 0.6, 2),
    "9": (0.3, 0.6, 0.4, 0.6, 1),
    "(": (0.7, 1, 0.7, 1, 0),
    ")": (0, 0.3, 0, 0.3, 0),
}


def drawn(c):
    """A letter as a box with its edges, and its accent if it has one."""
    base, accent = {"é": ("e", ACUTE), "è": ("e", GRAVE), "ё": ("ё", DOTS)}.get(c, (c, []))
    width, low, high = LETTERS[base]
    if c not in ENDS:
        return width, [[(40, low), (40, high), (width - 40, high), (width - 40, low)], *accent]
    *ends, holes = ENDS[c]
    a, b, d, e = (round(40 + part * (width - 80)) for part in ends)
    middle = (low + high) // 2
    # The 1 is as wide as its ends.
    left, right = (a, b) if c == "1" else (40, width - 40)
    around = [(a, low), (left, middle), (d, high), (e, high), (right, middle), (b, low)]
    # A hole runs the other way.
    inside = [[(x, y), (x + 60, y), (x + 60, y + 60), (x, y + 60)] for x, y in ((250, 360), (250, 220))]
    return width, [around, *inside[:holes]]


def sfnt(tables):
    out, payload = pack(">IHHHH", 65536, len(tables), 64, 2, 16 * (len(tables) - 4) % 65536), b""
    for tag, data in sorted(tables.items()):
        out += pack(">4sIII", tag, 0, 12 + 16 * len(tables) + len(payload), len(data))
        payload += data + bytes(-len(data) % 4)
    return out + payload


def truetype(glyphs):
    """A TrueType program with the drawing of a glyph for its place."""
    glyf, ends, hmtx = b"", [0], b""
    for place in range(max(glyphs) + 1):
        width, lines = glyphs.get(place, (500, []))
        if points := [point for line in lines for point in line]:
            xs, ys = zip(*points, strict=True)
            glyf += pack(">hhhhh", len(lines), min(xs), min(ys), max(xs), max(ys))
            glyf += b"".join(pack(">H", sum(map(len, lines[: at + 1])) - 1) for at in range(len(lines)))
            glyf += pack(">H", 0) + b"\1" * len(points)
            for axis in (xs, ys):
                steps = zip((0, *axis), axis, strict=False)
                glyf += b"".join(pack(">h", after - before) for before, after in steps)
            glyf += bytes(-len(glyf) % 4)
        ends.append(len(glyf))
        hmtx += pack(">Hh", width, 0)
    return program(glyf, ends, hmtx)


def program(glyf, ends, hmtx):
    """A TrueType program. Each glyph lies between two of the ends."""
    count = len(ends) - 1
    head = bytearray(54)
    head[18:20], head[50:52] = pack(">H", 1000), pack(">H", 1)
    return sfnt(
        {
            b"head": bytes(head),
            b"hhea": pack(">I", 65536) + bytes(30) + pack(">H", count),
            b"maxp": pack(">IH", 0x5000, count),
            b"glyf": glyf,
            b"loca": b"".join(pack(">I", end) for end in ends),
            b"hmtx": hmtx,
        }
    )


def shown(words, codes, size=2):
    """Show words with a gap between them."""
    return b"[<%s>] TJ" % b"> -300 <".join(
        b"".join(b"%0*x" % (size, codes[c]) for c in w) for w in words.split()
    )


def read(path, font, operators, more):
    doc = doctwill.load(page(path, font, operators, more))
    # A line alone on its page can be taken for a heading.
    return " ".join(doc.content.removeprefix("# ").split()), doc.warnings


def names_of(words, form):
    """The bytes of the letters, and the name of each one by its number."""
    letters = sorted(set(words) - {" "})
    return {c: 65 + at for at, c in enumerate(letters)}, [form % ord(c) for c in letters]


def by_name(words, names):
    """The bytes from 65 on, their names and their widths."""
    widths = b" ".join(b"%d" % drawn(c)[0] for c in sorted(set(words) - {" "}))
    entries = b"/Encoding<</Type/Encoding/Differences[65/%s]>>/FirstChar 65/LastChar %d/Widths[%s]"
    return entries % (b"/".join(names), 64 + len(names), widths)


def type3(words, names):
    """A Type 3 font. Each drawing begins with the width and the box of the glyph."""
    letters = sorted(set(words) - {" "})
    boxes = [(drawn(c)[0], *LETTERS[c][1:]) for c in letters]
    drawings = {
        at: stream(b"%d 0 0 %d %d %d d1 0 %d %d %d re f" % (w, low, w, high, low, w, high - low))
        for at, (w, low, high) in enumerate(boxes, 20)
    }
    procedures = b"".join(b"/%s %d 0 R" % (name, at) for at, name in enumerate(names, 20))
    font = b"/Subtype/Type3/FontBBox[0 -250 1000 1000]/FontMatrix[.001 0 0 .001 0 0]/Resources<<>>"
    return font + b"/CharProcs<<%s>>" % procedures + by_name(words, names), drawings


def cff(words, names, entries=None, codes=b""):
    """A font with a Type 1C program that has the letters in the order of their names.

    The program can have an encoding of its own, with a code for each letter.
    """

    def index(*items):
        ends = [1 + sum(map(len, items[:at])) for at in range(len(items) + 1)]
        return pack(">HB", len(items), 2) + b"".join(pack(">H", end) for end in ends) + b"".join(items)

    def drawing(lines):
        # One move, and a line to each of the other points.
        out, pen = b"", (0, 0)
        for x, y in lines[0]:
            out += pack(">BhBhB", 28, x - pen[0], 28, y - pen[1], 5 if out else 21)
            pen = (x, y)
        return out + b"\x0e"

    letters = sorted(set(words) - {" "})
    strings, glyphs = index(*names), index(b"\x0e", *(drawing(drawn(c)[1]) for c in letters))
    charset = b"\0" + b"".join(pack(">H", 391 + at) for at in range(len(names)))
    own = bytes([0, len(codes), *codes]) if codes else b""
    head = bytes([1, 0, 4, 2]) + index(b"Orchid")
    start = len(head + index(bytes(18 if own else 12)) + strings) + 2
    places = {15: start, 17: start + len(charset + own)} | ({16: start + len(charset)} if own else {})
    top = index(b"".join(pack(">BiB", 29, place, key) for key, place in places.items()))
    program = head + top + strings + b"\0\0" + charset + own + glyphs
    font = b"/Subtype/Type1/BaseFont/Orchid/FontDescriptor 7 0 R" + (entries or by_name(words, names))
    descriptor = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile3 8 0 R>>"
    return font, {7: descriptor, 8: stream(program, b"/Subtype/Type1C")}


@pytest.mark.parametrize("form", [b"C%d", b"G%02X"])
@pytest.mark.parametrize("build", [type3, cff])
def test_a_name_that_is_the_number_of_the_character(tmp_path, build, form):
    codes, names = names_of(TEXT, form)
    font, more = build(TEXT, names)
    text, warnings = read(tmp_path / "names.pdf", font, shown(TEXT, codes), more)
    assert text == TEXT
    assert not warnings


@pytest.mark.parametrize("listed", [b"", b"65/G54", b"127/G7F", b"128/G80", b"127/G7F/G80"])
def test_a_list_that_names_a_code_or_two(tmp_path, listed):
    """Each other code keeps the glyph that the program itself gives it."""
    words = TEXT + "–"
    codes = {c: min(ord(c), 128) for c in sorted(set(words) - {" "})}
    widths = {codes[c]: drawn(c)[0] for c in codes}
    entries = b"/Encoding<</Differences[%s]>>/FirstChar 33/LastChar 128/Widths[%s]" % (
        listed,
        b" ".join(b"%d" % widths.get(code, 0) for code in range(33, 129)),
    )
    names = [b"G%02X" % code for code in codes.values()]
    font, more = cff(words, names, entries, codes.values())
    text, warnings = read(tmp_path / "listed.pdf", font, shown(TEXT, codes), more)
    assert text == TEXT
    assert not warnings


@pytest.mark.parametrize("width", [0, 278, 750])
@pytest.mark.parametrize("again", ["at their characters", "at other codes"])
@pytest.mark.parametrize("form", [b"G%d", b"C%d", b"G%02X"])
def test_glyphs_that_the_program_has_at_other_codes_too(tmp_path, form, again, width):
    """The file names some codes of 256, and gives a width that means nothing to the others."""
    letters = sorted(set(TEXT) - {" "})
    codes = {c: code for code, c in enumerate(dict.fromkeys(TEXT.replace(" ", "")), 1)}
    widths = {code: drawn(c)[0] for c, code in codes.items()}
    entries = b"/Encoding<</Differences[1/%s]>>/FirstChar 0/LastChar 255/Widths[%s]" % (
        b"/".join(form % ord(c) for c in codes),
        b" ".join(b"%d" % widths.get(code, width) for code in range(256)),
    )
    own = [ord(c) for c in letters] if again == "at their characters" else range(100, 100 + len(letters))
    font, more = cff(TEXT, [form % ord(c) for c in letters], entries, own)
    text, warnings = read(tmp_path / "again.pdf", font, shown(TEXT, codes), more)
    assert text == TEXT
    assert not warnings


def test_a_list_that_names_half_of_the_codes(tmp_path):
    letters = sorted(set(TEXT) - {" "})
    codes = {c: ord(c) for c in letters}
    entries = b"/Encoding<</Differences[%s]>>/FirstChar 0/LastChar 255/Widths[%s]" % (
        b" ".join(b"%d/G%d" % (ord(c), ord(c)) for c in letters[::2]),
        b" ".join(b"%d" % (drawn(chr(n))[0] if chr(n) in codes else 0) for n in range(256)),
    )
    font, more = cff(TEXT, [b"G%d" % ord(c) for c in letters], entries, codes.values())
    text, warnings = read(tmp_path / "half.pdf", font, shown(TEXT, codes), more)
    assert text == TEXT
    assert not warnings


def test_signs_in_the_places_where_other_alphabets_have_letters(tmp_path):
    text = f"{TEXT} [one] | two"
    codes, names = names_of(text, b"G%02X")
    font, more = cff(text, names)
    found, warnings = read(tmp_path / "signs.pdf", font, shown(text, codes), more)
    assert found == text
    assert not warnings


def test_letters_in_the_places_of_signs(tmp_path):
    # The ţ has the edges of the bracket in whose place it stands. The ş says that these are no signs.
    text, places = f"{TEXT} şi viaţa", {"ş": "[", "ţ": "]", "â": "|"}
    codes, _ = names_of(text, b"G%02X")
    font, more = cff(text, [b"G%02X" % ord(places.get(c, c)) for c in codes])
    found, warnings = read(tmp_path / "letters.pdf", font, shown(text, codes), more)
    assert found == f"{TEXT} i via a"
    assert any("Omitted 2 glyphs with no Unicode mapping" in w for w in warnings)


@pytest.mark.parametrize("build", [type3, cff])
def test_names_that_the_forms_do_not_prove(tmp_path, build):
    # The same numbers, but each one at the drawing of another letter.
    codes, names = names_of(TEXT, b"C%d")
    random.Random(1).shuffle(names)
    font, more = build(TEXT, names)
    text, warnings = read(tmp_path / "shuffled.pdf", font, shown(TEXT, codes), more)
    assert not text
    assert any("no Unicode mapping" in w for w in warnings)


@pytest.mark.parametrize("build", [type3, cff])
@pytest.mark.parametrize("other_text", [False, True])
def test_an_empty_page_explains_why_drawn_letters_need_ocr(tmp_path, build, other_text):
    codes, names = names_of(TEXT, b"C%d")
    random.Random(1).shuffle(names)
    font, more = build(TEXT, names)
    operators = shown(TEXT, codes)
    if other_text:
        operators += b" /Plain 12 Tf 0 -40 Td (Leaf) Tj"
    path = page(tmp_path / "glyphs.pdf", font, operators, more)
    doc = doctwill.load(path)
    with pytest.warns(doctwill.IncompleteWarning, match="no Unicode mapping"):
        converted = json.loads(doctwill.convert(path, to="json"))
    (entry,) = doctwill.ingest(path)
    assert entry.status == ("partial" if other_text else "needs_ocr")
    assert bool(entry.chunks) == other_text
    assert doc.content.removeprefix("# ").strip() == ("Leaf" if other_text else "")
    for warnings in (doc.warnings, converted["warnings"], entry.warnings):
        (reason,) = [w for w in warnings if "no Unicode mapping" in w]
        assert "OCR may be required" in reason
        assert ("Type 3" in reason) == (build is type3 and not other_text)


def test_a_few_letters_prove_nothing(tmp_path):
    codes, names = names_of("The dog", b"C%d")
    font, more = type3("The dog", names)
    text, warnings = read(tmp_path / "few.pdf", font, shown("The dog", codes), more)
    assert not text
    assert any("no Unicode mapping" in w for w in warnings)


def by_cid(path, text, cids, *, places=None, draws=None, name=b"Orchid", apart=False):
    """Read a text in a composite font with a TrueType program. `cids` tells the CID of a character, `places` the
    place of a CID in the program, and `draws` the drawing at the place of a character."""
    letters = sorted(set(text) - {" "})
    places = places or {cids[c]: cids[c] for c in letters}
    glyphs = {places[cids[c]]: drawn((draws or {}).get(c, c)) for c in letters}
    table = b"".join(pack(">H", places.get(cid, 0)) for cid in range(max(places) + 1))
    font = composite(descriptor=b"/FontDescriptor 7 0 R/CIDToGIDMap 9 0 R").replace(b"Orchid", name)
    descriptor = b"<</Type/FontDescriptor/FontName/%s/Flags 4/FontFile2 8 0 R>>" % name
    more = {7: descriptor, 8: stream(truetype(glyphs)), 9: stream(table)}
    letters = [shown(c, cids, 4) if c != " " else b"[-300] TJ" for c in text]
    return read(path, font, b" ".join(letters) if apart else shown(text, cids, 4), more)


def mixed(cids):
    """Places in the program that say nothing of the characters."""
    places = random.Random(2).sample(range(1, len(cids) + 1), len(cids))
    return dict(zip(cids, places, strict=True))


def test_a_cid_that_is_the_number_of_the_character(tmp_path):
    # The forms of the letters prove it. Then it holds for a character without a form too.
    text = TEXT + " ’Ω"
    cids = {c: ord(c) for c in sorted(set(text) - {" "})}
    draws = {"Ω": "m"}
    found, warnings = by_cid(tmp_path / "unicode.pdf", text, cids, places=mixed(cids.values()), draws=draws)
    assert found == text
    assert not warnings


def test_a_cid_with_the_form_of_another_letter(tmp_path):
    letters = sorted(set(TEXT) - {" "})
    cids = {c: ord(c) for c in letters}
    draws = dict(zip(letters, random.Random(3).sample(letters, len(letters)), strict=True))
    found, warnings = by_cid(tmp_path / "other.pdf", TEXT, cids, places=mixed(cids.values()), draws=draws)
    assert not found
    assert any("Page 1" in w and "Orchid" in w for w in warnings)


@pytest.mark.parametrize("shift", [29, 31])
def test_the_place_in_the_order_of_a_common_font(tmp_path, shift):
    # In the order of Windows A stands at 36, in the one of Adobe at 34.
    cids = {c: ord(c) - shift for c in set(TEXT)}
    found, warnings = by_cid(tmp_path / "place.pdf", TEXT, cids)
    assert found == TEXT
    assert not warnings


def test_a_place_with_the_form_of_another_letter(tmp_path):
    # One letter in ten at the place of another one can be a glyph of its own kind.
    # With more of them the order is another one.
    cids = {c: ord(c) - 29 for c in set(TEXT)}
    draws = {"a": "j", "e": "l", "o": "g", "u": "h"}
    found, warnings = by_cid(tmp_path / "other.pdf", TEXT, cids, draws=draws)
    assert not found
    assert any("Page 1" in w and "Orchid" in w for w in warnings)


def by_alphabet(runs, figures):
    """The places of letters in a font that has them by the alphabet, and of the figures in one row."""
    letters = {c: first + n for first, run in runs.items() for n, c in enumerate(run)}
    return letters | {c: figures + n for n, c in enumerate("0123456789")}


# Each letter stands before the same with an accent, so that no shift leads to them.
CALIBRI = by_alphabet(
    {
        100: "T",
        258: "a",
        271: "bc",
        282: "d",
        286: "eèé",
        296: "f",
        336: "g",
        346: "h",
        349: "i",
        361: "j",
        364: "k",
    }
    | {367: "l", 373: "mn", 381: "o", 393: "p", 395: "qr", 400: "s", 410: "t", 437: "u", 448: "vw", 454: "xy"}
    | {460: "z", 856: ".", 859: "’", 884: "–"},
    1004,
)


@pytest.mark.parametrize(
    "name", [b"BCDEFG+Calibri", b"BCDEFG+Calibri-Bold", b"Calibri,Italic", b"ABCDEF+Calibri-Light"]
)
@pytest.mark.parametrize("text", ["over the lazy dog", "2019 4100 56738", "é è – ’"])
def test_a_font_with_an_order_of_its_own(tmp_path, name, text):
    found, warnings = by_cid(tmp_path / "calibri.pdf", f"{FOX} {text}", CALIBRI, name=name)
    assert found == f"{FOX} {text}"
    assert not warnings


def test_letters_that_share_a_glyph(tmp_path):
    # Calibri has one glyph for "ti" and one for "tt". Here they are drawn like an m, and are as wide.
    words, places = f"{FOX} m", CALIBRI | {"m": 373}
    pair = {"ti": 415, "tt": 425, "ft": 332}
    for letters, place in pair.items():
        found, warnings = by_cid(tmp_path / "pair.pdf", words, places | {"m": place}, name=b"BCDEFG+Calibri")
        assert found == f"{FOX} {letters}".replace("jumps", f"ju{letters}ps")
        assert not warnings


def test_the_order_of_a_font_counts_for_no_other_one(tmp_path):
    for name in (b"BCDEFG+Orchid", b"BCDEFG+CalibriOrchid"):
        found, warnings = by_cid(tmp_path / "other.pdf", TEXT, CALIBRI, name=name)
        assert not found
        assert any("Page 1" in w and "Orchid" in w for w in warnings)


def test_the_name_of_a_font_proves_no_letters(tmp_path):
    letters = sorted(set(TEXT) - {" "})
    draws = dict(zip(letters, random.Random(3).sample(letters, len(letters)), strict=True))
    found, warnings = by_cid(tmp_path / "other.pdf", TEXT, CALIBRI, draws=draws, name=b"BCDEFG+Calibri")
    assert not found
    assert any("Page 1" in w and "Calibri" in w for w in warnings)


@pytest.mark.parametrize("figures", [882, 886])
@pytest.mark.parametrize("more", ["2019 4100 56738", "4100", "26", "100", "4"])
def test_two_versions_of_a_font_with_the_figures_in_other_places(tmp_path, figures, more):
    cambria = by_alphabet({4: "ABCDEFGHIJKLMNOPQRSTUVWXYZ", 131: "abcdefghijklmnopqrstuvwxyz"}, figures)
    found, warnings = by_cid(tmp_path / "cambria.pdf", f"{FOX} {more}", cambria, name=b"BCDEFG+Cambria")
    # A few figures alone can fit both. Then they stay out, and the warning says so.
    assert found == f"{FOX} {more}" or warnings and found == FOX


@pytest.mark.parametrize("shift", [0, 28, 29, 30, 31])
@pytest.mark.parametrize("figures", ["2019 4100 56738", "(17: 4,200.50 / 6-38).", "over 7 dogs"])
def test_figures_in_the_order_of_the_letters(tmp_path, shift, figures):
    text = f"{FOX} {figures}"
    cids = {c: ord(c) - shift for c in set(text)}
    found, warnings = by_cid(tmp_path / "figures.pdf", text, cids)
    assert found == text
    assert not warnings


# A font that lacks one sign or two between 9 and A, or has more of them there.
@pytest.mark.parametrize("beside", [-2, -1, 1, 2])
@pytest.mark.parametrize("shift", [0, 28, 29, 30, 31])
@pytest.mark.parametrize("figures", ["2019 4100", "12 21", "135", "2", "6", "(2019), 4,100.50"])
def test_figures_beside_the_order_of_the_letters(tmp_path, shift, beside, figures):
    text = f"{TEXT} {figures}"
    cids = {c: ord(c) - shift + (beside if "!" <= c <= "9" else 0) for c in set(text)}
    found, warnings = by_cid(tmp_path / "beside.pdf", text, cids)
    # A wrong number is worse than none. With many glyphs in wrong places the
    # letters are not proven either.
    assert found in (TEXT, "")
    assert found or len(set(figures)) > 5
    assert any("Page 1" in w and "Orchid" in w for w in warnings)


def test_a_sign_between_figures_that_stand_beside_their_order(tmp_path):
    # The colon goes with the letters. It says nothing of the figures.
    text = f"{TEXT} at 20:19"
    cids = {c: ord(c) - 30 - c.isdigit() for c in set(text)}
    found, warnings = by_cid(tmp_path / "colon.pdf", text, cids)
    assert not any(c.isdigit() for c in found)
    assert found.startswith(f"{TEXT} at")
    assert any("Page 1" in w and "Orchid" in w for w in warnings)


@pytest.mark.parametrize("beside", [0, -1, 1])
def test_the_drawings_of_figures_and_signs(tmp_path, beside):
    # Such a font has the box of a glyph only, so a sign must prove the figures.
    text = f"{FOX}, over 2019 (4,100.50)"
    codes, _ = names_of(text, b"C%d")
    names = [b"C%d" % (ord(c) + (beside if "!" <= c <= "9" else 0)) for c in codes]
    font, more = type3(text, names)
    found, warnings = read(tmp_path / "drawings.pdf", font, shown(text, codes), more)
    if beside:
        assert not any(c in "0123456789.,()" for c in found)
        assert any("no Unicode mapping" in w for w in warnings)
    else:
        assert found == text
        assert not warnings


# Places behind ~ in Arial, Times New Roman and Courier New.
ARIAL = {"é": 112, "è": 113, "–": 177, "“": 179, "”": 180, "’": 182}


@pytest.mark.parametrize("name", [b"BCDEFG+ArialMT", b"BCDEFG+Orchid"])
def test_signs_and_letters_with_an_accent(tmp_path, name):
    text = "The quick brown fox “the é’s” – è"
    cids = {c: ARIAL.get(c, ord(c) - 29) for c in set(text)}
    found, warnings = by_cid(tmp_path / "signs.pdf", text, cids, name=name)
    assert found == text
    assert not warnings


def test_an_accent_that_leans_the_other_way(tmp_path):
    text = "The quick brown fox jumps é è"
    cids = {c: ARIAL.get(c, ord(c) - 29) for c in set(text)}
    found, warnings = by_cid(tmp_path / "accent.pdf", text, cids, draws={"é": "è"})
    assert "é" not in found
    assert found.startswith("The quick brown fox")
    assert any("Page 1" in w and "Orchid" in w for w in warnings)


@pytest.mark.parametrize("apart", [False, True])
@pytest.mark.parametrize(
    "text",
    [
        "The quick brown fox and a légende",
        "The quick brown fox légende théorie",
        # What is missing is no part of a word.
        "The quick brown fox é é é é é é é é",
        "éThe équick brownéé foxé",
        # Two torn words, though they are many of so few.
        "The quick fox éléphant répété",
    ],
)
def test_a_text_with_a_gap_here_and_there(tmp_path, text, apart):
    found, warnings = with_gaps(tmp_path / "gaps.pdf", text, apart)
    assert found.split() == text.replace("é", " ").split()
    assert any(f"Omitted {text.count('é')} glyph" in w for w in warnings)


@pytest.mark.parametrize("apart", [False, True])
def test_a_text_full_of_holes(tmp_path, apart):
    # Scraps of a text look like words, so nothing of it is given.
    text = "The quick brown fox éléphant répété régénéré"
    found, warnings = with_gaps(tmp_path / "holes.pdf", text, apart)
    assert not found
    assert any(f"Omitted {len(text.replace(' ', ''))} glyphs" in w for w in warnings)


def with_gaps(path, text, apart):
    """Read a text whose é has the accent of an è, so that nothing proves it. The letters are shown one by one if
    `apart` is true."""
    cids = {c: ARIAL.get(c, ord(c) - 29) for c in set(text)}
    return by_cid(path, text, cids, draws={"é": "è"}, apart=apart)


# The place of the first Cyrillic letter in Arial, and one that no font of Windows has. There a single capital could
# belong to another order.
@pytest.mark.parametrize("first, text", [(570, RUSSIAN), (700, RUSSIAN[1:])])
def test_cyrillic_letters_stand_together(tmp_path, first, text):
    letters = "".join(map(chr, range(0x410, 0x450))) + "ё"
    cids = {c: first + letters.index(c) for c in set(text) - {" "}}
    found, warnings = by_cid(tmp_path / "russian.pdf", text, cids)
    assert found == text
    assert not warnings


def test_a_row_of_letters_that_is_not_cyrillic(tmp_path):
    letters = "".join(map(chr, range(0x410, 0x450))) + "ё"
    used = sorted(set(RUSSIAN) - {" "})
    cids = {c: 700 + letters.index(c) for c in used}
    draws = dict(zip(used, random.Random(4).sample(used, len(used)), strict=True))
    found, warnings = by_cid(tmp_path / "other.pdf", RUSSIAN, cids, draws=draws)
    assert not found
    assert any("Page 1" in w and "Orchid" in w for w in warnings)


def crowded():
    """A glyph of 65,535 points in 528 bytes: a flag and a count stand for 256 points that do not move."""
    flags = b"\1\1\1" + b"\x38\xff" * 255 + b"\x38\xfb"
    moves = pack(">hhhhhh", 0, 1000, -500, 0, 0, 700)
    return pack(">hhhhhHH", 1, 0, 0, 1000, 700, 65534, 0) + flags + moves + b"\0"


def with_fonts(path, fonts, more):
    """A page on which each of the fonts shows some letters."""
    numbers = range(100, 100 + len(fonts))
    names = b"".join(b"/F%d %d 0 R" % (at, at) for at in numbers)
    letters = b"".join(b"/F%d 9 Tf <4142434445464748> Tj " % at for at in numbers)
    resources = b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 500]/Contents 4 0 R/Resources<</Font<<%s>>>>>>"
    more |= {3: resources % names, 4: stream(b"BT 40 380 Td " + letters + b" ET")}
    return page(path, b"", b"", more | dict(zip(numbers, fonts, strict=True)))


@pytest.mark.parametrize("count", [60, 600])
def test_many_fonts_with_one_program_of_crowded_glyphs(tmp_path, count):
    glyph = crowded()
    data = program(glyph, [0, len(glyph)] * 1024, pack(">Hh", 600, 0) * 2047)
    font = b"<</Type/Font" + composite(descriptor=b"/FontDescriptor 7 0 R/CIDToGIDMap/Identity") + b">>"
    fonts = [font.replace(b"Orchid", b"Orchid%d" % at) for at in range(count)]
    descriptor = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile2 8 0 R>>"
    path = with_fonts(tmp_path / "crowded.pdf", fonts, {7: descriptor, 8: stream(data)})
    start = time.process_time()
    doc = doctwill.load(path)
    assert time.process_time() - start < 10
    assert any("Page 1" in w and "Orchid" in w for w in doc.warnings)


def listing(tables, codes):
    """A program that lists so many tables, and so many lists of codes in its `cmap`. All lists are the same one, and
    it has a glyph for each letter from B to H."""
    program = truetype(dict.fromkeys(range(1, 8), (600, [[(0, 0), (0, 700), (500, 700), (500, 0)]])))
    count = unpack(">H", program[4:6])[0]
    records = [unpack(">4sIII", program[at : at + 16]) for at in range(12, 12 + 16 * count, 16)]
    own = {tag: program[start : start + size] for tag, _, start, size in records}
    one = pack(">HHIIIIII", 12, 0, 28, 0, 1, ord("B"), ord("H"), 1)
    own[b"cmap"] = pack(">HH", 0, codes) + pack(">HHI", 0, 4, 4 + 8 * codes) * codes + one
    own |= {b"%04x" % at: b"" for at in range(tables - len(own))}
    return sfnt(own)


@pytest.mark.parametrize("few, many", [((60, 1), (60_000, 1)), ((20, 60), (20, 60_000))])
def test_many_fonts_with_one_program_that_lists_too_much(tmp_path, few, many):
    def seconds(lists):
        names = b"/Encoding<</BaseEncoding/WinAnsiEncoding/Differences[65/zzqa]>>/FontDescriptor 7 0 R>>"
        fonts = [b"<</Type/Font/Subtype/TrueType/BaseFont/Orchid%d" % at + names for at in range(400)]
        descriptor = b"<</Type/FontDescriptor/FontName/Orchid/Flags 32/FontFile2 8 0 R>>"
        data = stream(zlib.compress(listing(*lists)), b"/Filter/FlateDecode")
        path = with_fonts(tmp_path / "lists.pdf", fonts, {7: descriptor, 8: data})
        start = time.process_time()
        doc = doctwill.load(path)
        spent = time.process_time() - start
        assert set(doc.content.split()) == {"BCDEFGH"}
        assert any("no Unicode mapping" in w for w in doc.warnings)
        return spent

    assert seconds(many) < 4 * seconds(few)


def test_many_fonts_with_one_long_drawing(tmp_path):
    drawing = b"600 0 0 0 500 700 d1 " + b"0 0 500 700 re f\n" * 2_400_000
    names = [b"C%d" % at for at in range(65, 85)]
    procedures = b"/CharProcs<<%s>>" % b"".join(b"/%s 8 0 R" % name for name in names)
    entries = b"/Encoding<</Differences[65/%s]>>/FirstChar 65/LastChar 84/Widths[%s]" % (
        b"/".join(names),
        b"600 " * 20,
    )
    font = b"<</Type/Font/Subtype/Type3/FontBBox[0 0 0 0]/FontMatrix[.001 0 0 .001 0 0]/Name/N%d" + procedures
    fonts = [font.replace(b"N%d", b"N%d" % at) + entries + b">>" for at in range(60)]
    path = with_fonts(
        tmp_path / "long.pdf", fonts, {8: stream(zlib.compress(drawing), b"/Filter/FlateDecode")}
    )
    start = time.process_time()
    doc = doctwill.load(path)
    assert time.process_time() - start < 10
    assert any("no Unicode mapping" in w for w in doc.warnings)
