"""Bullets and automatic numbers of slides, on decks built here."""

import doctwill
from test_office_text import deck, read, replaced, shape, slide_lines


def item(text, level=0, mark=None, start=None):
    """A paragraph: `mark` is a numbering scheme, a bullet character, "" for no mark, or None for nothing said."""
    if mark is None:
        look = ""
    elif not mark:
        look = "<a:buNone/>"
    elif len(mark) == 1:
        look = f'<a:buChar char="{mark}"/>'
    else:
        look = f'<a:buAutoNum type="{mark}"' + (f' startAt="{start}"/>' if start else "/>")
    text = text and f"<a:r><a:t>{text}</a:t></a:r>"
    return f'<a:p><a:pPr lvl="{level}">{look}</a:pPr>{text}</a:p>'


def body(*items):
    return shape("", kind="body", paragraphs="".join(items))


ONE = "arabicPeriod"


def test_each_level_of_a_list_keeps_its_own_kind():
    steps = body(
        item("Open the valve", 0, ONE),
        item("slowly", 1, "•"),
        item("Start the pump", 0, ONE),
        item("wait", 1, ONE),
        item("listen", 1, ONE),
    )
    assert slide_lines(steps) == [
        "1. Open the valve",
        "   - slowly",
        "2. Start the pump",
        "   1. wait",
        "   2. listen",
    ]
    points = body(item("Tools", 0, "•"), item("wrench", 1, ONE), item("gauge", 1, ONE), item("Parts", 0, "•"))
    assert slide_lines(points) == ["- Tools", "  1. wrench", "  2. gauge", "- Parts"]


def test_a_number_is_shown_in_its_scheme():
    letters = body(item("Pumps", 0, "alphaLcParenR"), item("Valves", 0, "alphaLcParenR"))
    assert slide_lines(letters) == ["- a) Pumps", "- b) Valves"]
    roman = body(item("Scope", 0, "romanUcPeriod", 4), item("Terms", 0, "romanUcPeriod", 4))
    assert slide_lines(roman) == ["- IV. Scope", "- V. Terms"]
    # Markdown has a form of its own for these two.
    assert slide_lines(body(item("Left", 0, "arabicParenR"), item("Right", 0, "arabicParenR"))) == [
        "1) Left",
        "2) Right",
    ]
    chinese = body(item("範圍", 0, "ea1ChtPeriod"), item("時程", 0, "ea1ChtPeriod"))
    assert slide_lines(chinese) == ["- 一. 範圍", "- 二. 時程"]


def test_a_count_goes_on_past_a_deeper_line_and_starts_again_after_one_of_its_level():
    lines = slide_lines(
        body(
            item("First", 0, ONE),
            item("what it needs", 1, ""),
            item("Second", 0, ONE),
            item("", 0, ONE),
            item("Third", 0, ONE),
            item("A pause", 0, ""),
            item("New", 0, ONE),
            item("Letter", 0, "alphaUcPeriod"),
        )
    )
    assert lines == ["1. First", "what it needs", "2. Second", "3. Third", "A pause", "1. New", "- A. Letter"]


def test_a_deeper_line_stays_below_its_point_after_an_empty_line():
    for empty in (item("", 0, ""), item("", 0, "•"), item("", 1, ""), item("", 0, "") + item(" ", 1, "•")):
        points = body(
            item("Two cases:", 0, "•"),
            empty,
            item("Steel", 1, "•"),
            item("rust", 2, "•"),
            item("End", 0, "•"),
        )
        assert slide_lines(points) == ["- Two cases:", "  - Steel", "    - rust", "- End"]
    # An empty line between points of one level still parts two lists, and words end a list.
    apart = read(deck(body(item("One", 0, "•"), item("", 0, ""), item("Two", 0, "•"))), "a.pptx")
    assert apart.content.rstrip().endswith("- One\n\n- Two")
    words = body(item("One", 0, "•"), item("Now:", 0, ""), item("deep", 1, "•"))
    assert slide_lines(words) == ["- One", "Now:", "- deep"]


def test_a_picture_from_the_master_or_the_box_is_a_bullet():
    blip = '<a:buBlip><a:blip r:embed="rId5"/></a:buBlip>'
    dot = '<a:buChar char="–"/>'
    lines = body(item("Point"), item("deeper", 1), item("Next"))
    data = deck(shape("Plan", kind="title") + shape("7", kind="sldNum") + lines)
    master = "ppt/slideMasters/slideMaster1.xml"

    def style(first):
        levels = f'<a:lvl1pPr marL="1">{first}<a:defRPr/></a:lvl1pPr><a:lvl2pPr marL="2">{dot}</a:lvl2pPr>'
        text = f"<p:txStyles><p:titleStyle/><p:bodyStyle>{levels}</p:bodyStyle><p:otherStyle/></p:txStyles>"
        return replaced(data, master, lambda xml: xml.replace("</p:sldMaster>", text + "</p:sldMaster>"))

    want = "## Plan\n\n- Point\n  - deeper\n- Next\n\n7"
    assert read(style(blip), "a.pptx").content.strip() == want
    assert read(style('<a:buChar char="•"/>'), "a.pptx").content.strip() == want
    assert "- Point" not in read(style("<a:buNone/>"), "a.pptx").content
    own = f"<a:lstStyle><a:lvl1pPr>{blip}</a:lvl1pPr></a:lstStyle>"
    boxes = deck(shape("Own").replace("<a:bodyPr/>", "<a:bodyPr/>" + own) + shape("Plain"))
    assert read(boxes, "a.pptx").content.split() == ["-", "Own", "Plain"]


def test_two_boxes_count_for_themselves_and_a_deck_without_numbers_is_as_before():
    first = shape("", place=(0, 0, 40, 10), paragraphs=item("One", 0, ONE) + item("Two", 0, ONE))
    second = shape("", place=(50, 0, 40, 10), paragraphs=item("Own one", 0, ONE) + item("dot", 1, "•"))
    # Without the backslash a viewer would count on over both boxes.
    assert slide_lines(first, second) == ["1. One", "2. Two", r"1\. Own one", "   - dot"]
    assert slide_lines(body(item("Dot", 0, "•"), item("deep", 1, "•"))) == ["- Dot", "  - deep"]


def test_passages_and_search_units_show_the_same_marks(tmp_path):
    path = tmp_path / "steps.pptx"
    steps = body(
        item("Open the valve", 0, ONE),
        item("slowly", 1, "•"),
        item("Check", 0, ONE),
        item("oil", 1, "alphaLcParenR"),
    )
    path.write_bytes(deck(shape("Start", kind="title") + steps))
    want = "1. Open the valve\n   - slowly\n2. Check\n   - a) oil"
    assert want in read(path.read_bytes(), "steps.pptx").content
    (passage,) = doctwill.convert(path, to="chunks")
    assert want in passage["text"] and any(want in unit["text"] for unit in passage["embed"])
