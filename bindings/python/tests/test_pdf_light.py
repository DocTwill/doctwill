"""A text is read if it stands out from what a person sees under it.

What is seen there is a matter of more than colours: a box may let nearly all light through or be mixed with the page
(ISO 32000-1, 11.3), a dashed line leaves places free, and a later box covers what was a dark ground before.
"""

import re
import time

import doctwill
import pytest
from test_pdf_empty_glyphs import _boxes, _simple, _to_unicode, _truetype
from test_pdf_hidden_text import BODY, STRIPS, _assert_no_leak, _form, _page, _picture, _stream, _t

GROUND = "60 590 300 24 re f\n"
ON_IT = "BT /F1 12 Tf 72 598 Td (%s_text) Tj ET\n"
STATES = (
    "/ExtGState<</Faint<</ca 0.01/CA 0.01>>/Full<</ca 1/CA 1/BM/Normal>>"
    + "".join(f"/Part{part:02}<</ca 0.{part:02}/CA 0.{part:02}>>" for part in (2, 60, 80, 99))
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
    """A letter over most of the page. The M is a box, and the O a frame that is 56 wide."""
    return f"BT /F2 560 Tf 0 300 Td ({letter}) Tj ET\n"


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
    # Lines of a form or of music. One in ten points of a letter lies on them.
    **{
        f"white on thin lines {gap} apart, moved by {by}": _on(
            "0 g " + "".join(f"60 {585 + by + i * gap:.2f} 400 0.3 re f\n" for i in range(12)), seen=False
        )
        for gap in (2, 2.4, 3, 4.8)
        for by in (0, 0.6, 1.2)
    },
    "white on dark columns": _on("0 g " + "".join(f"{60 + i * 0.5} 590 0.5 24 re f\n" for i in range(600))),
    "white on thin columns": _on(
        "0 g " + "".join(f"{60 + i * 2.4:.1f} 590 0.3 24 re f\n" for i in range(130)), seen=False
    ),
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


def _under(cover, colour="0 g\n", seen=True):
    return _case(colour + ON_IT % ("SEEN" if seen else "LEAK") + cover)


COVERS = {
    "a white box": _under("1 g " + GROUND, seen=False),
    "a box that lets a little light through": _under("/Part99 gs 1 g " + GROUND, seen=False),
    "a box that lets more light through": _under("/Part60 gs 1 g " + GROUND),
    "four such boxes": _under("/Part60 gs 1 g " + GROUND * 4, seen=False),
    "many faint boxes": _under("/Part02 gs 1 g " + GROUND * 200, seen=False),
    "a black box that is multiplied": _under("/Multiply gs 0 g " + GROUND, seen=False),
    "a yellow box that is multiplied": _under("/Multiply gs 1 1 0 rg " + GROUND),
    "a white box that is screened": _under("/Screen gs 1 g " + GROUND, seen=False),
    "a box that is mixed by its colour": _under("/Color gs 1 g " + GROUND),
    "a box over light letters": _under("/Part80 gs 1 g " + GROUND, "0.85 g\n", seen=False),
    "a box over dark letters": _under("/Part80 gs 1 g " + GROUND),
    "a faint box over white letters with a black rim": _under(
        "2 Tr /Faint gs 1 g " + GROUND, "2 Tr 1 g 0 G\n"
    ),
    "strips side by side": _under("1 g " + "".join(STRIPS), seen=False),
    "strips with room between them": _under("1 g " + "".join(STRIPS[::2])),
    "strips that cover the feet of the letters": _under("1 g " + "".join(STRIPS[:19])),
    "lines side by side": _under("0.8 w 1 G " + LINES, seen=False),
    "a hatch in one path": _under("0.8 w 1 G " + LINES.replace(" S\n", "\n") + "S\n", seen=False),
    "a hatch that lets the light through": _under("/Part60 gs 0.8 w 1 G " + LINES),
    "strips that were there before": _case("1 g " + "".join(STRIPS) + "0 g\n" + ON_IT % "SEEN"),
    "a large letter": _under("1 g " + _large("M"), seen=False),
    "the frame of a large letter": _under("1 g " + _large("O")),
    "a large letter that lets the light through": _under("/Part60 gs 1 g " + _large("M")),
    "the outline of a large letter": _under("1 Tr 1 G " + _large("M")),
    "a large letter that a clip cuts away": _under("0 0 40 40 re W n 1 g " + _large("M")),
    "a box over a part of the words": _case(
        "0 g\n" + _t(72, 598, "LEAK_before SEEN_behind") + "/Part99 gs 1 g 60 590 88 24 re f\n"
    ),
}


ALL = "0 0 612 792 re f\n"


def _through(
    group, seen, kind="Luminosity", more="", text=None, box="0 0 612 792", resources="", objects=None
):
    """A text that is painted through a soft mask."""
    head = f"/Type/XObject/Subtype/Form/BBox[{box}]/Group<</S/Transparency/CS/DeviceGray>>"
    head += f"/Resources<</Font<</F1 5 0 R>>{resources}>>"
    mask = f"/ExtGState<</Mask<</SMask<</S/{kind}/G 20 0 R{more}>>>>/Free<</SMask/None>>>>"
    text = text or "/Mask gs\n" + ON_IT
    text = "q " + text % ("SEEN" if seen else "LEAK") + "Q\n"
    objects = {20: _stream(group.encode(), head.encode())} | (objects or {})
    return _case(text, mask + "/XObject<</Fm 21 0 R/X1 22 0 R>>", objects)


INVERTED = "/TR<</FunctionType 2/Domain[0 1]/N 1/C0[1]/C1[0]>>"
SHADE = "/Shading<</S1<</ShadingType 2/ColorSpace/DeviceGray/Coords[0 0 612 0]/Extend[true true]"
SHADE += "/Function<</FunctionType 2/Domain[0 1]/N 1/C0[0]/C1[1]>>>>>>"
MASKS = {
    "black": _through("0 g " + ALL, seen=False),
    "nearly black": _through("0.02 g " + ALL, seen=False),
    "nothing": _through(" ", seen=False),
    "white elsewhere": _through("1 g 0 0 20 20 re f", seen=False),
    "white beyond its box": _through("1 g " + ALL, seen=False, box="0 0 20 20"),
    "white that lets nothing through": _through("1 g 1 0 0 1 0 0 cm 0 0 0 0 re f", seen=False),
    "black over white": _through("1 g " + ALL + "0 g " + ALL, seen=False),
    "nothing, by its opacity": _through(" ", seen=False, kind="Alpha"),
    "white": _through("1 g " + ALL, seen=True),
    "grey": _through("0.3 g " + ALL, seen=True),
    "white at the text": _through("1 g 50 580 400 40 re f", seen=True),
    "white over black": _through("0 g " + ALL + "1 g " + ALL, seen=True),
    "black, by its opacity": _through("0 g " + ALL, seen=True, kind="Alpha"),
    "nothing on white": _through(" ", seen=True, more="/BC[1]"),
    "black that is turned": _through("0 g " + ALL, seen=True, more=INVERTED),
    "a shading": _through("/S1 sh", seen=True, resources=SHADE),
    "a picture": _through(
        "q 612 0 0 792 0 0 cm /X1 Do Q",
        seen=True,
        resources="/XObject<</X1 22 0 R>>",
        objects={22: _picture(255)},
    ),
    "letters": _through("1 g " + _t(72, 598, "MMMMMMMMMM", 14), seen=True),
    "lines side by side": _through("1 G " + LINES, seen=True),
    "itself": _through(
        "/Mask gs 1 g " + ALL, seen=True, resources="/ExtGState<</Mask<</SMask<</S/Luminosity/G 20 0 R>>>>>>"
    ),
    "of a kind that nobody knows": _through("0 g " + ALL, seen=True, kind="Shiny"),
    "taken away again": _through("0 g " + ALL, seen=True, text="/Mask gs /Free gs\n" + ON_IT),
    "around a form": _through(
        "0 g " + ALL, seen=False, text="/Mask gs /Fm Do\n%%%s", objects={21: _form(ON_IT % "LEAK")}
    ),
    "around a group": _through(
        "0 g " + ALL,
        seen=False,
        text="/Mask gs /Fm Do\n%%%s",
        objects={
            21: _stream(
                (ON_IT % "LEAK").encode(),
                b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Group<</S/Transparency>>/Resources<</Font<</F1 5 0 R>>>>",
            )
        },
    ),
    "at the place where it was set": _through(
        "1 g 0 0 60 20 re f",
        seen=True,
        text="q 1 0 0 1 60 590 cm 9 0 0 9 0 0 cm /Mask gs 0.111 0 0 0.111 -6.6 -65.5 cm\n" + ON_IT + "Q ",
    ),
    "moved away from the text": _through(
        "1 g 50 580 400 40 re f",
        seen=False,
        text="q 1 0 0 1 0 -200 cm /Mask gs 1 0 0 1 0 200 cm\n" + ON_IT + "Q ",
    ),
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


@pytest.mark.parametrize("name", COVERS)
def test_a_cover_leaves_as_much_as_it_lets_through(tmp_path, name):
    _read(tmp_path, COVERS[name])


def _letters(text, x=72.0):
    """A text with a string for each letter, as some programs write it. Each is as wide as a digit."""
    strings = (f"1 0 0 1 {x + 6.672 * n:.3f} 598 Tm ({letter}) Tj\n" for n, letter in enumerate(text))
    return f"BT /F1 12 Tf\n{''.join(strings)}ET\n"


def _title(places, letter="M"):
    """Larger letters over some of these letters, each as wide as one of them."""
    strings = (f"1 0 0 1 {72 + 6.672 * n:.3f} 597 Tm ({letter}) Tj\n" for n in places)
    return f"BT /F2 16 Tf 41.7 Tz\n{''.join(strings)}ET\n"


def _under_a_title(path, line, places, more=None):
    content, resources, page, font, *others = _case(f"0 g\n{line}{_title(places)}", more=more)
    # Its box is as wide as the letter.
    font = font | {6: font[6].replace("500 " * 256, "1000 " * 256)}
    return doctwill.load(_page(path / "page.pdf", content, resources, page, font, *others)).content


# A number, its digits under larger letters, and whether it is read.
NUMBERS = [("2650", [2], True), ("2650", [0, 1], True), ("2650", [0, 1, 2], False), ("26", [0], True)]
NUMBERS += [("265", [0, 2], False), ("2650", [0, 1, 2, 3], False)]


@pytest.mark.parametrize("number, covered, whole", NUMBERS)
def test_a_number_under_a_title_is_read_whole_or_not_at_all(tmp_path, number, covered, whole):
    # Without the digits that a letter of the title covers, it would be another number.
    line = _letters("no.", 40) + _letters(number)
    content = _under_a_title(tmp_path, line, covered)
    assert content.count(number) == whole and "no." in content
    assert whole or not re.search(r"\d", content)


def test_a_covered_letter_does_not_join_two_words(tmp_path):
    line = _letters("no 26 of 50")
    content = _under_a_title(tmp_path, line, [3, 4])
    assert "26" not in content and "no" in content.split() and "50" in content.split()


def test_a_block_sign_takes_its_digits_away(tmp_path):
    # It is there to hide them, so what stands beside it brings nothing back.
    block = {9: _to_unicode(1, {ord("M"): "\u2588"})}
    content = _under_a_title(tmp_path, _letters("2650"), [2], block)
    assert "5" not in content and "2" in content


@pytest.mark.parametrize("name", MASKS)
def test_a_text_shows_where_its_soft_mask_has_light(tmp_path, name):
    _read(tmp_path, MASKS[name])


def test_a_soft_mask_can_show_a_part_of_a_line(tmp_path):
    case = _through(
        "1 g 0 0 200 792 re f",
        seen=True,
        text="/Mask gs\nBT /F1 12 Tf 72 598 Td (%s_text and all the other words LEAK of this line) Tj ET\n",
    )
    _read(tmp_path, case)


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


WORDS = "BT /F1 8 Tf\n" + "".join(
    f"1 0 0 1 {20 + 57 * (i % 10)} {780 - i // 10 * 7.5:.1f} Tm (word{i:04}) Tj\n" for i in range(1000)
)
MANY = 50_000
CROWDS = {
    "clear boxes": ("/Part02 gs 1 g " + "".join(f"0 {i * 13 % 760} 612 30 re f\n" for i in range(MANY)), 0),
    "one long clear shape": (
        "/Part60 gs 1 g 0 0 m " + "".join(f"{i * 7 % 600} {i * 13 % 790} l\n" for i in range(MANY)) + "f\n",
        1000,
    ),
    "strips": ("1 g " + "".join(f"20 {20 + i * 0.0152:.3f} 580 0.5 re f\n" for i in range(MANY)), 0),
    "large letters beside each other": (
        "1 g BT /F1 60 Tf "
        + "".join(f"1 0 0 1 {i * 7 % 560} {i * 13 % 760} Tm (M) Tj\n" for i in range(MANY))
        + "ET\n",
        1000,
    ),
}


@pytest.mark.parametrize("many", [1, 2000])
def test_very_many_names_for_long_patterns_are_judged_quickly(tmp_path, many):
    # The text is seen, whatever the patterns paint.
    long = {20 + i: _tile("0 0 9 9 re " * 90000 + "f") for i in range(min(many, 60))}
    names = "".join(f"/P{i} {20 + i % len(long)} 0 R" for i in range(MANY))
    cover = "/Pattern cs " + "".join(f"/P{i} scn {i % 600} {i % 700} 9 9 re f\n" for i in range(MANY))
    path = _page(tmp_path / "page.pdf", *_case(cover + "0 g " + WORDS + "ET\n", f"/Pattern<<{names}>>", long))
    start = time.perf_counter()
    content = doctwill.load(path).content
    assert time.perf_counter() - start < 20
    assert content.count("word") == WORDS.count("word")


@pytest.mark.parametrize("name", CROWDS)
def test_a_text_under_very_many_covers_is_judged_quickly(tmp_path, name):
    cover, seen = CROWDS[name]
    path = _page(tmp_path / "page.pdf", WORDS + "ET\n" + cover, STATES)
    start = time.perf_counter()
    content = doctwill.load(path).content
    assert time.perf_counter() - start < 20
    # Hidden words at the edge of the page may be free of the covers.
    assert content.count("word") == pytest.approx(seen, abs=50)
