"""Generated PDFs: `read_layout()` gives each picture of a page its box, and the title that belongs to it."""

import doctwill
import pytest

W, H = 612, 792
PROSE = [
    "The plants were kept in one house and each of them had its own pot of soil that",
    "we weighed twice a week. Those that had no water for ten days lost their leaves",
]


class Page:
    """Draw with y counted from the top of the page."""

    def __init__(self, path, picture):
        self.canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
            str(path), pagesize=(W, H), invariant=1
        )
        self.path, self.picture = path, picture

    def text(self, x, y, value, size=9.0):
        self.canvas.setFont("Helvetica", size)
        self.canvas.drawString(x, H - y, value)

    def prose(self, y):
        for n, line in enumerate(PROSE):
            self.text(72, y + 12 * n, line)

    def image(self, left, top, right, bottom):
        self.canvas.drawImage(self.picture, left, H - bottom, right - left, bottom - top)

    def turn(self):
        self.canvas.showPage()

    def figures(self):
        """The box of each picture of the document with its page and its title."""
        self.canvas.save()
        graph = doctwill.read_layout(self.path)
        blocks = {block.id: block for block in graph.blocks}
        titles = {r["source"]: blocks[r["target"]] for r in graph.relations if r["type"] == "caption"}
        found = []
        for block in graph.blocks:
            if block.kind == "image":
                title = titles.get(block.id)
                box = [round(side) for side in block.source["bbox_pt"]]
                assert title is None or title.source["page"] == block.source["page"]
                found.append((block.source["page"], box, title and title.text))
        return found


@pytest.fixture
def page(tmp_path):
    picture = tmp_path / "picture.png"
    pytest.importorskip("PIL.Image").new("RGB", (60, 40), "teal").save(picture)
    return Page(tmp_path / "figures.pdf", str(picture))


def test_a_title_below_or_above_its_picture(page):
    page.prose(72)
    page.image(150, 110, 450, 300)
    page.text(200, 316, "Figure 1. Growth of the plants")
    page.prose(350)
    page.turn()
    # Text right above the title, and a picture below it.
    page.prose(200)
    page.text(200, 238, "Figure 2. The house from above")
    page.image(150, 250, 450, 400)
    page.prose(440)
    page.turn()
    # The next picture is that of nobody: a sentence begins with the number of another one.
    page.image(150, 72, 450, 200)
    page.text(72, 220, "Figure 2 shows the house from above, and the plants stand in it in four rows.")
    assert page.figures() == [
        (1, [150, 110, 450, 300], "Figure 1. Growth of the plants"),
        (2, [150, 250, 450, 400], "Figure 2. The house from above"),
        (3, [150, 72, 450, 200], None),
    ]


def test_all_parts_of_a_figure_have_its_title(page):
    page.prose(72)
    page.image(100, 110, 300, 200)
    page.image(310, 110, 510, 200)
    page.text(190, 212, "(a) in spring")
    page.text(390, 212, "(b) in autumn")
    page.text(200, 230, "Figure 3. The garden in both seasons")
    page.prose(260)
    page.image(100, 300, 510, 400)
    page.prose(420)
    title = "Figure 3. The garden in both seasons"
    assert [(box[0], text) for _, box, text in page.figures()] == [(100, title), (310, title), (100, None)]


def test_two_figures_side_by_side(page):
    page.image(72, 110, 290, 300)
    page.image(322, 110, 540, 300)
    page.text(90, 316, "Figure 4. The soil in May")
    page.text(340, 316, "Figure 5. The soil in June")
    assert [(box[0], text) for _, box, text in page.figures()] == [
        (72, "Figure 4. The soil in May"),
        (322, "Figure 5. The soil in June"),
    ]


def test_a_logo_of_all_pages_has_no_title(page):
    for n in range(4):
        page.image(500, 30, 560, 60)
        if n == 1:
            page.text(380, 80, "Figure 6. A drawing of the house by its owner")
            for line in range(8):
                page.canvas.line(100, H - 100 - 10 * line, 500, H - 140 - 10 * line)
        page.prose(300)
        page.turn()
    assert [text for _, _, text in page.figures()] == [None] * 4


def test_passages_do_not_change(page):
    page.prose(72)
    page.image(150, 110, 450, 300)
    page.text(200, 316, "Figure 1. Growth of the plants")
    page.prose(350)
    page.figures()
    (item,) = doctwill.ingest(page.path)
    text = "\n".join(text for text, _ in item.records())
    assert text.count("Figure 1. Growth of the plants") == 1 and "image" not in text.lower()
