"""A letter of a second font stays in its word.

Fonts made for Western Europe have no letters for Czech, Slovak or Polish, so a
producer takes `ě`, `č` or `ą` from another font and places every piece of the
word by a text matrix of its own. The pieces touch, and the word is one word.
"""

import doctwill
import pytest


def write(path, objects):
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number, body in objects.items():
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start, size = len(out), max(objects) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for number in range(1, size):
        out += b"%010d 00000 n \n" % offsets[number]
    out += b"trailer\n<</Root 1 0 R/Size %d>>\nstartxref\n%d\n%%%%EOF\n" % (size, start)
    path.write_bytes(out)
    return path


# Helvetica.
FIRST = {**dict.fromkeys(b"adenopu", 556), **dict.fromkeys(b"csz", 500)}
FIRST |= {b"S"[0]: 667, b"i"[0]: 222, b"m"[0]: 833, b"r"[0]: 333, b"t"[0]: 278}
SECOND = {1: 556, 2: 500}  # ě and č


def width(font, text):
    table = FIRST if font == b"F1" else SECOND
    return sum(table[c] for c in text)


def shown(text):
    return b"<%s>" % text.hex().encode()


def ghostscript(pieces, size=12, tracking=0):
    """Each array ends with a move back: the width of its last glyph, or the
    tracking behind it."""
    x, out = 72.0, [b"%g Tc" % (tracking * size / 1000)]
    for font, text, gap in pieces:
        x += gap * size / 1000
        back = tracking or width(font, text[-1:])
        out.append(b"/%s %d Tf 1 0 0 1 %.3f 700 Tm" % (font, size, x))
        out.append(b"[%s%d]TJ" % (shown(text), back))
        x += (width(font, text) + tracking * (len(text) - 1)) * size / 1000
    return b"\n".join(out)


def distiller(pieces, size=12):
    """Fonts of size 1 under a matrix that holds the size."""
    x, face, out = 72.0, None, []
    for font, text, gap in pieces:
        x += gap * size / 1000
        if font != face:
            out.append(b"/%s 1 Tf" % font)
        face = font
        out.append(b"%d 0 0 %d %.3f 700 Tm %sTj" % (size, size, x, shown(text)))
        x += width(font, text) * size / 1000
    return b"\n".join(out)


def read(tmp_path, content):
    content = b"BT\n%s\nET" % content
    second = (
        b"<</Type/Font/Subtype/Type1/BaseFont/Second/FirstChar 1/LastChar 2/Widths[556 500]"
        b"/Encoding<</Type/Encoding/Differences[1/ecaron/ccaron]>>>>"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>",
        4: b"<</Length %d>>\nstream\n%s\nendstream" % (len(content), content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        6: second,
    }
    return " ".join(doctwill.load(str(write(tmp_path / "line.pdf", objects))).content.split())


F1, F2 = b"F1", b"F2"
WORDS = [
    (F1, b"Siete", 0),
    (F1, b"ozna", 278),
    (F2, b"\x02", 0),
    (F1, b"ene", 0),
    (F1, b"sn", 278),
    (F2, b"\x01", 0),
    (F1, b"mu", 0),
]


@pytest.mark.parametrize("producer", [ghostscript, distiller])
def test_letter_of_a_second_font_stays_in_its_word(tmp_path, producer):
    assert read(tmp_path, producer(WORDS)) == "Siete označene sněmu"


@pytest.mark.parametrize("producer", [ghostscript, distiller])
def test_gap_before_a_letter_of_a_second_font_stays_a_space(tmp_path, producer):
    pieces = [(F1, b"Siete", 0), (F1, b"sn", 278), (F2, b"\x02", 278), (F1, b"az", 0)]
    assert read(tmp_path, producer(pieces)) == "Siete sn čaz"


def test_matrix_before_the_font_leaves_the_gap(tmp_path):
    """The matrix moves on before the font changes: the gap is not the run's."""
    x = 72 + 12 * width(F1, b"Siete") / 1000
    y = x + 12 * (278 + width(F1, b"sn")) / 1000
    content = b"\n".join(
        [
            b"/F1 1 Tf 12 0 0 12 72 700 Tm %sTj" % shown(b"Siete"),
            b"12 0 0 12 %.3f 700 Tm %sTj" % (x + 12 * 0.278, shown(b"sn")),
            b"12 0 0 12 %.3f 700 Tm /F2 1 Tf %sTj" % (y + 12 * 0.278, shown(b"\x02")),
            b"12 0 0 12 %.3f 700 Tm /F1 1 Tf %sTj" % (y + 12 * 0.778, shown(b"az")),
        ]
    )
    assert read(tmp_path, content) == "Siete sn čaz"


def test_move_back_takes_the_tracking_behind_the_last_glyph(tmp_path):
    pieces = [(F1, b"Siete", 0), (F1, b"sn", 278), (F2, b"\x02", 278), (F1, b"az", 0)]
    assert read(tmp_path, ghostscript(pieces, tracking=100)) == "Siete sn čaz"
