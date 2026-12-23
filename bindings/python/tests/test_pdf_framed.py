"""A frame around a page or around a part of it, whose lines look like the grid of a table."""

import doctwill
import pytest
from test_pdf_paint import canvas, rows

HARBOUR = [
    "The harbour was built when the first boats",
    "came up the river with coal and corn, and",
    "for sixty years it was the only place on",
    "this coast where a ship could be repaired",
    "in winter. The old crane still stands near",
    "the north wall, though its engine was taken",
    "away when the yard was closed. Visitors can",
    "climb the stairs on the first Sunday of the",
    "month and look over the roofs of the town.",
]
ROOMS = [
    "In the second room there are drawings that",
    "show how the keel of a boat was laid, and a",
    "model of the slipway in which every rail and",
    "every block can be seen. The model was made",
    "by a carpenter who had worked in the yard as",
    "a boy, and he remembered the name of every",
    "ship. His notes are kept in the drawer below",
    "the window, where they may be read by anyone",
    "who asks for them at the desk downstairs.",
]


def column(page, x, texts, top=680, step=14):
    for i, text in enumerate(texts):
        page.drawString(x, top - step * i, text)


def framed(path, left, right, frames=1, middle=()):
    """A frame with a title and a page number above, a note below, and two columns between them."""
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for i in range(frames):
        page.rect(50 - 3 * i, 500 - 3 * i, 510 + 6 * i, 230 + 6 * i)
    page.line(50, 706, 560, 706)
    page.line(50, 520, 560, 520)
    page.line(450, 706, 450, 730)
    for x, y0, y1 in middle:
        page.line(x, y0, x, y1)
    page.drawString(60, 713, "Notes on the harbour museum")
    page.drawString(460, 713, "Page 1 of 9")
    column(page, 60, left)
    column(page, 310, right)
    page.drawString(60, 505, "Printed by the museum")
    page.save()


# A second line around the frame, and a rule between the columns that touches no other one.
@pytest.mark.parametrize("extra", [{}, {"frames": 4}, {"middle": [(302, 525, 700)]}])
def test_the_columns_in_a_frame_are_read_one_after_the_other(tmp_path, extra):
    path = tmp_path / "museum.pdf"
    framed(path, HARBOUR, ROOMS, **extra)
    document = doctwill.load(path)
    assert not document.tables
    paragraphs = [text.strip() for text in document.content.split("\n\n")]
    assert paragraphs[1:] == [" ".join(HARBOUR), " ".join(ROOMS), "Printed by the museum"]
    assert "Notes on the harbour museum" in paragraphs[0]


ACCOUNT = [
    ("Income", "2019", "2018"),
    ("Harbour dues", "1,204", "988"),
    ("Sale of ice", "77", "81"),
    ("Repairs of boats", "12,310", "9,455"),
    ("Rent of the quay", "640", "615"),
    ("Gifts from visitors", "95", "102"),
    ("Interest", "18", "21"),
    ("Total income", "14,344", "11,262"),
]


def account(page, x, top):
    for i, (label, *amounts) in enumerate(ACCOUNT):
        page.drawString(x, top - 15 * i, label)
        for right, amount in zip([430, 500], amounts):
            page.drawRightString(right, top - 15 * i, amount)


def test_a_table_without_lines_in_a_frame_is_a_table(tmp_path):
    path = tmp_path / "account.pdf"
    page = canvas(path)
    page.rect(50, 500, 510, 230)
    page.line(50, 706, 560, 706)
    page.line(50, 520, 560, 520)
    page.line(450, 500, 450, 520)
    page.setFont("Helvetica-Bold", 14)
    page.drawString(60, 713, "Accounts of the harbour")
    page.setFont("Helvetica", 10)
    account(page, 60, 680)
    page.drawString(60, 505, "Printed by the museum for its members and friends")
    page.drawString(460, 505, "Page 1 of 9")
    page.save()
    found = [tuple(row) for row in rows(doctwill.load(path).content)]
    assert [row for row in found if row in ACCOUNT] == ACCOUNT


