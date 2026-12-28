import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas")


@pytest.mark.parametrize(
    "labels,expected",
    [
        (["Example 4", "Example 5", "Example 6"], True),
        (["Fall 8", "Fall 9", "Fall 10"], True),
        (["Chart 1", "Chart 2", "Chart 3"], False),
        (["Example 3", "Example 5", "Example 6"], False),
    ],
)
def test_counted_titles_above_running_text(tmp_path, labels, expected):
    path = tmp_path / "tasks.pdf"
    pdf = canvas.Canvas(str(path))
    for i, title in enumerate(labels):
        y = 730 - i * 150
        pdf.drawString(70, y, title)
        pdf.drawString(
            70, y - 31, "Take a long piece of wire and connect the ends to the terminals on the meter."
        )
        pdf.drawString(70, y - 46, "Measure the voltage across the wire and then disconnect the circuit.")
    pdf.save()
    doc = doctwill.load(path)
    assert all(("# " + title in doc.content) == expected for title in labels), doc.content
