"""Titles that are not in bold type: a number and a font of their own, or larger letters than their text."""

import doctwill
import pytest
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from test_pdf_paint import canvas
from test_pdf_section_numbers import BODY, headings

TEXT = [(line, "Helvetica", 11) for line in BODY]
NAMES = ["Study area", "Boats and captains", "Letters of the office"]


def page_of(path, parts, *, head=None):
    """Pages of paragraphs: a list of lines of (words, font, size) for each."""
    page = canvas(path)

    def begin():
        if head:
            page.setFont(head[1], head[2])
            page.drawString(72, 762, head[0])
        return 730

    y = begin()
    for lines in parts:
        if y < 72 + 14 * len(lines):
            page.showPage()
            y = begin()
        for words, font, size in lines:
            page.setFont(font, size)
            page.drawString(72, y, words)
            y -= 14
        y -= 14
    page.save()
    return path


def titled(names, font, size):
    return [part for name in names for part in ([(name, font, size)], TEXT)]


@pytest.mark.parametrize(
    ("font", "size"), [("Helvetica-Oblique", 11), ("Times-Roman", 11), ("Helvetica", 12)]
)
def test_a_title_with_a_number_and_a_look_of_its_own_is_a_heading(tmp_path, font, size):
    names = [f"2.{i} {name}" for i, name in enumerate(NAMES, 1)]
    path = page_of(tmp_path / "numbers.pdf", [TEXT, *titled(names, font, size)])
    assert headings(path) == names


def test_a_number_in_the_type_of_the_text_makes_no_heading(tmp_path):
    names = [f"2.{i} {name}" for i, name in enumerate(NAMES, 1)]
    assert headings(page_of(tmp_path / "same.pdf", [TEXT, *titled(names, "Helvetica", 11)])) == []


def test_larger_titles_in_a_font_of_their_own_are_headings_where_two_look_alike(tmp_path):
    path = page_of(tmp_path / "larger.pdf", [TEXT, *titled(NAMES, "Times-Roman", 11.5)])
    assert headings(path) == NAMES
    path = page_of(tmp_path / "one.pdf", [TEXT, *titled(NAMES[:1], "Times-Roman", 11.5)])
    assert headings(path) == []


@pytest.mark.parametrize("gap", [" ", "    "])
def test_the_last_line_of_a_list_is_no_title(tmp_path, gap):
    """Songs with a number and names without one: the last one stands above the text that follows."""
    songs = [(f"{i}.{gap}{name}", "Times-Roman", 12) for i, name in enumerate(NAMES, 1)]
    names = [(name, "Times-Roman", 12) for name in NAMES]
    parts = [TEXT, *[[song] for song in songs], TEXT, *[[name] for name in names], TEXT]
    assert headings(page_of(tmp_path / "items.pdf", parts * 2)) == []


def test_a_paragraph_with_a_number_above_the_next_one_is_no_title(tmp_path):
    """The text below it belongs to the next number."""
    clauses = [
        (f"2.{i} The engine is measured at {90 + i} dB on the quay", "Times-Roman", 11) for i in (1, 3)
    ]
    titles = [(f"2.{i} Noise.", "Helvetica-Bold", 11) for i in (2, 4)]
    parts = [part for clause, title in zip(clauses, titles) for part in ([clause], [title, *TEXT])]
    found = headings(page_of(tmp_path / "clauses.pdf", [TEXT, *parts]))
    assert not {clause[0] for clause in clauses} & set(found)


def test_a_line_right_below_a_name_and_a_formula_are_no_titles(tmp_path):
    below = [
        [(name, "Helvetica-Bold", 11), (post, "Times-Roman", 12), *TEXT]
        for name, post in [("Emily Smith", "Clerk of the harbour"), ("John Miller", "Captain")]
    ]
    formula = [("N × Max (Floor, 100 + P × Performance)", "Times-Italic", 12)]
    parts = [TEXT, *below, formula, TEXT, formula, TEXT]
    found = headings(page_of(tmp_path / "names.pdf", parts))
    assert not {"Clerk of the harbour", "Captain", formula[0][0]} & set(found)


def test_a_line_above_the_names_of_columns_is_no_title(tmp_path):
    """The place of each station, in larger letters above its table."""
    path = tmp_path / "stations.pdf"
    page = canvas(path)
    y = 740
    for place in ["Inlet near the old mill", "Harbour below the bridge", "River at the ferry"]:
        page.setFont("Times-Roman", 12)
        page.drawString(72, y, place)
        page.setFont("Helvetica", 11)
        for row in [["Date", "Depth", "Colour", "Time"], *[["3 May", "0.5", "190", "14:35"]] * 5]:
            y -= 14
            for column, words in enumerate(row):
                page.drawString(72 + 45 * column, y, words)
        y -= 40
    page.save()
    assert headings(path) == []


