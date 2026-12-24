"""Running heads, running feet and page numbers of generated PDFs leave the text and stay as data."""

from __future__ import annotations

import re

import doctwill
import pytest


def canvas(path, size=(612, 792)):
    return pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=size, invariant=1)


def text(page, number, top=700, size=10, lead=12, count=40):
    """Lines of minutes, in the place where a page has its text."""
    page.setFont("Helvetica", size)
    lines = [
        f"Item {number}.{i} of the minutes, where the board records what it decided." for i in range(count)
    ]
    for i, line in enumerate(lines):
        page.drawString(72, top - lead * i, line)
    return lines


def furniture(doc):
    return [(f["page"], f["place"], f["text"]) for f in doc.metadata.get("page_furniture", [])]


def test_running_heads_and_page_numbers_leave_the_text(tmp_path):
    path = tmp_path / "minutes.pdf"
    page = canvas(path)
    lines = []
    for n in (1, 2, 3):
        page.setFont("Helvetica", 8)
        page.drawString(72, 750, "Harbour Board Minutes")
        page.setFont("Helvetica", 10)
        page.drawString(270, 40, f"Page {n} of 3")
        lines += text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    # The first copy of the running head stays, so that the document says it once.
    assert doc.content.count("Harbour Board") == 1
    assert doc.content.index("Harbour Board") < doc.content.index("Item 1.0 of")
    assert "of 3" not in doc.content
    assert all(line in doc.content for line in lines)
    expected = [(n, "header", "Harbour Board Minutes") for n in (2, 3)]
    expected += [(n, "footer", f"Page {n} of 3") for n in (1, 2, 3)]
    assert sorted(furniture(doc)) == sorted(expected)
    # Nothing stands between the last line of a page and the first of the next.
    paragraphs = [p.strip() for p in doc.content.split("\n\n") if p.strip()]
    last = next(i for i, p in enumerate(paragraphs) if "Item 1.39 of" in p)
    first = next(i for i, p in enumerate(paragraphs) if "Item 2.0 of" in p)
    assert first - last in (0, 1)


@pytest.mark.parametrize("bold", [True, False])
@pytest.mark.parametrize("label", ["Depot", "Outpost"])
def test_a_numbered_title_opens_an_independent_text_on_each_page(tmp_path, bold, label):
    path = tmp_path / "sites.pdf"
    page = canvas(path)
    titles = [f"{label} {n}" for n in range(1, 7)]
    for n, title in enumerate(titles, 1):
        page.setFont("Helvetica-Bold" if bold else "Helvetica", 10)
        page.drawString(72, 745, title)
        text(page, n, top=720, count=30)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert furniture(doc) == []
    for n, title in enumerate(titles, 1):
        assert doc.content.count(title) == 1
        assert doc.content.index(title) < doc.content.index(f"Item {n}.0")
        if n > 1:
            assert doc.content.index(f"Item {n - 1}.29") < doc.content.index(title)


@pytest.mark.parametrize("kind", ["small", "folio", "continuing", "separate"])
def test_running_counters_still_leave_the_text(tmp_path, kind):
    path = tmp_path / "running.pdf"
    page = canvas(path)
    label = "Page" if kind == "folio" else "Review"
    for n in range(1, 7):
        page.setFont("Helvetica-Bold", 8 if kind == "small" else 10)
        if kind == "separate":
            page.drawString(72, 745, label)
            page.drawString(510, 745, str(n))
        else:
            page.drawString(72, 745, f"{label} {n}")
        text(page, n, top=720, count=30)
        if kind == "continuing":
            page.drawString(72, 360, f"The last report of meeting {n} continued at")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count(label) <= 1
    assert all(any(p == n and where == "header" for p, where, _ in furniture(doc)) for n in range(2, 7))


@pytest.mark.parametrize("counter", [False, True])
@pytest.mark.parametrize("gap", [14, 26, 44])
@pytest.mark.parametrize("wrapped", [True, False])
def test_a_common_opening_paragraph_belongs_to_each_letter(tmp_path, counter, gap, wrapped):
    path = tmp_path / "letters.pdf"
    page = canvas(path)
    shared = [
        "Thank you for bringing the vehicle in for service. We have inspected the tires",
        "and can confirm they remain in good condition. We suggest the next inspection",
        "take place in twelve months. Please keep this certificate for your records.",
    ]
    if not wrapped:
        shared = [
            "Thank you for bringing the vehicle in for service.",
            "Please keep the date of your next inspection for your records.",
        ]
    for n in range(1, 7):
        page.setFont("Helvetica", 11)
        y = 750
        if counter:
            page.drawString(72, y, f"Notice No. {n}")
            y -= 23
        for i, line in enumerate(shared):
            page.drawString(72, y - 14 * i, line)
        y -= 14 * (len(shared) - 1) + gap
        page.drawString(72, y, f"Vehicle {201 + n} had a recorded distance of {15123 + n * 40} kilometres.")
        page.drawString(72, y - 14, f"Next appointment at the branch on {n + 10} June.")
        page.drawString(72, y - 40, f"Sincerely, branch {n % 3 + 1}")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    raw = doc.content.encode()
    for n in range(1, 7):
        blocks = [b for b in doc.blocks if b["source"]["page"] == n]
        words = " ".join(raw[b["start"] : b["end"]].decode() for b in blocks)
        # A much more distant introductory notice stays a running header.
        expected = int(gap != 44 or n == 1)
        assert words.count("bringing the vehicle") == words.count("next inspection") == expected
        if expected:
            assert words.index("for your records.") < words.index(f"Vehicle {201 + n}")
    aside = any("service" in line or "records." in line for _, _, line in furniture(doc))
    assert aside == (gap == 44)


def test_a_document_of_running_lines_alone_keeps_them(tmp_path):
    # Pages that hold nothing but their page number, as a print of an empty
    # form or web page does: the lines interrupt no body.
    path = tmp_path / "printed.pdf"
    page = canvas(path)
    for n in (1, 2, 3):
        page.setFont("Helvetica", 8)
        page.drawString(270, 40, f"Page {n} of 3")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [f"Page {n} of 3" in doc.content for n in (1, 2, 3)] == [True] * 3
    assert furniture(doc) == []


def gallery(path, body=b"", titled=True):
    """Three pages with a photograph under a title that the file tags as a running head."""
    from test_pdf_words import FONT, stream, write

    head = b"/Artifact <</Type /Pagination /Subtype /Header>> BDC BT /F1 14 Tf 72 750 Td (Harbour Gallery) Tj ET EMC\n"
    head = head if titled else b""
    photo = b"/Type/XObject/Subtype/Image/Width 60/Height 40/ColorSpace/DeviceGray/BitsPerComponent 8"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Kids[3 0 R 4 0 R 5 0 R]/Count 3>>",
        9: FONT,
        10: stream(b"\x80" * 2400, photo),
    }
    for n in (3, 4, 5):
        objects[n] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R"
            b"/Resources<</Font<</F1 9 0 R>>/XObject<</Im1 10 0 R>>>>>>" % (n + 3)
        )
        objects[n + 3] = stream(head + b"q 300 0 0 200 72 300 cm /Im1 Do Q\n" + body)
    return write(path, objects)


def test_running_heads_over_pictures_are_said_once(tmp_path):
    # The title is all that the document says.
    path = gallery(tmp_path / "gallery.pdf")
    for doc in (doctwill.load(path), doctwill.load(path, image_references=True)):
        assert doc.content.count("Harbour Gallery") == 1
        assert furniture(doc) == [(2, "header", "Harbour Gallery"), (3, "header", "Harbour Gallery")]
    (item,) = doctwill.ingest(path)
    assert item.status != "empty"
    assert any("Harbour Gallery" in text for text, _ in item.records())
    # So it is beside text.
    body = b"BT /F1 10 Tf 72 200 Td (The harbour at dawn, seen from the old pier.) Tj ET\n"
    path = gallery(tmp_path / "captioned.pdf", body)
    doc = doctwill.load(path, image_references=True)
    assert doc.content.count("Harbour Gallery") == 1 and "old pier" in doc.content
    assert [f[1:] for f in furniture(doc)] == [("header", "Harbour Gallery")] * 2
    # Pictures without any text still say that they need OCR.
    (item,) = doctwill.ingest(gallery(tmp_path / "scan.pdf", titled=False))
    assert item.status == "needs_ocr" and not list(item.records())
    assert any("OCR may be required" in note for note in item.warnings)


def test_a_larger_heading_in_the_same_place_stays(tmp_path):
    # The same words with another number in the same place on every page, but larger than the text.
    path = tmp_path / "chapters.pdf"
    page = canvas(path)
    for n in (1, 2, 3):
        page.setFont("Helvetica-Bold", 18)
        page.drawString(72, 740, f"Chapter {n}")
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert all(f"Chapter {n}" in doc.content for n in (1, 2, 3))
    assert furniture(doc) == []


