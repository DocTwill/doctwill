"""The number before a title is no value and no end of a sentence: a numbered title heads its section."""

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_paint import canvas

BODY = [
    "The committee met on a quiet morning and went through the list of open points one by one.",
    "Nobody had expected that the harbour office would answer the letter within the same week.",
    "The answer was short, and it left the most important question to the people of the town.",
]


def page_of(path, titles, *, gap=0):
    """Titles of (words, size, bold), each over three lines of text in 11 point."""
    page = canvas(path)
    y = 740
    for words, size, bold in titles:
        if y < 120:
            page.showPage()
            y = 740
        page.setFont("Helvetica-Bold" if bold else "Helvetica", size)
        x = 72
        if gap:
            number, _, words = words.partition(" ")
            page.drawString(x, y, number)
            x += page.stringWidth(number, page._fontname, size) + gap
        page.drawString(x, y, words)
        y -= size + 6
        page.setFont("Helvetica", 11)
        for line in BODY:
            page.drawString(72, y, line)
            y -= 14
        y -= 24
    page.save()
    return path


def headings(path):
    doc = doctwill.load(path)
    text = doc.content.encode()
    found = [b for b in doc.blocks if b["kind"] == "heading"]
    return [text[b["start"] : b["end"]].decode().lstrip("# ") for b in found]


@pytest.mark.parametrize("gap", [0, 18])
def test_a_numbered_title_is_a_heading(tmp_path, gap):
    titles = [
        ("2. General Profile of Firms", 24, False),
        ("3 Results of the Survey", 24, False),
        ("3.1 Method of Work", 16, False),
        ("3.2. Störungen im Betrieb", 16, False),
        ("IV. Legal Background", 16, False),
        ("5. A Small Step", 12, True),
        ("5.1 Tools of the Trade", 11, True),
    ]
    assert headings(page_of(tmp_path / "titles.pdf", titles, gap=gap)) == [t[0] for t in titles]


def test_values_dates_and_steps_are_no_headings(tmp_path):
    lines = [
        ("4.2 days", 24, False),
        ("15 million people", 24, False),
        ("12 March 2021", 24, False),
        ("12. März 2021", 16, False),
        ("0.7 ISO", 24, False),
        ("1 Sam. 16: 14 - end", 24, False),
        ("1. Open the lid.", 16, False),
        ("1. Taulukko", 16, False),
        ("7.1 The Supplier shall deliver the goods in good order;", 12, True),
    ]
    assert headings(page_of(tmp_path / "values.pdf", lines)) == []


@pytest.mark.parametrize("bold", [False, True])
def test_the_items_of_a_list_are_no_headings(tmp_path, bold):
    path = tmp_path / "list.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold" if bold else "Helvetica", 18)
    steps = ["1. Open the lid", "2. Pour the water in", "3. Close the lid and wait", "4. Press the button"]
    for i, step in enumerate(steps):
        page.drawString(72, 700 - 26 * i, step)
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 560 - 14 * i, line)
    page.save()
    assert headings(path) == []


def test_a_title_and_the_first_title_below_it_are_two_headings(tmp_path):
    path = tmp_path / "two.pdf"
    first = "4. Materials of the Old Harbour and the Many Ways in Which Our"
    page = canvas(path)
    y = 740
    for title, size in [(first, 14), ("Boats Were Used There", 14), ("4.1 Subjects", 13.5)]:
        page.setFont("Helvetica-Bold", size)
        page.drawString(72, y, title)
        y -= 17
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY * 3):
        page.drawString(72, y - 14 * i, line)
    page.save()
    assert headings(path) == [f"{first} Boats Were Used There", "4.1 Subjects"]


@pytest.mark.parametrize("pieces", [["3.1. Samples"], ["3.", "1. ", "Samples"], ["3", ".1. ", "Samples"]])
def test_a_subsection_number_can_change_font_in_the_middle(tmp_path, pieces):
    path = tmp_path / "parts.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 15)
    page.drawString(72, 740, "3. Findings")
    x = 72
    for i, piece in enumerate(pieces):
        font = "Times-Bold" if i == 1 else "Helvetica-Bold"
        page.setFont(font, 14.5)
        page.drawString(x, 722, piece)
        x += page.stringWidth(piece, font, 14.5)
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 700 - 14 * i, line)
    page.save()
    lines = doctwill.load(path).content.splitlines()
    assert [line for line in lines if line.startswith("#")] == ["# 3. Findings", "## 3.1. Samples"]


@pytest.mark.parametrize(
    "first, second, size, expected",
    [
        ("Findings", "Study area", 14.5, ["Findings", "Study area"]),
        ("Findings", "Study area", 15, ["Findings Study area"]),
        ("Overview of", "Study area", 14.5, ["Overview of Study area"]),
        ("Findings", "from all sites", 14.5, ["Findings from all sites"]),
    ],
)
def test_adjacent_titles_in_slightly_different_sizes(tmp_path, first, second, size, expected):
    path = tmp_path / "stacked.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 15)
    page.drawString(72, 740, first)
    page.setFont("Helvetica-Bold", size)
    page.drawString(72, 722, second)
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 700 - 14 * i, line)
    page.save()
    assert headings(path) == expected
    if len(expected) == 2:
        assert f"# {first}\n\n## {second}" in doctwill.load(path).content


def test_a_count_goes_on_with_the_title_above_it(tmp_path):
    path = tmp_path / "count.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 18)
    page.drawString(72, 740, "Ultrasonic Washing Machine")
    page.drawString(72, 718, "15 Litres")
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 690 - 14 * i, line)
    page.save()
    assert headings(path) == ["Ultrasonic Washing Machine 15 Litres"]


