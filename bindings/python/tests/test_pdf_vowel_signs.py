"""Vowel signs and tone marks that a file draws by themselves. By their places they would follow the next letter."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import composite, page

SIZE = 14


class Face:
    """A font with a code for each glyph. A key that is no text stands for a glyph with another name."""

    def __init__(self, names=None):
        self.names = names or {}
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
