"""A text is read if it stands out from what a person sees under it.

What is seen there is a matter of more than colours: a box may let nearly all light through or be mixed with the page
(ISO 32000-1, 11.3), a dashed line leaves places free, and a later box covers what was a dark ground before.
"""

import re

import pytest
from test_pdf_empty_glyphs import _boxes, _simple, _truetype
from test_pdf_hidden_text import BODY, STRIPS, _assert_no_leak, _form, _page, _picture, _stream, _t

GROUND = "60 590 300 24 re f\n"
ON_IT = "BT /F1 12 Tf 72 598 Td (%s_text) Tj ET\n"
STATES = (
    "/ExtGState<</Faint<</ca 0.01/CA 0.01>>/Full<</ca 1/CA 1/BM/Normal>>"
    + "".join(
        f"/{mode}<</BM/{mode}>>"
        for mode in (
            *("Multiply", "Screen", "Overlay", "Darken", "Lighten", "ColorDodge", "ColorBurn", "HardLight"),
            *("SoftLight", "Difference", "Exclusion", "Hue", "Saturation", "Color", "Luminosity", "Shiny"),
        )
    )
    + "/Some<</BM[/Shiny/Multiply]>>>>"
)
LINES = "".join(f"60 {590 + i * 0.8:.1f} m 360 {590 + i * 0.8:.1f} l S\n" for i in range(32))
# A frame as large as a letter can be, with room for a text within it.
FRAME = bytes.fromhex("0002") + b"".join(n.to_bytes(2, "big", signed=True) for n in (0, 0, 1000, 700))
FRAME += b"".join(n.to_bytes(2, "big") for n in (3, 7)) + bytes(2) + bytes([1] * 8)
FRAME += b"".join(
    n.to_bytes(2, "big", signed=True)
    for n in (*(0, 0, 1000, 0, -900, 800, 0, -800), *(0, 700, 0, -700, 100, 0, 500, 0))
)
LARGE = _simple("TrueType", _truetype(_boxes(c79=FRAME, c77=(0, 0, 1000, 700))), "FontFile2")


def _large(letter):
    """A letter over most of the page. The M is a box, and the O a frame that is 60 wide."""
    return f"BT /F2 600 Tf 0 300 Td ({letter}) Tj ET\n"


def _tile(content, paint=1):
    head = b"/PatternType 1/PaintType %d/TilingType 1/BBox[0 0 9 9]/XStep 9/YStep 9/Resources<<>>" % paint
    return _stream(content.encode(), head)


def _case(content, resources=STATES, more=None):
    return BODY + content, resources, "", LARGE | (more or {}), "", "0 0 612 792", "/F2 6 0 R"


def _on(ground, colour="1 g\n", seen=True):
    return _case(ground + colour + ON_IT % ("SEEN" if seen else "LEAK"))


GROUNDS = {
    # Boxes that change the page only a little, or not at all.
    "white on black that lets the light through": _on("/Faint gs 0 g " + GROUND + "/Full gs ", seen=False),
    "white on black": _on("0 g " + GROUND),
    "white on white that is multiplied": _on("/Multiply gs 1 g " + GROUND + "/Full gs ", seen=False),
    "white on red that is multiplied": _on("/Multiply gs 1 0 0 rg " + GROUND + "/Full gs "),
    "white on black that is screened": _on(
        "1 g " + GROUND + "/Screen gs 0 g " + GROUND + "/Full gs ", seen=False
    ),
    "a picture that lets the light through": _case(
        "/Faint gs q 300 0 0 24 60 590 cm /X1 Do Q /Full gs 1 g\n" + ON_IT % "LEAK",
        STATES + "/XObject<</X1 20 0 R>>",
        {20: _picture(0)},
    ),
    "a pattern in white": _case(
        "/Pattern cs /P1 scn " + GROUND + ON_IT % "LEAK" + "1 g\n" + _t(72, 560, "LEAK_white"),
        STATES + "/Pattern<</P1 20 0 R>>",
        {20: _tile("1 g 0 0 9 9 re f")},
    ),
    "a pattern in the white that its colour space gives": _case(
        "/C1 cs 1 1 1 /P1 scn "
        + GROUND
        + "1 g\n"
        + ON_IT % "LEAK"
        + "0 0 0.5 /P1 scn "
        + _t(72, 560, "SEEN_blue"),
        STATES + "/ColorSpace<</C1[/Pattern/DeviceRGB]>>/Pattern<</P1 20 0 R>>",
        {20: _tile("0 0 9 9 re f", 2)},
    ),
    "a pattern in black and white": _case(
        "/Pattern cs /P1 scn " + GROUND + "1 g\n" + ON_IT % "SEEN",
        STATES + "/Pattern<</P1 20 0 R>>",
        {20: _tile("1 g 0 0 5 9 re f 0 g 5 0 4 9 re f")},
    ),
    "a pattern that lets the light through": _case(
        "/Faint gs /Pattern cs /P1 scn " + GROUND + "/Full gs 1 g\n" + ON_IT % "LEAK",
        STATES + "/Pattern<</P1 20 0 R>>",
        {20: _tile("0 g 0 0 9 9 re f")},
    ),
    # Lines.
    "white on a dashed white line": _on("q [10 10] 0 d 24 w 1 G 60 602 m 360 602 l S Q ", seen=False),
    "white on a dashed black line": _on("q [60 2] 0 d 24 w 0 G 60 602 m 360 602 l S Q "),
    "white on black lines side by side": _on("0.8 w 0 G " + LINES),
    "white on faint lines side by side": _on("/Faint gs 0.8 w 0 G " + LINES + "/Full gs ", seen=False),
    "white on lines under a white box": _on("0.8 w 0 G " + LINES + "1 g " + GROUND, seen=False),
    # Strips.
    "white on black strips": _on("0 g " + "".join(STRIPS)),
    "white on faint strips": _on("/Faint gs 0 g " + "".join(STRIPS) + "/Full gs ", seen=False),
    "white on strips under a white box": _on("0 g " + "".join(STRIPS) + "1 g " + GROUND, seen=False),
    "white on strips that a clip cuts away": _on(
        "q 58 588 2 2 re 458 618 4 4 re W n 0 g " + "".join(STRIPS) + "Q ", seen=False
    ),
    "white on white strips that are multiplied": _on(
        "/Multiply gs 1 g " + "".join(STRIPS) + "/Full gs ", seen=False
    ),
    # Large letters.
    "white on a large letter": _on("0 g " + _large("M")),
    "white in the hole of a large letter": _on("0 g " + _large("O"), seen=False),
    "white on the stem of a large letter": _case("0 g " + _large("O") + "1 g\n" + _t(3, 598, "SEEN_i", 9)),
    "white on a faint large letter": _on("/Faint gs 0 g " + _large("M") + "/Full gs ", seen=False),
    "white on a large letter under a white box": _on("0 g " + _large("M") + "1 g " + GROUND, seen=False),
    "white on a large letter that a clip cuts away": _on(
        "q 0 0 40 40 re W n 0 g " + _large("M") + "Q ", seen=False
    ),
    "white on a large letter in a clear pattern": _case(
        "/Pattern cs /P1 scn " + _large("M") + "1 g\n" + ON_IT % "LEAK",
        STATES + "/Pattern<</P1 20 0 R>>",
        {20: _tile(" ")},
    ),
    "white on a triangle of a symbol font": _case(
        "0 g BT /F2 480 Tf 60 400 Td (s) Tj ET 1 g\n" + _t(170, 420, "SEEN_sign", 8),
        STATES,
        {6: "<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats>>"},
    ),
    # The mode of the text itself.
    "white that is multiplied": _on("/Multiply gs ", seen=False),
    "black that is multiplied": _on("/Multiply gs ", "0 g\n"),
    "white in a mode that is not known": _on("/Shiny gs ", seen=False),
    "white in a list of modes": _on("/Some gs ", seen=False),
    "red that is multiplied with black": _on("0 g " + GROUND + "/Multiply gs ", "1 0 0 rg\n", seen=False),
    "white that is the darker one on black": _on("0 g " + GROUND + "/Darken gs ", seen=False),
}


