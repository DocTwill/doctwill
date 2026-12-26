"""The signs and numbers that the items of a list in a PDF file begin with, and the lines that only look like
items: the lines of a dialogue, dates, rows of dots, boxes to tick and headings."""

from pathlib import Path

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas
from test_pdf_symbol_fonts import BEFORE, GOODS, document

LIST = "\n".join(f"- {words}" for words in GOODS)
# The items of a list whose sentences go on, as a dash often has them.
PARTS = ["flour from the mill by the river;", "butter from the farm on the hill;", "honey from the garden."]


def page(path: Path, runs):
    """The Markdown of runs at (x, y from the top, font, size, words)."""
    canvas = Canvas(str(path / "a.pdf"), pagesize=(612, 792), invariant=1)
    for x, y, font, size, words in runs:
        canvas.setFont(font, size)
        canvas.drawString(x, 792 - y, words)
    canvas.save()
    return doctwill.load(path / "a.pdf").content


def body(y, *lines, x=72):
    return [(x, y + 14 * n, "Helvetica", 11, words) for n, words in enumerate(lines)]


@pytest.mark.parametrize("reverse", [False, True], ids=["numbers-first", "texts-first"])
@pytest.mark.parametrize(
    "markers",
    [
        ["1.", "2.", "3.", "4."],
        ["(a)", "(b)", "(c)", "(d)"],
        ["a)", "b)", "c)", "d)"],
        ["3.2.1", "3.2.2", "3.2.3", "3.2.4"],
        ["①", "②", "③", "④"],
    ],
)
def test_separate_list_markers_join_their_text_once(tmp_path, markers, reverse):
    from test_pdf_laws import law

    words = [
        "Unplug the device before removing the cover.",
        "Rotate the latch toward the blue indicator.",
        "Pull the red handle before lifting the tray.",
        "Close the door and test the alarm system.",
    ]
    labels = [(72, 80 + 28 * n, mark) for n, mark in enumerate(markers)]
    items = [(180, 80 + 28 * n, word) for n, word in enumerate(words)]
    runs = items + labels if reverse else labels + items
    if markers[0] == "①":
        shown = law(tmp_path, [(800 - y, [(x, text, False)]) for x, y, text in runs], small=[])
    else:
        shown = page(tmp_path, [(x, y, "Helvetica", 11, text) for x, y, text in runs])
    lines = [line.replace("\\", "") for line in shown.splitlines() if line]
    assert lines == [f"{mark} {word}" for mark, word in zip(markers, words, strict=True)]


@pytest.mark.parametrize(
    "markers, values",
    [
        (["(1)", "(2)", "(3)"], ["Length = width", "Mass = distance / time", "Pressure = force / area"]),
        (["1.2", "1.3", "1.4"], ["Ground level", "First level", "Second level"]),
        (["1.", "2.", "3."], ["290.50", "391.00", "527.75"]),
    ],
)
def test_formula_labels_and_scales_are_not_list_markers(tmp_path, markers, values):
    rows = [(72, markers), (180, values)]
    runs = [(x, 80 + 28 * i, "Helvetica", 11, t) for x, items in rows for i, t in enumerate(items)]
    lines = page(tmp_path, runs).splitlines()
    for mark, value in zip(markers, values, strict=True):
        assert f"| {mark} | {value} |" in lines


@pytest.mark.parametrize("sign", "•▪◦⦁●○■□❖➢►▶✓⁃")
def test_one_line_with_the_sign_of_a_list_is_an_item(tmp_path: Path, sign):
    text = document(tmp_path, [[BEFORE], [0, f"  {GOODS[0]}"], [BEFORE]], "ABCDEF+Garamond", sign)
    kept = "□ " if sign == "□" else ""
    assert f"\n- {kept}{GOODS[0]}\n" in text


@pytest.mark.parametrize("sign", "*+·›»→⇒★−・")
def test_a_sign_of_other_texts_marks_items_where_lines_show_a_list(tmp_path: Path, sign):
    lines = [[BEFORE], *([0, f"  {words}"] for words in GOODS)]
    assert LIST in document(tmp_path, lines, "ABCDEF+Garamond", sign)


