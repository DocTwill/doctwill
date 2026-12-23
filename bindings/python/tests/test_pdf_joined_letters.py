"""Joined letters and second copies of a letter that the list of a font leaves out are told by their pictures."""

from __future__ import annotations

from struct import pack, unpack

import pytest
from test_pdf_characters import stream
from test_pdf_glyph_order import read, sfnt, truetype
from test_pdf_mapping import composite, to_unicode


def box(left, low, right, high):
    return [(left, low), (left, high), (right, high), (right, low)]


# The width of a letter and the lines around its ink, in thousandths of the em. A hole runs the other way.
STEM, DOT = box(80, 0, 160, 480), box(80, 560, 160, 640)
LETTERS = {
    "t": (340, [box(120, 0, 200, 640), box(200, 400, 310, 480), box(30, 400, 120, 480)]),
    "f": (
        300,
        [box(110, 0, 190, 620), box(110, 620, 290, 700), box(190, 400, 270, 480), box(30, 400, 110, 480)],
    ),
    "i": (240, [STEM, DOT]),
    "l": (240, [box(80, 0, 160, 700)]),
    "n": (540, [STEM, box(160, 400, 460, 480), box(380, 0, 460, 400)]),
    "o": (
        520,
        [
            [(140, 0), (40, 100), (40, 380), (140, 480), (380, 480), (480, 380), (480, 100), (380, 0)],
            box(120, 80, 400, 400)[::-1],
        ],
    ),
    "s": (
        460,
        [
            box(40, 0, 420, 80),
            box(340, 80, 420, 200),
            box(40, 200, 420, 280),
            box(40, 280, 120, 400),
            box(40, 400, 420, 480),
        ],
    ),
    "a": (500, [box(40, 0, 460, 80), box(380, 80, 460, 480), box(40, 80, 120, 240), box(120, 170, 380, 240)]),
    "E": (
        620,
        [box(80, 0, 160, 700), box(160, 0, 560, 80), box(160, 310, 500, 390), box(160, 620, 560, 700)],
    ),
    # A letter that the font lacks, so that it shows a box.
    "g": (500, [box(50, 0, 450, 700), box(100, 50, 400, 650)[::-1]]),
}
OTHERS = {
    # The bar of the t goes on to the i, and the two stand closer than others.
    "ti": (550, [*LETTERS["t"][1], box(390, 0, 470, 480), box(390, 560, 470, 640), box(310, 400, 390, 480)]),
    "tt": (640, [*LETTERS["t"][1], box(420, 0, 500, 640), box(310, 400, 420, 480), box(500, 400, 610, 480)]),
    "É": (620, [*LETTERS["E"][1], [(300, 740), (360, 860), (440, 860), (360, 740)]]),
    # Marks that are one line with their letter: the ogonek below it, and a thin bar through the stem.
    "ę": (
        620,
        [
            *LETTERS["E"][1][:1],
            [(160, 0), (160, 80), (560, 80), (560, 0), (540, 0), (510, -90), (470, -90), (500, 0)],
        ]
        + LETTERS["E"][1][2:],
    ),
    "ŧ": (
        340,
        [
            [(120, 0), (120, 236), (20, 236), (20, 244), (120, 244), (120, 640), (200, 640), (200, 0)],
            *LETTERS["t"][1][1:],
        ],
    ),
    "◆": (620, [[(310, 0), (40, 350), (310, 700), (580, 350)]]),
    # Two upright lines with a bar between them. No font joins two l.
    "H": (500, [box(80, 0, 160, 700), box(340, 0, 420, 700), box(160, 310, 340, 390)]),
}
OTHERS["lacking"] = LETTERS["g"]
PLACES = {c: at for at, c in enumerate([*LETTERS, *OTHERS, "copy"], 3)}


