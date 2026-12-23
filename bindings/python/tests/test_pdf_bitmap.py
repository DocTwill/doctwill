"""Generated Type 3 procedures with and without the TeX font convention."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import page


def sample(tmp_path, slots, shown, *, prefix=b"a", constant=False, shared=False):
    codes = sorted(set(slots))
    names = range(256) if shared else codes
    diffs = b" ".join(b"%d /%s%d" % (n, prefix, n) for n in names)
    procedures = b" ".join(b"/%s%d 7 0 R" % (prefix, n) for n in codes)
    widths = [600 if constant else 480 + n for n in range(256)]
    font = (
        b"/Subtype/Type3/FontBBox[0 0 800 900]/FontMatrix[.001 0 0 .001 0 0]"
        b"/CharProcs<<%s>>/Encoding<</Differences[%s]>>/FirstChar 0/LastChar 255/Widths[%s]/Resources<<>>"
    ) % (procedures, diffs, b" ".join(str(n).encode() for n in widths))
    ink = stream(b"600 0 d0 10 10 50 550 re f")
    path = page(tmp_path / "type.pdf", font, b"<%s> Tj" % shown.hex().encode(), {7: ink})
    return doctwill.load(path)


TEXT = b"aeinorst,.NT2\x0b\x0c\x0d\x0e\x0f"


def test_tex_bitmap_encoding_uses_text_slots_only(tmp_path):
    doc = sample(tmp_path, TEXT + b"$\x60'", b"N\x0cne2$\x60T'")
    assert doc.content.strip() == "Nfine2 ‘T’"
    assert any("substitute" in w for w in doc.warnings)
    assert any("1 glyph " in w for w in doc.warnings)


@pytest.mark.parametrize(
    "slots, opts",
    [
        (TEXT + b" ", {}),
        (TEXT, {"prefix": b"g"}),
        (TEXT.replace(b",", b""), {}),
        (TEXT.replace(b".", b""), {}),
        (TEXT.replace(b"t", b"u"), {}),
        (b"abcdeghi", {"shared": True}),
        (b"NT2", {}),
    ],
)
def test_numbered_shapes_do_not_establish_a_text_encoding(tmp_path, slots, opts):
    doc = sample(tmp_path, slots, slots[:3], **opts)
    assert not doc.content
    assert any("no Unicode" in w for w in doc.warnings)


@pytest.mark.parametrize("extra, constant", [(b"\x1f", False), (b"\x80", False), (b"", True)])
def test_a_typewriter_or_t1_mapping_has_no_ot1_ligatures(tmp_path, extra, constant):
    doc = sample(tmp_path, TEXT + extra, b"T\x0f", constant=constant)
    assert doc.content.strip() == "T"
    assert any("1 glyph " in w for w in doc.warnings)


def alphabet():
    widths = {n: 420 + n for n in b"aeinorst,.fZl"}
    widths.update({28: 525, 29: 525, 224: widths[97], 232: widths[101], 233: widths[101]})
    return widths


def numbered_font(widths, *, ref=7, omit=(), malformed=False, dvips=False):
    def name(c):
        if dvips:
            group, digit = divmod(c, 36)
            return bytes([65 + group, b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"[digit]])
        return b"a%d" % c

    first, last = min(widths), max(widths)
    names = b" ".join(b"%d /%s" % (c, name(c)) for c in sorted(widths, reverse=True))
    offset = 10 if ref == 7 else 310
    procs = b" ".join(b"/%s %d 0 R" % (name(c), c + offset) for c in widths if c not in omit)
    objects = {
        c + offset: stream(f"{w} 0 d0 10 10 50 550 re f".encode()) for c, w in widths.items() if c not in omit
    }
    advances = [str(widths.get(c, 0)).encode() for c in range(first, last + 1)]
    if malformed:
        advances.insert(1, b"null")
    font = (
        b"/Subtype/Type3/FontBBox[0 0 800 900]/FontMatrix[.001 0 0 .001 0 0]"
        b"/CharProcs<<%s>>/Encoding<</Differences[%s]>>/FirstChar %d/LastChar %d/Widths %d 0 R/Resources<<>>"
    ) % (procs, names, first, last, ref)
    return font, objects | {ref: b"[" + b" ".join(advances) + b"]"}


@pytest.mark.parametrize(
    "shown, expected",
    [
        (b"\x10Z\x1b-\x1c-\x1d-\x1e-\x1f\x11", "“Zff-fi-fl-ffi-ffl”"),
        (b"\x13\xd7\xf7\x15\xff\x16\x19\x14", "«Œœ–ß—ı»"),
        (b"\x80\x81\xa3\xa4\xaa\xba\xdf\xef", "ĂĄčďłžSSï"),
        (b"\xe0\xe8\xe9\xea\xeb\xfc", "àèéêëü"),
    ],
)
def test_cork_letters_ligatures_and_punctuation(tmp_path, shown, expected):
    widths = alphabet()
    for c in shown:
        widths.setdefault(c, 520)
    widths.update({16: 352, 17: 352, 234: widths[101], 235: widths[101]})
    font, objects = numbered_font(widths)
    doc = doctwill.load(page(tmp_path / "cork.pdf", font, b"<%s> Tj" % shown.hex().encode(), objects))
    assert doc.content.strip() == expected
    assert any("substitute" in w for w in doc.warnings)
    assert not any("no Unicode" in w for w in doc.warnings)


def test_latin_accents_do_not_choose_between_qx_and_cork(tmp_path):
    # QX has the same high accents but puts oslash and AE at 28 and 29.
    font, objects = numbered_font(alphabet() | {28: 500, 29: 900, 247: 570})
    doc = doctwill.load(page(tmp_path / "qx.pdf", font, b"<e0e8e91c1df7> Tj", objects))
    assert doc.content.strip() == "àèé"
    assert any("3 glyphs " in w for w in doc.warnings)


def test_cork_keeps_explicit_unicode_and_omits_unused_codes(tmp_path):
    # D0 can mean either capital eth or D with stroke.
    font, objects = numbered_font(alphabet() | {30: 0, 31: 790, 208: 650}, omit={31})
    objects[8] = stream(to_unicode(b"1 beginbfchar\n<1C> <03A9>\nendbfchar"))
    path = page(tmp_path / "override.pdf", font + b"/ToUnicode 8 0 R", b"<1ce91e1fd0> Tj", objects)
    doc = doctwill.load(path)
    assert doc.content.strip() == "Ωé"
    assert any("3 glyphs " in w for w in doc.warnings)


@pytest.mark.parametrize(
    "changes, opts",
    [
        ({224: 0}, {}),  # Only forms of e, also compatible with Greek epsilon.
        ({232: 0}, {}),  # No second mark on any base.
        ({224: 517.000001}, {}),  # Different even if both round to the same f32.
        ({232: 530, 233: 530}, {}),  # Cyrillic и, й with the width of n.
        ({232: 531, 233: 531}, {}),  # Vietnamese o accents.
        # Even matches across distinct advances can fit a second alphabet.
        ({110: 521}, {}),  # T2, n has the width of codes E8 and E9.
        ({105: 517, 111: 521}, {}),  # T5, E0 matches i and E8, E9 match o.
        ({97: 521, 224: 521, 117: 495, 249: 495}, {}),  # LGR, E0 and E8 match epsilon.
        ({233: 522, 234: 521}, {}),  # One contradictory accent.
        (dict.fromkeys(alphabet(), 550), {}),
        ({}, {"omit": {224}}),  # Differences and widths alone cannot prove an accent.
        ({}, {"malformed": True}),
    ],
)
def test_cork_evidence_is_local_and_requires_all_pairs(tmp_path, changes, opts):
    good, objects = numbered_font(alphabet())
    other, other_objects = numbered_font(alphabet() | changes, ref=8, **opts)
    # Both fonts share a page but have independent widths and CharProcs.
    objects.update(other_objects)
    objects[6] = b"<</Type/Font" + other + b">>"
    shown = b"<5ae9> Tj 0 -40 Td /Plain 14 Tf <5ae9> Tj"
    doc = doctwill.load(page(tmp_path / "mixed.pdf", good, shown, objects))
    assert doc.content.split() == ["Zé", "Z"]
    assert any("1 glyph " in w for w in doc.warnings)


def ot1_widths():
    widths = {n: 510 for n in b'aeinorst,.fcplg1234"\\{|$'}
    widths.update({102: 320, 105: 280, 108: 280, 123: 510, 124: 1020})
    widths.update({11: 600, 12: 562, 13: 562, 14: 842, 15: 842})
    return widths


@pytest.mark.parametrize(
    "changes, pixels",
    [
        ({}, False),
        # Italic fi is narrower than fl. Only ffl adds ff - f to fl directly.
        ({102: 347, 105: 347, 108: 287, 11: 694, 12: 627, 13: 651, 14: 986, 15: 998}, False),
        # An integer-pixel bitmap subset can be missing the ffl procedure.
        ({102: 26, 105: 23, 108: 23, 11: 49, 12: 46, 13: 46, 14: 70, 124: 83}, True),
    ],
)
def test_ot1_ranges_and_quotes(tmp_path, changes, pixels):
    widths = ot1_widths()
    if pixels:
        widths = dict.fromkeys(widths, 42)
        del widths[15]
    font, objects = numbered_font(widths | changes)
    if pixels:
        font = font.replace(b".001", b".012")
    shown = b"[<7061676573> -333 <31327b3334>] TJ 0 -30 Td <5c6f0e6365227c67> Tj"
    doc = doctwill.load(page(tmp_path / "ranges.pdf", font, shown, objects))
    assert doc.content.split() == ["pages", "12–34", "“office”—g"]
    assert any("substitute" in w for w in doc.warnings)
    assert not any("no Unicode" in w for w in doc.warnings)


@pytest.mark.parametrize("dvips", [False, True])
def test_ot1_letter_slots_can_coexist_with_ligatures(tmp_path, dvips):
    widths = ot1_widths() | {16: 280, 25: 518, 26: 720, 27: 760, 28: 510, 29: 915, 30: 990, 31: 750}
    font, objects = numbered_font(widths, dvips=dvips)
    shown = b"<10191a1b1c1d1e1f> Tj 0 -30 Td <6f0e636524> Tj"
    doc = doctwill.load(page(tmp_path / "letters.pdf", font, shown, objects))
    assert doc.content.split() == ["ıßæœøÆŒØ", "office"]
    assert any("1 glyph " in w for w in doc.warnings)  # Dollar or sterling.


@pytest.mark.parametrize("mixed", [False, True])
def test_dvips_needs_consistent_names_and_widths_and_respects_unicode(tmp_path, mixed):
    widths = ot1_widths()
    font, objects = numbered_font(widths, dvips=True)
    # An explicit mapping for slot 14 takes precedence over its name /AE.
    objects[9] = stream(to_unicode(b"1 beginbfchar\n<0e> <03a8>\nendbfchar"))
    font += b"/ToUnicode 9 0 R"
    other, more = numbered_font(widths if mixed else widths | {14: 607}, ref=8, dvips=True)
    if mixed:
        other = other.replace(b"/DF", b"/a123")
    objects.update(more)
    objects[6] = b"<</Type/Font" + other + b">>"
    shown = b"<0e31327b3334> Tj 0 -40 Td /Plain 14 Tf <31327b3334> Tj"
    doc = doctwill.load(page(tmp_path / "dvips.pdf", font, shown, objects))
    assert doc.content.strip() == "Ψ12–34"
    assert any("5 glyphs " in w for w in doc.warnings)


@pytest.mark.parametrize(
    "changes, opts",
    [
        ({11: 440, 12: 280, 13: 280, 14: 440, 15: 440}, {}),  # Cork accents and quotes.
        ({11: 560, 12: 560, 13: 320, 14: 320, 15: 515}, {}),  # Small caps, arrows and signs.
        (dict.fromkeys(ot1_widths(), 525), {}),  # Typewriter.
        ({14: 909, 15: 909}, {}),  # Both triples have an unrelated advance.
        ({14: 0, 15: 0}, {}),  # No evidence from either triple.
        ({123: 390}, {}),  # A narrower brace.
        ({124: 510}, {}),  # A bar.
        ({92: 270}, {}),  # Quotation widths disagree.
        ({16: 492}, {}),  # Dotless i conflicts with i.
        ({233: 510}, {}),  # An eight-bit font.
        ({}, {"omit": {12}}),  # Shared Differences and widths are insufficient.
        ({}, {"malformed": True}),
    ],
)
def test_ot1_requires_positive_evidence_in_each_font(tmp_path, changes, opts):
    good, objects = numbered_font(ot1_widths())
    other, more = numbered_font(ot1_widths() | changes, ref=8, **opts)
    objects.update(more)
    objects[6] = b"<</Type/Font" + other + b">>"
    shown = b"<31327b3334> Tj 0 -40 Td /Plain 14 Tf <31327b3334> Tj"
    doc = doctwill.load(page(tmp_path / "contrast.pdf", good, shown, objects))
    assert doc.content.split() == ["12–34", "12", "34"]
    assert any("1 glyph " in w for w in doc.warnings)


LETTERS = {ord(c): 500 + 3 * n for n, c in enumerate("abcdefghilnorstuxy")} | {
    ord("f"): 306,
    ord("i"): 278,
    ord("l"): 278,
}
JOINED = {0x0B: 583, 0x0C: 556, 0x0D: 556, 0x0E: 833}


def named(widths, shown, tmp_path, *, moved=b"", written=False):
    """Load a page in a font as old versions of dvips write it: /a, /3 and /, name the slots a, 3 and the comma.

    The slots in `moved` have the first codes of the font. With `written` a control character stands
    as the three characters #0C in its name.
    """
    code = {slot: moved.index(slot) if slot in moved else slot for slot in widths}
    name = {s: bytes([s]) if chr(s).isalnum() or s in b",.:;" else b"#%02X" % s for s in widths}
    if written:
        name |= {s: b"#23%02X" % s for s in widths if s < 32}
    advance = {code[s]: w for s, w in widths.items()}
    font = (
        b"/Subtype/Type3/FontBBox[0 0 800 900]/FontMatrix[.001 0 0 .001 0 0]/CharProcs<<%s>>"
        b"/Encoding<</Differences[%s]>>/FirstChar 0/LastChar 127/Widths[%s]/Resources<<>>"
    ) % (
        b" ".join(b"/%s 7 0 R" % name[s] for s in widths),
        b" ".join(b"%d /%s" % (code[s], name[s]) for s in widths),
        b" ".join(b"%d" % advance.get(c, 0) for c in range(128)),
    )
    words = (bytes(code[s] for s in word) for word in shown.split(b" "))
    content = b"[" + b" -333 ".join(b"<%s>" % word.hex().encode() for word in words) + b"] TJ"
    ink = stream(b"600 0 d0 10 10 50 550 re f")
    return doctwill.load(page(tmp_path / "named.pdf", font, content, {7: ink}))


DIGITS = dict.fromkeys(b"0123456789", 500)
MARKS = {
    ord(c): w
    for c, w in {
        ",": 278,
        ".": 278,
        ":": 278,
        "(": 389,
        ")": 389,
        "-": 333,
        "'": 278,
        '"': 500,
        "\\": 500,
    }.items()
}


@pytest.mark.parametrize(
    "opts",
    [{}, {"written": True}, {"moved": b"\x0c\x0b(),.13"}],
    ids=["slots", "written", "moved"],
)
def test_the_character_of_its_slot_names_a_sign(tmp_path, opts):
    widths = LETTERS | JOINED | DIGITS | MARKS
    doc = named(widths, b"\x0cnd o\x0b (13 \\ends\", 20.5): it's x-ray", tmp_path, **opts)
    assert doc.content.strip() == "find off (13 “ends”, 20.5): it’s x-ray", doc.content
    assert not any("no Unicode" in w for w in doc.warnings), doc.warnings


def test_a_font_of_digits_alone_needs_them_in_their_own_places(tmp_path):
    assert named(DIGITS, b"1999", tmp_path).content.strip() == "1999"
    # Here the names are the numbers of the glyphs.
    assert not named(DIGITS, b"1999", tmp_path, moved=b"0123456789").content


@pytest.mark.parametrize(
    ("widths", "shown", "expected"),
    [
        # The letters of formulas have a point and a comma in the places of the colon and the semicolon.
        (LETTERS | {ord(":"): 278, ord(";"): 278}, b"x:y;", "xy"),
        # A typewriter has arrows in the places of the joined letters.
        (dict.fromkeys([*LETTERS, *DIGITS, *MARKS, *JOINED], 525), b'a\x0cb,"', "ab,"),
        # Numbers of glyphs in the hexadecimal system.
        ({ord(c): 500 for c in "123456789ABCDEF"}, b"129", ""),
    ],
    ids=["formula", "typewriter", "numbers"],
)
def test_other_fonts_that_name_slots_keep_their_unknown_signs(tmp_path, widths, shown, expected):
    moved = b"0123456789ABCDEF" if not expected else b""
    doc = named(widths, shown, tmp_path, moved=moved)
    assert doc.content.replace(" ", "").strip() == expected, doc.content
    assert any("no Unicode" in w for w in doc.warnings), doc.warnings
