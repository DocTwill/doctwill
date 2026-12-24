"""Timetables whose centered labels cover several rows."""

import doctwill
import pytest
from test_pdf_painted_columns import load, page, rows, t


def timetable(groups, *, first=True, prose=False):
    labels = b"".join(t(72, 128 + 64 * k, name, 9, b"F2") for k, name in enumerate(groups))
    values = []
    for k in range(len(groups)):
        values.append(
            [[f"{6 + k + 2 * j + c // 2:02}:{10 + (c % 2) * 30}" for c in range(3)] for j in range(3)]
        )
    times = b"".join(
        t(x, 112 + 64 * k + 16 * r, ("Gate " if prose else "") + row[c])
        for k in range(len(groups))
        for c, x in enumerate((200, 270, 340))
        for r, row in enumerate(values[k])
    )
    return (labels + times if first else times + labels), values


@pytest.mark.parametrize("first", [True, False])
def test_a_centered_label_beside_times_names_all_the_rows(tmp_path, first):
    groups = ["Section 2", "Section 6"]
    stream, times = timetable(groups, first=first)
    path = page(tmp_path / "services.pdf", stream)
    doc = doctwill.load(path, include_table_cells=True)
    text = doc.content
    expected = [
        [name, *block[0]] if i == 0 else block[i]
        for name, block in zip(groups, times, strict=True)
        for i in range(3)
    ]
    assert [[item for item in row if item] for row in rows(text)] == expected, text
    assert text.count('rowspan="3"') == 2
    (table,) = doc.tables
    assert table["rows"] == 6 and table["columns"] == 4
    assert [(cell["row"], cell["text"]) for cell in table["cells"] if cell["column"] == 1] == [
        (1, groups[0]),
        (4, groups[1]),
    ]


def test_a_multiline_text_does_not_create_timetable_rows(tmp_path):
    groups = ["Section 2", "Section 6"]
    stream, _ = timetable(groups, prose=True)
    text = load(tmp_path, stream)
    assert 'rowspan="3"' not in text
    assert text.count("Gate ") == 18


def colored(groups, *, aligned=True):
    names = ["Blue", "Amber", "Coral"]
    labels = []
    times = []
    expected = []
    y = 112
    for group, count in enumerate(groups):
        mid = (count - 1) * 8 if aligned else 0
        labels.append(t(72, y + mid, names[group], 9, b"F2"))
        for i in range(count):
            hour = 6 + len(times)
            entries = [f"{hour:02}:{m}" for m in [11, 27, 43]]
            times.append((y, entries))
            expected.append(([names[group]] if i == 0 else []) + entries)
            y += 16
        y += 16
    stream = t(72, 75, "Scheduled connections", 13, b"F2") + b"".join(labels)
    stream += b"".join(t(x, y, row[c]) for c, x in enumerate((200, 270, 340)) for y, row in times)
    return stream + t(72, y + 54, "Details may vary with the season."), expected


@pytest.mark.parametrize("groups", [[2, 4], [3, 3, 3]])
def test_a_label_uses_the_height_of_its_own_group(tmp_path, groups):
    stream, expected = colored(groups)
    text = load(tmp_path, stream)
    assert [[item for item in row if item] for row in rows(text)] == expected, text
    assert text.index("Scheduled connections") < text.index("Blue") < text.index("Details may vary")
    for height in set(groups):
        assert text.count(f'rowspan="{height}"') == groups.count(height)


def test_labels_on_the_first_line_do_not_claim_other_rows(tmp_path):
    stream, _ = colored([3, 3], aligned=False)
    text = load(tmp_path, stream)
    assert 'rowspan="3"' not in text
    for label in ["Blue", "Amber"]:
        assert text.count(label) == 1
