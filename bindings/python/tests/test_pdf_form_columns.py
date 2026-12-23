"""Forms whose labels are painted before their values, on a page that has a ruled table too."""

import doctwill
import pytest
from test_pdf_paint import canvas

VALUES = [
    ("Topic:", "Care of the boats in winter"),
    ("Number:", "P 3375"),
    ("Contact:", "mary.stone@harbour.example"),
    ("Telephone:", "020 7382 9026"),
]
WORK = [
    "The harbour looks at the wood of each boat before the first ice",
    "and writes down what the owner has to mend until spring. A boat",
    "that leaks stays in its shed for the summer.",
]


def form(path, step, labels, values):
    """The labels from the top, then the values, then a table with lines."""
    page = canvas(path)
    for x, font, texts in ((72, "Helvetica-Bold", labels), (150, "Helvetica", values)):
        page.setFont(font, 9)
        for text, y in texts:
            page.drawString(x, y, text)
    page.setFont("Helvetica", 9)
    for n in range(4):
        page.line(72, 250 - 18 * n, 400, 250 - 18 * n)
    for x in (72, 200, 400):
        page.line(x, 250, x, 196)
    cells = (("Port", "Depth"), ("Lakeside", "4 metres"), ("Northport", "7 metres"))
    for n, row in enumerate(cells):
        for x, text in zip((76, 204), row, strict=True):
            page.drawString(x, 238 - 18 * n, text)
    page.save()
    return doctwill.load(path).content.replace("**", "")


@pytest.mark.parametrize("step", [13, 18])
def test_a_mail_address_is_a_value_like_the_others(tmp_path, step):
    """It begins in small letters, but no sentence goes on with it."""
    labels, values = [[(row[i], 640 - step * n) for n, row in enumerate(VALUES)] for i in (0, 1)]
    lines = form(tmp_path / "form.pdf", step, labels, values).splitlines()
    for name, value in VALUES:
        assert any(name in line and value.split("@")[0] in line for line in lines), lines


@pytest.mark.parametrize("step", [13, 18])
def test_a_label_of_two_lines_has_its_value_beside_it(tmp_path, step):
    labels, values = [[(row[i], 640 - step * n) for n, row in enumerate(VALUES)] for i in (0, 1)]
    y = 640 - step * 4
    labels += [("Focus of the", y), ("work:", y - 11)]
    values += [(line, y - 11 * n) for n, line in enumerate(WORK)]
    text = form(tmp_path / "form.pdf", step, labels, values)
    lines = text.splitlines()
    for name, value in VALUES:
        assert any(name in line and value.split("@")[0] in line for line in lines), text
    assert any("Focus of the work:" in line and WORK[0] in line for line in lines), text
