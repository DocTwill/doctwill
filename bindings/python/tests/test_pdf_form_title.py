"""A centered form title belongs above the fields on the left."""

import doctwill
import pytest
from test_pdf_paint import canvas


@pytest.mark.parametrize("first", [True, False])
@pytest.mark.parametrize("size", [11, 15])
@pytest.mark.parametrize("split", [False, True])
def test_the_title_precedes_the_first_fields(tmp_path, first, size, split):
    path = tmp_path / "fields.pdf"
    page = canvas(path)

    def title():
        page.setFont("Helvetica-Bold", size)
        page.drawCentredString(301, 716, "River District")
        page.drawCentredString(301, 697, "History of a parcel")

    if first:
        title()
    page.setFont("Helvetica", 10)
    fields = [
        ("Registry:", "A-241"),
        ("Tenant:", "Hale"),
        ("Site:", "13 West Street"),
        ("Permit:", "Approved"),
    ]
    for i, (a, b) in enumerate(fields):
        if split:
            page.drawString(54, 655 - i * 19, a)
            page.drawString(122, 655 - i * 19, b)
        else:
            page.drawString(54, 655 - i * 19, f"{a} {b}")
    if not first:
        title()
    page.save()
    doc = doctwill.load(path)
    words = ["River District", "History of a parcel", *[r[0] for r in fields]]
    offsets = [doc.content.index(w) for w in words]
    assert offsets == sorted(offsets), doc.content
    assert all(doc.content.count(word) == 1 for word in words)


def test_a_title_beside_other_fields_does_not_move_before_them(tmp_path):
    path = tmp_path / "columns.pdf"
    page = canvas(path)
    for i, label in enumerate(["Branch: West", "Owner: Grant", "Category: B", "Permit: Issued"]):
        page.setFont("Helvetica", 10)
        page.drawString(62, 688 - 17 * i, label)
    page.setFont("Helvetica-Bold", 12)
    page.drawString(328, 668, "Eastern office")
    page.setFont("Helvetica", 10)
    page.drawString(328, 650, "Approvals are pending.")
    page.save()
    content = doctwill.load(path).content
    assert content.index("Branch") < content.index("Eastern office")
