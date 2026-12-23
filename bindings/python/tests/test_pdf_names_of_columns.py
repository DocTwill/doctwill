"""The names, years and units over the amounts of a report, which come again at the head of each of its pages."""

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas

WORDS = "boat quay tide rope mast sail crew harbour pilot anchor deck cargo crane shore wave lamp chart bell"
EDGES = [380, 430, 500, 550]


def words(n, i, count=3):
    all_ = WORDS.split()
    return " ".join(all_[(5 * n + 7 * i + i * k + k * k) % len(all_)] for k in range(count))


def report(path, head, pages=8, rows=20, first=0):
    """Pages of notes: a title, the lines of `head`, and rows with a label and four amounts."""
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, pages + 1):
        page.setFont("Helvetica-Bold", 11)
        page.drawString(57, 710, "NOTES")
        head(page, n)
        page.setFont("Helvetica-Bold", 9)
        page.drawString(80, 600, f"{words(n, 40, 2).upper()}")
        page.setFont("Helvetica", 9)
        for i in range(rows):
            page.drawString(80, 584 - 16 * i, f"{words(n, i)} {31 * n + i}")
            for k, right in enumerate(EDGES[first:]):
                page.drawRightString(right, 584 - 16 * i, f"{(7919 * (31 * n + 4 * i + k)) % 90001:,}")
        page.setFont("Helvetica", 9)
        page.drawCentredString(306, 30, str(n))
        page.showPage()
    page.save()
    return doctwill.load(path)