def test_a_light_running_head_is_no_heading(tmp_path):
    head = ("Yearbook of the harbour office", "Times-Italic", 12)
    path = page_of(tmp_path / "running.pdf", [TEXT] * 24, head=head)
    assert headings(path) == []


def test_a_light_title_stands_below_a_bold_one(tmp_path):
    bold = [("2. Methods", "Helvetica-Bold", 11)]
    light = titled(["2.1 Study area", "2.2 Boats and captains"], "Helvetica-Oblique", 11)
    path = page_of(
        tmp_path / "levels.pdf", [TEXT, bold, TEXT, *light, [("3. Results", "Helvetica-Bold", 11)], TEXT]
    )
    found = [b["level"] for b in doctwill.load(path).blocks if b["kind"] == "heading"]
    assert found == [1, 2, 2, 1]


def test_a_label_of_a_drawing_above_its_caption_is_no_title(tmp_path):
    """The labels are set in the font of the drawing, and the caption reads as a text below them."""
    label = [("Reducing step", "Times-Roman", 12)]
    caption = [("Figure 1. The way of the harbour dues", "Helvetica", 11), *TEXT]
    parts = [
        TEXT,
        label,
        caption,
        TEXT,
        label,
        [("Figure 2. Dues of the ferry", "Helvetica", 11), *TEXT],
        TEXT,
    ]
    assert headings(page_of(tmp_path / "labels.pdf", parts)) == []


def test_a_line_to_write_on_is_no_heading(tmp_path):
    """A line to write on heads nothing in larger letters either, and the field above it is no title."""
    names = ["Notes of the clerk", "Boats and captains"]
    form = [
        [("Harbour clerk: Emily Smith", "Helvetica-Bold", 11)],
        [("Decided by: ____________________ on 30 June", "Helvetica-Bold", 11)],
        [("Signature: ______________", "Helvetica-Bold", 16)],
    ]
    path = page_of(tmp_path / "form.pdf", [*titled(names, "Helvetica-Bold", 11), *form, TEXT])
    assert headings(path) == names


def test_larger_titles_in_the_font_of_the_text_are_headings_where_two_look_alike(tmp_path):
    path = page_of(tmp_path / "larger.pdf", [TEXT, *titled(NAMES, "Helvetica", 12.5)])
    assert headings(path) == NAMES
    path = page_of(tmp_path / "one.pdf", [TEXT, *titled(NAMES[:1], "Helvetica", 12.5)])
    assert headings(path) == []
    path = page_of(tmp_path / "hardly.pdf", [TEXT, *titled(NAMES, "Helvetica", 11.5)])
    assert headings(path) == []


def test_the_name_of_an_author_above_an_address_is_no_title(tmp_path):
    places = [
        "Office of the Harbour and the Letters of the Town",
        "University of the Islands, Department of Boats and Nets",
        "office@harbour.example",
    ]
    names = ["Jane Doe", "John Roe", "Ada Poe"]
    parts = [[(name, "Helvetica", 12.5), *((line, "Helvetica", 11) for line in places)] for name in names]
    assert headings(page_of(tmp_path / "authors.pdf", [*parts, TEXT, TEXT])) == []


def test_japanese_titles_have_wide_digits_and_a_font_without_serifs(tmp_path):
    serif, sans = "HeiseiMin-W3", "HeiseiKakuGo-W5"
    for font in (serif, sans):
        pdfmetrics.registerFont(UnicodeCIDFont(font))
    lines = [
        "港の事務所は令和7年の春に川の向こう側へ移り、窓口の数も二",
        "倍になりました。古い建物は町の人たちが集まる場所として使わ",
        "れ、毎月15日には市が立ちます。",
    ]
    text = [(line, serif, 11) for line in lines]
    names = ["１．港の概要", "２．船の数", "３．事務所の手紙"]
    parts = [part for name in names for part in ([(name, sans, 11)], text)]
    assert headings(page_of(tmp_path / "wide.pdf", [text, *parts])) == names
    # In the type of the text they are items.
    parts = [part for name in names for part in ([(name, serif, 11)], text)]
    assert headings(page_of(tmp_path / "items.pdf", [text, *parts])) == []


@pytest.mark.parametrize(("letters", "found"), [("ABC", 0), ("abc", 0), ("BDF", 2)])
def test_the_first_item_of_a_list_with_letters_is_no_title(tmp_path, letters, found):
    """Its number can be set in another font than those of the next ones."""
    rest = "and everything belonging to them, along the quay as well as throughout the older books"
    items = [
        [(f"{letter}. {name} {rest}", "Times-Roman", 11 if i else 12.5)]
        for i, (letter, name) in enumerate(zip(letters, NAMES, strict=True))
    ]
    path = page_of(tmp_path / "list.pdf", [TEXT, *items, TEXT, *items, TEXT])
    assert len(headings(path)) == found