# The lines between two boxes keep their texts apart.
def test_two_boxes_in_a_frame_stay_a_table(tmp_path):
    path = tmp_path / "form.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.rect(50, 400, 510, 330)
    page.line(50, 706, 560, 706)
    page.line(50, 540, 560, 540)
    page.line(300, 400, 300, 540)
    page.drawString(60, 713, "Notes on the harbour museum")
    column(page, 60, HARBOUR, top=690)
    column(page, 310, ROOMS, top=690)
    for i, field in enumerate(["Name", "Street", "Town", "Phone", "Boat", "Date"]):
        page.drawString(60, 520 - 20 * i, f"{field}: ....................")
    column(page, 310, ROOMS, top=525, step=13)
    page.save()
    (table,) = doctwill.load(path, include_table_cells=True).tables
    assert " ".join(ROOMS) in [cell["text"] for cell in table["cells"]]


# The fields of a form are worth more than the order within its largest one.
def test_a_form_with_an_account_in_its_last_field_stays_a_table(tmp_path):
    path = tmp_path / "form.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    names = ["Name", "Street", "Town", "Phone", "Boat"]
    values = ["Anna Berg", "Mill Lane 4", "Newtown", "555 102", "Gull"]
    for i, (name, value) in enumerate(zip(names, values)):
        page.rect(50, 710 - 20 * i, 200, 20)
        page.rect(250, 710 - 20 * i, 310, 20)
        page.drawString(60, 716 - 20 * i, name)
        page.drawString(260, 716 - 20 * i, value)
    page.rect(50, 470, 510, 160)
    account(page, 60, 610)
    page.save()
    (table,) = doctwill.load(path).tables
    assert (table["rows"], table["columns"]) == (6, 2)


def test_hidden_text_in_a_frame_stays_out(tmp_path):
    path = tmp_path / "museum.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.rect(50, 500, 510, 230)
    page.line(50, 706, 560, 706)
    page.line(50, 520, 560, 520)
    page.line(450, 706, 450, 730)
    page.drawString(60, 713, "Notes on the harbour museum")
    page.drawString(460, 713, "Page 1 of 9")
    column(page, 60, HARBOUR)
    page.drawString(60, 545, "Words that nobody can see", mode=3)
    column(page, 310, ROOMS)
    page.setFillGray(1)
    page.drawString(310, 545, "Words in the colour of the paper", mode=0)
    page.setFillGray(0)
    page.drawString(60, 505, "Printed by the museum")
    page.save()
    text = doctwill.load(path).content
    assert " ".join(HARBOUR) in text
    assert "Words" not in text


# Two addresses, as a cell may hold them.
def test_a_few_lines_side_by_side_stay_in_their_table(tmp_path):
    path = tmp_path / "people.pdf"
    left = ["Anna Berg, keeper of the harbour", "Harbour Road 4", "Newtown", "Phone 555 102"]
    right = ["Jon Falk, keeper of the lighthouse", "Mill Lane 9", "Oldtown", "Phone 555 877"]
    framed(path, left, right)
    (table,) = doctwill.load(path).tables
    assert (table["rows"], table["columns"]) == (3, 2)


def test_a_long_cell_with_words_beside_it_stays_in_its_table(tmp_path):
    path = tmp_path / "museum.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.rect(50, 500, 510, 230)
    page.line(50, 706, 560, 706)
    page.line(50, 520, 560, 520)
    page.line(110, 500, 110, 730)
    for y, label, value in [(713, "Museum", "Harbour"), (600, "Rooms", None), (505, "Entry", "Free")]:
        page.drawString(55, y, label)
        page.drawString(120, y, value or "")
    column(page, 120, HARBOUR)
    column(page, 340, ROOMS)
    page.save()
    (table,) = doctwill.load(path).tables
    assert (table["rows"], table["columns"]) == (3, 2)


def test_long_cells_side_by_side_stay_a_table(tmp_path):
    path = tmp_path / "museum.pdf"
    framed(path, HARBOUR, ROOMS, middle=[(302, 500, 730)])
    document = doctwill.load(path, include_table_cells=True)
    (table,) = document.tables
    cells = [cell["text"] for cell in table["cells"]]
    assert " ".join(HARBOUR) in cells
    assert " ".join(ROOMS) in cells
