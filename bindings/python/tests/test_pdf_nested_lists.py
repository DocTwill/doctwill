"""Lists inside lists: an item stands under the item that it belongs to."""

import doctwill
import pytest
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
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


def test_letters_in_brackets_below_a_number_keep_a_line_each(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    canvas.drawString(72, 700, "28. Some lessons of the project are as follows:")
    entries = [
        "(a) the scope is matched with the means;",
        "(b) the risks are watched;",
        "(c) the costs are known.",
    ]
    for i, words in enumerate(entries):
        canvas.drawString(72 + canvas.stringWidth("28. ", FONT, SIZE), 683 - 17 * i, words)
    canvas.save()
    lines = doctwill.load(tmp_path / "a.pdf").content.split("\n")
    assert [line.strip() for line in lines if line.strip().startswith("(")] == entries


def test_only_the_rest_of_a_sentence_joins_an_item_from_further_away(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    y = 700
    for sign, words in [
        ("•", "The stores of the lodge are kept in the dry room below the kitchen and"),
        ("", "Garden."),
        ("•", "The cook writes down each evening what was taken from the dry room."),
        ("", "Guests who bring their own food can use the shelf beside the door."),
    ]:
        canvas.drawString(72, y, sign)
        canvas.drawString(86, y, words)
        y -= 17
    canvas.save()
    lines = doctwill.load(tmp_path / "a.pdf").content.split("\n")
    assert "- The stores of the lodge are kept in the dry room below the kitchen and Garden." in lines
    assert "- The cook writes down each evening what was taken from the dry room." in lines


def slide(path, lines, *, font, number="", large=24):
    """Markdown of a slide with small print at its foot. The lines at (x, sign, words) are in large type,
    1.54 em apart, and a sign stands 30 points before its words."""
    pdfmetrics.registerFont(UnicodeCIDFont("HeiseiKakuGo-W5"))
    canvas = Canvas(str(path / "a.pdf"), pagesize=(720, 540), invariant=1)
    canvas.setFont("Helvetica-Bold", 32)
    canvas.drawString(50, 480, "Stores")
    for i, (x, sign, words) in enumerate(lines):
        canvas.setFont("Helvetica", large)
        canvas.drawString(x - 30, 420 - 37 * i, sign)
        canvas.setFont(font, 24)
        canvas.drawString(x, 420 - 37 * i, words)
    canvas.setFont("Helvetica", 10)
    canvas.drawString(650, 427 - 37 * len(lines), number)
    for i in range(6):
        canvas.drawString(50, 110 - 13 * i, "The small print at the foot says where the numbers are from.")
    canvas.save()
    return doctwill.load(path / "a.pdf").content


@pytest.mark.parametrize("signs", ["••", "--", ("1.", "2.")], ids=["bullet", "dash", "number"])
@pytest.mark.parametrize("script", ["japanese", "latin"])
def test_a_wrapped_line_in_large_type_stays_in_its_item(tmp_path, signs, script):
    font, blank = ("HeiseiKakuGo-W5", "") if script == "japanese" else ("Helvetica", " ")
    first = ["北部の農場の収穫は港に近い古い", "倉庫に保管されていることが多", "いです。"]
    second = ["どの倉庫にも袋を数える管理人が", "います。"]
    if script == "latin":
        first = ["The farms in the north keep the", "Harvest of the year in the barns of", "Elsdon Harbour."]
        second = ["Every barn has a keeper from the", "Council of Elsdon."]
    lines = [(110, signs[0] if words is first[0] else "", words) for words in first]
    lines += [(110, signs[1] if words is second[0] else "", words) for words in second]
    found = slide(tmp_path, lines, font=font).split("\n")
    marks = ["- ", "- "] if signs[0] != "1." else ["1. ", "2. "]
    want = [mark + blank.join(item) for mark, item in zip(marks, (first, second), strict=True)]
    assert [line.replace(" ", "") for line in found if line.startswith(tuple(marks))] == [
        line.replace(" ", "") for line in want
    ]


def test_a_sign_larger_than_its_words_does_not_change_the_level(tmp_path):
    lines = [(110, "•", "Barns of the north"), (132, "-", "The farms in the north keep the")]
    lines += [(132, "", "Harvest of the year there."), (132, "-", "Every barn has a keeper")]
    want = [
        "- Barns of the north",
        "  - The farms in the north keep the Harvest of the year there.",
        "  - Every barn has a keeper",
    ]
    assert "\n".join(want) in slide(tmp_path, lines, font="Helvetica", large=48)


def test_the_number_of_a_slide_is_no_part_of_the_last_item(tmp_path):
    last = "Barns of the south and stores of the harbour"
    lines = [(110, "•", "Barns of the north"), (110, "•", last)]
    found = slide(tmp_path, lines, font="Helvetica", number="27").split("\n")
    assert f"- {last}" in found and "27" in found


def test_a_heading_in_large_type_below_a_list_stays_a_heading(tmp_path):
    lines = [(110, "•", "Barns of the north"), (110, "•", "Barns of the south"), (80, "", "Farms of Elsdon")]
    assert "## Farms of Elsdon" in slide(tmp_path, lines, font="Helvetica").split("\n")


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
