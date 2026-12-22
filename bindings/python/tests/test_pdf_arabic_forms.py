"""Shaped Arabic in a composite font whose text map gives base letters only.

Layout programs such as InDesign paint Arabic glyph by glyph in visual order.
Each letter takes the form that its neighbours ask for, and ToUnicode maps
every form back to the base letter. The codes then change with the joining
context of each letter, which only text shaped in visual order shows.
"""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import composite, page

RIGHT_ONLY = set("آأؤإاةدذرزو")


def joins(c):
    return ("\u0622" <= c <= "\u063a" or "\u0641" <= c <= "\u064a") and c != "ء"


def dual(c):
    return joins(c) and c not in RIGHT_ONLY


class Face:
    """One code per letter and form, as a subset font keeps its glyphs."""

    def __init__(self, shaped=True):
        self.shaped = shaped
        self.codes = {" ": 3}

    def code(self, key):
        return self.codes.setdefault(key, len(self.codes) + 16)

    def word(self, word):
        """The codes of one word or number in reading order."""
        out = []
        for i, c in enumerate(word):
            before = i > 0 and dual(word[i - 1]) and joins(c)
            after = i + 1 < len(word) and dual(c) and joins(word[i + 1])
            out.append(self.code((c, before, after) if self.shaped and joins(c) else c))
        return out

    def visual(self, line):
        """Words right to left, letters right to left, numbers left to right."""
        out = []
        for i, token in enumerate(reversed(line.split(" "))):
            if i:
                out.append(self.code(" "))
            codes = self.word(token)
            out.extend(codes if token.isdigit() else reversed(codes))
        return out

    def logical(self, line):
        out = []
        for i, token in enumerate(line.split(" ")):
            if i:
                out.append(self.code(" "))
            out.extend(self.word(token))
        return out

    def cmap(self):
        letter = lambda key: key[0] if isinstance(key, tuple) else key
        rows = [b"%d beginbfchar" % len(self.codes)]
        for key, code in self.codes.items():
            rows.append(b"<%04x> <%s>" % (code, letter(key).encode("utf-16-be").hex().encode()))
        rows.append(b"endbfchar")
        return stream(to_unicode(b"\n".join(rows), width=2))


def hexed(codes):
    return b"<" + b"".join(b"%04x" % c for c in codes) + b">"


def kerned(codes):
    """A TJ array as InDesign writes it: small kerning, wider word spaces."""
    parts, word = [], []
    for c in codes:
        if c == 3:
            parts += [hexed(word), b"-3", hexed([3]), b"-74"] if word else [hexed([3])]
            word = []
        else:
            word.append(c)
    parts.append(hexed(word))
    return b"[" + b" ".join(parts) + b"] TJ"


def read(tmp_path, face, shown):
    path = page(tmp_path / "forms.pdf", composite(extra=b"/ToUnicode 7 0 R"), shown, {7: face.cmap()})
    content = doctwill.load(path).content.translate(dict.fromkeys(range(0x2066, 0x206A)))
    return " ".join(content.split())


def words(tmp_path, face, shown):
    """The words of the page, without the marks of a heading."""
    return read(tmp_path, face, shown).replace("#", "").split()


# Lam stands twice between two joining letters and three times after an alef.
LINE = "يعلم الطالب في المكتبة مع المعلم"


def test_codes_that_follow_the_joining_context_prove_visual_order(tmp_path):
    face = Face()
    assert read(tmp_path, face, kerned(face.visual(LINE))) == LINE


def test_numbers_keep_their_digits_inside_a_shaped_line(tmp_path):
    face = Face()
    line = "يعلم الطالب 581 في المكتبة مع المعلم"
    assert read(tmp_path, face, kerned(face.visual(line))) == line


def test_a_short_run_takes_the_evidence_of_its_face_on_the_page(tmp_path):
    face = Face()
    shown = kerned(face.visual(LINE)) + b" 0 -20 Td " + kerned(face.visual("كتب"))
    assert read(tmp_path, face, shown) == LINE + " كتب"


def test_a_headline_in_a_size_of_its_own_takes_the_evidence_of_the_page(tmp_path):
    face = Face()
    shown = kerned(face.visual(LINE)) + b" /Ink 30 Tf 0 -60 Td " + kerned(face.visual("كتب الشهر"))
    assert words(tmp_path, face, shown) == (LINE + " كتب الشهر").split()


def test_a_line_that_another_program_wrote_tells_by_its_spelling(tmp_path):
    """Its letters stand on the page from left to right as they are read: only the end of a word is a teh marbuta."""
    face, plain = Face(), Face(shaped=False)
    plain.codes = face.codes
    shown = kerned(face.visual(LINE)) + b" /Ink 9 Tf 0 -60 Td " + kerned(plain.logical("نسخة تجريبية"))
    assert words(tmp_path, face, shown) == (LINE + " نسخة تجريبية").split()


