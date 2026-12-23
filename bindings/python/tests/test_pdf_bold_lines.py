"""A line in bold type stands apart from the text below it where its writer has ended it."""

import doctwill
import pytest
from test_pdf_paint import canvas
from test_pdf_section_numbers import BODY

TEXT = " ".join(BODY)


def page_of(path, parts, *, fonts=("Helvetica", "Helvetica-Bold"), leading=14):
    """Pages of paragraphs in 11 point: a list of lines of (words, bold) for each."""
    page = canvas(path)
    y = 740
    for lines in parts:
        if y < 72 + leading * len(lines):
            page.showPage()
            y = 740
        for words, bold in lines:
            page.setFont(fonts[bold], 11)
            page.drawString(72, y, words)
            y -= leading
        y -= leading
    page.save()
    return path


def paragraphs(path):
    doc = doctwill.load(path)
    text = doc.content.encode()
    return [text[b["start"] : b["end"]].decode().replace("*", "").lstrip("# ") for b in doc.blocks]


BELOW = [(line, False) for line in BODY]


@pytest.mark.parametrize(
    "title", ["Study population", "How do the boats leave the harbour?", "2. The Harbour"]
)
def test_a_bold_line_does_not_stand_in_the_text_below_it(tmp_path, title):
    path = page_of(tmp_path / "title.pdf", [BELOW, [(title, True), *BELOW], BELOW])
    assert paragraphs(path) == [TEXT, title, TEXT, TEXT]


def test_the_notes_of_a_song_are_no_title(tmp_path):
    """Letters that are set apart make a word, though."""
    parts = [BELOW, [("C#m E", True)], BELOW, [("S t u d i e s", True)], BELOW]
    doc = doctwill.load(page_of(tmp_path / "song.pdf", parts))
    assert [str(b["kind"]) for b in doc.blocks] == ["text", "text", "text", "heading", "text"]


def test_a_bold_line_ends_the_text_above_it(tmp_path):
    """No empty line stands between them, only the end of a sentence."""
    titles = ["Study population", "What we found"]
    lines = [line for title in titles for line in [(title, True), *BELOW]]
    path = page_of(tmp_path / "close.pdf", [lines, BELOW])
    assert paragraphs(path) == [titles[0], TEXT, titles[1], TEXT, TEXT]


def test_a_title_of_two_lines_stays_whole(tmp_path):
    first = "The boats that left the harbour in the first quiet week of the year and"
    path = page_of(tmp_path / "two.pdf", [[(first, True), ("their crews", True), *BELOW], BELOW])
    assert paragraphs(path) == [f"{first} their crews", TEXT, TEXT]


@pytest.mark.parametrize(
    "words",
    [
        # The next word had no room on the line.
        "Nobody had expected that the harbour office would answer the short letter in time",
        "Figure 3. Boats in the harbour",
        "Tab. 2-1",
    ],
)
def test_stressed_words_and_captions_go_on(tmp_path, words):
    path = page_of(tmp_path / "words.pdf", [BELOW, [(words, True), *BELOW], BELOW])
    assert paragraphs(path) == [TEXT, f"{words} {TEXT}", TEXT]


def test_a_sentence_goes_on_in_small_letters(tmp_path):
    first = "The harbour office on the other side of the river"
    lines = [
        (first, True),
        ("answers each letter within the same week, and the committee", False),
    ]
    path = page_of(tmp_path / "small.pdf", [BELOW, [*lines, (BODY[0], False)], BELOW])
    assert paragraphs(path)[1].startswith(f"{first} answers each letter")


def test_words_before_the_text_on_their_line_stay_there(tmp_path):
    path = tmp_path / "beside.pdf"
    # The first word of the next line has no room behind these.
    words = BODY[0][:77]
    page = canvas(path)
    page.setFont("Helvetica-Bold", 11)
    page.drawString(72, 700, "Harbour.")
    page.setFont("Helvetica", 11)
    page.drawString(72 + page.stringWidth("Harbour. ", "Helvetica-Bold", 11), 700, words)
    for i, line in enumerate(BODY):
        page.drawString(72, 686 - 14 * i, line)
    page.save()
    assert paragraphs(path) == [f"Harbour. {words} {TEXT}"]


def test_the_lines_of_a_listing_stay_together(tmp_path):
    path = tmp_path / "code.pdf"
    page = canvas(path)
    lines = [
        ("Courier-Bold", "dirm for userbob get nolock"),
        ("Courier", "DVHXMT1191I Your GET request has been sent for processing to DIRMAINT"),
        ("Courier", "DVHREQ2288I Your GET request for USERBOB at the node of the harbour has"),
    ]
    for i, (font, words) in enumerate([("Helvetica", line) for line in BODY] + lines):
        page.setFont(font, 11)
        page.drawString(72, 740 - 14 * i - (20 if font != "Helvetica" else 0), words)
    page.save()
    # The command in bold type can stand by itself, the answer to it is one.
    assert [p for p in paragraphs(path) if "DVHXMT1191I" in p and "DVHREQ2288I" in p]