def test_the_middle_dot_of_japanese_touches_the_words_of_its_item(tmp_path: Path):
    lines = [[BEFORE], *([0, words] for words in GOODS)]
    assert LIST in document(tmp_path, lines, "ABCDEF+Garamond", "・")


def test_items_with_the_letter_o_keep_their_dashes_on_a_page_of_short_lines(tmp_path: Path):
    """The letter is no part of the text, so a page with a dash in its place has lost nothing."""
    words = [
        f"{kind} {place}"
        for kind in ("Flour", "Butter", "Honey")
        for place in ("in sacks", "in jars", "in boxes")
    ]
    runs = body(72, BEFORE)
    for n, item in enumerate(words):
        runs += [(72, 90 + 14 * n, "Courier", 11, "o"), (90, 90 + 14 * n, "Helvetica", 11, item)]
    assert "\n".join(f"- {item}" for item in words) in page(tmp_path, runs)


@pytest.mark.parametrize("sign", ["o", "–"])
def test_a_page_whose_lines_are_written_again_keeps_the_items_of_its_lists(tmp_path: Path, sign):
    """The sign of an amount that stands alone is lost at first, so that the lines are read again."""
    runs = body(72, BEFORE)
    for n, words in enumerate(GOODS):
        font = "Courier" if sign == "o" else "Helvetica"
        runs += [(72, 90 + 14 * n, font, 11, sign), (90, 90 + 14 * n, "Helvetica", 11, words)]
    for n, (words, amount) in enumerate([("Flour", "1,250.00"), ("Butter", "310.50"), ("Honey", "98.75")]):
        y = 160 + 20 * n
        runs += [
            (72, y, "Helvetica", 11, words),
            (300, y, "Helvetica", 11, "€"),
            (420, y, "Helvetica", 11, amount),
        ]
    text = page(tmp_path, runs)
    assert "€" in text
    assert LIST in text.replace("\n\n-", "\n-")


def test_the_boxes_of_a_form_stay_beside_their_words(tmp_path: Path):
    lines = [[BEFORE], [0, "  Flour from the mill"], [1, "  Honey from the garden"], [BEFORE]]
    text = document(tmp_path, lines, "ABCDEF+Garamond", "☐☑")
    assert "- ☐ Flour from the mill\n- ☑ Honey from the garden" in text


def test_a_bullet_that_stands_there_twice_marks_one_item(tmp_path: Path):
    """A program sets a bullet, and somebody typed another one."""
    runs = body(72, BEFORE)
    for n, words in enumerate(GOODS):
        y = 88 + 16 * n
        runs += [
            (72, y, "Helvetica", 11, "•"),
            (90, y, "Helvetica", 11, "•"),
            (99, y, "Helvetica", 11, words),
        ]
    assert LIST in page(tmp_path, runs)


def test_a_dash_that_stands_for_no_amount_is_no_item(tmp_path: Path):
    runs = [*body(72, BEFORE), *body(180, BEFORE)]
    for n, (words, amount) in enumerate([("Flour", "-"), ("Butter", "-"), ("Honey", "1,775.87")]):
        runs += [(72, 100 + 22 * n, "Helvetica", 11, words), (324, 100 + 22 * n, "Helvetica", 11, amount)]
    lines = page(tmp_path, runs).split("\n")
    assert "Honey 1,775.87" in lines
    assert not [line for line in lines if line.startswith("-")]


def test_a_dash_without_words_below_an_item_is_no_item(tmp_path: Path):
    runs = [*body(72, BEFORE), *body(88, "•"), *body(88, "Repairs of the year", x=90)]
    runs += [*body(104, "-", "-", "-", x=112), *body(160, BEFORE)]
    lines = page(tmp_path, runs).split("\n")
    assert [line for line in lines if line.startswith(("-", " "))] == ["- Repairs of the year"]


