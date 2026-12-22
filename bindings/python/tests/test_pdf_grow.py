"""Tables of values that a page shows without lines, and what stands close to them."""

import doctwill
from test_pdf_paint import canvas, rows, width

ACCOUNT = [
    ("Harbour dues", "1,204", "988"),
    ("Sale of ice", "77", "81"),
    ("Repairs of boats", "12,310", "9,455"),
    ("Rent of the quay", "640", "—"),
    ("Total income", "14,231", "10,524"),
]


def right(page, x, y, text, size=10):
    page.drawString(x - width(text, size), y, text)


def values(page, top, account=ACCOUNT, step=15):
    page.setFont("Helvetica", 10)
    for i, (name, *amounts) in enumerate(account):
        page.drawString(72, top - step * i, name)
        for x, amount in zip([430, 500], amounts):
            right(page, x, top - step * i, amount)
    return top - step * len(account)


def test_the_notes_below_the_values_are_no_rows(tmp_path):
    path = tmp_path / "account.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    right(page, 430, 700, "2019")
    right(page, 500, 700, "2018")
    top = values(page, 685)
    notes = [
        ("(1)", "Boats of members pay no dues in the first week of a stay, and half of them after."),
        ("(2)", "The quay was closed for the whole of the year 2018, so that no rent was paid for it."),
    ]
    for i, (sign, note) in enumerate(notes):
        page.drawString(72, top - 14 * i, sign)
        page.drawString(96, top - 14 * i, note)
    page.save()
    text = doctwill.load(path).content
    assert [tuple(row) for row in rows(text) if row[0]] == ACCOUNT
    assert all(note in text for _, note in notes)


def test_a_long_label_below_the_head_stays_in_the_table(tmp_path):
    path = tmp_path / "account.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.drawString(72, 700, "Harbour")
    right(page, 430, 700, "Decision")
    right(page, 500, 700, "Proposal")
    group = "Income of the harbour and of the boats that belong to its members"
    page.drawString(72, 685, group)
    values(page, 670)
    page.save()
    found = [tuple(row) for row in rows(doctwill.load(path).content)]
    assert found == [("Harbour", "Decision", "Proposal"), (group, "", ""), *ACCOUNT]


def test_the_text_between_the_prices_stays_in_the_table(tmp_path):
    path = tmp_path / "prices.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    offers = [
        ("Trailer 249", "with a cover", "249.00", "list 342.00"),
        ("Trailer 405", "with brakes", "405.00", "list 451.20"),
        ("Roller 209", "", "209.00", "235.20"),
        ("Roller 189", "", "189.00", "211.20"),
    ]
    text = "It carries up to 400 kg, is painted with care and lasts for many years on the quay."
    for i, (name, detail, price, before) in enumerate(offers):
        for x, field in zip([72, 170, 400, 500], (name, detail, price, before)):
            page.drawString(x, 700 - 42 * i, field)
        page.drawString(110, 686 - 42 * i, text)
    page.save()
    found = [[field for field in row if field] for row in rows(doctwill.load(path).content)]
    offered = [[field for field in offer if field] for offer in offers]
    assert found == [row for offer in offered for row in (offer, [text])][:-1]
