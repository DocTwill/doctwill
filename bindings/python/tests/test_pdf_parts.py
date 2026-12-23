"""The name and the number of a part, "Article 5", head it in every type, and so does the title below them."""

import doctwill
import pytest
from test_pdf_bold_titles import levels
from test_pdf_paint import canvas
from test_pdf_section_numbers import BODY, headings

TEXT = [(line, "") for line in BODY]
FONTS = {"": "Helvetica", "bold": "Helvetica-Bold", "italic": "Helvetica-Oblique"}


def page_of(path, parts, *, center=True, footer=None):
    """Pages of paragraphs: a list of lines of (words, type) for each, 11 point. A line that is not of the
    text stands in the middle of the page or at its left edge."""
    page = canvas(path)

    def begin():
        if footer:
            page.setFont("Helvetica", 9)
            page.drawString(72, 760, footer)
        return 730

    y = begin()
    for lines in parts:
        if y < 72 + 14 * len(lines):
            page.showPage()
            y = begin()
        for words, style in lines:
            page.setFont(FONTS[style], 11)
            if center and words not in BODY:
                page.drawCentredString(306, y, words)
            else:
                page.drawString(72, y, words)
            y -= 14
        y -= 14
    page.save()
    return path


def pages(path):
    """The pages of the headings."""
    return [b["source"]["page"] for b in doctwill.load(path).blocks if b["kind"] == "heading"]


@pytest.mark.parametrize("center", [True, False])
def test_the_number_of_a_part_heads_it_in_every_type(tmp_path, center):
    titles = [
        "Article 1",
        "Artikel 2",
        "Artículo 3",
        "Art. 4",
        "5. cikk",
        "6 straipsnis",
        "§ 7",
        "8 §",
        "Chapter Nine",
        "Annex B",
        "TITRE II",
        "ANNEXE",
    ]
    parts = [part for title in titles for part in ([(title, "")], TEXT)]
    assert headings(page_of(tmp_path / "parts.pdf", parts, center=center)) == titles


@pytest.mark.parametrize(
    "title, style",
    [
        ("Scope of the rules", "bold"),
        ("Scope of the rules", "italic"),
        ("(Scope of the rules)", "italic"),
        ("SCOPE OF THE RULES", ""),
    ],
)
def test_the_title_below_a_number_is_one_step_below_it(tmp_path, title, style):
    parts = [[("Harbour rules", "bold")], TEXT]
    for number in "123":
        parts += [[(f"Article {number}", "")], [(title, style)], TEXT]
    found = levels(page_of(tmp_path / "titles.pdf", parts))
    assert [words for words, _ in found] == [
        "Harbour rules",
        *["Article 1", title, "Article 2", title, "Article 3", title],
    ]
    articles = {level for words, level in found if words.startswith("Article")}
    titles = {level for words, level in found if words == title}
    assert len(articles) == len(titles) == 1 and titles.pop() == articles.pop() + 1


def test_a_plain_line_below_a_number_is_no_title(tmp_path):
    parts = []
    for number, first in zip("123", ["The harbour", "Every captain", "No boat"]):
        parts += [[(f"Article {number}", "")], [(first, "")], TEXT]
    assert headings(page_of(tmp_path / "plain.pdf", parts)) == ["Article 1", "Article 2", "Article 3"]


def test_the_names_of_parts_in_lists_and_sentences_are_no_headings(tmp_path):
    parts = [
        # A list of the parts.
        [("Article 1", "")],
        [("Article 2", "")],
        [("Article 3", "")],
        TEXT,
        # Another one, with their titles.
        [("Annex A", "")],
        [("Letters of the captains", "")],
        [("Annex B", "")],
        [("Letters of the harbour", "")],
        [("Annex C", "")],
        [("Letters of the town", "")],
        TEXT,
        [("Chapter 1 ........................................ 12", "")],
        TEXT,
        # A sentence can break there.
        [("A captain has the rights that are laid down in", "")],
        [("Article 5", "")],
        [("of the rules of the harbour.", "")],
        TEXT,
        # What a shop sells, a lesson, and a reference.
        [("Art. 1407", "")],
        TEXT,
        [("Unit 19", "")],
        TEXT,
        [("Article 5(2)", "")],
        TEXT,
        # The last line of the page has no text.
        [("Article 9", "")],
    ]
    assert headings(page_of(tmp_path / "lists.pdf", parts, center=False)) == []


