"""Lists inside lists: an item stands under the item that it belongs to."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas

FONT, SIZE = "Helvetica", 11


def text(path, lines, *, split=True):
    """Markdown of lines at (x, marker, words): the words start 14 points behind the marker, or right
    behind it in the same run."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    y = 780
    for x, marker, words in lines:
        canvas.setFont(FONT, SIZE)
        if marker and split:
            canvas.drawString(x, y, marker)
            canvas.drawString(x + 14, y, words)
        else:
            canvas.drawString(x, y, f"{marker} {words}".strip())
        y -= 15
    canvas.save()
    return doctwill.load(path / "a.pdf").content


INTRO = (72, "", "The kitchen of the lodge keeps these goods in store all year:")


def items(first, second):
    return [
        INTRO,
        (90, first[0], "Flour from the mill by the river"),
        (108, second[0], "white flour for the bread"),
        (108, second[1], "dark flour for the crust"),
        (90, first[1], "Butter from the farm on the hill"),
        (108, second[0], "salted butter in tins"),
        (90, first[2], "Honey from the garden"),
    ]


def outline(first, second, inner):
    return "\n".join(
        [
            f"{first[0]} Flour from the mill by the river",
            f"{inner}{second[0]} white flour for the bread",
            f"{inner}{second[1]} dark flour for the crust",
            f"{first[1]} Butter from the farm on the hill",
            f"{inner}{second[0]} salted butter in tins",
            f"{first[2]} Honey from the garden",
        ]
    )


@pytest.mark.parametrize("split", [True, False], ids=["apart", "one run"])
@pytest.mark.parametrize("sign", ["•", "–"], ids=["bullet", "dash"])
def test_a_list_in_a_list_is_indented(tmp_path, sign, split):
    markdown = text(tmp_path, items("•••", [sign, sign]), split=split)
    assert outline("---", "--", "  ") in markdown


@pytest.mark.parametrize("split", [True, False], ids=["apart", "one run"])
def test_letters_under_numbers_are_indented(tmp_path, split):
    markdown = text(tmp_path, items(["1.", "2.", "3."], ["a)", "b)"]), split=split)
    assert outline(["1.", "2.", "3."], ["a)", "b)"], "   ") in markdown


def test_bullets_under_numbers_are_indented(tmp_path):
    markdown = text(tmp_path, items(["1.", "2.", "3."], "••"))
    assert outline(["1.", "2.", "3."], "--", "   ") in markdown


def test_the_items_of_one_list_stay_at_one_level(tmp_path):
    lines = [(90, "•", f"Goods of shelf {n} in the store") for n in "ABCD"]
    markdown = text(tmp_path, [INTRO, *lines])
    assert "\n".join(f"- Goods of shelf {n} in the store" for n in "ABCD") in markdown


def test_lists_apart_from_each_other_start_at_the_margin(tmp_path):
    second = [
        (72, "", "The cellar below the kitchen keeps these goods in the dark:"),
        (108, "•", "Potatoes in sacks"),
        (108, "•", "Apples on straw"),
    ]
    markdown = text(tmp_path, [*items("•••", "••"), *second])
    assert "\n- Potatoes in sacks\n- Apples on straw" in markdown


def test_a_dash_at_the_margin_opens_no_list(tmp_path):
    talk = [
        (72, "", "They met at the gate of the lodge and one of them spoke first."),
        (72, "–", "Good morning, is the kitchen open"),
        (72, "–", "It opens at eight"),
    ]
    markdown = text(tmp_path, talk, split=False)
    assert "– Good morning, is the kitchen open" in markdown
    assert "– It opens at eight" in markdown


def test_numbers_apart_from_their_words_keep_one_line_each(tmp_path):
    lines = [(90, f"{n}.", f"Step {n} of the recipe for the bread") for n in range(1, 5)]
    markdown = text(tmp_path, [INTRO, *lines])
    for n in range(1, 5):
        assert f"\n{n}. Step {n} of the recipe for the bread" in markdown