@pytest.mark.parametrize("subtype", [b"TrueType", b"Type1"])
def test_the_kind_of_its_font_file_does_not_keep_a_headline_from_the_page(tmp_path, subtype):
    """A subset font whose file gives a name to each glyph, as a newspaper sets its headlines."""
    letters = "كتبرهشل ا"
    shown = "الشهر كتاب"
    codes = bytes(65 + letters.index(c) for c in reversed(shown))
    rows = b"".join(b"<%02X><%04X>" % (65 + i, ord(c)) for i, c in enumerate(letters))
    cmap = to_unicode(b"%d beginbfchar" % len(letters) + rows + b"endbfchar")
    names = b"/behfinalarabic/tehmedialarabic/kafinitialarabic"
    headline = b"<</Type/Font/Subtype/%s/BaseFont/Olive/FirstChar 65/LastChar %d/Widths[%s]" % (
        subtype,
        64 + len(letters),
        b"570 " * len(letters),
    )
    headline += b"/Encoding<</Differences[65%s]>>/ToUnicode 8 0 R>>" % names
    face = Face()
    text = kerned(face.visual(LINE)) + b" /Plain 30 Tf 0 -60 Td (" + codes + b") Tj"
    more = {6: headline, 7: face.cmap(), 8: stream(cmap)}
    path = page(tmp_path / "headline.pdf", composite(extra=b"/ToUnicode 7 0 R"), text, more)
    assert doctwill.load(path).content.replace("#", "").split() == (LINE + " " + shown).split()


def test_a_kerned_pair_does_not_hide_the_order_of_a_short_word(tmp_path):
    """Of the two steps in this word one stands still, because the reh lies under the alef."""
    face = Face()
    seen, alef, reh = face.visual("رأس")
    word = b"[" + hexed([seen, alef]) + b" 600 " + hexed([reh]) + b"] TJ"
    assert read(tmp_path, face, kerned(face.visual(LINE)) + b" 0 -20 Td " + word) == LINE + " رأس"


@pytest.mark.parametrize("glyphs", [["ك", "تّ", "ب"], ["ك", "تَ", "ب"], ["ك", "ت", "ب", "تُ", "ه"]])
def test_a_letter_and_its_sign_in_one_glyph_wait_with_their_word(tmp_path, glyphs):
    face = Face()
    codes = [face.code((glyph,)) for glyph in reversed(glyphs)]
    shown = kerned(face.visual(LINE)) + b" 0 -20 Td " + hexed(codes) + b" Tj"
    assert read(tmp_path, face, shown) == LINE + " " + "".join(glyphs)


def test_a_sign_of_its_own_waits_with_its_letter(tmp_path):
    """It is painted at the left edge of its letter, before the letter itself."""
    face = Face()
    beh, teh, kaf = face.visual("كتب")
    sign = face.code("\u064e")
    font = composite(extra=b"/ToUnicode 7 0 R", descriptor=b"/W[%d[0]]" % sign)
    shown = kerned(face.visual(LINE)) + b" 0 -20 Td " + hexed([beh, sign, teh, kaf]) + b" Tj"
    path = page(tmp_path / "sign.pdf", font, shown, {7: face.cmap()})
    assert " ".join(doctwill.load(path).content.split()) == LINE + " كتَب"


@pytest.mark.parametrize("sign", ["", "\u064e"], ids=["plain", "vowel sign"])
def test_a_lam_alef_that_the_file_spells_out_does_not_hold_back_its_line(tmp_path, sign):
    """InDesign gives the text of such a glyph beside it, inside the painted line."""
    face = Face()
    line = "درَس الطالب السلام في المكتبة".replace("\u064e", sign)
    codes = face.visual(line)
    ligature = codes.index(face.code(("ا", True, False)))
    before, after = codes[:ligature], codes[ligature + 2 :]
    shown = kerned(face.visual(LINE)) + b" 0 -20 Td " + kerned(before)
    shown += b" /Span<</ActualText<FEFF06440627>>> BDC " + hexed([face.code("ﻼ")]) + b" Tj EMC "
    shown += kerned(after)
    font = composite(extra=b"/ToUnicode 7 0 R", descriptor=b"/W[%d[0]]" % face.code("\u064e"))
    path = page(tmp_path / "span.pdf", font, shown, {7: face.cmap()})
    assert " ".join(doctwill.load(path).content.split()) == LINE + " " + line


def test_pieces_cut_at_kashidas_are_read_in_order(tmp_path):
    # InDesign paints the stretched joint of a word as a show of its own and
    # places each piece with Td from the start of the line.
    face = Face()
    word = face.visual("المســحوب")
    first, kashidas, last = word[:3], word[3:5], word[5:]
    advance = lambda n: b"%.1f 0 Td " % (n * 0.6 * 14)
    shown = (
        kerned(face.visual(LINE))
        + b" 0 -20 Td "
        + kerned(first)
        + b" "
        + advance(3)
        + hexed(kashidas)
        + b" Tj "
        + advance(2)
        + kerned(last)
    )
    assert read(tmp_path, face, shown) == LINE + " المســحوب"