def aside(doc):
    return [(line["page"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


def years(page, n):
    page.setFont("Helvetica-Bold", 7)
    page.drawCentredString(395, 672, "Group")
    page.drawCentredString(515, 672, "Parent")
    for y, names in ((656, ["2018", "2017"]), (640, ["USD", "USDk"])):
        for right, name in zip(EDGES, names * 2, strict=True):
            page.drawRightString(right, y, name)


@pytest.mark.parametrize("first", [0, 2])
def test_the_years_and_the_units_over_the_amounts_stay(tmp_path, first):
    # On the page of a parent company alone the first columns are empty.
    doc = report(tmp_path / "report.pdf", years, first=first)
    text = " ".join(doc.content.replace("|", " ").replace("*", "").split())
    assert text.count("2018 2017 2018 2017") == 8, aside(doc)
    assert text.count("USD USDk USD USDk") == text.count("Group Parent") == 8
    assert [line for line in aside(doc) if line[1] != "NOTES"] == [(n, str(n)) for n in range(1, 9)]


def test_the_parts_of_a_running_head_over_the_amounts_leave(tmp_path):
    def head(page, n):
        page.setFont("Helvetica", 8)
        page.drawString(57, 760, "Harbour Union")
        # Two of its parts end where a column of amounts ends.
        page.drawRightString(EDGES[1], 760, "Annual Report")
        page.drawRightString(EDGES[-1], 760, "May 2018")

    doc = report(tmp_path / "head.pdf", head)
    for part in ("Harbour Union", "Annual Report", "May 2018"):
        assert doc.content.count(part) == 1
    assert [n for n, text in aside(doc) if "Annual Report" in text] == list(range(2, 9))


STARTS = [57, 170, 260, 420]
CHAPTERS = ["Rules of the harbour", "Pending papers"]


def book(path, under, pages=8):
    """A chapter of text and one with a register, each with its title in large letters over all its pages. The words
    of the entries begin in the columns, their names stand over the middle."""
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, 2 * pages + 1):
        chapter = (n - 1) // pages
        page.setFont("Helvetica-Bold", 14)
        page.drawString(57, 740, CHAPTERS[chapter])
        page.setFont("Helvetica-Bold", 9)
        under(page, chapter)
        page.setFont("Helvetica", 9)
        for i in range(13):
            y = 660 - 44 * i
            for line in range(0 if chapter else 4):
                page.drawString(
                    57, y - 11 * line, f"The {words(n, 9 * i + line, 11)} goes to number {31 * n + i} now."
                )
            if chapter:
                page.drawString(57, y, f"HRB-{31 * n + i}")
                page.drawString(170, y, words(n, 9 * i, 1))
                for x in (260, 420):
                    for line in range(4):
                        page.drawString(x, y - 11 * line, words(n, 9 * i + x + line, 3))
        page.showPage()
    page.save()
    return doctwill.load(path)


def test_the_names_of_columns_under_the_title_of_a_chapter_stay(tmp_path):
    def under(page, chapter):
        if chapter:
            page.drawString(57, 700, "Number")
            page.drawString(170, 700, "Expires")
            page.drawCentredString(300, 700, "Subject")
            page.drawCentredString(460, 700, "Purpose of action")

    doc = book(tmp_path / "register.pdf", under)
    text = " ".join(doc.content.replace("|", " ").replace("*", "").split())
    assert text.count("Number Expires Subject Purpose of action") == 8, aside(doc)
    assert [doc.content.count(title) for title in CHAPTERS] == [1, 1]


def test_the_parts_of_a_running_line_under_the_title_of_a_chapter_leave(tmp_path):
    def under(page, chapter):
        page.drawString(57, 712, "Harbour Union")
        page.drawCentredString(306, 712, "Second edition")
        page.drawRightString(550, 712, "May 2018")

    doc = book(tmp_path / "edition.pdf", under)
    assert doc.content.count("Second edition") <= 2
    assert len([n for n, text in aside(doc) if "Second edition" in text]) >= 14
    assert [doc.content.count(title) for title in CHAPTERS] == [1, 1]


def test_the_names_of_columns_in_the_lines_of_a_printer_stay(tmp_path):
    """Each line of the list is one run, with blanks between its columns."""
    path = tmp_path / "list.pdf"
    page = canvas(str(path), pagesize=(792, 612))
    for n in range(1, 9):
        page.setFont("Courier", 9)
        lines = [
            f"{'HARBOUR UNION':>50}",
            f"{'SUMMARY BUDGET REPORT':>54}",
            f"{'PERIOD ENDING 10/31/10':>54}{'PAGE':>30}{n:>5}",
            f"FUND  0{(n - 1) // 4 + 7}0 GENERAL",
            f"{'**** ACTUAL LAST YEAR *****':>57}   {'**** ACTUAL THIS YEAR *****':>30}{'LEFT':>14}",
            f"{'ACCOUNT':<30}{'MONTH':>12}{'YEAR TO DATE':>15}   {'MONTH':>15}{'YEAR TO DATE':>15}{'BUDGET':>14}",
        ]
        for i in range(44):
            amounts = [(7919 * (31 * n + 4 * i + k)) % 900001 / 100 for k in range(5)]
            shown = [f"{amount:,.2f}" for amount in amounts]
            name = f"{31 * n + i} {words(n, i, 2).upper()}"
            lines.append(
                f"{name:<30}{shown[0]:>12}{shown[1]:>15}   {shown[2]:>15}{shown[3]:>15}{shown[4]:>14}"
            )
        for i, line in enumerate(lines):
            page.drawString(36, 572 - 8 * i - (8 if i > 2 else 0) - (8 if i > 3 else 0), line)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    text = " ".join(doc.content.replace("|", " ").replace("\\*", "*").split())
    assert text.count("ACTUAL LAST YEAR") == text.count("ACTUAL THIS YEAR") == 8, aside(doc)
    assert text.count("BUDGET") - text.count("SUMMARY BUDGET REPORT") >= 8
    assert text.count("SUMMARY BUDGET REPORT") == 1


def test_a_running_head_with_wide_blanks_over_the_text_leaves(tmp_path):
    """One run over a heading, or over two columns of text."""
    path = tmp_path / "journal.pdf"
    page = canvas(str(path), pagesize=(612, 792))
    for n in range(1, 9):
        page.setFont("Helvetica-Bold", 8)
        page.drawString(54, 720, f"<< Back{' ' * 70}HARBOUR JOURNAL{' ' * 70}Next >>")
        page.setFont("Helvetica-Bold", 10)
        if n % 2:
            page.drawString(54, 708, f"{words(n, 60).title()}")
        page.setFont("Helvetica", 10)
        for i in range(n % 2, 40):
            page.drawString(54, 708 - 13 * i, f"The {words(n, i, 5)} {31 * n + i} is new.")
            page.drawString(318, 708 - 13 * i, f"The {words(n, i + 50, 5)} {47 * n + i} is old.")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("HARBOUR JOURNAL") == 1, aside(doc)