def test_running_feet_also_leave_a_page_of_small_print(tmp_path):
    # The last page holds references in a size below that of the running foot; the pages before, the text.
    path = tmp_path / "paper.pdf"
    page = canvas(path)
    for n in (1, 2, 3):
        if n < 3:
            text(page, n, count=50)
        else:
            text(page, n, top=720, size=7.5, lead=9, count=40)
        page.setFont("Helvetica", 8)
        page.drawString(72, 30, f"Journal of Tests | 5:123 | DOI: 10.1000/test.{n}")
        page.setFont("Helvetica", 10)
        page.drawString(530, 30, str(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Journal of Tests") == 1
    feet = sorted((p, place) for p, place, line in furniture(doc) if line.startswith("Journal of Tests"))
    assert feet == [(2, "footer"), (3, "footer")]
    assert (1, "footer", "1") in furniture(doc)


def test_a_line_in_the_same_place_on_pages_close_by(tmp_path):
    path = tmp_path / "board.pdf"
    page = canvas(path)
    for n in (1, 2, 3):
        page.setFont("Helvetica", 10)
        page.drawString(72, 750, "Harbour Board of the City")
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harbour Board of the City") == 1
    assert furniture(doc) == [(n, "header", "Harbour Board of the City") for n in (2, 3)]


def test_a_line_on_one_page_stays(tmp_path):
    path = tmp_path / "notice.pdf"
    page = canvas(path)
    for n in (1, 2, 3):
        if n == 2:
            page.setFont("Helvetica", 10)
            page.drawString(72, 750, "Notice to the members of the board")
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "Notice to the members of the board" in doc.content
    assert furniture(doc) == []


@pytest.mark.parametrize(("number", "leaves"), [("1", True), ("17", False)])
def test_a_page_number_beside_a_running_head(tmp_path, number, leaves):
    # Said once, a number at the end of a line shows a running head when it
    # is the number of its page; else it can close a total or a note. The
    # words stay, which stand nowhere else.
    path = tmp_path / "journal.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Oblique", 10)
    page.drawString(72, 750, "Journal of Coastal Studies")
    page.drawString(526, 750, number)
    lines = text(page, 1)
    page.showPage()
    lines += text(page, 2)
    page.save()
    doc = doctwill.load(path)
    head = doc.content[: doc.content.index("Item")].replace("*", "").split()
    assert head == ["Journal", "of", "Coastal", "Studies", *([] if leaves else [number])]
    assert all(line in doc.content for line in lines)
    assert furniture(doc) == ([(1, "header", number)] if leaves else [])


def test_titles_and_notes_stay(tmp_path):
    path = tmp_path / "review.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 18)
    page.drawString(72, 740, "Annual Review of the Harbour")
    lines = text(page, 1)
    page.setFont("Helvetica", 8)
    page.drawString(72, 60, "1 The figures for March are provisional.")
    page.save()
    doc = doctwill.load(path)
    assert "Annual Review of the Harbour" in doc.content
    assert "The figures for March are provisional." in doc.content
    assert all(line in doc.content for line in lines)
    assert furniture(doc) == []


def test_text_close_to_the_margin_stays(tmp_path):
    path = tmp_path / "close.pdf"
    page = canvas(path)
    # A smaller line at the top, but at the distance of the lines of the text.
    page.setFont("Helvetica", 8)
    page.drawString(72, 712, "Harbour Board Minutes")
    lines = text(page, 1)
    page.save()
    doc = doctwill.load(path)
    assert "Harbour Board Minutes" in doc.content
    assert all(line in doc.content for line in lines)
    assert furniture(doc) == []


def slides(path, turn):
    """Slides drawn on their side on tall pages, as a deck printed to PDF has them."""
    # reportlab takes the size that a turned page shows, wide, and keeps the page itself tall.
    page = canvas(path, size=(792, 612) if turn else (612, 792))
    lines = []
    for n in (1, 2, 3):
        if turn:
            # The page turns them, so that a viewer shows them level.
            page.setPageRotation(90)
        page.saveState()
        page.rotate(90)
        page.translate(0, -612)
        page.setFont("Helvetica", 8)
        page.drawString(72, 590, "Harbour Board Briefing")
        page.drawString(600, 20, f"Page {n} of 3")
        lines += text(page, n, top=520, lead=14, count=30)
        page.restoreState()
        page.showPage()
    page.save()
    return lines


def test_slides_that_the_page_turns_lose_their_running_lines(tmp_path):
    path = tmp_path / "briefing.pdf"
    lines = slides(path, turn=True)
    doc = doctwill.load(path)
    assert doc.content.count("Harbour Board Briefing") == 1
    assert "of 3" not in doc.content
    assert all(line in doc.content for line in lines)
    expected = [(n, "header", "Harbour Board Briefing") for n in (2, 3)]
    expected += [(n, "footer", f"Page {n} of 3") for n in (1, 2, 3)]
    assert sorted(furniture(doc)) == sorted(expected)


def test_slides_shown_on_their_side_keep_their_running_head(tmp_path):
    # A viewer shows these pages with the text along the side, where a line
    # at the top of a slide is no line at the top of the page. A number along
    # the side of a page is its page number, as before.
    path = tmp_path / "sideways.pdf"
    lines = slides(path, turn=False)
    doc = doctwill.load(path)
    assert "Harbour Board Briefing" in doc.content
    assert all(line in doc.content for line in lines)
    assert all(text != "Harbour Board Briefing" for _, _, text in furniture(doc))


def test_an_invoice_keeps_its_bank_details(tmp_path):
    # One page, with its bank details and legal note set small and apart at
    # the foot: no page number, nothing repeated, so they are its content.
    path = tmp_path / "invoice.pdf"
    page = canvas(path, size=(595, 842))
    page.setFont("Helvetica", 7)
    page.drawString(56, 800, "Harbour Supplies Ltd · 4 Quay Street · Leith EH6 6LX · VAT GB 123 4567 89")
    lines = text(page, 1, top=720, count=30)
    foot = [
        "Bank: Example Bank plc, IBAN GB29 NWBK 6016 1331 9268 19, BIC NWBKGB2L",
        "Payment due within 30 days. Company registered in England No. 01234567.",
    ]
    page.setFont("Helvetica", 7)
    page.drawString(56, 50, foot[0])
    page.drawString(56, 41, foot[1])
    page.save()
    doc = doctwill.load(path)
    assert "VAT GB 123 4567 89" in doc.content
    assert all(line in doc.content for line in foot + lines)
    assert furniture(doc) == []


def test_a_letter_keeps_its_letterhead(tmp_path):
    # The letterhead and the line of directors stand on the first page only;
    # the company line and the page number at the foot of each page leave.
    path = tmp_path / "letter.pdf"
    page = canvas(path)
    for n in (1, 2):
        if n == 1:
            page.setFont("Helvetica", 8)
            page.drawString(72, 760, "Harbour Supplies Ltd, 4 Quay Street, Leith EH6 6LX")
            page.setFont("Helvetica", 7)
            page.drawString(72, 750, "Directors: A. Smith, B. Jones, C. Brown")
        text(page, n, top=690)
        page.setFont("Helvetica", 7)
        page.drawString(72, 52, "Harbour Supplies Ltd is registered in Scotland.")
        page.drawString(270, 40, f"Page {n} of 2")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "Leith EH6 6LX" in doc.content
    assert "Directors: A. Smith, B. Jones, C. Brown" in doc.content
    assert doc.content.count("registered in Scotland") == 1
    assert "of 2" not in doc.content
    kept = sorted(furniture(doc))
    assert kept == sorted(
        [(2, "footer", "Harbour Supplies Ltd is registered in Scotland.")]
        + [(n, "footer", f"Page {n} of 2") for n in (1, 2)]
    )


@pytest.mark.parametrize(
    "lines",
    [
        # A note whose number stands apart, on the page whose number it is.
        {1: (60, [(56, "1"), (70, "See the annex for the full data of the survey.")])},
        # The last item of a numbered list.
        {3: (60, [(56, "4"), (75, "Keep a copy of document 4 with the application.")])},
        # A total that closes a table, not in bold.
        {2: (60, [(56, "Total of all districts"), (500, "5678")])},
        # A numbered heading at the top of a page, not in bold.
        {2: (800, [(56, "3"), (75, "Results of the second year")])},
        # Captions whose number counts on in the same place.
        {n: (60, [(56, f"Table {n + 1}. Population by district and year")]) for n in (2, 3)},
        # A source whose year changes, in the same place on every page.
        {n: (60, [(56, f"Source: Statistics Office, survey of {2020 + n}.")]) for n in (1, 2, 3)},
        # A numbered heading, even at body size and increasing with the pages.
        {n: (800, [(56, f"Question {n + 4}")]) for n in (1, 2, 3)},
        # The count happens to equal the page number, which is printed below it.
        {2: (60, [(56, "Districts counted"), (500, "2")])},
    ],
)
def test_lines_of_content_in_the_margins_stay(tmp_path, lines):
    # Three pages with a page number at the foot, and lines of content set
    # apart in their margins.
    path = tmp_path / "survey.pdf"
    page = canvas(path, size=(595, 842))
    for n in (1, 2, 3):
        text(page, n, top=730, count=40)
        page.setFont("Helvetica", 9)
        y, parts = lines.get(n, (0, []))
        for x, words in parts:
            page.drawString(x, y, words)
        page.setFont("Helvetica", 10)
        page.drawString(270, 30, f"Page {n} of 3")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    for _, parts in lines.values():
        assert all(words in doc.content for _, words in parts)
    assert furniture(doc) == [(n, "footer", f"Page {n} of 3") for n in (1, 2, 3)]


def test_a_note_repeated_under_each_page_is_said_once(tmp_path):
    path = tmp_path / "tables.pdf"
    page = canvas(path)
    note = "Note: Figures may not add up to the totals because of rounding."
    for n in (1, 2, 3):
        text(page, n)
        page.setFont("Helvetica", 8)
        page.drawString(72, 50, note)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count(note) == 1
    assert furniture(doc) == [(n, "footer", note) for n in (2, 3)]


@pytest.mark.parametrize("printed", ["Page 92", "Strana 37", "Página 16"])
def test_named_counter_does_not_take_a_title_with_it(tmp_path, printed):
    path = tmp_path / "manual.pdf"
    page = canvas(path)
    text(page, 1)
    page.setFont("Helvetica-Bold", 9)
    page.drawString(72, 37, "Travel destinations")
    page.drawRightString(540, 37, printed)
    page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "Travel destinations" in doc.content and printed not in doc.content
    assert furniture(doc) == [(1, "footer", printed)]
    (i,) = [
        i
        for i, block in enumerate(doc.blocks)
        if b"Travel destinations" in doc.content.encode()[block["start"] : block["end"]]
    ]
    assert doc.metadata["block_boxes"][str(i)][2] < 200


@pytest.mark.parametrize("label", [43, 61, None])
def test_page_label_next_to_sparse_title(tmp_path, label):
    from reportlab.pdfbase.pdfdoc import PDFPageLabel

    path = tmp_path / "folio.pdf"
    page = canvas(path)
    if label:
        page.addPageLabel(0, style=PDFPageLabel.ARABIC, start=label)
    page.setFont("Helvetica-Bold", 13)
    page.drawString(66, 746, "Notes sur le voyage")
    page.setFont("Helvetica", 9)
    page.drawRightString(550, 746, "43")
    page.drawString(60, 540, "Le silence de la gare laissait entendre les bruits de la rue.")
    page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "Notes sur le voyage" in doc.content
    assert ("43" in doc.content) == (label != 43)
    assert furniture(doc) == ([(1, "header", "43")] if label == 43 else [])


def test_a_footnote_stays_beside_an_isolated_folio(tmp_path):
    path = tmp_path / "decree.pdf"
    page = canvas(path)
    text(page, 1, count=24)
    page.setFont("Helvetica", 8)
    page.drawString(50, 84, "1   Liability for damage remains with the operator.")
    page.drawString(50, 74, "2   The earlier decree also applies to public land.")
    page.setFont("Helvetica", 10)
    page.drawRightString(570, 74, "1")
    page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "earlier decree" in doc.content
    assert "Liability for damage" in doc.content
    assert furniture(doc) == [(1, "footer", "1")]


@pytest.mark.parametrize("first_label", [None, 19, 20])
def test_a_value_beside_its_label_is_not_a_separate_folio(tmp_path, first_label):
    from reportlab.pdfbase.pdfdoc import PDFPageLabel

    path = tmp_path / "attendance.pdf"
    page = canvas(path)
    if first_label:
        page.addPageLabel(0, style=PDFPageLabel.ARABIC, start=first_label)
    for n, members in enumerate((20, 24, 19)):
        text(page, n + 1)
        page.setFont("Helvetica", 10)
        page.drawString(72, 43, "Members in attendance")
        page.drawRightString(516, 43, str(members))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "Members in attendance 20" in " ".join(doc.content.split())
    assert (1, "footer", "20") not in furniture(doc)


def test_a_counter_can_run_on_from_a_page_where_it_stood_alone(tmp_path):
    path = tmp_path / "chapters.pdf"
    page = canvas(path)
    for n in range(3):
        text(page, n + 1)
        page.setFont("Helvetica", 9)
        if n:
            page.drawString(72, 43, "Notes from the voyage")
        page.drawRightString(516, 43, str(35 + n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "Notes from the voyage" in doc.content
    assert (2, "footer", "36") in furniture(doc)


@pytest.mark.parametrize("direction", [1, -1])
def test_sparse_sheets_need_advancing_folios(tmp_path, direction):
    path = tmp_path / "sheets.pdf"
    page = canvas(path)
    seq = [70 + direction * i for i in range(3)]
    titles = ["Au port", "Le voyage", "Les quais"]
    for title, n in zip(titles, seq, strict=True):
        page.setFont("Helvetica", 9)
        page.drawString(55, 752, title)
        page.drawRightString(552, 752, str(n))
        page.drawString(90, 418, "La mer était calme pendant trois jours.")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert all(title in doc.content for title in titles)
    expected = [(i, "header", str(n)) for i, n in enumerate(seq, 1)]
    assert furniture(doc) == (expected if direction > 0 else [])


def test_a_lone_count_does_not_take_its_paragraph(tmp_path):
    path = tmp_path / "leaflet.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 9)
    page.drawString(55, 425, "Information on registration")
    page.drawRightString(552, 34, "1 / 1")
    page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "Information on registration" in doc.content
    assert furniture(doc) == [(1, "footer", "1 / 1")]
    assert doc.metadata["block_boxes"]["0"][3] < 400


@pytest.mark.parametrize("pages", [1, 2])
def test_the_heading_uses_its_own_box_when_repeated_in_the_header(tmp_path, pages):
    path = tmp_path / "chapter.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Oblique", 8)
    page.drawString(440, 756, "Village life")
    page.drawString(555, 756, "1")
    page.setFont("Helvetica-Bold", 22)
    page.drawString(50, 695, "VILLAGE LIFE")
    text(page, 1, top=650)
    page.showPage()
    if pages == 2:
        text(page, 2)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    # On the only page of a file the head stays, before the heading.
    assert ("Village life" in doc.content) is (pages == 1)
    (at,) = (n for n, b in enumerate(doc.blocks) if "VILLAGE LIFE" in doc.content[b["start"] : b["end"]])
    assert doc.metadata["block_boxes"][str(at)][0] == pytest.approx(50)


@pytest.mark.parametrize(
    "pairs",
    [b"0 <</S/D/St 43>> 1", b"-1 <</S/D/St 42>>", b"0 <</S/D/St 43/P(A-)>>", b"0 6 0 R"],
)
def test_incomplete_or_prefixed_label_is_no_evidence(tmp_path, pairs):
    from test_pdf_words import page, text

    data = text(72, 750, b"Notes") + text(550, 750, b"43") + text(72, 600, b"Voyage details")
    path = page(
        tmp_path / "labels.pdf",
        data,
        {1: b"<</Type/Catalog/Pages 2 0 R/PageLabels 6 0 R>>", 6: b"<</Nums[" + pairs + b"]>>"},
    )
    doc = doctwill.load(path)
    assert "43" in doc.content and "Notes" in doc.content
    assert furniture(doc) == []


@pytest.mark.parametrize(
    ("fmt", "first"),
    [("A:{:02}", "A:11"), ("Partie 4–{}", "Partie 4–11"), ("Pg. – {}", ""), ("Vol. III | {}", "Vol. III")],
)
def test_running_labels_need_no_separate_number_run(tmp_path, fmt, first):
    path = tmp_path / "book.pdf"
    page = canvas(path)
    for n in range(1, 4):
        text(page, n)
        page.setFont("Helvetica", 9)
        page.drawString(70, 45, fmt.format(n + 10))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    # A page number says nothing, so it leaves the first copy too.
    said = [line for line in doc.content.split("\n") if line and "minutes" not in line]
    assert said == [first] * bool(first)
    for n in (2, 3):
        assert fmt.format(n + 10) not in doc.content
        assert (n, "footer", fmt.format(n + 10)) in furniture(doc)


def test_running_title_above_numbered_body_heading(tmp_path):
    path = tmp_path / "exercises.pdf"
    page = canvas(path)
    for n in range(1, 4):
        text(page, n, top=680)
        page.setFont("Helvetica", 10)
        page.drawString(72, 760, "Guide du voyageur")
        page.drawString(72, 718, f"Exercice {n + 4}")
        page.drawCentredString(306, 36, f"Page {n} of 3")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Guide du voyageur") == 1
    assert all(f"Exercice {n}" in doc.content for n in (5, 6, 7))
    assert all("Exercice" not in line for _, _, line in furniture(doc))


def test_a_folio_cannot_change_the_order_of_an_inserted_graphic(tmp_path):
    from test_pdf_words import page, text

    def column(x, name):
        return b"".join(
            text(x, 640 - 18 * i, f"{name} paragraph {i} describes the surface winds.".encode(), 10)
            for i in range(14)
        )

    def sequence(label):
        graphic = (
            b"/PlacedPDF BMC\n"
            + text(38, 222, b"Graph of winds")
            + text(374, 211, b"Annual observations")
            + b"EMC\n"
        )
        footer = text(42, 68, label) + text(530, 68, b"Boreal")
        data = text(52, 707, b"Navigation handbook", 16) + column(42, "West") + footer + column(320, "East")
        doc = doctwill.load(page(tmp_path / "chart.pdf", data + graphic))
        assert doc.metadata["figure_text"]
        return sorted(["West", "East", "Graph of winds"], key=doc.content.index)

    assert sequence(b"Page 12") == sequence(b"Part 12")


def test_a_page_number_is_no_value_of_the_text_above_it(tmp_path):
    # The sentence goes on on the next page. The page number does not belong
    # to its last words, as the sum does in "Total 418".
    path = tmp_path / "count.pdf"
    page = canvas(path)
    for n in (1, 2, 3):
        text(page, n, count=30)
        page.drawString(72, 320, f"In week {n} the observers of the board counted no more birds than")
        page.drawString(300, 40, str(n + 6))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    ends = [p.split("no more birds than")[1] for p in doc.content.split("\n\n") if "no more birds" in p]
    assert ends == ["", "", ""]
    assert furniture(doc) == [(n, "footer", str(n + 6)) for n in (1, 2, 3)]


def marked(page, kind, draw):
    """What `draw` paints, tagged by the file as a header or a footer (ISO 32000-1, 14.8.2.2.1)."""
    page.addLiteral(f"/Artifact <</Type /Pagination /Subtype /{kind}>> BDC")
    draw()
    page.addLiteral("EMC")


def test_a_tagged_head_that_one_page_has_stays(tmp_path):
    # Word makes a header of the letterhead, and a program for slides calls a
    # text box a footer. The words stand nowhere else in the document.
    path = tmp_path / "letter.pdf"
    page = canvas(path)
    lines = []
    for n in (1, 2, 3):
        page.setFont("Helvetica", 9)
        if n == 1:
            marked(page, "Header", lambda: page.drawString(72, 760, "Harbour Supplies Ltd, 4 Quay Street"))
        else:
            marked(page, "Header", lambda: page.drawString(72, 760, "To the board of the port"))
        if n == 2:
            marked(
                page,
                "Footer",
                lambda: page.drawString(72, 60, "Tide tables were bought from the observatory."),
            )
        marked(page, "Footer", lambda n=n: page.drawString(300, 36, f"Page {n}"))
        lines += text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harbour Supplies Ltd, 4 Quay Street") == 1
    assert doc.content.count("Tide tables were bought from the observatory.") == 1
    assert doc.content.count("To the board of the port") == 1
    assert all(line in doc.content for line in lines)
    assert sorted(furniture(doc)) == [
        (1, "footer", "Page 1"),
        (2, "footer", "Page 2"),
        (3, "footer", "Page 3"),
        (3, "header", "To the board of the port"),
    ]


def test_a_year_that_ends_the_title_of_one_page_stays(tmp_path):
    path = tmp_path / "report.pdf"
    page = canvas(path)
    for n in range(1, 7):
        if n == 4:
            page.setFont("Helvetica-Bold", 20)
            page.drawString(72, 745, "Financial Summary")
            marked(page, "Header", lambda: page.drawString(72, 721, "2020"))
        text(page, n, top=690)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert re.search(r"Financial Summary\W+2020", doc.content)
    assert furniture(doc) == []


def test_the_year_at_the_head_of_every_page_leaves(tmp_path):
    path = tmp_path / "minutes.pdf"
    page = canvas(path)
    for n in range(1, 3):
        page.setFont("Helvetica", 9)
        marked(page, "Header", lambda: page.drawString(300, 760, "2021"))
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [(p, words) for p, _, words in furniture(doc)] == [(1, "2021"), (2, "2021")]
    assert "2021" not in doc.content


def test_a_tagged_foot_set_by_hand_leaves(tmp_path):
    # It moves from slide to slide, and its name is larger than the words
    # beside it. The first slide keeps it.
    path = tmp_path / "slides.pdf"
    page = canvas(path, (720, 540))
    lines = []
    for n, x in enumerate((290, 308, 101), 1):

        def foot(n=n, x=x):
            page.setFont("Helvetica-Bold", 20)
            page.drawString(x, 30, "Harbour days")
            page.setFont("Helvetica", 9)
            page.drawString(x + 160, 24, f"Spring meeting, day {n} of three")

        marked(page, "Footer", foot)
        lines += text(page, n, top=440, size=18, lead=30, count=9)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harbour days") == 1
    assert doc.content.count("Spring meeting") == 1
    assert all(line in doc.content for line in lines)
    assert {n for n, place, _ in furniture(doc) if place == "footer"} == {2, 3}


def test_the_tagged_letterhead_of_one_page_stays(tmp_path):
    path = tmp_path / "invoice.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 9)
    marked(page, "Header", lambda: page.drawString(72, 760, "Harbour Supplies Ltd, invoice of 8 March 2024"))
    marked(page, "Footer", lambda: page.drawString(300, 36, "Page 1 of 1"))
    text(page, 1)
    page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.startswith("Harbour Supplies Ltd, invoice of 8 March 2024")
    assert furniture(doc) == [(1, "footer", "Page 1 of 1")]


def test_a_file_of_one_page_loses_only_its_page_number(tmp_path):
    # Nothing repeats, so nothing shows that a line is more than text: not the
    # number at its end, and not a number alone that is not the one of the page.
    path = tmp_path / "certificate.pdf"
    page = canvas(path)
    page.drawString(72, 760, "Harbour Supplies Ltd, copies of the certificate:")
    page.drawString(500, 760, "1")
    page.drawString(300, 60, "457")
    page.drawString(300, 36, "Page 1")
    text(page, 1, count=30)
    page.showPage()
    page.save()
    doc = doctwill.load(path)
    head = doc.content.partition("Item 1.0")[0]
    assert "Harbour Supplies Ltd, copies of the certificate:" in head
    assert "1" in head
    assert "457" in doc.content
    assert furniture(doc) == [(1, "footer", "Page 1")]


def test_the_first_letter_of_a_running_head_is_not_looked_for_in_the_text(tmp_path):
    # The sign of a value is a run of its own in the left column, and the head above the right one begins with the
    # same letter.
    path = tmp_path / "columns.pdf"
    page = canvas(path)
    for n, kind in enumerate(["old", "young", "heavy", "small", "wild"], 1):
        page.setFont("Helvetica", 10)
        for x in (60, 320):
            for k in range(44):
                page.drawString(x, 690 - 12 * k, f"Sample {n}.{x + k} was kept in salt water for a day")
        page.drawString(60, 150, f"The {kind} groups differ with")
        page.drawString(222, 150, "below 5 in 100.")
        page.drawString(490, 760, f"Page {n} of 5")
        page.setFont("Helvetica-Oblique", 10)
        page.drawString(212, 150, "p")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert furniture(doc) == [(n, "header", f"Page {n} of 5") for n in range(1, 6)]
    assert "of 5" not in doc.content
    assert doc.content.count("*p*") == 5


HEAD = [
    "Harbour Supplies Ltd",
    "Quality manual, part 3",
    "Edition of March 2024",
    "Approved by the board",
]
FOOT = ["4 Quay Street, Leith EH6 6LX", "Tel. 0131 496 0000", "www.harbour.example"]


def manual(path, pages=4, lead=18, draw=lambda page, n: None):
    """Pages with a head of four lines and a foot of three, text in lines far apart, and what `draw` adds."""
    page = canvas(path)
    lines = []
    for n in range(1, pages + 1):
        page.setFont("Helvetica", 9)
        for i, line in enumerate(HEAD):
            page.drawString(72, 760 - 11 * i, line)
        for i, line in enumerate(FOOT):
            page.drawString(72, 76 - 11 * i, line)
        page.drawString(480, 54, f"Page {n} of {pages}")
        lines += text(page, n, top=700, lead=lead, count=540 // lead)
        draw(page, n)
        page.showPage()
    page.save()
    return lines


def test_heads_and_feet_of_several_lines(tmp_path):
    path = tmp_path / "manual.pdf"
    lines = manual(path)
    doc = doctwill.load(path)
    assert [doc.content.count(line) for line in HEAD + FOOT] == [1] * 7
    assert all(line in doc.content for line in lines)
    assert "of 4" not in doc.content
    kept = {n: " ".join(t for p, _, t in furniture(doc) if p == n) for n in (1, 2, 3, 4)}
    assert all(line in kept[n] for n in (2, 3, 4) for line in HEAD + FOOT)
    assert all(f"Page {n} of 4" in kept[n] for n in (1, 2, 3, 4))


def test_a_large_name_on_most_pages_is_a_running_head(tmp_path):
    # The name of the firm on each page is larger than the text, and so is the
    # title of a part of the text, which two pages have in the same place.
    path = tmp_path / "firm.pdf"
    page = canvas(path)
    for n in range(1, 7):
        page.setFont("Helvetica-Bold", 14)
        if n < 6:
            page.drawString(72, 756, "Harbour Supplies Ltd")
        else:
            page.drawString(72, 756, "Annex")
        page.setFont("Helvetica-Bold", 13)
        page.drawString(72, 716, "Results of the survey" if n in (3, 4) else f"Part {n} of the plan")
        text(page, n, top=690)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harbour Supplies Ltd") == 1
    assert doc.content.count("Results of the survey") == 2
    assert "Annex" in doc.content
    assert furniture(doc) == [(n, "header", "Harbour Supplies Ltd") for n in (2, 3, 4, 5)]


def test_what_pages_close_by_share_in_their_text_stays(tmp_path):
    def draw(page, n):
        page.setFont("Helvetica", 10)
        # An item on each page, whose number counts on as the page number does.
        page.drawString(72, 716, f"Case {n + 10} for decision")
        # The last row of a list whose rows stand far apart.
        page.drawString(72, 700 - 540, "December: inspection of the quays")

    path = tmp_path / "cases.pdf"
    lines = manual(path, draw=draw)
    doc = doctwill.load(path)
    assert all(f"Case {n + 10} for decision" in doc.content for n in (1, 2, 3, 4))
    assert doc.content.count("December: inspection of the quays") == 4
    assert all(line in doc.content for line in lines)


def test_the_sentence_that_two_pages_end_with_stays(tmp_path):
    # It stands high above the foot, where no other page has text.
    path = tmp_path / "aid.pdf"
    page = canvas(path)
    lines = []
    for n in range(1, 10):
        same = n in (4, 5)
        lines += text(page, n, lead=18, count=29 if same else 24)
        if same:
            page.drawString(72, 154, "- either it had not lost more than half of its share capital because")
            page.drawString(72, 136, "of accumulated losses,")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("half of its share capital because of accumulated losses,") == 2
    assert all(line in doc.content for line in lines)
    assert furniture(doc) == []


def test_heads_of_chapters_of_one_page_and_of_more(tmp_path):
    # Most pages around have another head in this place. It stands apart from
    # their text too, so it is no line of it.
    path = tmp_path / "alarm.pdf"
    page = canvas(path)
    chapters = [
        "1. Safety",
        "2. Daily use",
        "2. Daily use",
        "2. Daily use",
        "3. Alarm",
        "4. Batteries",
        "5. Range",
        "6. Special functions",
        "6. Special functions",
        "7. Service",
    ]
    for n, chapter in enumerate(chapters, 1):
        page.setFont("Helvetica", 8)
        page.drawString(72, 750, chapter)
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert furniture(doc) == [
        (3, "header", "2. Daily use"),
        (4, "header", "2. Daily use"),
        (9, "header", "6. Special functions"),
    ]
    assert all(doc.content.count(chapter) == 1 for chapter in chapters)


def test_the_date_on_each_page_leaves_with_its_foot(tmp_path):
    # A date and a number that stay the same say no words. They run through
    # the document, apart from the text. The value of an axis, close to the
    # next one, runs too and stays.
    path = tmp_path / "log.pdf"
    page = canvas(path)
    lines = []
    for n in range(1, 6):
        lines += text(page, n, count=30)
        page.drawString(72, 48, "27.05.2021")
        page.drawString(300, 748, "250")
        page.drawString(300, 736, "200")
        page.drawString(300, 724, "150")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("27.05.2021") == 1
    assert doc.content.count("250") == 5
    assert all(line in doc.content for line in lines)


@pytest.mark.parametrize("words", [["The quays from the north"], []])
def test_a_page_with_a_picture_loses_its_running_lines(tmp_path, words):
    # Its two or three lines are the running head and foot of the other pages
    # and at most a caption: nothing else tells what they are, and that is
    # enough.
    path = tmp_path / "views.pdf"
    page = canvas(path)
    for n in range(1, 7):
        page.setFont("Helvetica", 9)
        page.drawString(72, 760, "Harbour Supplies Ltd, views of the port")
        page.drawString(300, 36, str(n))
        if n in (3, 4):
            page.rect(100, 200, 400, 400, fill=1)
            for i, line in enumerate(words):
                page.drawString(100, 180 - 12 * i, line)
        else:
            text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("views of the port") == 1
    assert doc.content.count("The quays from the north") == 2 * len(words)
    assert [f for f in furniture(doc) if f[0] in (3, 4)] == [
        (n, place, line)
        for n in (3, 4)
        for place, line in (
            ("header", "Harbour Supplies Ltd, views of the port"),
            ("footer", str(n)),
        )
    ]


def test_two_short_pages_that_begin_alike_keep_their_lines(tmp_path):
    # One other page with the same line proves nothing where a page has three
    # lines in all.
    path = tmp_path / "tickets.pdf"
    page = canvas(path)
    for name in ("Anna Berg", "Carl Dahl"):
        page.setFont("Helvetica", 12)
        page.drawString(72, 740, "Admit one")
        page.drawString(72, 400, name)
        page.drawString(72, 380, "Harbour theatre, row 4")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Admit one") == 2
    assert furniture(doc) == []


def test_text_that_two_pages_begin_with_stays(tmp_path):
    # The place for a signature, and the title of the next item with its
    # number, stand at the top of two pages each. The pages beside them have
    # text of their own at this height, so no running head stands there.
    path = tmp_path / "council.pdf"
    page = canvas(path)
    tops = {
        3: "ATTEST:",
        5: "ATTEST:",
        8: "ORDINANCE NO. 2256",
        9: "ORDINANCE NO. 2257",
    }
    own = [
        "budget",
        "road",
        "school",
        "water",
        "library",
        "tree",
        "market",
        "noise",
        "ferry",
        "bridge",
        "parking",
        "harbour",
    ]
    lines = []
    for n in range(1, 13):
        page.setFont("Helvetica", 10)
        page.drawString(
            72, 712, tops.get(n, f"The {own[n - 1]} was discussed for an hour and put to the vote.")
        )
        lines += text(page, n, top=680 if n in tops else 700)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("ATTEST:") == 2
    assert "ORDINANCE NO. 2257" in doc.content
    assert all(line in doc.content for line in lines)
    assert furniture(doc) == []


def test_a_year_alone_at_the_foot_is_no_page_number(tmp_path):
    # The next entry of a list of projects begins at the foot of the page.
    path = tmp_path / "projects.pdf"
    page = canvas(path)
    for n in (1, 2, 3):
        text(page, n, count=40)
        page.drawString(72, 80, "2018" if n == 2 else "Harbour of the north")
        page.drawString(300, 36, str(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "2018" in doc.content
    assert [f[2] for f in furniture(doc) if f[2].isdigit()] == ["1", "2", "3"]


def test_the_head_of_a_short_chapter_leaves_by_its_page_number(tmp_path):
    # The pages around have text of their own at its height too, but the
    # number that counts on stands apart from the words, as a page number does.
    path = tmp_path / "chapter.pdf"
    page = canvas(path)
    for n in range(1, 10):
        text(page, n, top=690 if n in (5, 6) else 712)
        if n in (5, 6):
            page.setFont("Helvetica", 10)
            page.drawString(72, 712, "Chapter 3. The quays")
            page.drawString(520, 712, str(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Chapter 3. The quays") == 1
    assert furniture(doc) == [(5, "header", "5"), (6, "header", "Chapter 3. The quays 6")]


@pytest.mark.parametrize("kind", ["plain", "groups", "lines", "empty"])
def test_the_first_row_of_a_table_on_each_page_stays(tmp_path, kind):
    # Its cells stand apart from the rows and from the running head, as a
    # running head does, but the line between the columns runs on into them.
    # The title of a group of rows can stop it for one line. The last line of
    # the row can have the words of one cell alone, and a column can be empty.
    path = tmp_path / "standards.pdf"
    page = canvas(path)
    groups = kind == "groups"
    for n in range(1, 6):
        page.setFont("Helvetica", 11)
        page.drawString(40, 790, "HARBOUR GAZETTE")
        page.drawString(300, 30, str(n))
        page.setFont("Helvetica", 8)
        page.drawString(68, 737, "Number")
        page.drawString(260, 737, "Reference of the standard")
        page.line(60, 748, 500, 748)
        page.line(110, 748, 110, 728 if groups else 80)
        if groups:
            page.line(110, 710, 110, 80)
            page.drawString(260, 716, ["Ladders", "Ropes", "Lamps", "Boats", "Nets"][n - 1])
        if kind == "lines":
            page.line(440, 748, 440, 80)
            page.drawString(445, 741, "Date of")
            page.drawString(445, 731, "publication")
        page.setFont("Helvetica", 10)
        for row in range(14):
            y = {"groups": 698, "lines": 690}.get(kind, 716) - 44 * row
            if kind in ("plain", "groups") or not row:
                page.line(60, y + 12, 500, y + 12)
            if kind != "empty":
                page.drawString(70, y, f"{14 * n + row}.")
            page.drawString(116, y, f"EN {300 + 14 * n + row}:2023")
            page.drawString(
                116,
                y - 12,
                "Protection against falls from a height, equipment for the crew",
            )
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert "Reference of the standard" in doc.content
    assert {(place, text) for _, place, text in furniture(doc)} == {
        ("header", "HARBOUR GAZETTE"),
        *(("footer", str(n)) for n in range(1, 6)),
    }


def test_the_edge_of_a_panel_is_no_line_between_columns(tmp_path):
    # The page number stands beside the tinted panel that holds the text and
    # the foot, so the edge of the panel runs between the two.
    path = tmp_path / "panel.pdf"
    page = canvas(path)
    lines = []
    for n in range(1, 6):
        page.setFillGray(0.9)
        page.rect(48, 24, 520, 740, stroke=0, fill=1)
        page.setFillGray(0)
        page.setFont("Helvetica", 9)
        page.drawString(24, 36, str(n + 23))
        page.drawString(72, 36, "Harbour Supplies Ltd Annual Report")
        lines += text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harbour Supplies Ltd Annual Report") == 1
    assert all(line in doc.content for line in lines)
    assert {(n, text) for n, _, text in furniture(doc) if n > 1} == {
        (n, text) for n in range(2, 6) for text in (str(n + 23), "Harbour Supplies Ltd Annual Report")
    }


def test_what_a_running_line_says_stands_in_the_text_once(tmp_path):
    # The file tags the foot of each page. Its words stand nowhere else.
    path = tmp_path / "figures.pdf"
    page = canvas(path)
    foot = "Source: ministry of finance. In thousands, as of 28 February 2021."
    lines = []
    for n in (1, 2, 3):
        lines += text(page, n)
        page.setFont("Helvetica", 8)
        marked(page, "Footer", lambda: page.drawString(72, 48, foot))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count(foot) == 1
    assert doc.content.index(foot) < doc.content.index(lines[40])
    assert furniture(doc) == [(2, "footer", foot), (3, "footer", foot)]
    assert all(line in doc.content for line in lines)


@pytest.mark.parametrize("tagged", [False, True])
def test_a_running_head_that_the_title_says_leaves_every_page(tmp_path, tagged):
    path = tmp_path / "report.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 22)
    page.drawString(72, 600, "Report of the harbour board")
    text(page, 1, top=540, count=20)
    page.showPage()
    for n in (2, 3, 4):

        def head(n=n):
            page.setFont("Helvetica", 8)
            page.drawString(72, 756, "Report of the Harbour Board")
            page.drawString(520, 756, str(n))

        marked(page, "Header", head) if tagged else head()
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.lower().count("report of the harbour board") == 1
    heads = {n: " ".join(line for page, _, line in furniture(doc) if page == n) for n in (1, 2, 3, 4)}
    assert heads == {1: "", **{n: f"Report of the Harbour Board {n}" for n in (2, 3, 4)}}


@pytest.mark.parametrize("tagged", [False, True])
def test_a_heading_that_the_contents_name_stays(tmp_path, tagged):
    # The pages after it repeat the heading at their top. The list of the
    # contents says it too, but far before.
    path = tmp_path / "book.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for i, line in enumerate(["The harbour", "The quays", "The lighthouse"]):
        page.drawString(72, 700 - 14 * i, line)
        page.drawString(400, 700 - 14 * i, str(2 + 3 * i))
    page.showPage()
    for n in range(2, 8):
        if n > 4:

            def head():
                page.setFont("Helvetica-Bold", 10)
                page.drawString(72, 756, "The quays")

            marked(page, "Header", head) if tagged else head()
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("The quays") == 2
    assert doc.content.rindex("The quays") < doc.content.index("Item 5.0 ")
    assert furniture(doc) == [(n, "header", "The quays") for n in (6, 7)]


@pytest.mark.parametrize("tagged", [False, True])
def test_two_lines_of_a_page_that_say_the_same_leave_one(tmp_path, tagged):
    path = tmp_path / "review.pdf"
    page = canvas(path)
    lines = []
    for n in range(1, 5):

        def edges():
            page.setFont("Helvetica-Oblique", 9)
            page.drawString(72, 756, "The Harbour Review")
            page.setFont("Helvetica", 7)
            page.drawString(240, 30, "THE HARBOUR REVIEW")

        lines += text(page, n)
        marked(page, "Header", edges) if tagged else edges()
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.lower().count("the harbour review") == 1
    assert all(line in doc.content for line in lines)
    assert [n for n, _, _ in furniture(doc)] == [1, 2, 2, 3, 3, 4, 4]


NOTES = {
    1: "Lake Museum, Shore Road 5, telephone 0555 41 27",
    2: "Third edition, corrected in August 2026",
    3: "Form LM-18, free of charge",
}


@pytest.mark.parametrize("tagged", [False, True])
@pytest.mark.parametrize("kind", ["before", "bar", "apart", "raised", "bold"])
def test_the_page_number_leaves_a_line_that_stays(tmp_path, kind, tagged):
    path = tmp_path / "feet.pdf"
    page = canvas(path)
    lines = []
    for n in (1, 2, 3):

        def foot(n=n):
            page.setFont("Helvetica", 9)
            if kind == "before":
                page.drawString(72, 36, f"Page {n} of 3   {NOTES[n]}")
            elif kind == "bar":
                page.drawString(72, 36, f"{n} | Harbour works")
            else:
                page.drawString(72, 36, "Harbour works")
            if kind == "apart":
                page.drawString(500, 36, f"{n} (3)")
            elif kind == "raised":
                page.setFont("Helvetica", 14)
                page.drawString(500, 33, str(n))
            elif kind == "bold":
                x = 450
                for i, part in enumerate(["Page ", str(n), " of ", "3"]):
                    page.setFont("Helvetica-Bold" if i % 2 else "Helvetica", 9)
                    page.drawString(x, 36, part)
                    x += page.stringWidth(part)

        lines += text(page, n)
        marked(page, "Footer", foot) if tagged else foot()
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    words = NOTES.values() if kind == "before" else ["Harbour works"]
    number = {"before": "Page {} of 3", "apart": "{} (3)", "bold": "Page {} of 3"}.get(kind, "{}")
    paragraphs = doc.content.replace("*", "").split("\n\n")
    assert [p for p in paragraphs if "minutes" not in p] == list(words)
    assert all(line in doc.content for line in lines)
    for n in (1, 2, 3):
        said = " ".join(line for page, _, line in furniture(doc) if page == n)
        rest = said.replace(number.format(n), "", 1)
        assert rest != said and rest.strip(" |") == ("Harbour works" if n > 1 and kind != "before" else "")


def test_the_data_about_running_lines_is_plain_text(tmp_path):
    # Bold type begins or ends inside a word, and a bar stands beside the number.
    path = tmp_path / "journal.pdf"
    page = canvas(path)
    for n in range(1, 5):
        x = 72
        for font, part in [("Helvetica", "Life"), ("Helvetica-Bold", "LINES"), ("Helvetica", " 2021; ")]:
            page.setFont(font, 9)
            page.drawString(x, 756, part)
            x += page.stringWidth(part)
        page.setFont("Helvetica-Bold", 9)
        page.drawString(x, 756, "97")
        x += page.stringWidth("97")
        page.setFont("Helvetica", 9)
        page.drawString(x, 756, f":201-208 | {n}")
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    heads = [line for n, _, line in furniture(doc) if n > 1]
    assert heads == [f"LifeLINES 2021; 97:201-208 | {n}" for n in (2, 3, 4)]


def test_a_running_line_beside_its_page_number_on_left_and_right_pages(tmp_path):
    # The first page says the name of the journal too. It ends with a number
    # of its own, behind a dash of another font.
    path = tmp_path / "article.pdf"
    page = canvas(path)

    def name(x, y):
        for font, part in [
            ("Helvetica", "Harb. Rev. (2010) 3:68"),
            ("Times-Roman", "-"),
            ("Helvetica", "84"),
        ]:
            page.setFont(font, 8)
            page.drawString(x, y, part)
            x += page.stringWidth(part)

    for n in range(1, 6):
        if n == 1:
            name(72, 744)
            page.drawString(72, 733, "Received in March 2009")
        else:
            name(72 if n % 2 == 0 else 420, 756)
            page.drawString(520 if n % 2 == 0 else 72, 756, str(n + 67))
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harb. Rev. (2010) 3:68-84") == 1
    said = {n: " ".join(line for page, _, line in furniture(doc) if page == n) for n in range(1, 6)}
    assert said[3] == "70 Harb. Rev. (2010) 3:68-84"
    assert said[1] == "" and all(str(n + 67) in said[n] for n in (2, 3, 4, 5))


def test_a_head_of_cells_leaves_when_its_number_counts_on(tmp_path):
    # Its text begins close below, and one page has nothing but a picture.
    path = tmp_path / "gazette.pdf"
    page = canvas(path)
    lines = []
    for n in range(1, 7):
        page.setFont("Helvetica", 10)
        page.drawString(72, 724, "Journal of Laws")
        page.drawString(290, 724, f"- {n} -")
        page.drawString(500, 724, "Item 631")
        if n == 4:
            page.rect(72, 100, 460, 580, fill=1)
        else:
            lines += text(page, n, top=700, lead=18, count=30)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert all(line in doc.content for line in lines)
    assert doc.content.count("Journal of Laws") == doc.content.count("Item 631") == 1
    assert not any(f"- {n} -" in doc.content for n in range(1, 7))


def test_the_heads_of_two_pages_on_one_sheet_leave(tmp_path):
    # Each sheet shows two pages of a book, so both numbers count on by two.
    path = tmp_path / "book.pdf"
    page = canvas(path, (792, 612))
    lines = []
    for n in range(1, 7):
        page.setFont("Helvetica", 9)
        page.drawString(60, 572, str(2 * n + 8))
        page.drawString(100, 572, "The harbour and its people")
        page.drawString(560, 572, "Ships of the north")
        page.drawString(720, 572, str(2 * n + 9))
        for side, x in (("left", 60), ("right", 430)):
            said = [f"Line {i} on the {side} of sheet {n} tells of the harbour." for i in range(32)]
            for i, line in enumerate(said):
                page.drawString(x, 540 - 15 * i, line)
            lines += said
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert all(line in doc.content for line in lines)
    assert doc.content.count("The harbour and its people") == doc.content.count("Ships of the north") == 1
    kept = " ".join(line for page, _, line in furniture(doc) if page > 1).split()
    assert {str(n) for n in range(12, 22)} <= set(kept)


@pytest.mark.parametrize("place", ["ends", "middle"])
def test_a_large_head_leaves_when_its_number_counts_on(tmp_path, place):
    # Each of four pages has a head of its own. The large title of an
    # exercise counts on too, but its number belongs to its words.
    path = tmp_path / "magazine.pdf"
    page = canvas(path)
    names = ["Harbour News", "Ships and Crews", "Letters"]
    lines = []
    for n in range(1, 13):
        name = names[(n - 1) // 4]
        page.setFont("Helvetica-Bold", 14)
        if place == "middle":
            page.drawString(72, 744, name)
            page.drawString(290, 744, f"Page {n}")
            page.drawString(470, 744, "June 2021")
        elif n % 2:
            page.drawString(330, 744, name)
            page.drawString(520, 744, str(n))
        else:
            page.drawString(72, 744, str(n))
            page.drawString(110, 744, name)
        page.setFont("Helvetica", 18)
        page.drawString(72, 700, f"Exercise {n}")
        lines += text(page, n, top=670, count=36)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert all(line in doc.content for line in lines)
    assert [doc.content.count(name) for name in names] == [1, 1, 1]
    assert [re.search(rf"(?m)^#* *Exercise {n}$", doc.content) is not None for n in range(1, 13)] == [
        True
    ] * 12
    kept = [line for _, _, line in furniture(doc)]
    assert sum(any(name in line for name in names) for line in kept) == 9


def test_the_foot_below_a_table_that_goes_on_leaves(tmp_path):
    # A browser draws the lines of the table down to the next page, behind the
    # clip that ends the table on this one. They pass between the two cells of
    # the foot.
    path = tmp_path / "printout.pdf"
    page = canvas(path)
    for n in range(1, 6):
        page.saveState()
        clip = page.beginPath()
        clip.rect(50, 50, 510, 720)
        page.clipPath(clip, stroke=0)
        for x in (60, 100, 330, 550):
            page.line(x, 740, x, 0)
        page.setFont("Helvetica", 9)
        for row in range(42):
            y = 728 - 16 * row
            page.line(60, y + 12, 550, y + 12)
            page.drawString(66, y, str(42 * n + row))
            page.drawString(106, y, f"Corridor {n}.{row} between the flats")
            page.drawString(336, y, f"Floor {row}, section {n}")
        page.restoreState()
        page.setFont("Helvetica", 8)
        page.drawString(60, 24, "https://harbour.example/houses/declarations")
        page.drawString(530, 24, f"{n}/5")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("harbour.example") == 1
    assert not any(f"{n}/5" in doc.content for n in range(1, 6))
    assert all(f"Corridor {n}.41 between the flats" in doc.content for n in range(1, 6))


@pytest.mark.parametrize("beside", ["", "Harbour lamps"])
@pytest.mark.parametrize("tagged", [False, True])
def test_the_number_of_an_exercise_is_no_page_number(tmp_path, beside, tagged):
    # It counts on from page to page too, alone or on the line of a title, and
    # each page has its number at its foot, perhaps with a tag that says so.
    path = tmp_path / "exercises.pdf"
    page = canvas(path)
    for n in range(1, 7):
        page.setFont("Helvetica-Bold", 20)
        if n > 1:
            page.drawString(72, 740, beside)
            page.drawString(500, 740, str(n - 1))
        text(page, n)
        page.setFont("Helvetica", 9)
        if tagged:
            page._code.append("/Artifact <</Type /Pagination /Subtype /Footer>> BDC")
        page.drawString(300, 36, str(n))
        if tagged:
            page._code.append("EMC")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert furniture(doc) == [(n, "footer", str(n)) for n in range(1, 7)]


def test_the_names_of_short_chapters_over_the_page_number_leave(tmp_path):
    # Most chapters have one page, so the names there are text of their own.
    path = tmp_path / "chapters.pdf"
    page = canvas(path)
    names = [
        "Foreword",
        "Contents",
        "Harbour works",
        "Harbour works",
        "Staff",
        "Outlook",
        "Accounts",
        "Accounts",
        "Index",
    ]
    for n, name in enumerate(names, 1):
        page.setFont("Helvetica", 6)
        page.drawString(72, 764, name)
        page.setFont("Helvetica", 12)
        page.drawString(72, 748, str(n))
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [doc.content.count(name) for name in dict.fromkeys(names)] == [1] * 7
    assert not {str(n) for n in range(1, 10)} & set(doc.content.splitlines())


def test_a_running_head_beside_an_insert_leaves(tmp_path):
    # Left and right pages have other heads, and the pages of the insert none.
    path = tmp_path / "accounts.pdf"
    page = canvas(path)
    for n in range(1, 37):
        text(page, n)
        page.setFont("Helvetica", 8)
        if n in range(18, 26):
            pass
        elif n % 2:
            for x, name, pages in (
                (72, "Overview", "1-9"),
                (300, "Report", "10-25"),
                (480, "Accounts", "26-36"),
            ):
                page.drawString(x, 764, name)
                page.drawString(x, 752, pages)
        else:
            page.drawString(72, 764, "Harbour Supplies Ltd")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("10-25") == doc.content.count("Harbour Supplies Ltd") == 1


def test_the_name_of_a_speaker_at_the_top_of_many_pages_stays(tmp_path):
    # The other pages begin with text of their own at its height.
    path = tmp_path / "dialogue.pdf"
    page = canvas(path)
    words = ["harbour", "ferry", "bridge", "library", "budget", "school"]
    for n in range(1, 37):
        speaker = n % 6 in (1, 3)
        text(page, n, top=716 if speaker else 728)
        other = f"The {words[n % 6]} and the {words[n // 6 % 6]} were what they spoke about"
        page.drawString(72, 740, "ALVIANO" if speaker else other)
        page.setFont("Helvetica", 9)
        page.drawString(300, 36, str(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("ALVIANO") == 12


def test_a_head_of_two_lines_is_said_whole_where_it_comes_first(tmp_path):
    # The title of the first page has the words of its second line. The number
    # stands a little lower than the words beside it.
    path = tmp_path / "sample.pdf"
    page = canvas(path)
    for n in range(1, 6):
        page.setFont("Helvetica-Bold", 10)
        page.drawString(72, 764, "File type PDF, harbour")
        page.drawString(72, 751, "lamp and engine manual")
        if n == 1:
            page.setFont("Helvetica-Bold", 16)
            page.drawString(72, 716, "Harbour lamp and engine manual")
        text(page, n, top=690)
        page.setFont("Helvetica", 9)
        page.drawString(300, 36, str(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("File type PDF, harbour") == 1
    assert doc.content.count("lamp and engine manual") == 2
    assert [n for n, place, _ in furniture(doc) if place == "header"] == [2, 3, 4, 5]


def test_a_page_number_a_little_lower_than_its_line(tmp_path):
    # Left pages have another head than right ones, and the next article begins on the last page.
    path = tmp_path / "journal.pdf"
    page = canvas(path)
    for n in range(1, 7):
        text(page, n, top=700 if n < 6 else 756)
        if n < 6:
            page.setFont("Helvetica", 9)
            name = "Tadesse: Blood groups" if n % 2 == 0 else "J. Harbour Med. 50, December"
            page.drawString(230, 756, name)
            page.setFont("Helvetica", 11)
            page.drawString(540 if n % 2 == 0 else 72, 754.6, str(n + 291))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("J. Harbour Med.") == doc.content.count("Tadesse") == 1
    assert "296" not in doc.content


@pytest.mark.parametrize("size", [18, 20, 28])
def test_the_title_of_a_slide_stays_on_each_slide(tmp_path, size):
    # Three slides have one title, not larger than their text. The name of the
    # council stands on each slide, and the name of the part is small.
    path = tmp_path / "slides.pdf"
    page = canvas(path, size=(720, 540))
    titles = ["Agenda", "Results", "Results", "Results", "Costs", "Costs", "Agenda", "Plan", "Plan", "Thanks"]
    words = [
        "harbour",
        "ferry",
        "bridge",
        "library",
        "budget",
        "school",
        "market",
        "noise",
        "parking",
        "water",
    ]
    for n, title in enumerate(titles):
        page.setFont("Helvetica", 12)
        page.drawString(560, 510, "Part one" if n < 5 else "Part two")
        page.setFont("Helvetica-Bold", size)
        page.drawString(40, 480, title)
        page.setFont("Helvetica", 22)
        for k in range(4):
            page.drawString(60, 400 - 70 * k, f"The {words[n]} of the town, point {k + 1}")
        page.setFont("Helvetica", 22)
        page.drawString(40, 20, "Town council")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    said = [line.strip("#* ") for line in doc.content.splitlines()]
    assert [line for line in said if line in titles] == titles
    assert said.count("Part one") == said.count("Part two") == said.count("Town council") == 1


@pytest.mark.parametrize("cells", [False, True])
def test_a_large_head_directly_over_the_text_leaves(tmp_path, cells):
    # Its letters are larger than those of the text, so it is no line of it,
    # but the row with the names of the columns of a list is none either.
    path = tmp_path / "book.pdf"
    page = canvas(path)
    for n in range(1, 7):
        page.setFont("Helvetica-Bold", 14)
        page.drawString(72, 764, "Read online: Harbour lamps")
        page.drawString(72, 746, "and how they were made")
        if cells:
            page.setFont("Helvetica-Bold", 12)
            for x, name in ((72, "Permit"), (200, "Street"), (330, "Fees"), (450, "Paid")):
                page.drawString(x, 706, name)
            page.drawString(72, 692, "Date")
        text(page, n, top=678 if cells else 730)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Read online") == doc.content.count("how they were made") == 1
    assert doc.content.count("Permit") == doc.content.count("Date") == (6 if cells else 0)


@pytest.mark.parametrize("spaced", [False, True])
def test_a_page_number_between_dashes_at_one_end_of_a_line(tmp_path, spaced):
    # The words of the first copy stay in the text, its number does not.
    path = tmp_path / "letter.pdf"
    page = canvas(path)
    for n in range(1, 5):
        text(page, n)
        page.setFont("Helvetica", 9)
        if spaced:
            page.drawString(72, 48, f"Harbour Office - {n} -")
        else:
            page.drawString(72, 60, f"-{n}- ")
            page.drawString(300, 60, "Item 1.0 of the minutes")
            page.drawString(72, 48, "Harbour Office")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harbour Office") == 1
    assert not re.search(r"- ?\d ?-", doc.content)


@pytest.mark.parametrize("left", [False, True])
def test_the_number_of_a_first_copy_leaves_when_it_counts_on(tmp_path, left):
    # An article begins on page 313 of its journal. The words of its running
    # lines stay where they come first, the numbers of the pages leave there too.
    path = tmp_path / "article.pdf"
    page = canvas(path)
    for n in range(313, 318):
        text(page, n)
        page.setFont("Helvetica", 9)
        if left and n % 2 == 0:
            page.drawString(72, 43, str(n))
            page.drawRightString(516, 43, "Moreno and Gomes")
        else:
            page.drawString(72, 43, "Topic 3: the use of models")
            page.drawRightString(516, 43, str(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Topic 3: the use of models") == 1
    assert doc.content.count("Moreno and Gomes") == int(left)
    numbers = [text for _, _, line in furniture(doc) for text in line.split() if text.isdigit()]
    assert sorted(numbers) == [str(n) for n in range(313, 318)]


@pytest.mark.parametrize("tagged", [False, True])
def test_a_title_that_the_next_pages_repeat_in_small_letters_stays(tmp_path, tagged):
    # The list of contents says it too. Some programs tag the title as a header of its page.
    path = tmp_path / "report.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for i, line in enumerate(["Harbour works . . . 2", "Quarry road . . . 5"]):
        page.drawString(72, 600 - 14 * i, line)
    text(page, 1, top=500, count=20)
    page.showPage()
    for n in range(2, 8):
        chapter, opens = ("Harbour works", n == 2) if n < 5 else ("Quarry road", n == 5)
        kind = "/Artifact <</Type /Pagination /Subtype /Header>> BDC"
        if tagged:
            page._code.append(kind)
        page.setFont("Helvetica", 26 if opens else 9)
        page.drawString(72, 640 if opens else 750, chapter)
        if tagged:
            page._code.append("EMC")
        text(page, n, top=600 if opens else 700)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    lines = [line.strip("# ") for line in doc.content.splitlines()]
    assert lines.count("Harbour works") == lines.count("Quarry road") == 1
    said = [(3, "Harbour works"), (4, "Harbour works"), (6, "Quarry road"), (7, "Quarry road")]
    assert furniture(doc) == [(n, "header", chapter) for n, chapter in said]


@pytest.mark.parametrize("small", ["Harbour works", "HARBOUR WORKS"])
@pytest.mark.parametrize("place", ["header", "footer"])
@pytest.mark.parametrize("top", [720, 520])
def test_the_running_line_leaves_and_not_the_title_that_says_the_same(tmp_path, small, place, top):
    path = tmp_path / "report.pdf"
    page = canvas(path)
    for n in range(1, 6):
        page.setFont("Helvetica", 9)
        page.drawRightString(540, 750 if place == "header" else 40, small)
        if n in (1, 4):
            page.setFont("Helvetica-Bold", 20)
            page.drawString(72, top, "Harbour works")
        text(page, n, top=top - 40, count=25)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("# Harbour works") == doc.content.lower().count("harbour works") == 2
    assert furniture(doc) == [(n, place, small) for n in range(1, 6)]


@pytest.mark.parametrize("tagged", [False, True])
def test_a_link_leaves_with_its_line_whole(tmp_path, tagged):
    path = tmp_path / "letter.pdf"
    page = canvas(path)
    for n in range(1, 5):
        text(page, n)
        if tagged:
            page._code.append("/Artifact <</Type /Pagination /Subtype /Footer>> BDC")
        page.setFont("Helvetica", 9)
        page.drawString(72, 52, "15 Quarry Road, Portland · Telephone 555 0134 · ")
        x = 72 + page.stringWidth("15 Quarry Road, Portland · Telephone 555 0134 · ", "Helvetica", 9)
        page.drawString(x, 52, "www.harbour.example · ")
        page.linkURL("http://www.harbour.example/", (x, 50, x + 90, 60))
        page.drawString(72, 41, "office@harbour.example")
        page.linkURL("mailto:office@harbour.example", (72, 39, 170, 49))
        if tagged:
            page._code.append("EMC")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    # The first copy stays, with both links; no other page keeps a piece of one.
    assert doc.content.count("](http://www.harbour.example/)") == 1
    assert doc.content.count("](mailto:office@harbour.example)") == 1
    assert doc.content.count("Quarry Road") == 1
    said = " ".join(f["text"] for f in doc.metadata["page_furniture"])
    assert said.count("Quarry Road") == 3 and said.count("office@harbour.example") == 3
    assert not set("[]()") & set(said)


def test_two_headings_with_the_same_words_keep_their_places(tmp_path):
    # The larger one stands below, and no running line has the words.
    path = tmp_path / "news.pdf"
    page = canvas(path)
    for n in (1, 2, 3):
        for top, size in ((600, 14), (360, 22)):
            page.setFont("Helvetica-Bold", size)
            page.drawString(72, top, "From the harbour")
            text(page, 100 * n + size, top=top - 30, count=15)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    says = [doc.content[b["start"] : b["end"]] for b in doc.blocks]
    tops = [doc.metadata["block_boxes"][str(i)][1] for i, t in enumerate(says) if "harbour" in t]
    assert [round(top, -2) for top in tops] == [200, 400] * 3


def test_a_running_line_whose_letters_have_no_width_leaves(tmp_path):
    # The font of a stamp can lack its widths.
    from test_pdf_words import FONT, stream, write

    bare = FONT[:-2] + b"/FirstChar 32/LastChar 126/Widths[" + b"0 " * 95 + b"]>>"
    pages = (3, 4, 5)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R 4 0 R 5 0 R]/Count 3>>",
        9: FONT,
        10: bare,
    }
    for n in pages:
        lines = b"".join(
            b"(Item %d.%d of the minutes of the harbour board.) Tj T*\n" % (n, i) for i in range(30)
        )
        shown = b"BT /F1 10 Tf 14 TL 72 700 Td\n%sET\n" % lines
        shown += b"BT /F2 8 Tf 10 20 Td (Downloaded from the quarry library on 5 May) Tj ET\n"
        objects[n + 3] = stream(shown)
        objects[n] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R"
            b"/Resources<</Font<</F1 9 0 R/F2 10 0 R>>>>>>" % (n + 3)
        )
    doc = doctwill.load(write(tmp_path / "paper.pdf", objects))
    said = "Downloaded from the quarry library on 5 May"
    assert doc.content.count(said) == 1
    assert furniture(doc) == [(2, "footer", said), (3, "footer", said)]


def test_running_lines_right_beside_the_text_leave(tmp_path):
    # No more space than between two lines of the text.
    path = tmp_path / "journal.pdf"
    page = canvas(path)
    head = "Accepted for the next number of the Harbour Gazette, and final but for its page numbers"
    foot = "Downloaded from the quarry library on 5 May 2020"
    terms = "Terms of use: no part may be copied, sold or lent without a letter of the board of the harbour, "
    terms += "which meets on the first day of each month in the old lamp house at the end of the quay."
    who = (
        "The sailors",
        "Two brothers",
        "All the lamps",
        "Old ropes",
        "Her nets",
        "The boards",
        "Three boats",
    )
    did = ("lay beside", "came back to", "were sold behind", "could be seen from", "went by")
    lines = []
    for n in range(1, 7):
        page.setFont("Times-Roman", 8)
        page.drawString(72, 741, head)
        page.setFont("Helvetica", 10)
        for i in range(56):
            words = f"{who[(3 * n + i) % 7]} {did[(2 * n + i) % 5]} the quay of the town by the sea, "
            lines.append(words + f"where {who[(n * i) % 7].lower()} had stood for {n + i} years.")
            page.drawString(72, 730 - 12 * i, lines[-1])
        page.setFont("Times-Roman", 7)
        page.drawString(72, 60, foot)
        page.setFont("Times-Roman", 6)
        page.drawString(72, 40, terms)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    # The first copies stay.
    assert [doc.content.count(line) for line in (head, foot, terms)] == [1, 1, 1]
    assert all(line in doc.content for line in lines)
    kept = {n: [t for p, _, t in furniture(doc) if p == n] for n in range(1, 7)}
    assert all(kept[n] == [head, foot, terms] for n in range(2, 7))


@pytest.mark.parametrize("number", ["§ {}", "{} %"])
def test_a_number_that_is_not_the_page_s_stays_at_its_edge(tmp_path, number):
    # The law has a section on each page, by chance.
    path = tmp_path / "law.pdf"
    page = canvas(path)
    for n in range(1, 6):
        page.setFont("Helvetica-Bold", 10)
        page.drawCentredString(306, 745, number.format(n + 12))
        text(page, n, top=715)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [doc.content.count(number.format(n + 12)) for n in range(1, 6)] == [1] * 5
    assert furniture(doc) == []


LABELS = {
    "rules": [f"Standing Rule {n}" for n in (3, 4, 5, 8, 11, 13, 14, 17, 22, 24, 26, 27)],
    "sheets": ["Activity Sheet 1", "Activity Sheet 2"] * 6,
    "forms": ["", "Form 3", "Form 4", "Form 6", "Form 5"] + [""] * 7,
    "figures": [f"Drawing H-{n}.{part}" for n in range(4, 10) for part in (2, 3)],
}


@pytest.mark.parametrize("kind", LABELS)
@pytest.mark.parametrize("top", [735, 40])
def test_a_label_with_a_number_of_its_own_stays(tmp_path, kind, top):
    # The number of a page counts on from page to page, and that of a part
    # stays for some pages in a row. That of a label does neither.
    path = tmp_path / "rules.pdf"
    page = canvas(path)
    for n, label in enumerate(LABELS[kind], 1):
        text(page, n)
        page.setFont("Helvetica-Bold", 10)
        page.drawString(72, top, label)
        page.showPage()
    page.save()
    (item,) = doctwill.ingest(path)
    for said in (doctwill.load(path).content, "\n".join(c["text"] for c in item.chunks)):
        labels = re.findall(r"Standing Rule \d+|Activity Sheet \d|Form \d|Drawing H-\d\.\d", said)
        assert labels == [label for label in LABELS[kind] if label]


HEADS = {
    "Harbour Review {}": list(range(231, 246)),
    "Harbour Pages {}": list(range(40, 25, -1)),
    "Harbour Slides {}": [1, 1, 2, 2, 2, 3, 4, 4, 5, 6, 6, 6, 7, 8, 8],
    "Harbour Rules {}": [1, 2, 3, 4, 5, 1, 2, 3, 4, 1, 2, 3, 4, 5, 6],
    "Annex {} to the harbour rules": [1] * 5 + [2] * 4 + [3] * 6,
}


@pytest.mark.parametrize("head", HEADS)
@pytest.mark.parametrize("top", [735, 40])
def test_a_head_with_the_number_of_its_page_or_part_leaves(tmp_path, head, top):
    path = tmp_path / "review.pdf"
    page = canvas(path)
    numbers = HEADS[head]
    for n, number in enumerate(numbers, 1):
        text(page, n)
        page.setFont("Helvetica", 10)
        page.drawString(72, top, head.format(number))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    first = [n for n in range(1, 16) if n == 1 or "Annex" in head and numbers[n - 1] != numbers[n - 2]]
    left = {n: words for n, _, words in furniture(doc)}
    assert all(left.get(n) == head.format(numbers[n - 1]) for n in range(1, 16) if n not in first)


@pytest.mark.parametrize("foot", ["{}", "Guide to the harbour forms {}"])
def test_a_page_that_shows_its_number_has_no_other(tmp_path, foot):
    # Each page has a rule of its own, so the numbers of both count on.
    path = tmp_path / "bylaws.pdf"
    page = canvas(path)
    for n in range(1, 9):
        text(page, n)
        page.setFont("Helvetica-Bold", 10)
        page.drawString(72, 735, f"Standing Rule {n + 5}")
        page.setFont("Helvetica", 9)
        page.drawString(200, 30, foot.format(n + 20))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert re.findall(r"Standing Rule (\d+)", doc.content) == [str(n + 5) for n in range(1, 9)]
    first = 1 if foot == "{}" else 2
    assert furniture(doc) == [(n, "footer", foot.format(n + 20)) for n in range(first, 9)]


def test_the_line_of_a_print_shop_beside_the_page_number_leaves(tmp_path):
    # It counts the sheets of its file, in letters smaller than the text.
    path = tmp_path / "sheets.pdf"
    page = canvas(path)
    for n in range(1, 9):
        text(page, n)
        page.setFont("Helvetica", 9)
        page.drawString(300, 40, str(n + 20))
        page.setFont("Helvetica", 6)
        page.drawString(40, 12, f"Harbour_rules.indd {n} 12/03/21 14:05")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count(".indd") == 1
    assert sum(".indd" in f[2] for f in furniture(doc)) == 7


def test_a_measure_at_the_edge_of_a_plan_is_no_page_number(tmp_path):
    path = tmp_path / "plans.pdf"
    page = canvas(path)
    for n in range(1, 13):
        text(page, n)
        page.setFont("Helvetica", 7)
        if n in (3, 10):
            page.drawString(180, 752, "3932")
        page.drawString(300, 30, str(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("3932") == 2
    assert furniture(doc) == [(n, "footer", str(n)) for n in range(1, 13)]


def test_the_page_numbers_of_a_thick_volume_leave(tmp_path):
    path = tmp_path / "volume.pdf"
    page = canvas(path)
    for n in range(1, 7):
        text(page, n)
        page.setFont("Helvetica", 9)
        page.drawString(300, 30, str(3930 + n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert furniture(doc) == [(n, "footer", str(3930 + n)) for n in range(1, 7)]


def test_tags_that_call_all_text_of_a_page_its_header_tell_nothing(tmp_path):
    # What the tags name a header would leave from any place of a page, as
    # soon as another page has the same words.
    path = tmp_path / "commands.pdf"
    page = canvas(path)
    for n in range(1, 7):
        page._code.append("/Artifact <</Type /Pagination /Subtype /Header>> BDC")
        top = 740 - 9 * n
        page.setFont("Helvetica-Bold", 16)
        page.drawString(72, top, "Syntax")
        page.setFont("Helvetica-Bold", 9)
        page.drawString(72, top - 24, f"Table {3 * n}. Options and arguments")
        text(page, n, top=top - 48, count=36)
        page.setFont("Helvetica", 8)
        page.drawString(72, 40, "Harbour Command Handbook")
        page._code.append("EMC")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert len(re.findall(r"(?m)^#* *Syntax$", doc.content)) == 6
    assert re.findall(r"Table (\d+)\. Options", doc.content) == [str(3 * n) for n in range(1, 7)]
    assert furniture(doc) == [(n, "footer", "Harbour Command Handbook") for n in range(2, 7)]


@pytest.mark.parametrize("name", ["Harbour report {}", "Harbour report, page {} of 40"])
def test_a_marked_head_that_ends_with_the_number_of_its_page_leaves(tmp_path, name):
    # The pages were numbered with others before them, and the sheet has a
    # number too.
    path = tmp_path / "report.pdf"
    page = canvas(path)
    for n in range(1, 9):
        page._code.append("/Artifact <</Attached [/Top] /Type /Pagination>> BDC")
        page.setFont("Helvetica-Bold", 10)
        page.drawString(72, 760, name.format(n + 12))
        page.drawString(300, 30, f"{n + 69} of 159")
        page._code.append("EMC")
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harbour report") == 1
    heads = [n for n, _, words in furniture(doc) if words == name.format(n + 12)]
    assert heads == list(range(2, 9))


@pytest.mark.parametrize("lone", [True, False])
def test_marked_heads_that_differ_only_in_the_number_of_their_part_stay_once(tmp_path, lone):
    # Their number is one of their words, not that of a page: what is attached
    # begins where the other one ends.
    path = tmp_path / "attachments.pdf"
    page = canvas(path)
    parts = ["12.2 Attachment 1"] * 2 + ["15.1 Attachment 1"] * 3 + ["15.1 Attachment 2"] * 2
    for n, part in enumerate(parts, 1):
        page._code.append("/Artifact <</Attached [/Top] /Type /Pagination>> BDC")
        page.setFont("Helvetica-Bold", 10)
        page.drawString(72, 760, f"Item {part}")
        # The same line on every page, later in two pieces.
        name = "Harbour Council" if n > 2 else "Harbour Council 15/07/2021"
        page.drawString(72, 746, name)
        if n > 2:
            page.drawString(162, 746, "15/07/2021")
        if lone:
            page.drawString(300, 30, f"{n + 69} of 159")
        page._code.append("EMC")
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert re.findall(r"Item \d+\.\d Attachment \d", doc.content) == [
        "Item 12.2 Attachment 1",
        "Item 15.1 Attachment 1",
        "Item 15.1 Attachment 2",
    ]
    assert [n for n, _, words in furniture(doc) if "Attachment" in words] == [2, 4, 5, 7]
    assert doc.content.count("Harbour Council") == doc.content.count("15/07/2021") == 1


@pytest.mark.parametrize("head", ["Chapter {}", "Chapter {} page {}"])
def test_a_marked_head_keeps_the_number_of_its_part_beside_that_of_its_page(tmp_path, head):
    path = tmp_path / "chapters.pdf"
    page = canvas(path)
    for n in range(1, 13):
        page._code.append("/Artifact <</Attached [/Top] /Type /Pagination>> BDC")
        page.setFont("Helvetica-Bold", 10)
        page.drawString(72, 760, head.format(1 + (n - 1) // 4, n))
        if "page" not in head:
            page.drawRightString(540, 760, str(n))
        page._code.append("EMC")
        text(page, n)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert re.findall(r"Chapter \d+", doc.content) == ["Chapter 1", "Chapter 2", "Chapter 3"]
    assert {n for n, _, _ in furniture(doc)} >= set(range(1, 13)) - {1, 5, 9}


def test_the_time_of_the_print_makes_no_other_line(tmp_path):
    path = tmp_path / "printed.pdf"
    page = canvas(path)
    for n, second in enumerate((3, 4, 6, 7, 9, 12), 1):
        page._code.append("/Artifact <</Attached [/Top] /Type /Pagination>> BDC")
        page.setFont("Helvetica", 9)
        page.drawString(72, 760, f"Printed 15/07/2021 10:31:{second:02}")
        page.drawRightString(540, 760, str(n))
        page._code.append("EMC")
        text(page, n)
        page.showPage()
    page.save()
    assert doctwill.load(path).content.count("Printed") == 1


@pytest.mark.parametrize("line", ["Item 7.2 Annex {}", "Annex {}", "Harbour rules, part {}"])
@pytest.mark.parametrize("folio", [False, True])
def test_the_running_line_of_every_part_stays_once(tmp_path, line, folio):
    # A page number is another one on the next page. That of a part is not.
    path = tmp_path / "parts.pdf"
    page = canvas(path)
    for n in range(12):
        text(page, n + 1)
        page.setFont("Helvetica", 9)
        page.drawString(72, 40, line.format(3 + n // 4))
        if folio:
            page.drawString(300, 760, str(n + 1))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [doc.content.count(line.format(n)) for n in (3, 4, 5)] == [1, 1, 1]
    assert [n for n, place, _ in furniture(doc) if place == "footer"] == [2, 3, 4, 6, 7, 8, 10, 11, 12]


@pytest.mark.parametrize("total", [" / 6", ""])
def test_the_steps_of_a_slide_have_one_number(tmp_path, total):
    path = tmp_path / "slides.pdf"
    page = canvas(path)
    for n in range(12):
        text(page, n + 1)
        page.setFont("Helvetica", 9)
        page.drawString(72, 40, "Boats of the quay, lecture 3")
        page.drawRightString(540, 40, f"{1 + n // 2}{total}")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Boats of the quay") == 1
    assert {n for n, _, _ in furniture(doc)} >= set(range(2, 13))


@pytest.mark.parametrize("place", ["end", "middle", "item"])
def test_a_page_number_read_into_a_sentence_leaves(tmp_path, place):
    path = tmp_path / "gazette.pdf"
    page = canvas(path)
    said = "of the harbour lay at the quay of the town and"
    for n in range(1, 7):
        page.setFont("Times-Roman", 10)
        if place == "item":
            for i in range(46):
                page.drawString(60, 712 - 12 * i, f"boat {n}.{i} {said} {said} {said}")
            for i, words in enumerate(("ropes", "lamps", "nets")):
                page.drawString(60, 156 - 16 * i, f"{i + 1}. the {words} of boat {n}, all counted")
            page.drawString(300, 98, str(395 + n))
        else:
            for column, x in enumerate((60, 320)):
                for i in range(48):
                    page.drawString(x, 700 - 12 * i, f"boat {n}.{column}.{i} {said}")
            page.drawString(530 if place == "end" else 296, 118, str(395 + n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert not re.search(r"\b(39[6-9]|40[01])\b", doc.content)
    assert furniture(doc) == [(n, "footer", str(395 + n)) for n in range(1, 7)]
    last = "3. the nets of boat {}, all counted" if place == "item" else "boat {}.1.47 " + said
    assert all(last.format(n) in doc.content for n in range(1, 7))


def test_an_item_with_the_number_of_its_page_keeps_it(tmp_path):
    path = tmp_path / "rules.pdf"
    page = canvas(path)
    for n in range(1, 6):
        text(page, n, top=720, count=50)
        for k in (n - 1, n, n + 1):
            page.drawString(72, 106 - 14 * (k - n), f"{k + 10}.")
            page.drawString(92, 106 - 14 * (k - n), f"rule {n}.{k} of the harbour for boats of this length")
        page.drawString(300, 60, str(n + 10))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert all(
        f"{k + 10}. rule {n}.{k} of the harbour" in doc.content
        for n in range(1, 6)
        for k in (n - 1, n, n + 1)
    )
    assert furniture(doc) == [(n, "footer", str(n + 10)) for n in range(1, 6)]


@pytest.mark.parametrize("size", [(298, 210), (210, 298), (420, 298)])
def test_a_title_under_the_text_of_every_page_leaves(tmp_path, size):
    # A title of three lines on small pages, whose text begins over the last.
    path = tmp_path / "guide.pdf"
    page = canvas(path, size)
    title = ("Get Free Harbour", "Lamps And Keepers", "Third Edition")
    lines = []
    for n in range(1, 9):
        page.setFillGray(0.78)
        page.setFont("Helvetica-Bold", 16)
        for i, line in enumerate(title):
            page.drawString(42, size[1] - 42 - 20 * i, line)
        page.setFillGray(0)
        page.setFont("Courier", 10)
        for i in range(8):
            lines.append(f"boat {n}.{i} lay beside")
            page.drawString(44, size[1] - 78 - 12 * i, lines[-1])
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    # The first copy stays.
    assert [doc.content.count(line) for line in title] == [1, 1, 1]
    kept = {n: " ".join(t for p, _, t in furniture(doc) if p == n) for n in range(1, 9)}
    assert kept == {n: " ".join(title) if n > 1 else "" for n in range(1, 9)}
    assert all(line in doc.content for line in lines)


def test_a_word_printed_over_a_title_stays(tmp_path):
    # The title has all the letters of the word, and the word is no part of it.
    path = tmp_path / "course.pdf"
    page = canvas(path, (420, 298))
    title = ("Evolution For Teachers", "Trees And Kinds")
    words = ("trade", "roads", "cases", "tides", "sails", "hands", "notes", "stars")
    for n, word in enumerate(words):
        page.setFillGray(0.78)
        page.setFont("Helvetica-Bold", 16)
        for i, line in enumerate(title):
            page.drawString(42, 256 - 20 * i, line)
        page.setFillGray(0)
        page.setFont("Courier", 10)
        page.drawString(44, 240, word)
        for i in range(8):
            page.drawString(44, 200 - 12 * i, f"boat {n}.{i} lay beside")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [len(re.findall(rf"\b{word}\b", doc.content)) for word in words] == [1] * 8
    kept = {n: " ".join(t for p, _, t in furniture(doc) if p == n) for n in range(1, 9)}
    assert kept == {n: " ".join(title) if n > 1 else "" for n in range(1, 9)}


@pytest.mark.parametrize(
    "said",
    [
        ["repair manual or not, crew {} keeps", "the engine of its boat warm in the", "harbour until noon"],
        ["crew {} keeps the engine of its boat", "warm until noon and then reads the", "whole repair manual"],
    ],
)
def test_a_sentence_with_the_words_of_a_title_keeps_them(tmp_path, said):
    # The title of each page is printed under the first lines of the text.
    path = tmp_path / "engine.pdf"
    page = canvas(path, (420, 298))
    for n in range(1, 9):
        page.setFillGray(0.78)
        page.setFont("Helvetica-Bold", 16)
        for i, line in enumerate(("Harbour Engine", "Repair Manual")):
            page.drawString(42, 256 - 20 * i, line)
        page.setFillGray(0)
        page.setFont("Courier", 10)
        for i, line in enumerate(said):
            page.drawString(44, 242 - 12 * i, line.format(n))
        for i in range(8):
            page.drawString(44, 180 - 12 * i, f"boat {n}.{i} lay beside")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert len(re.findall(r"\brepair manual\b", doc.content)) == 8
    kept = {text for _, _, text in furniture(doc)}
    assert kept <= {"Harbour Engine", "Repair Manual", "Harbour Engine Repair Manual"} and kept


@pytest.mark.parametrize("pages", [1, 3])
def test_a_block_of_code_keeps_its_end_when_the_page_number_leaves(tmp_path, pages):
    path = tmp_path / "register.pdf"
    page = canvas(path)
    for n in range(1, pages + 1):
        page.setFont("Courier", 10)
        for i in range(54):
            page.drawString(72, 720 - 12 * i, f"TOTAL-{n}-{i} = QUAY({i}) + {boat(n, i)}")
        page.drawString(72, 60, "Certified on 10/25/2019 at the harbour office")
        page.drawString(450, 60, f"Page {n}")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    numbers = [p for p, _, words in furniture(doc) if f"Page {p}" in words]
    assert numbers == list(range(1, pages + 1))
    assert doc.content.count("Certified on") == 1
    fences = [i for i, line in enumerate(doc.content.split("\n")) if line.startswith("```")]
    assert len(fences) == 2 * pages and fences[0] == 0
    assert doc.content.rstrip().endswith("\n```")


def test_what_small_pages_repeat_in_their_text_stays(tmp_path):
    # The labels of a card, and the column heads of a table.
    path = tmp_path / "cards.pdf"
    page = canvas(path, (298, 210))
    for n in range(1, 9):
        for i, (label, value) in enumerate((("Name", "Ada"), ("Boat", "Heron"), ("Quay", "East"))):
            page.setFont("Helvetica-Bold", 10)
            page.drawString(30, 180 - 16 * i, f"{label}:")
            page.setFont("Helvetica", 10)
            page.drawString(80, 180 - 16 * i, f"{value} {n}")
        page.setFont("Helvetica", 9)
        for i in range(5):
            page.drawString(30, 110 - 12 * i, f"entry {n}.{i} of the harbour book of this year")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [doc.content.count(label) for label in ("Name:", "Boat:", "Quay:")] == [8, 8, 8]
    assert furniture(doc) == []

    path = tmp_path / "table.pdf"
    page = canvas(path, (842, 595))
    for n in range(1, 9):
        page.setFont("Helvetica-Bold", 10)
        for x, head in zip((60, 260, 460), ("Name of the boat", "Length in feet", "Place at the quay")):
            page.drawString(x, 545, head)
        page.setFont("Helvetica", 10)
        for i in range(30):
            for x, cell in zip((60, 260, 460), (f"boat {n}.{i}", f"{20 + n + i}", f"place {i}.{n}")):
                page.drawString(x, 527 - 16 * i, cell)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Length in feet") == 8
    assert furniture(doc) == []


def ruled(page, xs, ys, cells, tall=()):
    """A table with drawn lines. The cells of `tall` reach over the next row, whose own is None."""
    for r, row in enumerate(cells):
        for c, cell in enumerate(row):
            if cell is None:
                continue
            below = r + 1 + ((r, c) in tall)
            page.rect(xs[c], ys[below], xs[c + 1] - xs[c], ys[r] - ys[below], stroke=1, fill=0)
            for i, line in enumerate(cell.split("\n")):
                page.drawString(xs[c] + 4, ys[r] - 11 - 11 * i, line)


@pytest.mark.parametrize("wide", [540, 548])
def test_a_foot_in_cells_leaves(tmp_path, wide):
    # The last cell of the foot can reach over the edge of its box.
    path = tmp_path / "letters.pdf"
    page = canvas(path)
    for n in range(1, 7):
        text(page, n)
        page.setFont("Helvetica", 8)
        first = ("Harbour Office", "Quay 4, Eastport", "Telephone 555 0147")
        ruled(page, (72, 230, 400, 540), (58, 42, 26), [first, ("Lamps and ropes", "harbour.example", "")])
        page.drawRightString(wide, 31, f"Bank of Eastport, account 16 220 731, sheet {n} of 6")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [doc.content.count(w) for w in ("Quay 4, Eastport", "Lamps and ropes")] == [1, 1]
    aside = {n: " ".join(t for p, _, t in furniture(doc) if p == n) for n in range(2, 7)}
    assert all("Quay 4, Eastport" in t and f"sheet {n} of 6" in t for n, t in aside.items())
    assert all(f"Item {n}.39 of" in doc.content for n in range(1, 7))


@pytest.mark.parametrize("top", [60, 720])
@pytest.mark.parametrize("size", [12, 30])
@pytest.mark.parametrize(
    "label", ["Ticket No. {}", "Nr. {}", "Lot-{}", "Anlage {}", "SN{:04}", "#{}", "Inv-2024-{:03}"]
)
def test_a_page_that_holds_one_numbered_line_keeps_it(tmp_path, label, size, top):
    path = tmp_path / "tickets.pdf"
    page = canvas(path)
    for n in range(1, 13):
        page.setFont("Helvetica-Bold", size)
        page.drawString(80, top, label.format(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    lines = [line.strip("#* ").removeprefix("\\") for line in doc.content.splitlines() if line.strip()]
    assert lines == [label.format(n).lstrip("#") for n in range(1, 13)]
    assert furniture(doc) == []


def boat(n, i):
    """Another name for each row of each page: two rows must not differ by their number alone."""
    names = ("Heron", "Plover", "Curlew", "Gannet", "Osprey", "Merlin")
    names += ("Petrel", "Dunlin", "Linnet", "Siskin", "Avocet", "Bittern")
    return f"{names[(5 * n + i) % 12]} {names[(n + 7 * i) % 12]} {names[(3 * n + 5 * i) % 12]}"


def test_a_head_right_above_a_table_leaves_and_the_names_of_its_columns_stay(tmp_path):
    path = tmp_path / "register.pdf"
    page = canvas(path)
    xs = (60, 240, 380, 550)
    for n in range(1, 7):
        page.setFont("Helvetica", 9)
        top = [("Harbour Board of Eastport", "", f"Page {n} of 6")]
        top.append(("Name of the boat", "Length in feet", "Place at the quay"))
        ruled(page, xs, (770, 754, 730), top)
        page.rect(60, 702, 490, 28, stroke=1, fill=0)
        page.drawString(64, 712, f"Boats that came with the {boat(n, 0)}")
        rows = [
            (f"{boat(n, i)}\nbuilt of oak\nin the yard", "ten", f"berth of {boat(i, n)}") for i in range(14)
        ]
        ruled(page, xs, [702 - 40 * i for i in range(15)], rows)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harbour Board of Eastport") == 1
    assert [f"Page {n} of 6" in doc.content for n in range(2, 7)] == [False] * 5
    # The names of the columns stand in the same place on each page as well.
    assert doc.content.count("Length in feet") == 6
    assert doc.content.count("built of oak") == 6 * 14


def test_a_name_over_several_columns_stays_and_a_title_over_all_of_them_leaves(tmp_path):
    path = tmp_path / "fees.pdf"
    page = canvas(path)
    for n in range(1, 7):
        page.setFont("Helvetica", 9)
        ruled(page, (60, 550), (770, 740), [("Fees of the harbour of Eastport",)])
        ruled(page, (60, 220, 400, 550), (740, 710), [("Service", "Order of the count", "Terms")])
        rows = [(boat(n, i), "ten", "six", "two", f"for the {boat(i, n)}") for i in range(20)]
        ruled(page, (60, 220, 280, 340, 400, 550), [710 - 30 * i for i in range(21)], rows)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Fees of the harbour of Eastport") == 1
    assert doc.content.count("Order of the count") == doc.content.count("Terms") == 6
    assert doc.content.count("for the ") == 6 * 20


def test_the_names_of_columns_stay_where_no_row_shares_a_line_with_another_column(tmp_path):
    # On one page the cells of a row begin at different heights.
    path = tmp_path / "terms.pdf"
    page = canvas(path, (842, 595))
    outer = (84, 300, 624, 790)
    for n in range(1, 8):
        page.setFont("Helvetica", 9)
        ruled(page, outer, (530, 508), [("Service", "Order of the count", "Terms")])
        if n != 4:
            rows = [(boat(n, i), f"{n * i} of the oars", f"for keel {i}.{n}") for i in range(10)]
            ruled(page, outer, [508 - 42 * i for i in range(11)], rows)
            page.showPage()
            continue
        ruled(page, (84, 790), (508, 487), [("Boats that come from the north",)])
        inner = (84, 300, 408, 516, 624, 790)
        ruled(page, inner, (487, 283, 80), [("", "ten", "six", "two", "")] * 2)
        for r, top in enumerate((487, 283)):
            page.drawString(90, top - 100, f"boats of the {('sea', 'lake')[r]}")
            for i in range(8):
                page.drawString(630, top - 25 - 9.4 * i, f"line {r}.{i} of the terms")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    for name in ("Service", "Order of the count", "Terms"):
        assert doc.content.count(name) == 7


def test_the_title_of_a_table_that_shares_a_cell_with_its_rows_stays(tmp_path):
    # It counts on from page to page as a page number does.
    path = tmp_path / "lessons.pdf"
    page = canvas(path)
    xs = (60, 200, 320, 550)
    for n in range(1, 7):
        page.setFont("Helvetica", 9)
        top = [("Swimming", f"{n}. year", ""), ("Topic", "Hours", None)]
        rows = [(f"{boat(n, i)}\nin calm water", "three", f"with the {boat(i, n)}") for i in range(20)]
        ys = [770, 750, 730] + [730 - 28 * (i + 1) for i in range(20)]
        ruled(page, xs, ys, top + rows, {(0, 2)})
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert [f"{n}. year" in doc.content for n in range(1, 7)] == [True] * 6
    assert furniture(doc) == []


def printed(words, height, left=80, step=18):
    return [(line, left, height - step * i) for i, line in enumerate(words)]


HALL = "Concert in the Harbour"
TERMS = [
    HALL,
    "Doors open at seven",
    "Pier 4, Eastport",
    "No refunds after the first of May",
    "Please keep this part",
]
# What each page says: the text, how far from the left and how high.
SMALL = {
    "seats": lambda n: printed([HALL, f"Seat {n + 40}", f"No. {n}"], 720),
    "stubs": lambda n: [(HALL, 80, 720), (f"Ticket No. {n}", 80, 60)],
    "signs": lambda n: [(HALL, 80, 720), (f"#{n}", 80, 60)],
    "terms": lambda n: [*printed(TERMS, 720), (f"Ticket No. {n}", 80, 60)],
    "terms below": lambda n: [*printed(TERMS, 480), (f"Ticket No. {n}", 80, 750)],
    "numbers apart": lambda n: [("Ticket No.", 80, 720), (f"{n:04}", 300, 720)],
    "numbers apart below": lambda n: [(HALL, 80, 720), ("Ticket No.", 80, 60), (f"{n:04}", 300, 60)],
    "badges": lambda n: [(boat(n, 3), 80, 420), (f"Badge {n:03}", 80, 60)],
    "parcels": lambda n: [*printed([boat(n, i) for i in range(5)], 740), (f"Parcel {n}", 80, 60)],
}


@pytest.mark.parametrize("kind", SMALL)
def test_pages_that_say_little_keep_their_numbers(tmp_path, kind):
    path = tmp_path / "small.pdf"
    page = canvas(path)
    for n in range(1, 13):
        page.setFont("Helvetica", 12)
        for words, x, y in SMALL[kind](n):
            page.drawString(x, y, words)
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    for n in range(1, 13):
        own = SMALL[kind](n)[-1][0]
        assert re.search(rf"(?<!\w){re.escape(own)}(?!\w)", doc.content), (own, furniture(doc))
    assert furniture(doc) == []


@pytest.mark.parametrize("folio", ["{}", "Page {} of 12"])
def test_a_number_beside_that_of_the_page_stays(tmp_path, folio):
    path = tmp_path / "tickets.pdf"
    page = canvas(path)
    for n in range(1, 13):
        page.setFont("Helvetica", 12)
        page.drawString(80, 740, f"Ticket No. {n + 70}")
        page.drawString(300, 40, folio.format(n))
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert re.findall(r"Ticket No\. (\d+)", doc.content) == [str(n + 70) for n in range(1, 13)]
    assert furniture(doc) == [(n, "footer", folio.format(n)) for n in range(1, 13)]


def test_the_labels_of_scanned_pages_stay(tmp_path):
    path = tmp_path / "annexes.pdf"
    page = canvas(path)
    for n in range(12):
        page.rect(60, 90, 490, 640, stroke=0, fill=1)
        page.setFont("Helvetica", 10)
        page.drawString(80, 40, f"Item 7.2 Annex {3 + n // 4}")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert re.findall(r"Item 7\.2 Annex \d", doc.content) == [
        f"Item 7.2 Annex {3 + n // 4}" for n in range(12)
    ]
    assert furniture(doc) == []


def test_the_text_of_a_placed_graphic_is_that_of_its_page(tmp_path):
    path = tmp_path / "placed.pdf"
    page = canvas(path)
    for n in range(1, 7):
        page.setFont("Helvetica-Bold", 14)
        page.drawString(72, 200, boat(n, 4))
        page._code.append("/PlacedPDF BMC")
        text(page, n, count=16)
        page._code.append("EMC")
        page.setFont("Helvetica", 9)
        page.drawString(72, 40, str(n + 30))
        page.drawRightString(540, 40, "Harbour Office")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Harbour Office") == 1
    # The number at the foot of the first page is none of the title that stands above it.
    assert "# Siskin Merlin Bittern\n" in doc.content
    assert [p for p, _, words in furniture(doc) if str(p + 30) in words] == list(range(1, 7))


def test_a_page_with_a_picture_alone_loses_the_head_that_the_pages_of_text_have(tmp_path):
    path = tmp_path / "plates.pdf"
    page = canvas(path)
    for n in range(1, 13):
        if n not in (5, 9):
            text(page, n)
        page.setFont("Helvetica", 9)
        page.drawString(72, 770, f"Birds of the Quay {n}")
        page.showPage()
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Birds of the Quay") == 1
    assert [p for p, _, _ in furniture(doc)] == list(range(2, 13))
