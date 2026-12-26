"""Headers printed on one line above separate PDF tables."""

import re
from collections import Counter

import doctwill
import pytest
from test_pdf_painted_columns import by_column, page, rows, t


def shared_names(tmp_path, first, step, unrelated=False, measures=False, *, note=b""):
    left = [
        ("Chestnut", "16", "21"),
        ("Oak", "290", "371"),
        ("Walnut", "35", "24"),
        ("Teak", "169", "178"),
        ("Maple", "41", "32"),
        ("Poplar", "21", "15"),
    ]
    right = [
        ("Azure", "27", "13"),
        ("Gold", "332", "284"),
        ("White", "91", "341"),
        ("Silver", "16", "18"),
        ("Green", "62", "79"),
        ("Coral", "8", "4"),
    ]
    labels = [("Wood", "2022", "2023"), ("Finish", "2022", "2023")]
    if measures:
        labels = [("Wood", "Peak", "Mean"), ("Finish", "Peak", "Mean")]
    if unrelated:
        labels = [("Page", "131", "140"), ("Note", "470", "541")]
    header = b"".join(
        t(x, 92, word, 9, b"F2")
        for x, word in zip([42, 233, 272, 322, 497, 550], labels[0] + labels[1], strict=True)
    )
    data = by_column(left, [42, 252, 291], 113, 16) + by_column(right, [322, 517, 570], 117, step)
    stream = header + data if first else data + header
    result = doctwill.load(page(tmp_path / "tables.pdf", stream + note))
    return result, left, right, labels


@pytest.mark.parametrize("first", [True, False])
@pytest.mark.parametrize("step", [15, 19])
def test_simultaneous_names_above_separate_tables(tmp_path, first, step):
    result, left, right, labels = shared_names(tmp_path, first, step)
    assert rows(result.content) == [list(r) for r in [labels[0], *left, labels[1], *right]], result.content
    assert result.content.count("2022") == result.content.count("2023") == 2
    assert [table["headers"] for table in result.tables] == [list(row) for row in labels]


def test_repeated_names_of_measures_are_also_shared(tmp_path):
    doc, left, right, labels = shared_names(tmp_path, False, 19, measures=True)
    assert rows(doc.content) == [list(r) for r in [labels[0], *left, labels[1], *right]], doc.content
    assert [table["headers"] for table in doc.tables] == [list(row) for row in labels]


def test_a_line_of_amounts_is_not_two_headers(tmp_path):
    result, left, right, labels = shared_names(tmp_path, False, 19, unrelated=True)
    assert all(list(r) in rows(result.content) for r in [*left, *right])
    assert all(result.content.count(label[0]) == 1 for label in labels)
    assert not any(list(label) in rows(result.content) for label in labels)


@pytest.mark.parametrize("gap", [22, 42])
def test_a_complete_row_of_names_on_a_tall_band(tmp_path, gap):
    data = [
        ("Chestnut", "16", "21"),
        ("Oak", "290", "371"),
        ("Walnut", "35", "24"),
        ("Teak", "169", "178"),
        ("Maple", "41", "32"),
        ("Poplar", "21", "15"),
    ]
    labels = ("Wood", "2022", "2023")
    header = b"".join(t(x, 92, word, 9, b"F2") for x, word in zip([42, 233, 272], labels, strict=True))
    stream = header + by_column(data, [42, 252, 291], 92 + gap, 16)
    doc = doctwill.load(page(tmp_path / "high.pdf", stream))
    assert rows(doc.content) == [list(r) for r in [labels, *data]], doc.content


@pytest.mark.parametrize("x,top", [(114, 89), (398, 89), (114, 196), (398, 215)])
@pytest.mark.parametrize("first", [True, False])
def test_text_at_the_edge_of_one_inferred_table_is_never_swallowed(tmp_path, x, top, first):
    # The marker has its own baseline in a gap between columns. Its
    # center still lies just inside one of the two table rectangles.
    marker = "Audit 13827"
    document, left, right, labels = shared_names(tmp_path, first, 19, note=t(x, top, marker, 9))
    expected = [marker, *(v for row in [*labels, *left, *right] for v in row)]
    source = Counter(c for c in "".join(expected) if c.isalnum())
    body = re.sub(r"<[^>]+>", "", document.content)
    assert Counter(c for c in body if c.isalnum()) == source, document.content