def with_codes(font):
    """The same program with a table that says that the code of a glyph is its place."""
    tables = {}
    for at in range(12, 12 + 16 * unpack(">H", font[4:6])[0], 16):
        tag, _, start, size = unpack(">4sIII", font[at : at + 16])
        tables[tag] = font[start : start + size]
    codes = bytes(at if at in PLACES.values() else 0 for at in range(256))
    tables[b"cmap"] = pack(">HHHHI", 0, 1, 1, 0, 12) + pack(">HHH", 0, 262, 0) + codes
    return sfnt(tables)


def font_of(text, kind, none=b""):
    """Show words, given as the names of their glyphs, in a font whose list has the single letters alone. `none` is
    what the list says about the others."""
    drawn = LETTERS | OTHERS | {"copy": LETTERS["o"]}
    glyphs = {PLACES[c]: drawn[c] for c in PLACES}
    size = 4 if kind == "cid" else 2
    told = [b"<%0*x> <%04x>" % (size, PLACES[c], ord(c)) for c in LETTERS]
    told += [b"<%0*x> %s" % (size, PLACES[c], none) for c in PLACES if c not in LETTERS and none]
    mapping = to_unicode(b"%d beginbfchar\n%s\nendbfchar" % (len(told), b"\n".join(told)), width=size // 2)
    more = {
        7: b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile2 8 0 R>>",
        8: stream(truetype(glyphs)),
        9: stream(mapping),
    }
    if kind == "cid":
        widths = b"/W[3[%s]]" % b" ".join(b"%d" % glyphs[at][0] for at in sorted(glyphs))
        font = composite(
            extra=b"/ToUnicode 9 0 R", descriptor=b"/FontDescriptor 7 0 R/CIDToGIDMap/Identity" + widths
        )
    else:
        widths = b" ".join(b"%d" % glyphs[at][0] for at in sorted(glyphs))
        font = (
            b"/Subtype/TrueType/BaseFont/Orchid/FirstChar 3/LastChar %d/Widths[%s]/FontDescriptor 7 0 R"
            b"/ToUnicode 9 0 R" % (max(glyphs), widths)
        )
        more[8] = stream(with_codes(truetype(glyphs)))
    words = [b"".join(b"%0*x" % (size, PLACES[c]) for c in word) for word in text]
    return font, b"[<%s>] TJ" % b"> -300 <".join(words), more


STATION = ["s", "t", "a", "ti", "o", "n"], ["i", "n"], ["s", "o", "f", "t", "a"]


@pytest.mark.parametrize("kind", ["cid", "byte"])
@pytest.mark.parametrize("none", [b"", b"<0000>"])
def test_two_letters_that_the_list_leaves_out(tmp_path, kind, none):
    found, warnings = read(tmp_path / "ti.pdf", *font_of(STATION, kind, none))
    assert found == "station in softa"
    assert not warnings


def test_the_letters_that_are_most_alike_win(tmp_path):
    words = ["a", "tt", "a", "s"], ["f", "i", "t"], ["n", "o", "ti", "n", "E"]
    found, _ = read(tmp_path / "tt.pdf", *font_of(words, "cid"))
    assert found == "attas fit notinE"


def test_a_second_copy_of_a_letter(tmp_path):
    found, warnings = read(tmp_path / "copy.pdf", *font_of((["n", "copy", "t"], ["s", "o"]), "cid"))
    assert found == "not so"
    assert not warnings


@pytest.mark.parametrize("sign", ["É", "ę", "ŧ", "◆", "H", "lacking"])
def test_a_letter_with_a_mark_and_a_sign_stay_unread(tmp_path, sign):
    """They have nearly all their ink in common with E and t, and the font does not tell that they have a mark. A box
    is shown for any letter that the font lacks."""
    found, warnings = read(
        tmp_path / "accent.pdf", *font_of(([sign, "t", "a", "t"], ["f", "i", "n", "E"]), "cid")
    )
    assert found == "tat finE"
    assert any("Orchid" in w and "1 glyph" in w for w in warnings)