def test_overlapping_kashidas_do_not_hide_the_order_of_the_letters(tmp_path):
    # A justified line lengthens a joint with kashida glyphs drawn over each
    # other: the TJ number moves the second one back behind the first.
    face = Face()
    word = face.visual("المســحوب")
    kashida = b"[" + hexed(word[:4]) + b" 700 " + hexed(word[4:]) + b"] TJ"
    shown = kerned(face.visual(LINE)) + b" 0 -20 Td " + kashida
    assert read(tmp_path, face, shown) == LINE + " المســحوب"


@pytest.mark.parametrize(
    "line", ["دراسة ميدانية في محافظة", "قرار اللجنة", "إدارة الأسرار والأخبار في الدار"]
)
@pytest.mark.parametrize("back", [600, 650, 800])
def test_a_reh_drawn_under_its_alef_does_not_hide_the_order(tmp_path, line, back):
    # Word sets a reh so far to the left that it starts where the alef after
    # it starts, or before it. The other letters show the way of the line.
    face = Face()
    shown = kerned(face.visual(LINE)) + b" 0 -20 Td [<"
    codes = face.visual(line)
    letter = {code: key[0] for key, code in face.codes.items()}
    for before, code in zip([3, *codes], codes):
        kerning = letter[before] + letter[code] == "ار"
        shown += (b"> %d <" % back if kerning else b"") + b"%04x" % code
    assert read(tmp_path, face, shown + b">] TJ") == LINE + " " + line


@pytest.mark.parametrize("shaped", [False, True], ids=["one code per letter", "shaped forms"])
def test_text_painted_in_reading_order_stays_as_it_is(tmp_path, shaped):
    # A program that writes the logical text into the string gives no
    # evidence: one code per letter, or forms that do not follow the glyph on
    # the right. Its order is kept.
    face = Face(shaped=shaped)
    assert read(tmp_path, face, kerned(face.logical(LINE))) == LINE


GLYPH, KERNS = 14 * 0.6, 14 * (3 + 74) / 1000  # as kerned() writes a line
LINE_WITH_TANWEEN = "يعلم الطالب جميعا في المكتبة مع المعلم"


def left_edge(face, line, word):
    """Where the glyph that ends a word in reading order starts on the page."""
    x = 40.0
    for token in reversed(line.split(" ")):
        if token == word:
            return x
        x += GLYPH * (len(face.word(token)) + 1) + KERNS


@pytest.mark.parametrize(
    "mark, word, shift, expected",
    [
        # Drawn over the alef that ends the word, origin inside it.
        ("\u064b", "جميعا", 1.0, "يعلم الطالب جميعاً في المكتبة مع المعلم"),
        # The same tanween set before the alef, in the blank that parts the
        # word from the next one, as a layout program sets it.
        ("\u064b", "جميعا", -1.25, "يعلم الطالب جميعاً في المكتبة مع المعلم"),
        # A mark just past the end of the letter on its left stays with it.
        ("\u064e", "جميعا", -GLYPH - KERNS + 0.05, "يعلم الطالب جميعا فَي المكتبة مع المعلم"),
    ],
    ids=["inside its alef", "in the blank before its alef", "next to the letter on its left"],
)
def test_a_mark_drawn_on_its_own_stays_with_its_letter(tmp_path, mark, word, shift, expected):
    face = Face()
    code = face.code(mark)
    x = left_edge(face, LINE_WITH_TANWEEN, word) + shift
    shown = kerned(face.visual(LINE_WITH_TANWEEN))
    shown += b" ET BT /Ink 14 Tf 1 0 0 1 %.2f 380.8 Tm %s Tj" % (x, hexed([code]))
    font = composite(extra=b"/ToUnicode 7 0 R", descriptor=b"/W[%d[0]]" % code)
    path = page(tmp_path / "mark.pdf", font, shown, {7: face.cmap()})
    content = doctwill.load(path).content.translate(dict.fromkeys(range(0x2066, 0x206A)))
    assert " ".join(content.split()) == expected


def test_a_mark_on_a_dotted_circle_stays_there(tmp_path):
    """A grammar shows the vowel signs on a circle of their own (U+25CC)."""
    line = LINE_WITH_TANWEEN.replace(" مع ", " ◌ مع ")
    face = Face()
    code = face.code("\u064e")
    shown = kerned(face.visual(line))
    x = left_edge(face, line, "◌") + 1
    shown += b" ET BT /Ink 14 Tf 1 0 0 1 %.2f 380.8 Tm %s Tj" % (x, hexed([code]))
    font = composite(extra=b"/ToUnicode 7 0 R", descriptor=b"/W[%d[0]]" % code)
    path = page(tmp_path / "circle.pdf", font, shown, {7: face.cmap()})
    content = doctwill.load(path).content.translate(dict.fromkeys(range(0x2066, 0x206A)))
    assert " ".join(content.split()) == line.replace("◌", "◌\u064e")
