import doctwill
import pytest
from test_pdf_paint import canvas, rows


@pytest.mark.parametrize("order", ["hnab", "hnba", "abnh", "hanb", "hbna"])
def test_a_column_of_labels_between_two_columns_of_amounts(tmp_path, order):
    path = tmp_path / "facilities.pdf"
    p = canvas(path, (595, 842))
    line = "Each year the regional offices summarize their recorded expenditures."
    p.setFont("Times-Roman", 10)
    for i in range(3):
        p.drawString(72, 780 - i * 12, line + f" Part {i + 1}.")
    p.setFont("Helvetica-Bold", 12)
    p.drawString(72, 734, "Maintenance commitments for two years")
    labels = [
        "Replacement parts",
        "Exterior coating",
        "Lighting units",
        "Wood panels",
        "Pull handles",
        "Heat insulation",
    ]
    credits = ["1,392", "284", "67", "3,014", "482", "1,763"]
    debits = ["1,240", "262", "88", "3,210", "557", "922"]
    for k in order:
        if k == "h":
            p.setFont("Helvetica-Bold", 10)
            p.drawString(72, 660, "Supplies")
            p.drawRightString(330, 660, "2020")
            p.drawRightString(420, 660, "2021")
        else:
            p.setFont("Helvetica", 10)
            put = p.drawString if k == "n" else p.drawRightString
            for i, word in enumerate({"a": credits, "b": debits, "n": labels}[k]):
                put({"a": 330, "b": 420, "n": 72}[k], 640 - 16 * i, word)
    p.setFont("Times-Roman", 10)
    for i in range(3):
        p.drawString(72, 500 - i * 12, line + f" Note {i + 1}.")
    p.save()
    doc = doctwill.load(path)
    expected = [list(row) for row in zip(labels, credits, debits, strict=True)]
    assert rows(doc.content)[-6:] == expected, doc.content
    assert (
        doc.content.index("Maintenance commitments")
        < doc.content.index(labels[0])
        < doc.content.index("Note 1.")
    )