@pytest.mark.parametrize("sign", ["-", "*"])
def test_a_sign_that_several_lines_begin_with_marks_a_list(tmp_path, sign):
    goods = ["Flour from the mill by the river", "Butter from the farm on the hill", "Honey from the garden"]
    markdown = text(tmp_path, [INTRO, *((72, sign, words) for words in goods)], split=False)
    assert "\n".join(f"- {words}" for words in goods) in markdown


def test_a_letter_of_another_font_marks_a_list(tmp_path):
    """Word processors print the letter o of a typewriter font for a small circle."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    goods = ["white flour for the bread", "dark flour for the crust", "salted butter in tins"]
    canvas.setFont(FONT, SIZE)
    canvas.drawString(72, 780, INTRO[2])
    for n, words in enumerate(goods):
        canvas.setFont("Courier", SIZE)
        canvas.drawString(108, 765 - 15 * n, "o")
        canvas.setFont(FONT, SIZE)
        canvas.drawString(126, 765 - 15 * n, words)
    canvas.save()
    markdown = doctwill.load(tmp_path / "a.pdf").content
    assert "\n".join(f"- {words}" for words in goods) in markdown


def test_a_wrapped_line_that_begins_with_a_dash_is_no_item(tmp_path):
    lines = [
        INTRO,
        (90, "•", "Flour from the mill by the river, white for the bread and dark for the crust of it"),
        (104, "", "– the miller brings both on the first day of the month, or on the second in winter"),
        (90, "•", "Butter from the farm on the hill"),
    ]
    markdown = text(tmp_path, lines)
    assert "crust of it – the miller brings both on the first day" in markdown


def test_a_paragraph_below_a_list_is_no_part_of_its_last_item(tmp_path):
    goods = [(90, "•", "Flour from the mill"), (90, "•", "Honey from the garden")]
    below = (72, "", "The cellar below the kitchen keeps the wine and the beer for the guests.")
    markdown = text(tmp_path, [INTRO, *goods, below])
    assert "- Honey from the garden\n\nThe cellar below the kitchen" in markdown


def test_a_wrapped_line_at_the_margin_stays_in_its_item(tmp_path):
    lines = [
        INTRO,
        (90, "1.", "The miller by the river brings the flour on the first day of the month and in"),
        (72, "", "winter on the second one."),
        (90, "2.", "The farm on the hill brings the butter."),
    ]
    markdown = text(tmp_path, lines)
    assert "of the month and in winter on the second one.\n2. The farm" in markdown


@pytest.mark.parametrize("below", ["", "Goals and targets"])
def test_a_bold_heading_with_a_letter_has_no_list_inside(tmp_path, below):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    items = [
        ("11.", "The project had four parts, and each of them had its own budget"),
        ("12.", "The aim of the project was kept, and so were the outcomes and the targets"),
        ("13.", "The budget was cut in the second year of the project by a tenth"),
    ]
    lines = [items[0], ("B.", "Changes of the plan"), ("", below), *items[1:]]
    y = 780
    for mark, words in lines:
        bold = mark in ("B.", "")
        canvas.setFont(FONT + "-Bold" * bold, SIZE)
        canvas.drawString(60 if bold else 73, y, mark)
        canvas.drawString(73 if bold else 100, y, words)
        y -= 15 * bool(words)
    canvas.save()
    lines = doctwill.load(tmp_path / "a.pdf").content.splitlines()
    for mark, words in items:
        assert f"{mark} {words}" in lines


def test_a_bold_item_with_a_bullet_can_have_a_list_inside(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    lines = [
        ("\u2022", "Flour"),
        ("-", "white flour for the bread"),
        ("-", "dark flour for the crust"),
        ("\u2022", "Butter"),
        ("-", "salted butter in tins"),
    ]
    for n, (mark, words) in enumerate(lines):
        bold = mark != "-"
        canvas.setFont(FONT + "-Bold" * bold, SIZE)
        canvas.drawString(72 if bold else 90, 780 - 15 * n, mark)
        canvas.drawString(84 if bold else 102, 780 - 15 * n, words)
    canvas.save()
    markdown = doctwill.load(tmp_path / "a.pdf").content.replace("*", "")
    wanted = ["  " * (mark == "-") + f"- {words}" for mark, words in lines]
    assert markdown.splitlines() == wanted
