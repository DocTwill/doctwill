"""Close columns whose values are never painted far apart."""

import doctwill
import pytest
from test_pdf_paint import canvas, rows, width


def pairs(path, right, *, together=False, shifted=False, by_group=False):
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.drawString(72, 720, "Area")
    for x, name in [(260, "Indoor"), (368, "Outdoor")]:
        page.drawCentredString(x + 9, 720, name)
    labels = ["Orange", "Green", "Blue", "Yellow", "Purple", "Black"]
    expected = [[label] for label in labels]
    positions = [(i, group) for i in range(len(labels)) for group in range(2)]
    if by_group:
        positions.sort(key=lambda pos: pos[1])
    for i, group in positions:
        y = 700 - 16 * i
        if group == 0:
            page.drawString(72, y, labels[i])
        end = [260, 368][group]
        first = str(315 + group + i * 2)
        second = right.format(i + group + 1)
        if together:
            page.drawRightString(end + width(" " + second), y, first + " " + second)
        else:
            end += 5 * (i % 2) if shifted else 0
            page.drawRightString(end, y, first)
            page.drawString(end + 4, y, second)
        expected[i].extend([first, second])
    page.save()
    return doctwill.load(path, include_table_cells=True), expected


@pytest.mark.parametrize("right", ["{},51%", "${}.50", "1{}.00"])
@pytest.mark.parametrize("together", [True, False])
@pytest.mark.parametrize("by_group", [True, False])
def test_counts_and_shares_under_one_heading_stand_apart(tmp_path, right, together, by_group):
    doc, expected = pairs(tmp_path / "counts.pdf", right, together=together, by_group=by_group)
    assert rows(doc.content)[1:] == expected
    (table,) = doc.tables
    assert [(c["column"], c.get("colspan", 1), c["text"]) for c in table["cells"] if c["row"] == 1] == [
        (1, 1, "Area"),
        (2, 2, "Indoor"),
        (4, 2, "Outdoor"),
    ]


@pytest.mark.parametrize("right", ["(3{}%)", "- {}3", "{}10", "{}10.50", "5{} 64"])
def test_parentheses_ranges_and_groups_of_digits_stay_whole(tmp_path, right):
    doc, expected = pairs(tmp_path / "groups.pdf", right)
    assert rows(doc.content)[1:] == [[label, a + " " + b, c + " " + d] for label, a, b, c, d in expected]


def test_a_pair_without_matching_edges_stays_whole(tmp_path):
    doc, expected = pairs(tmp_path / "ragged.pdf", "{}%", shifted=True)
    assert rows(doc.content)[1:] == [[label, a + " " + b, c + " " + d] for label, a, b, c, d in expected]
