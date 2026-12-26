"""Choice labels that sit at the end of a multiline question."""

import pytest
from test_pdf_forms import CROSS, box, drawn, form, lines, said, square, stream, word


@pytest.mark.parametrize("offset", [4, 5])
@pytest.mark.parametrize("late", [True, False])
def test_a_partial_question_near_a_box_does_not_take_that_box(tmp_path, offset, late):
    first = "Has each owner read all of the updates that"
    next_line = "the registrar sent during the year"
    prompt = word(72, 700 + offset, first) + word(72, 688 + offset, next_line)
    choices = word(308, 700, "Yes") + word(368, 700, "No")
    boxes = square(290, 699) + CROSS.format(x=293, y=702, r=297, t=706) + square(350, 699)
    text = prompt + (choices + boxes if late else boxes + choices)
    found = " ".join(drawn(tmp_path / "mixed.pdf", text))
    assert first + " " + next_line in found and "☒ Yes" in found and "☐ No" in found, found


def test_a_label_that_straddles_the_box_keeps_its_side(tmp_path):
    stream = ""
    for i, name in enumerate(["Shipping", "Business"]):
        y = 702 - i * 54
        stream += (
            word(72, y + 5, name)
            + word(72, y - 6, "Address")
            + square(122, y - 2)
            + word(140, y - 1, "City or town")
        )
    found = " ".join(drawn(tmp_path / "wrapped.pdf", stream))
    assert "Shipping Address ☐" in found and "Business Address ☐" in found, found
    assert found.count("☐") == found.count("City or town") == 2


@pytest.mark.parametrize("left", [False, True])
def test_a_multiline_label_has_the_box_at_the_open_end(tmp_path, left):
    text = ""
    for y in [706, 658, 610]:
        at = 72 if left else 146
        text += square(128, y - 2) + word(at, y + 5, "Second") + word(at, y - 6, "address")
    found = " ".join(drawn(tmp_path / "several.pdf", text))
    label = "Second address ☐" if left else "☐ Second address"
    assert found == " ".join([label] * 3), found


def test_an_aligned_label_on_the_left_stays_there(tmp_path):
    text = word(72, 700, "Send by post") + square(140, 698) + word(167, 700, "Other information")
    assert "Send by post ☐ Other information" == " ".join(drawn(tmp_path / "left.pdf", text))


def question(path, turn, field):
    at = {
        0: lambda x, y: (x, y),
        90: lambda x, y: (612 - y, x),
        270: lambda x, y: (y, 792 - x),
    }[turn]
    matrix = {0: "1 0 0 1 0 0", 90: "0 1 -1 0 612 0", 270: "0 -1 1 0 0 792"}[turn]
    first = "Has each owner read all of the updates that"
    next_line = "the registrar sent during the year"
    text = word(72, 540, "Application", 14) + word(72, 505, first) + word(72, 493, next_line)
    text += word(308, 500, "Yes") + word(368, 500, "No")
    boxes = []
    if field:
        for x, state in [(290, "Yes"), (350, "Off")]:
            (a, b), (c, d) = at(x, 499), at(x + 10, 509)
            boxes.append(
                box(0, 0, f"/AS/{state}").replace(
                    "/Rect[0 0 10 10]", f"/Rect[{min(a, c)} {min(b, d)} {max(a, c)} {max(b, d)}]"
                )
            )
    else:
        text += square(290, 499) + CROSS.format(x=293, y=502, r=297, t=506) + square(350, 499)
    data = f"q {matrix} cm\n{text}\nQ"
    own = {
        4: stream(data.encode()),
        100: f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Rotate {turn}/Contents 4 0 R/Resources<</Font<</F 5 0 R/Z 6 0 R>>>>/Annots[{'10 0 R 11 0 R' if field else ''}]>>",
    }
    return " ".join(lines(form(path, [], boxes, more=own)))


@pytest.mark.parametrize("turn", [0, 90, 270])
@pytest.mark.parametrize("field", [True, False])
def test_each_rotated_page_keeps_the_question_and_the_choices(tmp_path, turn, field):
    text = question(tmp_path / "turned.pdf", turn, field)
    assert "updates that the registrar sent during the year" in text, text
    assert "☒ Yes ☐ No" in text, text


def multi(path, *, field=False, left=False, height=10, align=1):
    title = word(72, 740, "Application", 14)
    draw, marks, fields = "", "", []
    expected = ["Application"]
    for i, y in enumerate((680, 619, 558)):
        label = [f"Agreement {i}", "requires the", "bank review"]
        x = 72 if left else 156
        for j, line in enumerate(label):
            draw += word(x, y + (align - j) * 12, line, 10)
        at = 138 if left else 140
        bottom = y + 3 - height / 2
        if field:
            fields.append(box(at, bottom, "/AS/Yes" if i == 1 else "/AS/Off", height=height))
        else:
            marks += square(at, bottom, height)
            if i == 1:
                marks += CROSS.format(x=at + 2, y=bottom + 2, r=at + height - 2, t=bottom + height - 2)
        sign = "☒" if i == 1 else "☐"
        expected += label + [sign] if left else [sign] + label
    got = said(form(path, [], fields, more={4: stream((title + draw + marks).encode())}))
    return got, " ".join(expected)


@pytest.mark.parametrize("field", [False, True])
@pytest.mark.parametrize("left", [False, True])
@pytest.mark.parametrize("align", [0, 1, 2])
def test_a_three_line_label_starts_or_ends_at_its_box(tmp_path, field, left, align):
    got, want = multi(tmp_path / "long.pdf", field=field, left=left, align=align)
    assert got == want


def test_three_independent_choices_do_not_form_one_label(tmp_path):
    text = ""
    for i, name in enumerate(["Agreement form", "requires the", "bank review"]):
        y = 700 - i * 13
        text += square(130, y - 2) + word(146, y, name, 10)
    assert " ".join(drawn(tmp_path / "stack.pdf", text)) == "☐ Agreement form ☐ requires the ☐ bank review"


def under(path, field, above, offset=0):
    title = word(72, 742, "Application", 14)
    prompt = word(72, 700, "Delivery method:", 10)
    y = 714 if above else 689
    text = word(148 + offset, y, "Pickup", 9) + word(223 + offset, y, "Courier", 9)
    fields = []
    marks = ""
    for x, checked in ((157 + offset, True), (234 + offset, False)):
        if field:
            fields.append(box(x, 698, "/AS/Yes" if checked else "/AS/Off"))
        else:
            marks += square(x, 698)
            if checked:
                marks += CROSS.format(x=x + 2, y=700, r=x + 8, t=706)
    draw = title + prompt + text + marks
    return said(form(path, [], fields, more={4: stream(draw.encode())}))


@pytest.mark.parametrize("field", [False, True])
@pytest.mark.parametrize("above", [False, True])
@pytest.mark.parametrize("offset", [0, 8, 24])
def test_two_centered_choices_keep_their_boxes_next_to_a_prompt(tmp_path, field, above, offset):
    got = under(tmp_path / "stacked.pdf", field, above, offset)
    assert "☒ Pickup ☐ Courier" in got, got
    assert got.count("Delivery method:") == 1