@pytest.mark.parametrize("bold", [True, False])
def test_a_number_heads_no_section_by_itself(tmp_path, bold):
    """The words of a step can begin in bold type, beside a number of another weight."""
    path = tmp_path / "step.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 14)
    page.drawString(72, 740, "1.")
    page.setFont("Helvetica-Bold", 14)
    page.drawString(92, 740, "Quiet preparation:")
    page.setFont("Helvetica-Bold" if bold else "Helvetica", 14)
    page.drawString(236, 740, "We open the lid.")
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 710 - 14 * i, line)
    page.save()
    assert "1." not in headings(path)


def test_a_tag_can_make_a_numbered_title_the_item_of_a_list(tmp_path):
    """Word tags the number of a title as the label of an item, and the title as its body."""
    runs = [("Lbl", "B", 16, 72, 700, "1."), ("LBody", "B", 16, 96, 700, "Introduction")]
    runs += [("P", "R", 11, 72, 670 - 14 * i, line) for i, line in enumerate(BODY)]
    shown = [
        f"/{tag}<</MCID {i}>>BDC BT /{font} {size} Tf {x} {y} Td ({words}) Tj ET EMC"
        for i, (tag, font, size, x, y, words) in enumerate(runs)
    ]
    element = "<</Type/StructElem/S/{}/P {} 0 R/Pg 3 0 R/K {}>>".format
    objects = {
        1: "<</Type/Catalog/Pages 2 0 R/StructTreeRoot 7 0 R/MarkInfo<</Marked true>>>>",
        2: "<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/StructParents 0"
        "/Resources<</Font<</R 5 0 R/B 6 0 R>>>>>>",
        4: stream("\n".join(shown).encode()),
        5: "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: "<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold>>",
        7: "<</Type/StructTreeRoot/K[8 0 R 12 0 R]>>",
        8: element("L", 7, "[9 0 R]"),
        9: element("LI", 8, "[10 0 R 11 0 R]"),
        10: element("Lbl", 9, 0),
        11: element("LBody", 9, 1),
        12: element("P", 7, "[2 3 4]"),
    }
    objects = {n: v if isinstance(v, bytes) else v.encode() for n, v in objects.items()}
    assert headings(write(tmp_path / "tagged.pdf", objects)) == ["1. Introduction"]


def test_a_note_in_odd_type_is_an_item_like_its_neighbours(tmp_path):
    """The text layer of a scan gives lines of one type different sizes."""
    path = tmp_path / "notes.pdf"
    page = canvas(path)
    y = 740
    for i, size in enumerate([10, 10, 14, 10]):
        page.setFont("Helvetica", size)
        page.drawString(72, y, f"{i + 7}. See Coyle and Green, The Behaviour of Investors")
        page.setFont("Helvetica", 10)
        page.drawString(90, y - 14, "and the notes to the second part of the same book, which came later")
        y -= 40
    page.save()
    assert headings(path) == []


def test_the_number_of_the_page_is_no_item_below_a_title(tmp_path):
    page = canvas(tmp_path / "foot.pdf")
    page.setFont("Helvetica", 16)
    page.drawString(72, 740, "2. Repair of the Boats")
    page.setFont("Helvetica", 11)
    for n, line in enumerate(BODY):
        page.drawString(72, 715 - 14 * n, line)
    page.drawString(72, 40, "3")
    page.save()
    assert headings(tmp_path / "foot.pdf") == ["2. Repair of the Boats"]


def test_a_numbered_clause_in_bold_type_is_text(tmp_path):
    path = tmp_path / "clause.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 11)
    for i, line in enumerate(
        ["1.1 The Supplier shall deliver", "the goods to the harbour and store them there"]
    ):
        page.drawString(72, 700 - 14 * i, line)
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 660 - 14 * i, line)
    page.save()
    assert headings(path) == []


def test_the_words_below_the_number_of_a_table_are_its_caption(tmp_path):
    path = tmp_path / "caption.pdf"
    page = canvas(path)
    for y, font, words in [
        (740, "Helvetica-Bold", "4.1 Description of the use"),
        (712, "Helvetica-Oblique", "Table 1."),
        (688, "Helvetica-Bold", "1.1 Cleaning of the boats (at the quay)"),
    ]:
        page.setFont(font, 11)
        page.drawString(72, y, words)
    page.setFont("Helvetica", 11)
    for i, line in enumerate(BODY * 3):
        page.drawString(72, 660 - 14 * i, line)
    page.save()
    assert headings(path) == ["4.1 Description of the use"]


def test_each_passage_knows_its_numbered_section(tmp_path):
    titles = ["1. Introduction", "2. General Profile of Firms", "3. Outlook"]
    path = tmp_path / "sections.pdf"
    page = canvas(path)
    for title in titles:
        page.setFont("Helvetica", 24)
        page.drawString(72, 740, title)
        page.setFont("Helvetica", 11)
        for sheet in range(6):
            for i in range(44):
                page.drawString(72, 700 - 14 * i, f"{BODY[i % 3][:70]} {sheet}{i}.")
            page.showPage()
            page.setFont("Helvetica", 11)
    page.save()
    (doc,) = doctwill.ingest(path)
    texts = [text for text, _ in doc.records()]
    assert len(texts) > len(titles)
    assert all(any(title in text for title in titles) for text in texts)