def test_a_circle_in_the_place_of_a_word_is_no_sign_of_a_list(tmp_path: Path):
    lines = [
        [0, 0, "ville, the ", 0, "th of May"],
        [0, "h", 0, " in the evening"],
        [0, "Flour for ", 0, "ville"],
    ]
    text = document(tmp_path, [[BEFORE], [], *lines, [], [BEFORE]], "ABCDEF+Garamond", "○")
    assert "○○ville, the ○th of May" in text
    assert "○h○ in the evening" in text
    assert "- Flour for ○ville" in text


def test_a_row_of_boxes_is_no_item(tmp_path: Path):
    lines = [[BEFORE], [0, " every day  ", 0, " on Mondays  ", 0, " never"], [BEFORE]]
    text = document(tmp_path, lines, "ABCDEF+Garamond", "☐")
    assert "\n☐ every day ☐ on Mondays ☐ never\n" in text


def test_a_sign_of_two_lines_apart_from_its_words_stands_before_them(tmp_path: Path):
    """The sign is of another font and stands three points lower than its words."""
    runs = body(72, BEFORE)
    for n, words in enumerate(GOODS):
        runs += [(90, 91 + 22 * n, "Helvetica", 11, words), (72, 94 + 22 * n, "Symbol", 12, "\u2022")]
    assert LIST in page(tmp_path, runs).replace("\n\n-", "\n-")


@pytest.mark.parametrize("dash", ["–", "—"])
@pytest.mark.parametrize("kind", ["tab", "parts", "wrapped"])
def test_dashes_mark_a_list_where_its_lines_show_one(tmp_path: Path, dash, kind):
    runs, y = body(72, BEFORE), 86
    for words in PARTS if kind == "parts" else GOODS:
        if kind == "tab":
            runs += [(72, y, "Helvetica", 11, dash), (90, y, "Helvetica", 11, words)]
        elif kind == "parts":
            runs.append((72, y, "Helvetica", 11, f"{dash} {words}"))
        else:
            runs.append(
                (72, y, "Helvetica", 11, f"{dash} {words}, which came on Monday in the morning with the cart")
            )
            y += 14
            runs.append(
                (72 + (17.2 if dash == "—" else 9.2), y, "Helvetica", 11, "and is kept on the shelf.")
            )
        y += 14
    text = page(tmp_path, runs)
    for words in PARTS if kind == "parts" else GOODS:
        assert f"\n- {words}" in text


def test_the_lines_of_a_dialogue_keep_their_dashes(tmp_path: Path):
    talk = [
        "– Good morning. Is the kitchen of the lodge open today?",
        "– It opens at eight, and the bread comes at nine.",
        "– Then I shall wait at the gate.",
    ]
    text = page(tmp_path, body(72, "They met at the gate of the lodge, and one of them spoke first.", *talk))
    for line in talk:
        assert line in text
    assert "\n- " not in text


def test_the_same_sign_at_both_ends_of_a_line_adorns_it(tmp_path: Path):
    lines = [[BEFORE], [], [0, " The goods of the year ", 0], [], [BEFORE]]
    assert "\nThe goods of the year\n" in document(tmp_path, lines, "ABCDEF+Garamond", "*")
    # The hyphen of a word that goes on in the next line is no such sign.
    lines = [[BEFORE], [0, " the keys of the ware-"], ["house and of the mill"], [BEFORE]]
    assert "- the keys of the warehouse and of the mill" in document(tmp_path, lines, "ABCDEF+Garamond", "-")


def test_an_item_goes_on_behind_the_dash_at_the_end_of_its_line(tmp_path: Path):
    lines = [
        "- flour - one sack from the mill by the river, and one from the town;",
        "- butter, which is kept in the cold cellar of the lodge by the gate -",
        "two boxes from the farm on the hill;",
        "- honey - ten jars from the garden.",
    ]
    text = page(tmp_path, [*body(72, "The cart brings on Monday:"), *body(86, *lines)])
    items = [line for line in text.split("\n") if line.startswith("- ")]
    assert len(items) == 3
    assert items[1].startswith("- butter, which") and items[1].endswith(
        "two boxes from the farm on the hill;"
    )


