"""Numbers typed into printed comb cells without a form field."""

import doctwill
import pytest
from test_pdf_paint import canvas, rows


def digits(
    path,
    *,
    width=16,
    sets=(5,),
    label="Postal code:",
    cross=False,
    gap=0,
    grid=False,
    lines=False,
    walls=True,
    context=True,
    value=None,
):
    page = canvas(path)
    page.setFont("Helvetica-Bold", 14)
    page.drawString(72, 739, "Registration")
    page.setFont("Helvetica", 10)
    if context:
        page.drawString(72, 680, "Name: Taylor")
    if label:
        page.drawString(72, 650, label)
    x = 163
    i = 0
    for n in sets:
        for j in range(n):
            if lines:
                page.line(x, 646, x, 662)
                page.line(x, 646, x + width, 646)
                page.line(x, 662, x + width, 662)
                if j == n - 1:
                    page.line(x + width, 646, x + width, 662)
            elif walls:
                page.rect(x, 646, width, 16)
            digit = value[i] if value is not None else str((i * 3 + 2) % 10)
            page.drawCentredString(x + width / 2, 650, digit if not cross else chr(65 + i))
            if grid:
                page.rect(x, 630, width, 16)
                page.drawCentredString(x + width / 2, 634, str((i + 6) % 10))
            i += 1
            x += width + gap
        x += 7
    if context:
        page.drawString(72, 600, "City: Brunn")
    page.save()
    return doctwill.load(path)


@pytest.mark.parametrize(
    ("width", "gap", "lines"), [(13, 0, False), (16, 0, False), (20, 0, True), (16, 2, False)]
)
def test_digits_in_equal_cells_join_their_label(tmp_path, width, gap, lines):
    path = tmp_path / "comb.pdf"
    doc = digits(path, width=width, gap=gap, lines=lines)
    text = " ".join(doc.content.split())
    assert "Postal code: 25814 City: Brunn" in text, text
    assert text.count("25814") == 1
    (item,) = doctwill.ingest(path)
    assert "25814" in " ".join(chunk["text"] for chunk in item.chunks)


@pytest.mark.parametrize(
    "options", [{"label": False}, {"sets": (2, 2, 4)}, {"cross": True}, {"grid": True}, {"walls": False}]
)
def test_a_number_needs_a_labeled_unbroken_single_strip(tmp_path, options):
    doc = digits(tmp_path / "other.pdf", **options)
    assert "25814" not in doc.content
    assert "ABCDE" not in doc.content
    if options.get("grid"):
        assert rows(doc.content)[0] == list("25814")
    else:
        expected = "A B C D E" if options.get("cross") else "2 5 8 1 4"
        assert expected in " ".join(doc.content.split())


@pytest.mark.parametrize("context", [True, False])
def test_comb_fields_without_a_colon_need_evidence_of_other_fields(tmp_path, context):
    doc = digits(tmp_path / "fields.pdf", label="Record number", context=context)
    assert ("25814" in doc.content) == context
    assert "Record number" in doc.content


@pytest.mark.parametrize("number", ["068", "02505931"])
def test_digits_keep_leading_zeros_and_follow_cell_order(tmp_path, number):
    path = tmp_path / "reversed.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.drawString(72, 710, "Office number:")
    for i in range(len(number)):
        page.rect(155 + 17 * i, 706, 17, 16)
    for i in reversed(range(len(number))):
        page.drawCentredString(163.5 + 17 * i, 710, number[i])
    page.save()
    text = doctwill.load(path).content
    assert number in text and text.count(number) == 1, text


def test_a_day_month_and_year_in_separate_groups_stay_apart(tmp_path):
    doc = digits(tmp_path / "calendar.pdf", label="Date:", sets=(2, 2, 4), value="24122026")
    assert "24122026" not in doc.content
    assert "".join(c for c in doc.content if c.isdigit()) == "24122026"
    assert "2 4 1 2 2 0 2 6" in " ".join(doc.content.split())


def test_a_number_never_pulls_an_off_page_digit_into_the_visible_row(tmp_path):
    from test_pdf_forms import form, stream, word

    draw = word(72, 690, "Reference:", 10)
    for i, digit in enumerate("32049"):
        draw += f"{130 + 20 * i} 686 20 16 re S\n" + word(137.2 + 20 * i, 690, digit, 10)
    own = {
        4: stream(draw.encode()),
        100: "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/CropBox[0 0 211 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
    }
    doc = doctwill.load(form(tmp_path / "cropped.pdf", [], [], more=own))
    assert "".join(c for c in doc.content if c.isdigit()) == "3204", doc.content
