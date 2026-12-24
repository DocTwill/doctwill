import pytest
from test_pdf_painted_columns import load, rows, t


@pytest.mark.parametrize("group", [2, 3])
def test_fields_printed_in_turns_keep_their_rows(tmp_path, group):
    fields = [["Unit", "Area", "Ref", "Trips", "Ratio", "Amount"]]
    fields += [
        [f"North {i}", f"Section {i + 1}", f"A5-{i:02}", str(3200 + 6 * i), f"{10 + i}.75%", f"$54.{31 + i}"]
        for i in range(12)
    ]
    xs = [42, 122, 265, 361, 444, 515]
    content = b"".join(
        t(x, 100 + 15 * r, cells[c], 8)
        for n in range(group)
        for r, cells in enumerate(fields)
        for c, x in enumerate(xs)
        if c % group == n
    )
    after = "The details are presented in the following notes."
    text = load(tmp_path, content + t(42, 330, after, 11))
    assert rows(text) == fields, text
    assert text.count(after) == 1


def test_separate_tables_at_matching_heights_stay_separate(tmp_path):
    data = []
    expected = []
    for k, xs in enumerate([(44, 145, 218), (320, 420, 500)]):
        for i in range(7):
            items = [f"Class {k}-{i}", str(10 + i + k), str(28 + i + k)]
            expected.append(items)
            data += [t(x, 135 + 15 * i, word) for x, word in zip(xs, items, strict=True)]
    result = load(tmp_path, b"".join(data))
    assert rows(result) == expected, result
