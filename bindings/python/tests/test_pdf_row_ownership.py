"""When a table consumes a printed line it has already been read."""

import doctwill
import pytest
from test_pdf_order import fields, key


@pytest.mark.parametrize(
    ("label", "values"),
    [("Cost", ["6.70", "6.70", "6.74"]), ("Valeur", ["bleu", "gris", "vert"])],
)
def test_one_run_across_cells_is_not_repeated_as_prose(tmp_path, label, values):
    from reportlab.pdfgen.canvas import Canvas

    path = tmp_path / "row.pdf"
    canvas = Canvas(str(path), pagesize=(620, 730), invariant=True)
    canvas.setFont("Helvetica", 13)
    for i, value in enumerate(values):
        canvas.drawString(72, 620 - i * 21, f"{label}  {value}")  # one blank would be a line of text
    canvas.showPage()
    canvas.save()
    doc = doctwill.load(path)
    assert fields(doc.content) == [[label, value] for value in values]
    assert key(doc.content) == key(" ".join(f"{label} {value}" for value in values)), doc.content


def test_single_spaced_records_keep_their_internal_words(tmp_path):
    from reportlab.pdfgen.canvas import Canvas

    path = tmp_path / "parts.pdf"
    canvas = Canvas(str(path), pagesize=(620, 730), invariant=True)
    canvas.setFont("Courier", 11)
    records = [f"Lot {100 + i} AB {410 + i}" for i in range(9)]
    for i, record in enumerate(records):
        canvas.drawString(72, 620 - i * 18, record)
    canvas.showPage()
    canvas.save()
    text = doctwill.load(path).content
    for record in records:
        assert text.count(record) == 1, text


def test_blank_columns_in_a_fixed_width_report_still_divide_cells(tmp_path):
    from reportlab.pdfgen.canvas import Canvas

    path = tmp_path / "columns.pdf"
    canvas = Canvas(str(path), pagesize=(620, 730), invariant=True)
    canvas.setFont("Courier", 11)
    for i, line in enumerate(["East      Rock House", "West      Pond Lane", "North     Farm Yard"]):
        canvas.drawString(72, 620 - i * 18, line)
    canvas.showPage()
    canvas.save()
    text = doctwill.load(path).content
    assert fields(text)[0][0] == "East"
    assert key(text) == key("East Rock House West Pond Lane North Farm Yard")