def test_the_list_below_the_name_of_the_annexes_is_no_heading(tmp_path):
    items = ["A. RULES OF THE HARBOUR", "B. LETTERS OF THE CAPTAINS", "C. DUES OF THE BOATS"]
    parts = [TEXT, [("ANNEXES", "")], *([(item, "")] for item in items), TEXT]
    assert headings(page_of(tmp_path / "list.pdf", parts, center=False)) == ["ANNEXES"]
    parts = [TEXT, [("ANNEXES", "")], [(items[0], "")], TEXT]
    assert headings(page_of(tmp_path / "one.pdf", parts, center=False)) == ["ANNEXES", items[0]]


def test_a_part_above_every_page_is_its_running_head(tmp_path):
    path = page_of(tmp_path / "running.pdf", [TEXT] * 60, footer="Chapter 4")
    assert "# Chapter 4" not in doctwill.load(path).content


def test_the_parts_of_a_law_have_their_levels(tmp_path):
    parts = []
    for chapter, first in (("I", 1), ("II", 3)):
        parts += [[(f"CHAPTER {chapter}", "bold")], [("GENERAL RULES", "bold")]]
        for number in (first, first + 1):
            parts += [[(f"Article {number}", "italic")], [("Scope of the rules", "bold")], TEXT]
    found = levels(page_of(tmp_path / "law.pdf", parts))
    names = [(words.split()[0], level) for words, level in found]
    chapter, articles = [("CHAPTER", 1), ("GENERAL", 2)], [("Article", 3), ("Scope", 4)]
    assert names == [*chapter, *articles, *articles] * 2


def test_a_number_at_the_foot_of_a_page_heads_the_text_overleaf(tmp_path):
    parts = []
    for number in "123":
        parts += [[(f"Article {number}", "")], TEXT]
    # Eleven paragraphs of three lines and a number fill a page.
    path = page_of(tmp_path / "foot.pdf", [*parts, *[TEXT] * 5, [("Article 4", "")], TEXT])
    assert pages(path) == [1] * 4, "the last one ends page 1"
    assert headings(path) == ["Article 1", "Article 2", "Article 3", "Article 4"]


def test_an_entry_of_several_lines_in_a_list_of_contents_is_no_heading(tmp_path):
    entries = [
        (
            "Chapter 1",
            ["The harbour, its boats, and what the captains of the town", "have to pay for them", 12],
        ),
        ("Chapter 2", ["The signals that a boat gives at night, and the answers", "of the pilots", 34]),
    ]
    page = canvas(tmp_path / "contents.pdf")
    page.setFont("Helvetica", 11)
    y = 740
    for name, (first, second, number) in entries:
        page.drawCentredString(306, y, name)
        page.drawString(72, y - 28, first)
        page.drawString(72, y - 42, second)
        page.drawString(500, y - 42, str(number))
        dots = "." * int((490 - 76 - page.stringWidth(second, "Helvetica", 11)) / 3.06)
        page.drawString(76 + page.stringWidth(second, "Helvetica", 11), y - 42, dots)
        y -= 84
    page.showPage()
    page.setFont("Helvetica", 11)
    for i, line in enumerate([*BODY, "", "Chapter 1", "", *BODY]):
        page.drawString(72, 740 - 14 * i, line)
    page.save()
    assert pages(tmp_path / "contents.pdf") == [2]


