"""Tilted printed baselines and numbers at the ends of chart bars."""

from itertools import pairwise

import doctwill
import pytest
from test_pdf_paint import canvas, rows

LABELS = ["Repair", "Office", "Division", "Front", "Warehouse", "Collection"]


def tilted(path, slope, *, order="row", cols=4, jitter=False, affine=None):
    p = canvas(path)
    data = [["", "2018", "2019", "2020"]] + [
        [name, str(123 + i * 3), str(71 + 2 * i), str(39 + i)] for i, name in enumerate(LABELS)
    ]
    data = [row[:cols] for row in data]
    pieces = [(i, j) for i in range(len(data)) for j in range(cols) if data[i][j]]
    if order == "column":
        pieces.sort(key=lambda pair: pair[1])
    if affine is not None:
        p.transform(1, slope, -slope if affine == "rotate" else 0, 1, 0, 0)
    p.setFont("Helvetica", 10)
    for i, j in pieces:
        x = [72, 247, 344, 465][j]
        y = 690 - i * 17 + ((x - 72) * slope if affine is None else 0)
        if jitter:
            y += 0.45 * ((i + 2 * j) % 3 - 1)
            x += 0.4 * ((j + 2 * i) % 3 - 1)
        (p.drawRightString if j else p.drawString)(x, y, data[i][j])
    p.save()
    return doctwill.load(path), data


def bars(path, *, order="row", draw=True):
    p = canvas(path)
    p.setFont("Helvetica", 10)
    data = list(zip(LABELS, [12, 39, 24, 31, 18, 28], strict=True))
    if draw:
        p.setFillGray(0.6)
        for i, (name, amount) in enumerate(data):
            p.rect(198, 693 - i * 28, amount * 5, 11, fill=1, stroke=0)
        p.setFillGray(0)
    pieces = [(i, j) for i in range(len(data)) for j in range(2)]
    if order == "column":
        pieces.sort(key=lambda item: item[1])
    for i, j in pieces:
        name, amount = data[i]
        if j == 0:
            p.drawString(72, 695 - 28 * i, name)
        else:
            p.drawString(202 + amount * 5, 695 - 28 * i, str(amount))
    p.save()
    return doctwill.load(path), data


@pytest.mark.parametrize("order", ["row", "column"])
@pytest.mark.parametrize("slope", [0.0, 0.015, 0.034, -0.034, 0.04, -0.04, 0.05, -0.05])
def test_one_common_slope_keeps_each_record_under_its_year(tmp_path, order, slope):
    doc, expected = tilted(tmp_path / "records.pdf", slope, order=order)
    assert rows(doc.content) == expected, doc.content
    assert [t["columns"] for t in doc.tables] == [4]


@pytest.mark.parametrize("order", ["row", "column"])
@pytest.mark.parametrize("draw", [False, True])
def test_only_drawn_bars_explain_the_staggered_values(tmp_path, order, draw):
    doc, expected = bars(tmp_path / "plot.pdf", order=order, draw=draw)
    if draw:
        assert not rows(doc.content), doc.content
        assert all(f"{name} {amount}" in doc.content for name, amount in expected)
    else:
        assert [[v for v in row if v] for row in rows(doc.content)] == [
            [name, str(amount)] for name, amount in expected
        ]


@pytest.mark.parametrize("order", ["row", "column"])
@pytest.mark.parametrize("slope", [0.04, -0.04])
def test_baseline_noise_on_a_two_year_scan(tmp_path, order, slope):
    doc, expected = tilted(tmp_path / "narrow.pdf", slope, order=order, cols=3, jitter=True)
    assert rows(doc.content) == expected, doc.content
    assert [t["columns"] for t in doc.tables] == [3]


@pytest.mark.parametrize("affine", ["rotate", "shear"])
@pytest.mark.parametrize("slope", [0.04, -0.04])
@pytest.mark.parametrize("cols", [3, 4])
def test_the_same_rows_when_the_letters_tilt_with_the_page(tmp_path, affine, slope, cols):
    doc, expected = tilted(tmp_path / "angle.pdf", slope, order="column", cols=cols, affine=affine)
    assert rows(doc.content) == expected, doc.content
    assert [t["columns"] for t in doc.tables] == [cols]


def diagram(path, *, markers="square", order="row", stagger=0, line=True):
    p = canvas(path)
    names = [
        ["Cedar", "Harbor", "Ridge"],
        ["Dawn", "Coal", "West"],
        ["Heath", "Palms", "Ford"],
        ["Stone", "Olive", "Beacon"],
        ["Coast", "Maple", "Bay"],
    ]
    points = [(i, j, 84 + j * 147 + (i % 2) * stagger, 680 - 42 * i) for i in range(5) for j in range(3)]
    p.setFont("Helvetica", 10)
    if order == "column":
        points.sort(key=lambda v: v[1])
    if line:
        p.setStrokeColorRGB(0.8, 0.35, 0.15)
        p.setLineWidth(1.8)
        route = [(0, 2), (1, 1), (2, 2), (3, 1), (4, 0)]

        def locate(i, j):
            return 84 + j * 147 + (i % 2) * stagger - 9, 683 - 42 * i

        for (i, j), (a, b) in pairwise(route):
            p.line(*locate(i, j), *locate(a, b))
    p.setFillColorRGB(0.1, 0.32, 0.52)
    for i, j, x, y in points:
        if markers == "square":
            p.rect(x - 11.5, y + 0.5, 5, 5, fill=1, stroke=0)
        if markers == "circle":
            p.circle(x - 9, y + 3, 2.5, fill=1, stroke=0)
    p.setFillColorRGB(0, 0, 0)
    for i, j, x, y in points:
        p.drawString(x, y, names[i][j])
    p.save()
    return doctwill.load(path), names


@pytest.mark.parametrize("order", ["row", "column"])
@pytest.mark.parametrize("markers", ["square", "circle"])
@pytest.mark.parametrize("stagger", [0, 36])
def test_connected_markers_identify_map_labels_instead_of_cells(tmp_path, order, markers, stagger):
    doc, names = diagram(tmp_path / "route.pdf", markers=markers, order=order, stagger=stagger)
    assert not rows(doc.content) and not doc.tables, doc.content
    assert all(doc.content.count(name) == 1 for row in names for name in row)


@pytest.mark.parametrize(("markers", "line"), [("square", False), (None, True), (None, False)])
def test_isolated_dots_and_lines_do_not_outvote_an_ordinary_table(tmp_path, markers, line):
    doc, names = diagram(tmp_path / "ordinary.pdf", markers=markers, line=line)
    assert rows(doc.content) == names, doc.content
