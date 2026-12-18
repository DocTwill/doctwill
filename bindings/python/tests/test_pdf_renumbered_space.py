"""The space of a simple font is the code its own maps read as a space.

Typesetting programs that subset a face often number its glyphs anew from 1:
the space at code 1, letters after it, and whatever letter comes 32nd at code
0x20 (ISO 32000-1, 9.6.6 and 9.10.2: the encoding and ToUnicode say what each
code is). Word gaps are measured against the width of the space, so they must
be measured against the code the font reads as a space, not against the letter
that happens to sit at 0x20. Prince writes such pages, each word in a text
object of its own and no space drawn at all.
"""

import doctwill
import pytest
from test_pdf_actual_text import DESCRIPTOR, stream, usual, write

WORDS = "Lorem ipsum dolor sit amet, consetetur sadipscing elitr, sed diam nonumy eirmod"
LETTERS = " abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ,."


def renumbered(spaced):
    """Codes from 1 in the order of LETTERS, the space first or left out."""
    letters = LETTERS if spaced else LETTERS[1:]
    codes = {c: 1 + i for i, c in enumerate(letters)}
    widths = [250 if c == " " else usual(ord(c)) for c in letters]
    face = (
        b"<</Type/Font/Subtype/TrueType/BaseFont/ABCDEF+Renumbered/FirstChar 1/LastChar %d"
        b"/Widths[%s]/FontDescriptor 6 0 R/ToUnicode 7 0 R>>"
        % (len(letters), b" ".join(b"%d" % w for w in widths))
    )
    cmap = stream(
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Renumbered def\n"
        b"1 begincodespacerange <00> <FF> endcodespacerange\n%d beginbfchar\n"
        % len(letters)
        + b"".join(b"<%02X> <%04X>\n" % (codes[c], ord(c)) for c in letters)
        + b"endbfchar endcmap CMapName currentdict /CMap defineresource pop end end"
    )
    return codes, face, cmap


def page(tmp_path, gap, *, spaced=True, letters=False):
    """Each word (or each letter) in a text object of its own, `gap` em after the one before."""
    codes, face, cmap = renumbered(spaced)
    assert next(c for c, code in codes.items() if code == 0x20).isupper()
    size, x, ops = 10, 40.0, []
    pieces = [c for c in WORDS.replace(" ", "")] if letters else WORDS.split()
    for piece in pieces:
        shown = b"".join(b"%02x" % codes[c] for c in piece)
        ops.append(b"BT /Face %d Tf %.4f 300 Td <%s> Tj ET" % (size, x, shown))
        x += sum(usual(ord(c)) for c in piece) * size / 1000 + gap * size
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 3000 600]/Contents 4 0 R/Resources<</Font<</Face 5 0 R>>>>>>",
        4: stream(b"\n".join(ops)),
        5: face,
        6: DESCRIPTOR,
        7: cmap,
    }
    return doctwill.load(write(tmp_path / "renumbered.pdf", objects)).content


@pytest.mark.parametrize("spaced", [True, False])
@pytest.mark.parametrize("gap", [0.22, 0.3])
def test_words_of_a_renumbered_face_keep_their_spaces(tmp_path, gap, spaced):
    # A word space of a fifth of an em or more is wider than half the face's
    # own space (a quarter em), but narrower than half the capital at 0x20.
    assert " ".join(page(tmp_path, gap, spaced=spaced).split()) == WORDS


@pytest.mark.parametrize("gap", [0.0, 0.04])
def test_letters_of_a_renumbered_face_stay_one_word(tmp_path, gap):
    assert page(tmp_path, gap, letters=True).split() == WORDS.replace(" ", "").split()