def test_the_titles_of_a_list_of_contents_are_no_headings(tmp_path):
    """The names of the parts stand over the entries of their sections, in the look that they have in the text."""
    page = canvas(tmp_path / "book.pdf")
    names = ["GENERAL PART", "SPECIAL PART", "FINAL PART"]
    y = 740
    for number, name in enumerate(names, 1):
        page.setFont("Helvetica-Bold", 11)
        page.drawCentredString(306, y, f"CHAPTER {number}")
        page.drawCentredString(306, y - 14, name)
        page.setFont("Helvetica", 11)
        for i, entry in enumerate(["Boats", "Captains", "Letters"]):
            page.drawString(72, y - 42 - 14 * i, entry + "." * 120)
            page.drawRightString(540, y - 42 - 14 * i, str(10 * number + i))
        y -= 112
    for number, name in enumerate(names, 1):
        page.showPage()
        page.setFont("Helvetica-Bold", 11)
        page.drawCentredString(306, 700 - number, f"CHAPTER {number}")
        page.drawCentredString(306, 686 - number, name)
        page.setFont("Helvetica", 11)
        for i, line in enumerate(BODY * 3):
            page.drawString(72, 658 - 14 * i, line)
    page.save()
    found = [name for number, name in enumerate(names, 1) for name in (f"CHAPTER {number}", name)]
    assert headings(tmp_path / "book.pdf") == found and 1 not in pages(tmp_path / "book.pdf")


def test_a_part_with_its_text_beside_it_is_no_heading(tmp_path):
    page = canvas(tmp_path / "margin.pdf")
    page.setFont("Helvetica", 11)
    text = [
        "The letter that the office sends to the captains of the town in the first week",
        "of each year is sent with the answers that it has had from them in the year",
        "before that one, and with the names of the boats:",
    ]
    y = 740
    for number in range(1, 5):
        page.drawString(72, y, f"Article {number}")
        for x, words in [(180, text), (200, ["a) the boats of the harbour;", "b) all other boats."])]:
            for line in words:
                page.drawString(x, y, line)
                y -= 14
            y -= 4
    page.save()
    assert headings(tmp_path / "margin.pdf") == []


def test_a_part_between_the_words_of_a_foot_is_no_heading(tmp_path):
    page = canvas(tmp_path / "foot.pdf")
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 740 - 14 * i, line)
    for x, words in [(72, "Form 4 of the harbour"), (290, "SCHEDULE E"), (440, "Office of the town")]:
        page.drawString(x, 40, words)
    page.save()
    assert headings(tmp_path / "foot.pdf") == []


def test_a_part_beside_the_running_head_is_none(tmp_path):
    """Each page of a code names the first or the last of its sections in its head."""
    path = tmp_path / "code.pdf"
    page = canvas(path)
    for number in range(1, 9):
        page.setFont("Helvetica", 11)
        page.drawString(72, 750, f"§ 6-{7 * number}")
        page.drawCentredString(306, 750, "CODE OF THE HARBOUR")
        for i, line in enumerate(BODY * 6):
            page.drawString(72, 712 - 5 * number - 14 * i, line)
        page.showPage()
    page.save()
    assert headings(path) == []


def test_a_part_beside_its_title_at_the_top_of_a_page_is_a_heading(tmp_path):
    path = tmp_path / "titles.pdf"
    page = canvas(path)
    titles = ["Boats that need a captain", "Letters that need an answer", "Rules that nobody has read"]
    for number, name in enumerate(titles, 1):
        page.setFont("Helvetica", 11)
        page.drawString(72, 750 - number, f"Article {number}")
        page.setFont("Helvetica-Bold", 11)
        page.drawString(170, 750 - number, name)
        page.setFont("Helvetica", 11)
        for i, line in enumerate(BODY * 4):
            page.drawString(72, 725 - number - 14 * i, line)
        page.showPage()
    page.save()
    names = [words for i, name in enumerate(titles, 1) for words in (f"Article {i}", name)]
    assert headings(path) == names


