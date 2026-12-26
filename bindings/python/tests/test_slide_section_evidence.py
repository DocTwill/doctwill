"""Section titles on slides require typographic or list structure."""

import pytest
from test_odp_slides import TITLE as ODP_TITLE
from test_odp_slides import box, read
from test_slide_heads import BELOW, HEAD, NAMES, TEXTS, TOPS, WORDS, bold, content, line, listed, text


def slides_with(labels, head=HEAD):
    tops = [
        text(place, bold(label), number=10 + i)
        for i, (place, label) in enumerate(zip(TOPS, labels, strict=True))
    ]
    return content(head, *tops, *TEXTS)


@pytest.mark.parametrize(
    "labels",
    [
        ["1. Collect observations", "2. Estimate changes", "3. Compare results"],
        ["for x in rows:", "if new_value == 5:", "return total;"],
    ],
)
def test_manual_list_numbers_and_program_lines_do_not_become_headings(labels):
    lines = slides_with(labels)
    assert not any(
        label == heading.removeprefix("### ") and heading.startswith("### ")
        for label in labels
        for heading in lines
    )
    assert all(any(label in line or label.replace(".", "\\.") in line for line in lines) for label in labels)


def test_a_slide_of_acknowledgements_keeps_names_as_names():
    heading = text((500, 200, 8000, 700), line("Acknowledgements", 3200), kind="title")
    labels = ["Anna Hill", "Wei Sun", "Lars Berg"]
    lines = slides_with(labels, heading)
    assert not any(line.startswith("### ") for line in lines)
    assert all(any(label in line for line in lines) for label in labels)


def test_a_single_distinct_heading_over_a_long_list():
    lines = content(
        HEAD,
        text((500, 1200, 8000, 500), bold("Preparation", 2400), number=11),
        text((500, 1800, 8000, 3600), *(listed(line(words)) for words in WORDS), number=12),
    )
    assert "### Preparation" in lines and all(any(words in line for line in lines) for words in WORDS)


def test_a_single_stressed_word_above_plain_prose_is_still_just_emphasis():
    lines = content(
        HEAD,
        text((500, 1200, 8000, 500), bold("Notice", 2400), number=11),
        text((500, 1800, 8000, 3600), line(" ".join(WORDS)), number=12),
    )
    assert "### Notice" not in lines


@pytest.mark.parametrize("side", [False, True])
def test_repeated_list_labels_can_use_the_body_size_or_stand_beside_it(side):
    shapes = []
    for i, name in enumerate(NAMES):
        top = (500, 1400 + 1700 * i, 1750, 420) if side else TOPS[i]
        below = (2500, 1400 + 1700 * i, 6200, 1250) if side else BELOW[i]
        shapes.append(text(top, bold(name) if side else line(name), number=30 + i))
        shapes.append(
            text(
                below,
                listed(line(WORDS[i])),
                listed(line("Record the reading for this area.")),
                number=40 + i,
            )
        )
    lines = content(HEAD, *shapes)
    for name in NAMES:
        assert f"### {name}" in lines


def test_opendocument_uses_the_same_section_evidence_and_order():
    title = box("Island report", (1, 0.5, 24, 2), "large", ODP_TITLE)
    headers = [box(name, (1 + 9 * i, 4, 8, 1.5), "bold") for i, name in enumerate(NAMES)]
    bodies = [box(words, (1 + 9 * i, 6, 8, 10)) for i, words in enumerate(WORDS)]
    doc = read([title, *headers, *bodies])
    lines = [line for line in doc.content.splitlines() if line]
    assert lines[0] == "## Island report"
    for i, name in enumerate(NAMES):
        index = lines.index(f"### {name}")
        assert lines[index + 1] == WORDS[i]
    plain = [box(name, (1 + 9 * i, 4, 8, 1.5)) for i, name in enumerate(NAMES)]
    assert "### " not in read([title, *plain, *bodies]).content


@pytest.mark.parametrize("background", [False, True])
def test_labels_inside_a_chart_frame_are_distinct_from_headings_over_a_background(background):
    from test_office_text import picture
    from test_slide_heads import HEADS

    frame = (0, 0, 9144, 6858) if background else (300, 1200, 8600, 900)
    x, y, w, h = (value * 1000 for value in frame)
    place = f'<p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm></p:spPr>'
    chart = picture("Bar chart").replace("<p:spPr/>", place)
    lines = content(HEAD, chart, *HEADS, *TEXTS)
    for name in NAMES:
        assert (f"### {name}" in lines) == background
        assert any(name in line for line in lines)


def test_hidden_opendocument_headings_do_not_name_visible_text():
    title = box("Island report", (1, 0.5, 24, 2), "large", ODP_TITLE)
    headers = [box(name, (1 + 9 * i, 4, 8, 1.5), "bold") for i, name in enumerate(NAMES)]
    bodies = [box(words, (1 + 9 * i, 6, 8, 10)) for i, words in enumerate(WORDS)]
    hidden = [
        box("Private review", (1, 4, 8, 1.5), "bold", ' draw:layer="secret"'),
        box("Earlier notes", (10, 4, 8, 1.5), "bold", ' draw:display="none"'),
        box('<text:p text:style-name="quiet">Draft findings</text:p>', (19, 4, 8, 1.5), "bold"),
    ]
    doc = read([title, *hidden, *headers, *bodies])
    assert [line for line in doc.content.splitlines() if line.startswith("### ")] == [
        f"### {n}" for n in NAMES
    ]
    assert not any(
        word in str(doc.to_dict()) for word in ("Private review", "Earlier notes", "Draft findings")
    )


@pytest.mark.parametrize("intervening", [False, True])
def test_distant_lists_and_another_label_in_the_gap_supply_no_heading(intervening):
    shapes = []
    for i, name in enumerate(NAMES):
        y = 1400 + 1700 * i
        shapes.append(text((500, y, 1400, 420), bold(name), number=30 + i))
        if intervening:
            shapes.append(text((1900, y, 500, 420), line("Ref"), number=70 + i))
        body = (2500, y, 6200, 1250) if intervening else (5200, y, 3700, 1250)
        shapes.append(text(body, listed(line(WORDS[i])), listed(line("Check the totals.")), number=40 + i))
    lines = content(HEAD, *shapes)
    assert not any(line.startswith("### ") for line in lines)
    assert all(any(name in line for line in lines) for name in NAMES)
