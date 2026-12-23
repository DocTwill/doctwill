"""Codes of a bare CFF program whose own widths prove them ASCII.

A Type1C program names its glyphs through its charset; without the charset
operator the names are only the predefined ISOAdobe default. A writer that
lists a custom encoding of its own in the order of its codes, and leaves the
charset out, makes those default names say `five` for the glyph shown for `A`.
Where the font dictionary gives no encoding and no ToUnicode map, the widths it
lists are the file's other word on the glyphs: they prove ASCII when narrow
letters, wide letters and digits fit the codes of those letters and do not fit
the codes the default names give them. Otherwise the names stay.
"""

import doctwill
import pytest
from test_pdf_actual_text import write

PLAIN = "Mind my jolly Wall, 2024."
# The names of SIDs 1 to 95 (ISOAdobe), as characters.
ISOADOBE = ' !"#$%&\u2019()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_\u2018abcdefghijklmnopqrstuvwxyz{|}~'
# Widths of a made-up Latin text face, in thousandths of an em.
LATIN = {
    " ": 260,
    ",": 250,
    ".": 250,
    "'": 200,
    "s": 420,
    "t": 300,
    "I": 300,
    "M": 860,
    "W": 920,
    "a": 480,
    "d": 540,
    "i": 250,
    "j": 250,
    "l": 250,
    "m": 820,
    "n": 540,
    "o": 520,
    "y": 480,
}
LATIN.update({digit: 500 for digit in "0123456789"})

# The outline of a glyph, half as wide as the font is high: a move and three lines.
LETTER = bytes([139, 139, 21, 248, 136, 139, 139, 249, 80, 252, 136, 139, 5, 14])


def number(value):
    """A DICT operand in its five-byte form, so that offsets keep their size."""
    return bytes([29]) + value.to_bytes(4, "big", signed=True)


def index(items):
    if not items:
        return b"\x00\x00"
    offsets = [1]
    for item in items:
        offsets.append(offsets[-1] + len(item))
    size = 2 if offsets[-1] < 1 << 16 else 4
    return (
        len(items).to_bytes(2, "big")
        + bytes([size])
        + b"".join(o.to_bytes(size, "big") for o in offsets)
        + b"".join(items)
    )


def program(codes, *, charset=False):
    """A CFF program whose glyph n (from 1) is shown for codes[n - 1], with a
    custom encoding of format 0 and, if `charset`, the charset that names each
    glyph by the standard name of its code."""
    glyphs = index([b"\x0e"] + [LETTER] * len(codes))
    private = bytes([139, 20])

    def top(encoding, charstrings, private_at, charset_at):
        body = number(encoding) + b"\x10" + number(charstrings) + b"\x11"
        body += number(len(private)) + number(private_at) + b"\x12"
        if charset_at is not None:
            body += number(charset_at) + b"\x0f"
        return index([body])

    head = b"\x01\x00\x04\x02" + index([b"Made"])
    size = len(top(0, 0, 0, 0 if charset else None))
    encoding_at = len(head) + size + 4
    encoding = bytes([0, len(codes)]) + bytes(codes)
    sids = b"".join((code - 0x1F).to_bytes(2, "big") for code in codes)
    names = b"\x00" + sids if charset else b""
    charset_at = encoding_at + len(encoding) if charset else None
    glyphs_at = encoding_at + len(encoding) + len(names)
    private_at = glyphs_at + len(glyphs)
    return (
        head
        + top(encoding_at, glyphs_at, private_at, charset_at)
        + b"\x00\x00\x00\x00"
        + encoding
        + names
        + glyphs
        + private
    )


def page(tmp_path, text, *, codes=None, widths=None, charset=False, first=32, whole=False):
    """`text` shown in a simple Type1C face without /Encoding and /ToUnicode."""
    shown = text.encode("latin-1")
    codes = sorted(set(shown)) if codes is None else codes
    if widths is None:
        widths = b"[%s]" % b" ".join(b"%d" % LATIN.get(chr(c), 500) for c in range(first, 127))
    data = program(codes, charset=charset)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 300]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: b"<</Length %d>>\nstream\n%s\nendstream"
        % (
            len(b"BT /F 12 Tf 40 150 Td (" + shown + b") Tj ET"),
            b"BT /F 12 Tf 40 150 Td (" + shown + b") Tj ET",
        ),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/ABCDEF+Made/FirstChar %d/LastChar 126/Widths %s"
        b"/FontDescriptor 6 0 R>>" % (first, widths),
        6: b"<</Type/FontDescriptor/FontName/ABCDEF+Made/Flags 4/FontBBox[0 -200 1000 800]"
        b"/ItalicAngle 0/Ascent 800/Descent -200/CapHeight 700/StemV 80/FontFile3 7 0 R>>",
        7: b"<</Subtype/Type1C/Length %d>>\nstream\n%s\nendstream" % (len(data), data),
    }
    result = doctwill.load(write(tmp_path / "made.pdf", objects))
    return result if whole else result.content.strip()


def test_widths_that_fit_ascii_read_the_codes_as_ascii(tmp_path):
    assert page(tmp_path, PLAIN) == PLAIN


def test_a_face_named_rightly_keeps_its_names(tmp_path):
    # Every code from 0x20 to 0x7E, glyphs in ISOAdobe order: the default names
    # agree with the codes, so they stand (0x27 is a right quote by its name).
    text = page(tmp_path, "It's " + PLAIN, codes=list(range(0x20, 0x7F)))
    assert text == "It\u2019s " + PLAIN


def test_a_face_whose_program_names_its_glyphs_keeps_them(tmp_path):
    assert page(tmp_path, "It's " + PLAIN, charset=True) == "It\u2019s " + PLAIN


def test_widths_that_prove_nothing_keep_the_names(tmp_path):
    # The same program, but every letter as wide as the next: no proof.
    text = page(tmp_path, PLAIN, widths=b"[%s]" % b" ".join([b"600"] * 95))
    codes = sorted(set(PLAIN.encode()))
    named = "".join(ISOADOBE[codes.index(ord(c))] for c in PLAIN)
    assert "jolly" not in text
    assert "".join(text.split()) == "".join(named.split())


@pytest.mark.parametrize(
    "widths",
    [b"[260 250]", b"[%s]" % b" ".join([b"-540"] * 95), b"[%s]" % b" ".join([b"/n"] * 95), b"5 0 R"],
)
def test_damaged_widths_keep_the_names(tmp_path, widths):
    text = page(tmp_path, PLAIN, widths=widths)
    assert "jolly" not in text


def test_codes_beyond_ascii_stay_unproven_and_are_told(tmp_path):
    # Widths prove nothing of 0xE9; its glyph number would name it `three`.
    result = page(tmp_path, PLAIN + " caf\xe9", whole=True)
    assert result.content.strip() == PLAIN + " caf"
    assert any("no Unicode mapping" in warning for warning in result.warnings)
