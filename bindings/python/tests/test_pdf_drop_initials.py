"""A capital spanning two lines belongs to the first word, independent of draw order."""

import doctwill
import pytest
from test_pdf_actual_text import DESCRIPTOR, USUAL, stream, usual, write


def at(x, y, size, text, *, separate=False, font=b"/Text"):
    start = b"BT %s %g Tf %g %g Td " % (font, size, x, y)
    ops = []
    for ch in text if separate else [text]:
        ops.append(b"<%s> Tj" % ch.encode("cp1252").hex().encode())
        if separate:
            ops.append(b"%g 0 Td" % (size * usual(ord(ch)) / 1000))
    return start + b" ".join(ops) + b" ET\n"


def page(tmp_path, *lines):
    obj = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</Text 5 0 R/Large 7 0 R>>>>>>",
        4: stream(b"".join(lines)),
        5: USUAL,
        6: DESCRIPTOR,
        7: USUAL.replace(b"ABCDEF+Usual", b"SAMPLE+Display"),
    }
    path = write(tmp_path / "initial.pdf", obj)
    # Double-size type can give the paragraph a Markdown heading marker.
    return " ".join(doctwill.load(path).content.lstrip("# ").split())


@pytest.mark.parametrize("initial_first", [True, False])
@pytest.mark.parametrize("separate", [True, False], ids=["letters", "lines"])
@pytest.mark.parametrize("scale", [0.5, 1, 2])
def test_initial_belongs_to_first_of_two_indented_lines(tmp_path, initial_first, separate, scale):
    capital = at(50, 500, 30 * scale, "P", font=b"/Large")
    start = 50 + 21 * scale
    lines = [
        at(start, 500 + 14 * scale, 10 * scale, "ar ici le vent", separate=separate),
        at(start + 3 * scale, 500, 10 * scale, "traverse les pins", separate=separate),
        at(50, 500 - 14 * scale, 10 * scale, "avant la pluie.", separate=separate),
    ]
    lines.insert(0 if initial_first else len(lines), capital)
    assert page(tmp_path, *lines) == "Par ici le vent traverse les pins avant la pluie."


def test_initial_with_a_descending_baseline_and_body_below(tmp_path):
    # The first line may be further from the initial's own baseline
    # than the second. The third line goes back to the left margin.
    assert (
        page(
            tmp_path,
            at(60, 610, 38, "W"),
            at(87, 636, 12, "inter begins where"),
            at(87, 621, 12, "the old road meets"),
            at(60, 606, 12, "a frozen lake."),
        )
        == "Winter begins where the old road meets a frozen lake."
    )


def test_separate_initial_and_body_can_be_drawn_far_apart_in_the_stream(tmp_path):
    text = page(
        tmp_path,
        at(40, 435, 40, "S", font=b"/Large"),
        at(40, 600, 12, "Field notes"),
        at(70, 454, 12, "ome waves roll over", separate=True),
        at(70, 440, 12, "other waves until", separate=True),
        at(70, 426, 12, "the tide turns.", separate=True),
    )
    assert "Some waves roll over other waves until the tide turns." in text
    assert "Field notes" in text


def test_capital_above_ordinary_size_is_not_enough(tmp_path):
    # A stand-alone panel letter has a wide gap before the lines of its legend.
    text = page(
        tmp_path,
        at(50, 500, 32, "B", font=b"/Large"),
        at(155, 515, 11, "valve open"),
        at(155, 500, 11, "sensor off"),
    )
    assert "Bvalve" not in text and "Bsensor" not in text
    for word in ("valve", "open", "sensor", "off"):
        assert word in text