def _read(tmp_path, case):
    content, *others = case
    path = _page(tmp_path / "page.pdf", content, *others)
    words = re.findall(r"SEEN_\w+", content)
    _assert_no_leak(path, words)


@pytest.mark.parametrize("name", GROUNDS)
def test_a_ground_counts_as_much_as_it_shows(tmp_path, name):
    _read(tmp_path, GROUNDS[name])


@pytest.mark.parametrize("side", ["left", "right", "middle"])
@pytest.mark.parametrize("edge", range(78, 130, 3))
def test_a_letter_on_the_edge_of_a_box_is_read_once(tmp_path, side, edge):
    # A word in black, then a dark box over a part of it, and the word again in white within the box.
    left, right = {"left": (60, edge), "right": (edge, 300), "middle": (edge, edge + 17)}[side]
    box = f"{left} 590 {right - left} 24 re"
    word = "BT /F1 12 Tf 72 598 Td (SEEN_halves) Tj ET\n"
    path = _page(tmp_path / "page.pdf", f"{BODY}0 g {word}0.1 g {box} f\n1 g q {box} W n\n{word}Q\n")
    content = doctwill.load(path).content
    assert content.count("SEEN_halves") == 1
    assert content.count("SEEN") == BODY.count("SEEN") + 1


@pytest.mark.parametrize("mode", ["Screen", "Overlay", "Lighten", "ColorDodge", "SoftLight", "Difference"])
@pytest.mark.parametrize("ground", ["1 g ", "0 g "])
def test_black_that_changes_nothing_is_not_read(tmp_path, mode, ground):
    _read(tmp_path, _on(ground + GROUND + f"/{mode} gs ", "0 g\n", seen=False))


@pytest.mark.parametrize("mode", ["Screen", "Lighten", "Difference", "Exclusion", "Luminosity"])
def test_white_that_changes_black_is_read(tmp_path, mode):
    _read(tmp_path, _on("0 g " + GROUND + f"/{mode} gs "))


@pytest.mark.parametrize("mode", ["Multiply", "Darken", "ColorBurn", "HardLight", "Luminosity"])
def test_black_that_changes_white_is_read(tmp_path, mode):
    _read(tmp_path, _on("1 g " + GROUND + f"/{mode} gs ", "0 g\n"))


@pytest.mark.parametrize("mode", ["Screen", "Lighten", "ColorDodge", "Exclusion", "Hue"])
def test_viewers_may_mix_the_paper_as_if_it_were_not_there(tmp_path, mode):
    """On the bare paper some of them show the text in its own colour."""
    _read(tmp_path, _on(f"/{mode} gs ", "0 g\n"))


def test_a_group_may_be_mixed_without_the_page_under_it(tmp_path):
    group = _form("/Screen gs 0 g\n" + ON_IT % "SEEN", more=STATES).replace(
        b"/BBox", b"/Group<</S/Transparency/I true>>/BBox"
    )
    page = _case("1 g " + GROUND + "/X1 Do\n", STATES + "/XObject<</X1 20 0 R>>", {20: group})
    path = _page(tmp_path / "page.pdf", *page)
    _assert_no_leak(path, ["SEEN_text"])
