"""Vowel signs and tone marks that a file draws by themselves. By their places they would follow the next letter."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import composite, page

SIZE = 14
RING = "ring"
"""The glyph of the ring in the Thai "ำ", which has no width and which Word calls a blank."""


class Face:
    """A font with a code for each glyph. A key that is no text stands for a glyph with another name."""

    def __init__(self, names=None):
        self.names = {RING: " ", **(names or {})}
        self.codes = {}
        self.widths = {}

    def code(self, key, width):
        code = self.codes.setdefault(key, len(self.codes) + 16)
        self.widths[code] = round(width * 1000)
        return b"%04x" % code

    def write(self, path, shown):
        rows = [b"%d beginbfchar" % len(self.codes)]
        for key, code in self.codes.items():
            name = self.names.get(key, key).encode("utf-16-be").hex().encode()
            rows.append(b"<%04x> <%s>" % (code, name))
        rows.append(b"endbfchar")
        widths = b"/W[" + b"".join(b"%d[%d]" % pair for pair in self.widths.items()) + b"]"
        font = composite(extra=b"/ToUnicode 7 0 R", descriptor=widths)
        return page(path, font, shown, {7: stream(to_unicode(b"\n".join(rows), width=2))})


def apart(glyphs, back=0.0, down=0.0, names=None):
    """Word gives each glyph a show of its own and moves the pen between them. A glyph with no width stands
    where its letter ends, `down` below the line, and the next letter begins `back` further left."""
    face = Face(names)
    shows, dx, low = [], 0.0, 0.0
    for key, width in glyphs:
        below = 0.0 if width else down * SIZE
        shows.append(b"%.2f %.2f TD <%s> Tj" % (dx, low - below, face.code(key, width)))
        dx, low = (width - (0 if width else back)) * SIZE, below
    return face, b"\n".join(shows)


def word(text, signs, width=0.5):
    return [(c, 0 if c in signs else width) for c in text]


def read(tmp_path, face, shown):
    """The text of the line, which stands below three lines in ordinary letters."""
    plain = b" ".join(b"/Plain 14 Tf (%s %d) Tj 0 -16 Td" % (b"A line of plain words", i) for i in range(3))
    doc = doctwill.load(face.write(tmp_path / "signs.pdf", plain + b" /Ink 14 Tf 0 -30 Td " + shown))
    return doc.content.strip().split("\n")[-1]


@pytest.mark.parametrize("down", [0, 0.05, -0.05])
@pytest.mark.parametrize("back", [0, 0.01, 0.045, 0.1])
@pytest.mark.parametrize(
    "text, signs",
    [
        ("จังหวัดภูมิ", "ัูิ"),
        ("ที่นี่ผู้ป่วย", "ีู่้"),
        ("ກຸ່ມນີ້", "ຸ່ີ້"),
        ("गुरुमेले", "ुे"),
        ("ភ្នំពេញ", "្ំ"),
        ("မြို့", "ို့"),
    ],
    ids=["Thai", "Thai, two signs", "Lao", "Devanagari", "Khmer", "Burmese"],
)
def test_a_sign_stays_on_its_letter(tmp_path, text, signs, back, down):
    assert read(tmp_path, *apart(word(text, signs), back, down)) == text


def test_a_letter_with_no_width_stays_in_its_word(tmp_path):
    """The lower part of a group of consonants is drawn below the letter before it."""
    glyphs = [("ক", 0.6), ("র্", 0.5), ("low", 0), ("ক", 0.6), ("ত", 0.5), ("low", 0), ("ো", 0.2)]
    assert read(tmp_path, *apart(glyphs, 0.08, names={"low": "ম"})) == "কর্মকতমো"


VOWELS = {
    "ทำงาน": [("ท", 0.5), (RING, 0), ("า", 0.3), ("ง", 0.5), ("า", 0.3), ("น", 0.5)],
    "ลำดับ": [("ล", 0.5), (RING, 0), ("ำ", 0.3), ("ด", 0.5), ("ั", 0), ("บ", 0.5)],
    "น้ำใจ": [("น", 0.5), (RING, 0), ("้", 0), ("า", 0.3), ("ใ", 0.3), ("จ", 0.5)],
    "ค่ำนี้": [("ค", 0.5), ("่", 0), (RING, 0), ("า", 0.3), ("น", 0.5), ("ี", 0), ("้", 0)],
}


@pytest.mark.parametrize("back", [0, 0.045])
@pytest.mark.parametrize("name", [" ", "\u0e4d"])
@pytest.mark.parametrize("text", VOWELS)
def test_the_ring_of_a_vowel_is_no_blank(tmp_path, text, name, back):
    assert read(tmp_path, *apart(VOWELS[text], back, names={RING: name})) == text


@pytest.mark.parametrize("name", [" ", "\u0e4d"])
@pytest.mark.parametrize("text", VOWELS)
def test_the_ring_in_one_string(tmp_path, text, name):
    face = Face({RING: name})
    codes = b"".join(face.code(*glyph) for glyph in VOWELS[text])
    assert read(tmp_path, face, b"<%s> Tj" % codes) == text


def test_no_word_begins_with_the_vowel(tmp_path):
    """The other blanks of the line stay, and so does one behind another vowel."""
    face = Face()
    glyphs = word("สวนป่ าไม้ ใหญ่ สระ า", "่้")
    codes = b"".join(face.code(c, 0.25 if c == " " else width) for c, width in glyphs)
    assert read(tmp_path, face, b"<%s> Tj" % codes) == "สวนป่าไม้ ใหญ่ สระ า"


def test_a_blank_with_no_width_before_another_letter_is_a_blank(tmp_path):
    glyphs = [*word("ไป", ""), (RING, 0), *word("บาน", "")]
    face = Face()
    codes = b"".join(face.code(*glyph) for glyph in glyphs)
    assert read(tmp_path, face, b"<%s> Tj" % codes) == "ไป บาน"


HALF = {"half": "ำ"}
"""A font that calls the glyph of the "า" by the name of the whole vowel."""


@pytest.mark.parametrize("name", [" ", "\u0e4d"])
def test_a_font_with_one_name_for_two_vowels(tmp_path, name):
    """The glyph of the "า" stands for itself and, behind a ring, for the end of an "ำ". Word gives it one name."""
    glyphs = [("ก", 0.5), ("half", 0.3), ("ร", 0.4), *VOWELS["ทำงาน"]]
    glyphs = [("half" if key == "า" else key, width) for key, width in glyphs]
    face = Face({RING: name, **HALF})
    codes = b"".join(face.code(*glyph) for glyph in glyphs)
    assert read(tmp_path, face, b"<%s> Tj" % codes) == "การทำงาน"


@pytest.mark.parametrize("text", ["ทำนำ", "ทำนา"], ids=["no ring in the font", "both names in the font"])
def test_the_name_of_a_vowel_is_right_in_other_fonts(tmp_path, text):
    face = Face()
    codes = b"".join(face.code(c, 0.3 if c in "าำ" else 0.5) for c in text)
    assert read(tmp_path, face, b"<%s> Tj" % codes) == text


@pytest.mark.parametrize(
    "shown",
    [
        "[<{letter}> 145 <{sign}> -144.5 <{next}>] TJ",
        "-2 Tc [<{letter}{sign}> -286 <{next}>] TJ",
        "-2 Tc [<{letter}>] TJ [<{sign}> -286 <{next}>] TJ",
    ],
    ids=["a move back", "character spacing", "character spacing, two arrays"],
)
@pytest.mark.parametrize("text", ["ਅੱਗ", "กุน", "मुर"])
def test_the_pen_goes_back_to_the_end_of_the_letter(tmp_path, text, shown):
    """The sign is drawn over its letter. The way from there to the end of the letter is no blank."""
    face = Face()
    letter, sign, behind = (face.code(c, w).decode() for c, w in zip(text, (0.5, 0, 0.5), strict=True))
    assert read(tmp_path, face, shown.format(letter=letter, sign=sign, next=behind).encode()) == text


@pytest.mark.parametrize("spacing, move", [(0, -300), (-0.7, -400), (-2, -600)])
def test_a_wider_move_behind_a_sign_is_a_blank(tmp_path, spacing, move):
    face = Face()
    codes = b"".join(face.code(c, 0 if c == "ु" else 0.5) for c in "मगु")
    shown = b"%g Tc [<%s> %d <%s>] TJ" % (spacing, codes, move, codes)
    assert read(tmp_path, face, shown) == "मगु मगु"


@pytest.mark.parametrize("digit", ["1", "۲"])
def test_a_sign_over_a_number_in_a_right_to_left_line(tmp_path, digit):
    """The sign that ends a verse is drawn over its number when the brackets are painted. They keep facing the number."""
    face = Face()
    number, sign, word = (
        b"".join(face.code(c, 0 if c == "\u06da" else 0.5) for c in text)
        for text in (f"({digit})", "\u06da", " " + "שלום"[::-1])
    )
    shown = b"[<%s> 750 <%s> -750 <%s>] TJ" % (number, sign, word)
    assert read(tmp_path, face, shown) == f"שלום ({digit})\u06da"
