"""A chart or a row of boxes can be painted a line at a time, like a table."""

import doctwill
import pytest
from test_pdf_order import key, page, t


@pytest.mark.parametrize("draw", ["row", "box", "reverse"])
@pytest.mark.parametrize("framed", [False, True])
@pytest.mark.parametrize("pitch", [109, 140, 175])
def test_wrapped_captions_are_read_one_box_at_a_time(tmp_path, draw, framed, pitch):
    captions = [("Gather the", "raw samples"), ("Check the", "measurements"), ("Write the", "report")]
    before = "Quality process"
    after = "The resulting report is filed with the branch office."
    runs = t(72, 72, before, 15, b"F2")
    if framed:
        runs += b"".join(b"%d 557 100 65 re S\n" % (60 + i * pitch) for i in range(3))
    labels = [
        t(70 + pitch * i, 195 + j * 14, words, 11)
        for i, caption in enumerate(captions)
        for j, words in enumerate(caption)
    ]
    if draw == "row":
        labels = labels[::2] + labels[1::2]
    elif draw == "reverse":
        labels = [labels[i] + labels[i + 1] for i in range(len(labels) - 2, -1, -2)]
        captions.reverse()
    runs += b"".join(labels) + t(72, 288, after, 11)
    doc = doctwill.load(page(tmp_path / "process.pdf", runs))
    expected = [before, *(" ".join(pair) for pair in captions), after]
    assert key(doc.content) == key(" ".join(expected))
    assert not doc.tables and "|" not in doc.content


@pytest.mark.parametrize(
    "ticks",
    [
        ["Q1", "Q2", "Q3", "Q4", "25 %", "14 %"],
        ["2", "3", "4", "5", "7", "9"],
        ["Start", "Run", "Wait", "Check", "Pass", "Reset"],
    ],
)
@pytest.mark.parametrize("side", ["left", "right"])
@pytest.mark.parametrize("framed", [False, True])
@pytest.mark.parametrize("shift", [0, 3, 6])
def test_plot_labels_leave_the_paragraph_whole(tmp_path, side, framed, shift, ticks):
    lines = [
        "Before beginning the first test,",
        "look for the correct setting on",
        "the blue handle. Turn it slowly",
        "until the yellow light appears.",
        "Choose a new setting for every",
        "new sample from the workshop.",
    ]
    title = "Test instructions"
    runs = t(72, 72, title, 15, b"F2")
    body, axis = (303, 72) if side == "left" else (72, 344)
    if framed:
        runs += b"%d 485 200 140 re S\n" % (axis - 14)
    for i, (line, tick, dx) in enumerate(zip(lines, ticks, [24, 44, 0, 76, 28, 0], strict=True)):
        top = 196 + 14 * i
        runs += t(body, top, line, 11) + t(axis + dx, top + shift, tick, 8)
    doc = doctwill.load(page(tmp_path / "figure.pdf", runs))
    words = key(doc.content)
    assert words in {key(" ".join([title, *lines, *ticks])), key(" ".join([title, *ticks, *lines]))}
    assert not doc.tables


def test_a_rule_through_a_grid_keeps_its_rows(tmp_path):
    labels = [("Gather the", "raw samples"), ("Check the", "measurements"), ("Write the", "report")]
    runs = t(72, 72, "Quality process", 15, b"F2")
    runs += b"".join(b"%d 557 100 65 re S\n" % (60 + i * 100) for i in range(3))
    runs += b"60 588 m 360 588 l S\n"
    for i, row in enumerate(zip(*labels, strict=True)):
        runs += b"".join(t(70 + j * 100, 195 + 14 * i, label, 11) for j, label in enumerate(row))
    runs += t(72, 288, "The resulting report is filed with the branch office.", 11)
    doc = doctwill.load(page(tmp_path / "grid.pdf", runs))
    assert [(table["rows"], table["columns"]) for table in doc.tables] == [(2, 3)]
    for row in zip(*labels, strict=True):
        assert key(" ".join(row)) in key(doc.content)