def test_the_words_between_dots_are_no_items(tmp_path: Path):
    line = "•  Flour  •  Butter  •  Honey  •  Salt  •"
    text = page(tmp_path, body(72, BEFORE, line, BEFORE))
    assert "\n- " not in text


@pytest.mark.parametrize("sign", ["•", "–"])
def test_an_item_in_large_type_is_no_heading(tmp_path: Path, sign):
    runs = body(72, *[BEFORE] * 6)
    for n, words in enumerate(GOODS):
        runs += [
            (72, 180 + 24 * n, "Helvetica-Bold", 16, sign),
            (92, 180 + 24 * n, "Helvetica-Bold", 16, words),
        ]
    text = page(tmp_path, runs)
    assert "#" not in text
    for words in GOODS:
        assert f"- **{words}**" in text


def test_a_number_behind_other_words_begins_no_item(tmp_path: Path):
    """A link parts the line of a heading before its date."""
    canvas = Canvas(str(tmp_path / "a.pdf"), pagesize=(612, 792), invariant=1)
    canvas.setFont("Helvetica-Bold", 18)
    canvas.drawString(72, 720, "Meeting of ")
    x = 72 + canvas.stringWidth("Meeting of ")
    canvas.drawString(x, 720, "4. January 2021")
    canvas.linkURL("https://lodge.example/4", (x, 716, x + canvas.stringWidth("4. January 2021"), 734))
    canvas.setFont("Helvetica", 11)
    for n in range(6):
        canvas.drawString(72, 690 - 14 * n, BEFORE)
    canvas.save()
    text = doctwill.load(tmp_path / "a.pdf").content
    assert "# Meeting of [4. January 2021](https://lodge.example/4)\n" in text


@pytest.mark.parametrize(
    ("words", "heading"), [("Section 1. Goods of the year", True), ("Table 1. Goods of the year", False)]
)
def test_the_number_of_a_table_makes_no_heading(tmp_path: Path, words, heading):
    runs = [(72, 72, "Helvetica-Bold", 14, words), *body(100, *[BEFORE] * 4)]
    assert page(tmp_path, runs).startswith("#") is heading


def test_the_numbers_of_items_are_not_bold(tmp_path: Path):
    runs = body(72, BEFORE)
    for n, words in enumerate(GOODS, 1):
        runs += [
            (72, 72 + 16 * n, "Helvetica-Bold", 11, f"{n}. {words.split()[0]}"),
            (125, 72 + 16 * n, "Helvetica", 11, " ".join(words.split()[1:])),
        ]
    text = page(tmp_path, runs)
    for n, words in enumerate(GOODS, 1):
        first, rest = words.split(maxsplit=1)
        assert f"\n{n}. **{first}** {rest}" in text


def test_a_date_in_bold_type_stays_as_it_is(tmp_path: Path):
    runs = [
        *body(72, BEFORE),
        (72, 100, "Helvetica-Bold", 11, "19. May 2021"),
        (150, 100, "Helvetica", 11, "the kitchen opens"),
    ]
    assert "**19. May 2021** the kitchen opens" in page(tmp_path, runs)


def test_a_box_before_an_amount_is_shown_once(tmp_path: Path):
    """No dash stands before an amount, which would look like a debt. The star is the sign of the item."""
    lines = [[BEFORE], [0, "  Flour from the mill"], [0, "  $10.00 for the school"], [BEFORE]]
    text = document(tmp_path, lines, "ABCDEF+Garamond", "❏")
    assert "\n* $10.00 for the school\n" in text


@pytest.mark.parametrize("sign", "•–")
def test_the_sign_behind_painted_blanks_begins_its_line(tmp_path: Path, sign):
    """The blanks stand for the space before an item, and say nothing about the line."""
    runs = body(72, BEFORE)
    for n, words in enumerate(GOODS):
        y = 90 + 14 * n
        runs += [(72, y, "Helvetica-Bold", 11, " " * 5), (87, y, "Helvetica", 11, f"{sign} {words}")]
    assert LIST in page(tmp_path, runs)
