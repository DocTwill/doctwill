"""The words of a label that stand below each other in every row, and runs that several cells share."""

from __future__ import annotations

import doctwill
import pytest

TOWNS = [
    "Aldby",
    "Barrow on Sea",
    "Corley",
    "Denham Green",
    "Elsdon",
    "Formby upon Water",
    "Garton",
    "Hexham",
]


def tables(text):
    """The Markdown tables of a text, each a list of rows of cells."""
    found, last = [], ""
    for line in text.split("\n"):
        if line.startswith("|"):
            if not last.startswith("|"):
                found.append([])
            found[-1].append([cell.strip() for cell in line.strip().strip("|").split("|")])
        last = line
    for rows in found:
        assert len({len(row) for row in rows}) == 1
        del rows[1]
    return found


def page(path, rows, *, left=230, pitch=60, joined=(), font="Helvetica", size=9):
    """Rows of a label and values. The values of the `joined` rows are painted in one run."""
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), invariant=1)
    canvas.setFont(font, size)
    for i, (label, *values) in enumerate(rows):
        y = 700 - 15 * i
        canvas.drawString(60, y, label)
        if i in joined:
            gap = pitch - canvas.stringWidth(values[0] + " ", font, size)
            canvas.drawString(left, y, " ".join(values), wordSpace=gap)
            continue
        for j, value in enumerate(values):
            canvas.drawString(left + pitch * j, y, value)
    canvas.save()
    return doctwill.load(path).content


def numbers(labels, width=4):
    return [[label, *(f"{11 + i},{137 + 31 * j}" for j in range(width))] for i, label in enumerate(labels)]


@pytest.mark.parametrize("font", ["Helvetica", "Times-Roman", "Courier"])
@pytest.mark.parametrize(
    "label", ["Group {}", "Creditor group {}", "{} January 1994", "Class {} of the school"]
)
def test_the_words_of_a_label_are_one_cell(tmp_path, label, font):
    rows = numbers([label.format(i + 1) for i in range(8)])
    content = page(tmp_path / "a.pdf", rows, font=font)
    assert tables(content) == [rows]
    assert content.count(rows[2][0]) == 1


def test_a_column_of_words_with_room_before_it_stays_a_column(tmp_path):
    rows = [["Group", f"{i + 1}", f"{11 + i},137", f"{11 + i},168"] for i in range(8)]
    assert tables(page(tmp_path / "a.pdf", rows, left=95)) == [rows]


def test_numbers_that_stand_close_stay_apart(tmp_path):
    rows = numbers([f"Group {i + 1}" for i in range(8)], width=6)
    assert tables(page(tmp_path / "a.pdf", rows, pitch=29)) == [rows]


@pytest.mark.parametrize("font", ["Helvetica", "Times-Roman", "Courier"])
def test_the_lines_of_addresses_are_no_table(tmp_path, font):
    towns = [["Head office", "14 Harbour Lane", "East Barrow KT 40118"]]
    towns.append(["Branch office", "9 Mill Street", "North Quay KT 40962"])
    towns.append(["Store", "77 Station Road", "Old Denham KT 40310"])
    lines = [line for town in towns for line in town]
    content = page(tmp_path / "a.pdf", [[line] for line in lines], font=font)
    assert tables(content) == []
    assert all(line in content for line in lines)


def test_a_run_that_several_cells_share_is_not_repeated_below_the_table(tmp_path):
    rows = numbers(TOWNS)
    content = page(tmp_path / "a.pdf", rows, joined=(2, 3, 5))
    assert tables(content) == [rows]
    for row in rows:
        for value in row:
            assert content.count(value) == 1
