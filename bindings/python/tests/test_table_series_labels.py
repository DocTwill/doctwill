"""A second label is safe to repeat over an advancing key, even without a merge."""

import doctwill
import pytest
from doctwill._native import count_tokens
from test_header_look import write

NAMES = ["Region", "Depot", "Year", "Units"]


def table(path, rows):
    rows = [NAMES, *rows]
    if path.suffix == ".pdf":
        from test_pdf_table_spans import tagged

        body = [
            [("TH" if i == 0 else "TD", j, str(s), "") for j, s in enumerate(row)]
            for i, row in enumerate(rows)
        ]
        tagged(path, [body], head=1)
    elif path.suffix == ".xlsx":
        from test_sheet_tables import book

        book(path, dict(enumerate(rows, 1)))
    elif path.suffix in {".xls", ".ods"}:
        from test_framed_rows import ods, xls

        (ods if path.suffix == ".ods" else xls)(path, rows, [[]] * 4, ())
    else:
        write(path, [list(map(str, row)) for row in rows])
    return path


@pytest.mark.parametrize("kind", ["pdf", "docx", "rtf", "html", "xls", "ods", "xlsx"])
@pytest.mark.parametrize("series", [[2015 + i for i in range(9)], [f"Q{i}" for i in range(1, 10)]])
def test_later_passages_say_both_labels_above_their_first_key(tmp_path, kind, series):
    rows = []
    labels = {}
    for i, (region, depot) in enumerate([("West", "Town"), ("North", "Bay"), ("East", "Hill")]):
        for offset, key in enumerate(series):
            units = 5500 + 100 * i + offset
            labels[str(units)] = region, depot
            rows.append([*(["", ""] if offset else [region, depot]), key, units])
    path = table(tmp_path / f"volume.{kind}", rows)
    (item,) = doctwill.ingest(path, chunk_size=64)
    assert len(item.chunks) > 3
    seen = set()
    for packet in item.chunks:
        text = packet["text"]
        assert count_tokens(text) <= 64
        keys = [key for key in labels if key in text]
        for key in keys:
            region, depot = labels[key]
            assert region in text and depot in text, text
            assert key not in seen
            seen.add(key)
    assert seen == set(labels)


@pytest.mark.parametrize("kind", ["docx", "xlsx", "pdf"])
@pytest.mark.parametrize(
    "new",
    [
        [45 + i for i in range(8)],
        [2025] * 8,
        ["Total"] * 8,
        [2023, 2027, 2028, 2029, 2030, 2031, 2032, 2033],
        [2023, 2020, 2019, 2018, 2017, 2016, 2015, 2014],
    ],
)
def test_amounts_totals_and_discontinuous_keys_do_not_copy_a_second_label(tmp_path, kind, new):
    rows = [["West", "Old label", 2022, 44], *[["", "", key, 700 + i] for i, key in enumerate(new)]]
    path = table(tmp_path / f"volume.{kind}", rows)
    (item,) = doctwill.ingest(path, chunk_size=64)
    assert len(item.chunks) > 1
    assert "Old label" not in item.chunks[-1]["text"]


@pytest.mark.parametrize("kind", ["docx", "xlsx", "pdf"])
def test_a_change_in_one_label_cancels_the_old_pair(tmp_path, kind):
    rows = [["West", "Town", 2020, 500], ["", "", 2021, 501], ["", "Creek", 2022, 502]]
    rows.extend([["", "", 2023 + i, 503 + i] for i in range(9)])
    path = table(tmp_path / f"pairs.{kind}", rows)
    (item,) = doctwill.ingest(path, chunk_size=64)
    last = item.chunks[-1]["text"]
    assert "Town" not in last and "West" in last and "Creek" in last