def test_the_columns_beside_a_number_do_not_hide_it(tmp_path):
    """A gazette: three narrow columns, and the numbers of the articles stand in lines of the other two."""
    page = canvas(tmp_path / "columns.pdf")
    page.setFont("Helvetica", 9)
    for column in range(3):
        x, y = 60 + 170 * column, 740 - 33 * column
        for number in range(1, 5):
            page.drawCentredString(x + 75, y, f"{number + 4 * column}. cikk")
            y, line = y - 22, ""
            for word in " ".join(BODY).split():
                if page.stringWidth(f"{line} {word}", "Helvetica", 9) > 150:
                    page.drawString(x, y, line)
                    line, y = "", y - 11
                line = f"{line} {word}".strip()
            page.drawString(x, y, line)
            y -= 22
    page.save()
    assert headings(tmp_path / "columns.pdf") == [f"{number}. cikk" for number in range(1, 13)]


def test_an_annex_can_quote_the_next_one(tmp_path):
    """A law that changes another one: the new annex stands in quotes right below the number of this one."""
    parts = [[("Article 1", "")], TEXT, [("Annex I", "")], [("“Annex IVa", "")], TEXT, TEXT]
    assert headings(page_of(tmp_path / "quoted.pdf", parts)) == ["Article 1", "Annex I", "“Annex IVa"]


def test_a_part_is_no_value_and_no_item(tmp_path):
    parts = [
        TEXT,
        [("HAS ADOPTED THESE RULES:", "")],
        [("1 artikla", "")],
        TEXT,
        [("1. The captain pays for the boat.", "")],
        [("2. The pilot pays for nothing.", "")],
        [("2. artikla", "")],
        [("1. The office answers each letter.", "")],
        [("2. The town reads the answers.", "")],
    ]
    path = page_of(tmp_path / "items.pdf", parts, center=False)
    assert headings(path) == ["1 artikla", "2. artikla"]


def test_small_letters_refer_to_a_part(tmp_path):
    """Below the name of a schedule stands the section that it belongs to."""
    parts = [[("Schedule 1 Dictionary", "bold")], [("section 6", "")], TEXT, [("art. 5", "")], TEXT]
    found = headings(page_of(tmp_path / "reference.pdf", parts))
    assert not {"section 6", "art. 5"} & set(found)


ACT = "HARBOUR REGULATION (TOWN) 2026/787"
SUBJECT = "on the sale of boats and nets by the office of the harbour"


def act(*parts):
    """The parts of a title in bold type above the text of a law."""
    return [*([(words, "bold")] for words in parts), [("THE COUNCIL OF THE TOWN,", "")], TEXT, TEXT]


@pytest.mark.parametrize("date", ["of 8 April 2026", "(8 April 2026)", "2026. gada 3. julijs"])
def test_the_first_line_of_the_title_of_an_act_is_a_heading(tmp_path, date):
    path = page_of(tmp_path / "act.pdf", [*act(ACT, date, SUBJECT), [("Article 1", "")], TEXT])
    assert levels(path) == [(ACT, 1), ("Article 1", 2)]
    # The other parts of it stay in the text.
    assert SUBJECT in doctwill.load(path).content


def test_the_title_of_an_act_can_have_commas(tmp_path):
    lines = [f"{ACT},", "annettu 8 huhtikuuta 2026,", SUBJECT]
    path = page_of(tmp_path / "commas.pdf", [*act(*lines), [("Article 1", "")], TEXT])
    assert levels(path) == [(f"{ACT},", 1), ("Article 1", 2)]
    # "Dear Sir," begins a letter.
    path = page_of(tmp_path / "letter.pdf", act("DEAR CAPTAINS,"), center=False)
    assert headings(path) == []


@pytest.mark.parametrize(
    ("parts", "center"),
    [
        ((ACT, "of 8 April 2026", SUBJECT), False),
        (("OFFICE OF THE HARBOUR", "info@harbour.example"), True),
        (("NETS AND ROPES", "44 boats", "7 nets"), True),
        ((ACT, *["on the sale of boats"[: 20 - i] for i in range(7)]), True),
    ],
    ids=["left", "address", "counts", "poster"],
)
def test_other_bold_lines_above_each_other_begin_no_title(tmp_path, parts, center):
    assert headings(page_of(tmp_path / "lines.pdf", act(*parts), center=center)) == []
