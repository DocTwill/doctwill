"""PDF rows painted on the other side of the table or its surrounding text."""

import doctwill
import pytest
from test_pdf_paint import canvas, rows


def sample(path, order, by_column, edge, near=18, bold=False, gap=0, aside=False, *, perimeter=False):
    page = canvas(path)
    records = [
        [name, f"{i + 1},235", f"{9 - i},741"]
        for i, name in enumerate(
            [
                "Total assets",
                "Current assets",
                "Settlements",
                "Trucks",
                "Warehouses",
                "Equipment",
                "Cash in hand",
                "Net obligations",
            ]
        )
    ]
    if aside:
        records[edge] = ["Source:", "2022", "2023"]
    xs = [72, 295, 432]
    allrows = range(len(records))
    top = 646

    def row(i, j):
        name = records[i][j]
        strong = (i == edge) and bold
        page.setFont("Helvetica-Bold" if strong else "Helvetica", 10)
        y = top - 15 * i + (gap if i == 0 and edge == 0 else -gap if i == 7 and edge == 7 else 0)
        (page.drawRightString if j else page.drawString)(xs[j], y, name)

    prose = [
        "The board reported the following positions at the end of the accounting period",
        "after removing duplicated entries and adjusting for the other obligations.",
    ]

    def words():
        page.setFont("Helvetica", 10)
        for i, text in enumerate(prose):
            page.drawString(72, top + near + gap + 12 * (1 - i), text)

    def note():
        page.setFont("Helvetica", 10)
        page.drawString(
            72, top - 15 * 7 - near - gap, "A complete explanation appears with the provisional accounts."
        )

    def whole():
        for j in range(3):
            row(edge, j)

    def body():
        fields = [(i, j) for i in allrows if i != edge for j in range(3)]
        if by_column:
            fields.sort(key=lambda pair: pair[1])
        for i, j in fields:
            row(i, j)

    for k in order:
        {"w": words, "n": note, "e": whole, "b": body}[k]()
    if perimeter:
        direction = 1 if edge == 0 else -1
        baseline = top - 15 * edge
        page.setFont("Helvetica", 7)
        page.drawString(517, baseline + direction * 2, "Side")
        page.setFont("Helvetica", 10)
        page.drawString(158, baseline + direction * 4, "Audit 639")
    page.save()
    doc = doctwill.load(path)
    return records, doc


@pytest.mark.parametrize("by_column", [False, True])
@pytest.mark.parametrize(("edge", "order"), [(0, "wben"), (0, "ewbn"), (7, "webn"), (7, "wbne")])
@pytest.mark.parametrize("bold", [False, True])
def test_an_edge_row_painted_by_itself_stays_in_the_grid(tmp_path, by_column, edge, order, bold):
    expected, doc = sample(tmp_path / "figures.pdf", order, by_column, edge, bold=bold)
    assert rows(doc.content) == expected, doc.content
    assert doc.content.count(expected[edge][0]) == 1
    assert (
        doc.content.index("The board reported")
        < doc.content.index(expected[0][0])
        < doc.content.index("A complete explanation")
    )


@pytest.mark.parametrize(("edge", "order"), [(0, "webn"), (7, "wben")])
def test_an_ordinary_table_keeps_all_records(tmp_path, edge, order):
    expected, doc = sample(tmp_path / "normal.pdf", order, False, edge)
    assert rows(doc.content) == expected


def test_a_line_of_sources_below_the_grid_is_no_last_record(tmp_path):
    expected, doc = sample(tmp_path / "source.pdf", "wbne", False, 7, aside=True)
    assert all(r in rows(doc.content) for r in expected[:-1])
    assert expected[-1] not in rows(doc.content)
    assert doc.content.count("Source:") == 1


@pytest.mark.parametrize("by_column", [False, True])
@pytest.mark.parametrize(("edge", "order"), [(0, "wben"), (7, "webn")])
def test_a_note_between_columns_survives_a_nearer_line_outside_the_table(tmp_path, edge, order, by_column):
    expected, doc = sample(tmp_path / "margin.pdf", order, by_column, edge, perimeter=True)
    assert doc.content.count("Audit 639") == 1, doc.content
    assert doc.content.count("Side") == 1
    assert all(doc.content.count(field) == 1 for record in expected for field in record)


def test_extending_a_grid_cannot_hide_text_below_the_last_record(tmp_path):
    path = tmp_path / "foot.pdf"
    page = canvas(path)
    xs = (60, 200, 275, 350, 425, 500)
    for i in range(10):
        page.line(xs[0], 684 - 18 * i, xs[-1], 684 - 18 * i)
    for x in xs:
        page.line(x, 684, x, 522)
    names = [
        "Timber",
        "Fasteners",
        "Controls",
        "Plywood",
        "Panel",
        "Assembly",
        "Electrical",
        "Fixtures",
        "Repair",
    ]
    records = [["Station", "Net", "Tax", "Net", "Tax"]] + [
        [name, *[str(1543 + 100 * i + 10 * j) for j in range(4)]] for i, name in enumerate(names)
    ]
    page.setFont("Helvetica", 9)
    for i, row in enumerate(records):
        for x, value in zip(xs[:-1], row, strict=True):
            page.drawString(x + 6, 671 - 18 * i, value)
    page.setFont("Helvetica", 7)
    page.drawString(517, 507, "Side")
    page.setFont("Helvetica", 10)
    page.drawString(138, 505, "Audit 639")
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("Audit 639") == 1, doc.content
    assert doc.content.count("Side") == 1
    assert all(doc.content.count(field) == 1 for record in records[1:] for field in record)
