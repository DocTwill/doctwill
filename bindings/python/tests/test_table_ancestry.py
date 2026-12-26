"""A split in the middle of a group retains its current parent labels."""

import doctwill
import pytest
from doctwill._native import count_tokens
from test_group_titles import NAMES, html, word
from test_header_look import write


def table(path, rows):
    if path.suffix in {".ods", ".xls"}:
        from test_framed_rows import ods, xls

        (ods if path.suffix == ".ods" else xls)(path, rows, [[]] * len(rows[0]), ())
    else:
        write(path, [list(map(str, row)) for row in rows])
    return path


def numbered():
    for section, label in [(2, "Expenses"), (3, "Income")]:
        for branch, title in enumerate(["Seasonal", "Fixed"], 1):
            prefix = [f"{section}. {label}"] if branch == 1 else []
            headings = [*prefix, f"{section}.{branch} {title}"]
            yield headings, [[f"Item {section}x{branch}x{n:02}", str(n + 2), str(n + 3)] for n in range(24)]


@pytest.mark.parametrize("kind", ["docx", "rtf", "html", "xls", "ods", "merged", "wide"])
@pytest.mark.parametrize("size", [80, 160])
def test_a_numbered_sibling_stays_under_its_parent(tmp_path, kind, size):
    groups = list(numbered())
    if kind in {"merged", "wide"}:
        path = (
            html(tmp_path / "ledger.html", groups)
            if kind == "wide"
            else word(tmp_path / "ledger.docx", groups)
        )
    else:
        rows = [NAMES]
        for labels, body in groups:
            rows.extend([[title, "", ""] for title in labels])
            rows.extend(body)
        path = table(tmp_path / f"ledger.{kind}", rows)
    (item,) = doctwill.ingest(path, chunk_size=size)
    assert len(item.chunks) > 4
    for packet in item.chunks:
        assert count_tokens(packet["text"]) <= size
    for section, own, other in [(2, "Expenses", "Income"), (3, "Income", "Expenses")]:
        for branch, label in [(1, "Seasonal"), (2, "Fixed")]:
            body = f"Item {section}x{branch}x"
            packets = [packet["text"] for packet in item.chunks if body in packet["text"]]
            assert len(packets) >= 2
            for text in packets:
                assert text.count(f"{section}. {own}") == 1
                assert text.count(f"{section}.{branch} {label}") == 1
                if text not in (packets[0], packets[-1]):
                    assert other not in text
            assert not any("Seasonal" in text and "x1x" not in text for text in packets[1:] if branch == 2)


def test_an_unrelated_number_or_new_unnumbered_section_drops_the_old_parent(tmp_path):
    first, second, *_ = numbered()
    path = html(
        tmp_path / "ledger.html", [first, (["20.4 Deferred"], second[1]), (["Other notes"], first[1])]
    )
    (item,) = doctwill.ingest(path, chunk_size=100)
    changed = [packet["text"] for packet in item.chunks if "x2x" in packet["text"]]
    assert len(changed) > 2 and all("Expenses" not in text for text in changed[1:])
    assert "Expenses" not in item.chunks[-1]["text"] and "Deferred" not in item.chunks[-1]["text"]


@pytest.mark.parametrize("kind", ["docx", "rtf", "html", "xls", "ods"])
def test_repeating_children_of_different_subtotals_keep_the_correct_outer_label(tmp_path, kind):
    rows = [["Place", "Units", "Ships"]]
    for i in range(12):
        rows += [[f"Depot {i:02}", 50 + i, 20], ["  Open", 30 + i, 15], ["  Closed", 20, 5]]
    path = table(tmp_path / f"depots.{kind}", rows)
    (item,) = doctwill.ingest(path, chunk_size=43)
    assert len(item.chunks) > 4
    current = 0
    saw_split = False
    for packet in item.chunks:
        text = packet["text"]
        assert count_tokens(text) <= 43
        for line in text.splitlines():
            if "Open" in line or "Closed" in line:
                assert f"Depot {current:02}" in text
                saw_split |= "Closed" in line and "Open" not in text
            if "Closed" in line:
                current += 1
    assert current == 12 and saw_split


def test_unrelated_amounts_with_repeated_labels_are_not_subtotals(tmp_path):
    rows = [["Place", "Units", "Ships"]]
    for i in range(12):
        rows += [[f"Depot {i:02}", 500 + i, 20], ["Open", 30 + i, 15], ["Closed", 20, 5]]
    path = table(tmp_path / "depots.docx", rows)
    (item,) = doctwill.ingest(path, chunk_size=43)
    text = "\n".join(packet["text"] for packet in item.chunks)
    assert all(text.count(f"Depot {i:02}") == 1 for i in range(12))
