"""Labels such as "ITEM 1A." or "Annex B" stand before the titles of contents, however a page paints them."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas

FONT, SIZE = "Times-Roman", 11
LEFT, TITLE, RIGHT, TOP = 72, 142, 432, 730

TITLES = [
    "The Mill by the River",
    "Flour and Water",
    "The Flood",
    "Repairs in the Winter",
    "The Second Wheel",
    "Who Paid the Miller",
    "The Oven in the Cellar",
    "Bread for the Village",
]
PAGES = [3, 5, 9, 9, 12, 17, 21, 26]
LABELS = {
    "item": ["ITEM 1.", "ITEM 1A.", "ITEM 1B.", "ITEM 2.", "ITEM 3.", "ITEM 4.", "ITEM 5.", "ITEM 6."],
    "table": [f"Table {i}" for i in range(1, 9)],
    "annex": [f"Annex {letter}" for letter in "ABCDEFGH"],
    "section": [f"{1 + i // 4}.{1 + i % 4}" for i in range(8)],
}
LONG = {
    0: ["The Mill by the River, Its Two Owners and the", "Purchase of the Second Wheel after the Flood"],
    2: ["The Flood, the Repairs in the Winter and the", "Debts of the Miller, as He Told Them"],
    4: ["The Second Wheel, Its Price and the Men Who", "Carried It over the Mountain in the Spring"],
    6: ["The Oven in the Cellar, the Bread for the Village", "and the Quarrel about the Weight of a Loaf"],
}


def draw(path, labels, painted, leaders=False, name=None, long=False, numbers=PAGES):
    """The labels, the titles and the numbers. `painted` groups what is painted for one entry after the other."""
    canvas = Canvas(str(path), invariant=1)
    if name:
        canvas.setFont("Times-Bold", 16)
        canvas.drawString(LEFT, TOP + 40, name)
    canvas.setFont(FONT, SIZE)
    titles = [LONG.get(i, [title]) if long else [title] for i, title in enumerate(TITLES)]
    tops = [TOP]
    for title in titles[1:]:
        tops.append(tops[-1] - 18 - 12 * (len(titles[len(tops) - 1]) - 1))

    def label(i):
        canvas.drawString(LEFT, tops[i], labels[i])

    def title(i):
        for n, line in enumerate(titles[i]):
            canvas.drawString(TITLE, tops[i] - 12 * n, line)

    def number(i):
        y = tops[i] - 12 * (len(titles[i]) - 1)
        if leaders:
            x = TITLE + canvas.stringWidth(titles[i][-1], FONT, SIZE) + 4
            canvas.drawString(x, y, "." * int((RIGHT - 16 - x) / canvas.stringWidth(".", FONT, SIZE)))
        canvas.drawRightString(RIGHT, y, str(numbers[i]))

    parts = {"label": label, "title": title, "number": number}
    for group in painted.split(", "):
        for i in range(len(TITLES)):
            for part in group.split("+"):
                parts[part](i)
    for _ in range(40):
        canvas.showPage()
    canvas.save()
    return [f"{a} {' '.join(b)}\t{c}" for a, b, c in zip(labels, titles, numbers)]


def lines(path):
    return [line for line in doctwill.load(path).content.split("\n") if "\t" in line]


@pytest.mark.parametrize("name", ["Contents", None])
@pytest.mark.parametrize("leaders", [False, True], ids=["gap", "leaders"])
@pytest.mark.parametrize("painted", ["label, title+number", "title+number, label", "label+title+number"])
@pytest.mark.parametrize("kind", LABELS)
def test_a_label_stands_before_its_title(tmp_path, kind, painted, leaders, name):
    want = draw(tmp_path / "a.pdf", LABELS[kind], painted, leaders, name)
    assert lines(tmp_path / "a.pdf") == want


@pytest.mark.parametrize("name", ["Contents", None])
@pytest.mark.parametrize("kind", LABELS)
def test_a_label_stands_before_a_title_of_two_lines(tmp_path, kind, name):
    want = draw(tmp_path / "a.pdf", LABELS[kind], "label+title+number", True, name, long=True)
    assert lines(tmp_path / "a.pdf") == want


def test_the_labels_of_prices_stay_where_they_are(tmp_path):
    """Amounts lead to no page."""
    prices = ["3.50", "1,204.00", "7.10", "8.25", "9.00", "14.00", "2.75", "6.30"]
    draw(tmp_path / "a.pdf", LABELS["table"], "label, title+number", numbers=prices)
    assert not lines(tmp_path / "a.pdf")
