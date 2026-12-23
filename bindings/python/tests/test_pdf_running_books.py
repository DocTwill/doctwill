"""Running lines of books, catalogues, journals and web pages that were printed."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas


WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"


def words(n, i, count=9):
    known = WORDS.split()
    return " ".join(known[(5 * n + 7 * i + i * k + k * k) % len(known)] for k in range(count))


def text(page, n, lines=30, top=700, size=10, count=11):
    page.setFont("Helvetica", size)
    for i in range(lines):
        line = (
            f"The {words(n, i, count)} number {31 * n + i} is new."
            if count > 3
            else f"{words(n, i, count)} {31 * n + i}"
        )
        page.drawString(100, top - 16 * i, line)


def draw(path, pages, each, pagesize=(612, 792)):
    page = canvas(str(path), pagesize=pagesize)
    for n in range(1, pages + 1):
        each(page, n)
        page.showPage()
    page.save()
    return doctwill.load(path)


def aside(doc, words):
    return [line["page"] for line in doc.metadata.get("page_furniture", []) if words in line["text"]]


@pytest.mark.parametrize("pages", [2, 3])
def test_the_parts_of_a_running_line_change_places_on_the_other_page(tmp_path, pages):
    def each(page, n):
        text(page, n)
        page.setFont("Times-Roman", 8)
        left, right = f"E{n}", "example.org"
        if n % 2:
            left, right = right, left
        page.drawString(100, 40, left)
        page.drawCentredString(306, 40, "Harbour Medicine, May 2019")
        page.drawRightString(500, 40, right)

    doc = draw(tmp_path / "parts.pdf", pages, each)
    assert doc.content.count("Harbour Medicine, May 2019") == doc.content.count("example.org") == 1
    assert aside(doc, "example.org") == list(range(2, pages + 1))
    assert not [n for n in range(1, pages + 1) if f"E{n}\n" in f"{doc.content}\n" or f"E{n} " in doc.content]
    assert doc.content.count("is new.") == 30 * pages


def test_the_parts_of_a_large_running_line_change_places(tmp_path):
    def each(page, n):
        text(page, n, top=660)
        page.setFont("Times-Roman", 14)
        left, right = ("Harbour Medicine", "May 2019") if n % 2 else ("May 2019", "Harbour Medicine")
        page.drawString(100, 740, left)
        page.drawRightString(500, 740, right)

    doc = draw(tmp_path / "large.pdf", 5, each)
    assert doc.content.count("Harbour Medicine") == doc.content.count("May 2019") == 1
    assert aside(doc, "Harbour Medicine") == [2, 3, 4, 5]


def test_the_time_of_the_print_makes_no_new_line(tmp_path):
    def each(page, n):
        text(page, n)
        page.setFont("Courier", 7)
        page.drawString(60, 20, f"harbour_inside.indd   {n}")
        page.drawRightString(560, 20, f"2021-02-16   8:56:{36 + n}")

    doc = draw(tmp_path / "print.pdf", 5, each)
    assert doc.content.count("harbour_inside.indd") == 1
    assert aside(doc, "2021-02-16") == [2, 3, 4, 5]


def test_a_time_of_day_beside_other_words_stays(tmp_path):
    def each(page, n):
        text(page, n)
        page.drawString(100, 40, f"The ferry leaves on 2021-02-16 at 8:56:{10 + 7 * n} from quay {n * n}")

    doc = draw(tmp_path / "ferry.pdf", 5, each)
    assert doc.content.count("The ferry leaves") == 5


def test_a_foot_in_larger_letters_on_every_second_page(tmp_path):
    def each(page, n):
        text(page, n, size=9)
        if n % 2 == 0:
            page.setFont("Times-BoldItalic", 13)
            page.drawString(100, 40, "Learn on the water")

    doc = draw(tmp_path / "college.pdf", 12, each)
    assert doc.content.count("Learn on the water") == 1
    assert aside(doc, "Learn on the water") == [4, 6, 8, 10, 12]


def test_the_labels_of_a_drawing_at_the_foot_of_some_pages_stay(tmp_path):
    def each(page, n):
        text(page, n, lines=14, top=400, size=9)
        if 6 <= n <= 9:
            page.setFont("Helvetica-Bold", 13)
            page.drawString(130, 45, "Buyer")
            page.drawString(430, 45, "Seller")

    doc = draw(tmp_path / "talk.pdf", 24, each, (720, 540))
    assert doc.content.count("Buyer") == doc.content.count("Seller") == 4


def test_the_title_of_a_chapter_in_larger_letters_stays_once(tmp_path):
    chapters = ["Tides and currents", "Ropes, sails and masts", "Lamps on the shore"]

    def each(page, n):
        text(page, n, top=660)
        page.setFont("Helvetica-Bold", 14)
        page.drawString(100, 740, chapters[(n - 1) // 8])

    doc = draw(tmp_path / "manual.pdf", 24, each)
    for i, chapter in enumerate(chapters):
        assert doc.content.count(chapter) == 1
        assert aside(doc, chapter) == list(range(8 * i + 2, 8 * i + 9))
        assert f"# {chapter}" in doc.content


def test_a_title_that_goes_on_in_a_second_line_stays_whole(tmp_path):
    def each(page, n):
        text(page, n, lines=20, top=640)
        page.setFont("Helvetica-Bold", 15)
        page.drawString(100, 740, "Less work for the engine:")
        page.drawString(100, 721, f"{words(n, 3, 4)}")

    doc = draw(tmp_path / "saving.pdf", 12, each)
    assert doc.content.count("Less work for the engine:") == 12


def test_a_title_in_two_lines_stays_whole_where_three_pages_have_both(tmp_path):
    ways = ["a cooler harbour", "a lighter boat", "a shorter way"]

    def each(page, n):
        text(page, n, lines=24, top=640)
        page.setFont("Helvetica-Bold", 15)
        page.drawString(100, 740, "Less work for the engine:" if n < 8 else f"Work {words(n, 1, 2)}")
        page.drawString(100, 720, ways[(n - 1) // 3] if n < 8 else words(n, 3, 3))

    doc = draw(tmp_path / "ways.pdf", 14, each)
    assert doc.content.count("Less work for the engine:") == 7
    assert [doc.content.count(way) for way in ways] == [3, 3, 1]


def test_the_same_title_over_every_second_page_stays(tmp_path):
    def each(page, n):
        if n % 2:
            page.setFont("Helvetica-Bold", 15)
            page.drawString(100, 740, "DECISION OF THE HARBOUR COUNCIL")
            text(page, n, top=690)
        else:
            text(page, n, lines=12, top=650)

    doc = draw(tmp_path / "council.pdf", 14, each)
    assert doc.content.count("DECISION OF THE HARBOUR COUNCIL") == 7


def test_a_head_with_two_parts_right_over_the_text(tmp_path):
    def each(page, n):
        text(page, n, lines=40, top=716)
        page.setFont("Helvetica", 10)
        page.drawString(100, 732, "Cearns")
        page.drawRightString(500, 732, "The voice behind the mirror")

    doc = draw(tmp_path / "essay.pdf", 7, each)
    assert doc.content.count("The voice behind the mirror") == 1
    assert aside(doc, "The voice behind the mirror") == [2, 3, 4, 5, 6, 7]


def test_the_names_of_columns_right_over_their_rows_stay(tmp_path):
    def each(page, n):
        page.setFont("Helvetica", 10)
        page.drawString(100, 732, "Boat")
        page.drawRightString(500, 732, "The place where it was built")
        for i in range(40):
            page.drawString(100, 716 - 16 * i, words(n, i, 2))
            page.drawRightString(500, 716 - 16 * i, words(n + 3, i, 3))

    doc = draw(tmp_path / "boats.pdf", 7, each)
    assert doc.content.count("The place where it was built") == 7


def test_a_line_on_all_pages_right_over_short_lines_stays(tmp_path):
    """It can belong to them, as "This is to certify that" does over a name."""

    def each(page, n):
        text(page, n, lines=30, top=716, count=3)
        page.setFont("Helvetica-Bold", 10)
        page.drawString(100, 732, "ADA: 69084691O8-5D1")

    doc = draw(tmp_path / "act.pdf", 6, each)
    assert doc.content.count("ADA: 69084691O8-5D1") == 6
    assert aside(doc, "ADA: 69084691O8-5D1") == []


def test_the_title_of_a_form_right_over_its_labels_stays(tmp_path):
    def each(page, n):
        page.setFont("Helvetica", 10)
        page.drawString(100, 732, "Sheet for one boat")
        for i, label in enumerate(["Name", "Owner", "Harbour", "Length", "Built", "Crew"]):
            page.drawString(100, 716 - 16 * i, f"{label}:")
            page.drawString(200, 716 - 16 * i, words(n, i, 2))

    doc = draw(tmp_path / "form.pdf", 6, each)
    assert doc.content.count("Sheet for one boat") == 6


def test_a_head_and_a_number_beside_two_columns(tmp_path):
    def each(page, n):
        page.setFont("Helvetica", 9)
        for x in (75, 250):
            for i in range(20):
                page.drawString(x, 390 - 13 * i, f"{words(n, i + (x > 99) * 40, 4)} {31 * n + i}")
        page.drawString(555, 430, "Safety")
        page.drawString(546, 92, f"3 {44 + n}")

    doc = draw(tmp_path / "safety.pdf", 9, each, (665, 490))
    assert doc.content.count("Safety") == 1
    assert aside(doc, "3 ") == list(range(2, 10))
    assert not [n for n in range(2, 10) if f"3 {44 + n}" in doc.content.splitlines()]


def test_a_signature_on_two_letters_stays(tmp_path):
    def each(page, n):
        text(page, n, lines=30 if n < 3 else 24)
        page.setFont("Times-Roman", 13)
        page.drawString(260, 60 if n < 3 else 120, "Signed: E. Gallego")

    doc = draw(tmp_path / "letters.pdf", 3, each)
    assert doc.content.count("Signed: E. Gallego") == 3


def test_the_numbers_of_two_pages_beside_the_name_of_their_part(tmp_path):
    """The first of them says little, and the second one nothing but its head and its foot."""

    def each(page, n):
        if n != 2:
            text(page, n, lines=4 if n == 1 else 30)
        page.setFont("Helvetica-Bold", 10)
        page.drawCentredString(306, 740, "Harbour guide, release 2")
        names = [
            "Contents:",
            "Contents:",
            "",
            "Chapter 1. Tides",
            "1.2. Currents",
            "Chapter 1. Tides",
            "1.3. Winds",
        ]
        left, right = (f"{n}", names[n - 1]) if n % 2 == 0 else (names[n - 1], f"{n}")
        page.drawString(100, 40, left)
        page.drawRightString(500, 40, right)

    doc = draw(tmp_path / "guide.pdf", 7, each)
    lines = doc.content.splitlines()
    assert not [
        n for n in range(1, 8) if f"{n}" in lines or f"Contents: {n}" in lines or f"{n} Contents:" in lines
    ]
    assert doc.content.count("Contents:") == doc.content.count("Harbour guide, release 2") == 1
